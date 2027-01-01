//! Reviewed MCP providers behind the broker.

mod checks;
mod fit;
pub(crate) mod mcp;
mod program;
pub(super) mod sessions;
mod transport;

use serde_json::Value;
use ticketd_core::{
    connector_calls::ConnectorChangePassage,
    connector_setup::{ConnectorId, ToolKind},
};

use super::{Input, ItemName, PreparedChange, PreparedRead, ReadAnswer, ReadError, ReadTool};

/// Describes the visible tools and normalizes requests without invoking the service.
/// The broker owns credentials, the live tool check, approvals and all requests
/// on the wire.
pub trait RemoteConnector: Send + Sync {
    fn id(&self) -> ConnectorId;
    fn address(&self) -> &str;
    fn service(&self) -> &str;

    fn folder(&self) -> Option<&crate::FolderRemote> {
        None
    }

    fn program(&self) -> Option<&crate::FolderRemote> {
        None
    }

    fn alias(&self) -> Option<&str> {
        None
    }

    fn binding_address(&self) -> &str {
        self.address()
    }

    fn setup_status(
        &self,
        _: &Workspace,
    ) -> Result<Option<ticketd_core::connector_setup::PluginConnectorStatus>, ticketd_core::Error>
    {
        Ok(None)
    }

    fn uses_bearer(&self) -> bool {
        true
    }

    fn headers(&self, _: &ConnectorCredential) -> Result<reqwest::header::HeaderMap, ReadError> {
        Ok(reqwest::header::HeaderMap::new())
    }

    fn classify_live(&self, _: &Tool) -> Option<ToolKind> {
        None
    }

    fn safe_projection(&self, _: &Value) -> bool {
        true
    }

    fn read_tools(&self) -> Vec<ReadTool>;
    fn change_tools(&self) -> Vec<ReadTool>;
    fn kind(&self, tool: &str) -> ToolKind;

    fn wire_tool<'a>(&self, tool: &'a str) -> &'a str {
        tool
    }

    fn discovered_tool(&self, tool: ReadTool, _schema: &ToolShape) -> ReadTool {
        tool
    }

    fn shape_for_review(&self, shape: &ToolShape) -> Value {
        json!({"input": shape.input, "output": shape.output})
    }

    fn can_read_back(&self, _tool: &str) -> bool {
        false
    }

    /// A change that depends on a particular reviewed comparison read.
    fn required_comparison_read(&self, _tool: &str) -> Option<&str> {
        None
    }

    /// A public read can accept more inputs than a change can supply for comparison.
    fn supports_comparison_read(&self, _change: &str, read: &str, input: &Value) -> bool {
        self.supports(read, input)
    }

    /// Require provider-specific fields in the reviewed and live wire schema.
    fn supports(&self, _tool: &str, _input_schema: &Value) -> bool {
        true
    }

    /// Every request ticketd can send to this service tool, when ticketd
    /// writes the whole request itself. A saved tool whose definition changed
    /// then stays on if the change cannot affect any of these requests.
    /// `None` keeps the exact match, as for every tool the agent shapes.
    /// The requests must carry every input ticketd can ever fill in, and at
    /// least one of them must leave out each input it does not always send.
    /// `input_schema` is the definition the requests are written for: a
    /// service tool can ask for another shape of request than it used to.
    fn sent_requests(&self, _wire_tool: &str, _input_schema: &Value) -> Option<Vec<Input>> {
        None
    }

    /// Whether `supports` accepts this live schema for every reviewed tool
    /// that is sent through the service tool, or for the hidden tool itself.
    fn supports_wire_tool(&self, wire_tool: &str, input_schema: &Value) -> bool {
        let mut any = false;
        for tool in self.read_tools().iter().chain(self.change_tools().iter()) {
            if self.wire_tool(&tool.tool) == wire_tool {
                any = true;
                if !self.supports(&tool.tool, input_schema) {
                    return false;
                }
            }
        }
        any || self.supports(wire_tool, input_schema)
    }

    /// Guidance when a saved connection no longer offers any public tools.
    fn no_public_tools_message(&self) -> Option<&'static str> {
        None
    }

    /// A provider-owned, argument-free read required before its public tools.
    fn session_probe(&self) -> Option<&'static str> {
        None
    }

    fn check_session_probe(
        &self,
        _result: &Value,
        _input: Option<&Input>,
        _saved_scope: Option<&str>,
    ) -> Result<(), SessionProbeError> {
        Ok(())
    }

    /// Describe a hidden, read-only status check for an admitted change.
    fn poll_change(&self, _change: &PreparedChange, _result: &Value) -> Option<ChangePoll> {
        None
    }

    /// Verify that a status reply still describes the originally admitted task.
    fn change_status_matches(
        &self,
        _change: &PreparedChange,
        _original: &Input,
        _response: &Value,
    ) -> bool {
        false
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError>;

    /// Adapt a prepared read to a checked wire schema before validating its arguments.
    fn read_arguments(
        &self,
        _tool: &str,
        _input_schema: &Value,
        input: Input,
    ) -> Result<Input, ReadError> {
        Ok(input)
    }

    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError>;

    /// Name the item a fresh comparison read describes.
    fn compared_item(&self, _change: &PreparedChange, _current: &ReadAnswer) -> Option<ItemName> {
        None
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError>;

    /// Project an MCP complete result. A change projection may report
    /// uncertainty, for example when the service applied only part of an edit.
    fn project_read(&self, call: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError>;

    fn project_comparison(
        &self,
        call: &PreparedRead,
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        self.project_read(call, result)
    }

    fn project_change(
        &self,
        call: &PreparedChange,
        approved: &[ConnectorChangePassage],
        result: Value,
    ) -> Result<ReadAnswer, ReadError>;

    /// Recognize provider-specific guidance in an unsuccessful read result.
    fn read_error(&self, _result: &Value) -> Option<ReadError> {
        None
    }
}

pub enum SessionProbeError {
    Expired,
    Reconnect,
    Refused(ReadError),
}

pub struct ChangePoll {
    pub tool: &'static str,
    pub input: Input,
    pub delay: Duration,
}

use std::{
    borrow::Cow,
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use reqwest::Client;
use rmcp::{
    RoleClient, ServiceError,
    model::{CallToolRequestParams, CallToolResponse, Tool},
    service::RunningService,
    transport::{
        common::client_side_sse::NeverRetry,
        streamable_http_client::{
            StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
        },
    },
};
use serde_json::json;
use ticketd_core::{
    Workspace,
    connector_calls::ReviewedConnectorTool,
    connector_setup::{ConnectorCredential, ConnectorCredentials, ToolShape},
};

use super::{OpenWorkspace, ReadPermit, ReadServer, changed_tool, service_changed_tool};
use crate::setup_mcp::{RESPONSE_LIMIT, serve_hosted};
use ticketd_core::plugins::ReadFault;

use mcp::{
    Fault, InventoryClient, RequestAuthority, call_tool_once, connection_changed, credential_error,
    discovery_timeout, initialize_fault, inventory, load_credential, safe_value, service_fault,
    unavailable, unexpected, watch_binding, withheld,
};
use transport::{FirstEffect, GuardedClient, WriteDispatch, platform_connector};

type RemoteLine = RunningService<RoleClient, InventoryClient>;

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) struct RemoteRead {
    pub(super) adapter: Arc<dyn RemoteConnector>,
    pub(super) workspace: Arc<OpenWorkspace>,
    pub(super) changes_recovered: bool,
    pub(super) sessions: Arc<sessions::HostedSessions>,
    pub(super) approval_retirement: Option<tokio::sync::watch::Receiver<()>>,
}

#[derive(Clone)]
pub(super) struct CredentialPin {
    pub(super) binding: Arc<ConnectorCredentials>,
    secret: Arc<ConnectorCredential>,
}

pub(super) enum Delivery {
    Unsent(ReadError),
    Unconfirmed,
    UnconfirmedWithGuidance(ReadError),
    Confirmed(ReadAnswer),
    Withheld(Cow<'static, str>),
}

fn credentials_for(
    workspace: &Workspace,
    adapter: &dyn RemoteConnector,
) -> Result<ConnectorCredentials, ticketd_core::connector_setup::ConnectorCredentialError> {
    if let Some(folder) = adapter.folder() {
        let (plugin, entry) = folder.approved_program();
        workspace.folder_connector_credentials(plugin, entry)
    } else {
        workspace.connector_credentials(adapter.id(), adapter.binding_address())
    }
}

async fn open_hosted(
    adapter: Arc<dyn RemoteConnector>,
    credentials: Arc<ConnectorCredentials>,
    secret: &ConnectorCredential,
    permit: &ReadPermit,
) -> Result<RemoteLine, Fault> {
    let inventory_changed = Arc::new(AtomicBool::new(false));
    let endpoint = adapter.address();
    // Keep the approved HTTPS resource checks intact while unit tests send MCP
    // to a synthetic loopback listener.
    #[cfg(test)]
    let endpoint = adapter
        .folder()
        .and_then(|folder| folder.test_transport_endpoint.as_deref())
        .unwrap_or(endpoint);
    let mut config = StreamableHttpClientTransportConfig::with_uri(endpoint.to_owned())
        .max_json_response_size(RESPONSE_LIMIT)
        .max_sse_event_size(RESPONSE_LIMIT)
        .max_error_response_size(0)
        .reinit_on_expired_session(false);
    if adapter.uses_bearer() {
        config = config.auth_header(secret.access_token());
    }
    config.retry_config = Arc::new(NeverRetry::default());
    let default_headers = adapter.headers(secret)?;
    let client = Client::builder()
        .no_proxy()
        .default_headers(default_headers.clone())
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| unavailable())?;
    tokio::time::timeout(DISCOVERY_TIMEOUT, async {
        let startup = Arc::new(Mutex::new(Some(permit.clone())));
        let guarded = GuardedClient {
            client,
            tool_connector: platform_connector().map_err(|_| unavailable())?,
            default_headers,
            startup: startup.clone(),
            credentials,
            inventory_changed: inventory_changed.clone(),
            adapter: adapter.clone(),
        };
        let line = serve_hosted(|| {
            (
                InventoryClient(inventory_changed.clone()),
                StreamableHttpClientTransport::with_client(guarded.clone(), config.clone()),
            )
        })
        .await
        .map_err(|error| initialize_fault(*error))?;
        startup
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        Ok(line)
    })
    .await
    .map_err(|_| discovery_timeout())?
}

async fn live_inventory(
    line: &RemoteLine,
    adapter: &dyn RemoteConnector,
    secret: &ConnectorCredential,
    previous: Option<&ConnectorCredential>,
    permit: &ReadPermit,
) -> Result<Vec<Tool>, Fault> {
    let tools = tokio::time::timeout(DISCOVERY_TIMEOUT, inventory(line, permit))
        .await
        .map_err(|_| discovery_timeout())??;
    if line.service().0.load(Ordering::Acquire) {
        return Err(changed_tool().into());
    }
    if !safe_value(&tools, secret, previous)
        || serde_json::to_value(&tools).map_or(true, |value| !adapter.safe_projection(&value))
    {
        return Err(withheld().into());
    }
    Ok(tools)
}

async fn open_line(
    adapter: Arc<dyn RemoteConnector>,
    credentials: Arc<ConnectorCredentials>,
    secret: &ConnectorCredential,
    permit: &ReadPermit,
) -> Result<(RemoteLine, Vec<Tool>), Fault> {
    tokio::time::timeout(DISCOVERY_TIMEOUT, async {
        let line = open_hosted(adapter.clone(), credentials, secret, permit).await?;
        let tools = live_inventory(&line, adapter.as_ref(), secret, None, permit).await?;
        Ok((line, tools))
    })
    .await
    .map_err(|_| discovery_timeout())?
}

pub(crate) fn comparison_read_available(
    adapter: &dyn RemoteConnector,
    tool: &str,
    checked: &[ToolShape],
    available: impl Fn(&ToolShape) -> bool,
) -> bool {
    adapter.required_comparison_read(tool).is_none_or(|name| {
        let wire = adapter.wire_tool(name);
        checked.iter().any(|shape| {
            shape.name == wire
                && shape.kind == ToolKind::Read
                && adapter.supports_comparison_read(tool, name, &shape.input)
                && available(shape)
        })
    })
}

impl RemoteRead {
    fn selected(
        &self,
        tools: Vec<ReadTool>,
        checked: &[ToolShape],
        available: impl Fn(&ToolShape) -> bool,
    ) -> Vec<(ReadTool, ToolShape)> {
        let id = self.adapter.id();
        tools
            .into_iter()
            .filter_map(|tool| {
                let kind = self.adapter.kind(&tool.tool);
                if tool.connector != id.as_str() {
                    return None;
                }
                let wire = self.adapter.wire_tool(&tool.tool);
                let schema = checked
                    .iter()
                    .find(|saved| saved.name == wire && saved.kind == kind)?;
                (self.adapter.supports(&tool.tool, &schema.input)
                    && available(schema)
                    && comparison_read_available(
                        self.adapter.as_ref(),
                        &tool.tool,
                        checked,
                        &available,
                    ))
                .then(|| (tool, schema.clone()))
            })
            .collect()
    }

    fn policy(
        &self,
        workspace: &Workspace,
        tools: Vec<ReadTool>,
    ) -> Result<Vec<ReviewedConnectorTool>, ticketd_core::Error> {
        let Some(checked) = workspace
            .connector_tool_inventory(self.adapter.id(), self.adapter.binding_address())?
        else {
            return Ok(Vec::new());
        };
        Ok(self
            .selected(tools, &checked, |_| true)
            .into_iter()
            .map(|(tool, schema)| {
                ReviewedConnectorTool::new(
                    &tool.connector,
                    &tool.tool,
                    &tool.description,
                    schema.kind,
                    &self.adapter.shape_for_review(&schema),
                )
            })
            .collect())
    }

    fn tool_is_public(&self, tool: &str) -> bool {
        self.adapter
            .folder()
            .is_none_or(|folder| folder.is_public_tool(tool))
    }

    fn reviewed_reads(&self) -> Vec<ReadTool> {
        self.adapter
            .read_tools()
            .into_iter()
            .filter(|tool| self.adapter.kind(&tool.tool) == ToolKind::Read)
            .collect()
    }

    fn reviewed_changes(&self) -> Vec<ReadTool> {
        self.adapter
            .change_tools()
            .into_iter()
            .filter(|tool| self.adapter.kind(&tool.tool) != ToolKind::Read)
            .collect()
    }

    pub(super) fn change_tools(&self) -> Vec<ReadTool> {
        self.reviewed_changes()
            .into_iter()
            .filter(|tool| self.tool_is_public(&tool.tool))
            .collect()
    }

    pub(super) fn change_policy(
        &self,
        workspace: &Workspace,
    ) -> Result<Vec<ReviewedConnectorTool>, ticketd_core::Error> {
        self.policy(workspace, self.reviewed_changes())
    }

    async fn credentials(&self) -> Result<Arc<ConnectorCredentials>, ReadError> {
        let workspace = self.workspace.clone();
        let adapter = self.adapter.clone();
        tokio::task::spawn_blocking(move || {
            let workspace = workspace().map_err(|_| unavailable())?;
            workspace
                .read(|current| Ok(credentials_for(current, adapter.as_ref())))
                .map_err(|_| unavailable())?
                .map(Arc::new)
                .map_err(credential_error)
        })
        .await
        .map_err(|_| unavailable())?
    }

    fn live(
        &self,
        tools: Vec<ReadTool>,
        binding: &ConnectorCredentials,
        inventory: &[Tool],
    ) -> Vec<(ReadTool, ToolShape)> {
        self.selected(tools, binding.tools(), |shape| {
            self.current_shape(shape, inventory)
        })
    }

    /// Remember which reviewed tools this live listing refused, so Settings can
    /// say the service changed them.
    fn note_listing(&self, binding: &ConnectorCredentials, inventory: &[Tool]) {
        if self.adapter.program().is_some() {
            return;
        }
        let public: Vec<ReadTool> = self
            .reviewed_reads()
            .into_iter()
            .chain(self.reviewed_changes())
            .filter(|tool| self.tool_is_public(&tool.tool))
            .collect();
        let live = self.live(public.clone(), binding, inventory);
        // Without its session probe, none of the connector's tools can be used.
        let probed = self
            .adapter
            .session_probe()
            .is_none_or(|probe| self.hidden_schema(probe, binding, inventory).is_ok());
        let refused = self
            .selected(public, binding.tools(), |_| true)
            .into_iter()
            .filter(|(tool, _)| !probed || !live.iter().any(|(kept, _)| kept.tool == tool.tool))
            .map(|(tool, _)| tool.tool.into_owned())
            .collect();
        self.sessions.note_listing(binding.revision(), refused);
    }

    /// Why a reviewed tool is not offered after a live listing.
    fn not_offered(&self, tool: &str, binding: &ConnectorCredentials) -> ReadError {
        if self
            .sessions
            .refused_tools(binding.revision())
            .iter()
            .any(|refused| refused == tool)
        {
            service_changed_tool()
        } else {
            changed_tool()
        }
    }

    fn current_shape(&self, saved: &ToolShape, inventory: &[Tool]) -> bool {
        verified_tool(self.adapter.as_ref(), &saved.name, saved, inventory)
            && inventory
                .iter()
                .find(|actual| actual.name == saved.name.as_str())
                .is_some_and(|actual| {
                    self.adapter
                        .classify_live(actual)
                        .is_none_or(|kind| kind == saved.kind)
                })
    }

    async fn probe(
        &self,
        line: &RemoteLine,
        inventory: &[Tool],
        pin: &CredentialPin,
        previous: Option<&ConnectorCredential>,
        input: Option<&Input>,
        authority: RequestAuthority<'_>,
    ) -> Result<(), Fault> {
        let Some(tool) = self.adapter.session_probe() else {
            return Ok(());
        };
        if self
            .adapter
            .read_tools()
            .iter()
            .chain(self.adapter.change_tools().iter())
            .any(|entry| entry.tool == tool)
        {
            return Err(changed_tool().into());
        }
        let schema = self
            .hidden_schema(tool, &pin.binding, inventory)
            .map_err(|error| {
                if pin.binding.tools().iter().any(|saved| saved.name == tool) {
                    service_changed_tool()
                } else {
                    error
                }
            })?;
        let args = Input::new();
        let deadline = tokio::time::Instant::now() + PROBE_TIMEOUT;
        let probe = async {
            check_input(schema.input.clone(), args.clone()).await?;
            check_live_input(inventory, tool, &args).await?;
            if let Some(write) = authority.write {
                write.allow_status(tool, args.clone(), deadline)?;
            }
            complete_call(line, tool, args, authority).await
        };
        let result = tokio::time::timeout_at(deadline, probe).await;
        if let Some(write) = authority.write {
            write.end_status();
        }
        let (is_error, result) = result.map_err(|_| ReadError {
            code: "timeout",
            why: format!(
                "The service did not verify the session within {} seconds.",
                PROBE_TIMEOUT.as_secs()
            )
            .into(),
            next: "Check the connection in Settings → Plugins.",
        })??;
        if !safe_value(&result, &pin.secret, previous) {
            return Err(withheld().into());
        }
        match self
            .adapter
            .check_session_probe(&result, input, pin.binding.browser_workspace_id())
        {
            Ok(()) if is_error => Err(unexpected().into()),
            Ok(()) => Ok(()),
            Err(SessionProbeError::Expired) => Err(Fault::Unauthorized),
            Err(SessionProbeError::Reconnect) => {
                let binding = pin.binding.clone();
                let secret = pin.secret.clone();
                tokio::task::spawn_blocking(move || binding.end_browser_sign_in(&secret))
                    .await
                    .map_err(|_| unavailable())?
                    .map_err(credential_error)?;
                Err(credential_error(
                    ticketd_core::connector_setup::ConnectorCredentialError::SignInAgain,
                )
                .into())
            }
            Err(SessionProbeError::Refused(error)) => Err(error.into()),
        }
    }

    fn hidden_schema<'a>(
        &self,
        tool: &str,
        binding: &'a ConnectorCredentials,
        inventory: &[Tool],
    ) -> Result<&'a ToolShape, ReadError> {
        let mut saved = binding.tools().iter().filter(|saved| saved.name == tool);
        let shape = saved.next().ok_or_else(changed_tool)?;
        if saved.next().is_some()
            || shape.kind != ToolKind::Read
            || !verified_tool(self.adapter.as_ref(), tool, shape, inventory)
            || !self.adapter.supports(tool, &shape.input)
        {
            return Err(changed_tool());
        }
        Ok(shape)
    }

    pub(super) async fn pin_change(
        &self,
        tool: &ReadTool,
        call: &PreparedChange,
    ) -> Result<CredentialPin, ReadError> {
        let binding = self.credentials().await?;
        let secret = load_credential(binding.clone(), None).await?;
        let preview = change_preview(call);
        if !safe_value(&preview, &secret, None) {
            return Err(withheld());
        }
        if let Some(adapter) = self.adapter.program() {
            let sign_in = self.program_sign_in(adapter, &binding).await?;
            if !mcp::safe_value_with_secrets(
                &preview,
                sign_in.given().secrets.values().map(String::as_str),
            ) {
                return Err(withheld());
            }
        }
        let schema = self
            .selected(self.change_tools(), binding.tools(), |_| true)
            .into_iter()
            .find(|(entry, _)| entry.tool == tool.tool)
            .ok_or_else(changed_tool)?
            .1;
        let input = call.input.clone();
        check_input(schema.input, input).await?;
        Ok(CredentialPin { binding, secret })
    }

    pub(super) async fn write(
        &self,
        tool: &str,
        call: PreparedChange,
        approved: &[ConnectorChangePassage],
        permit: ReadPermit,
        pin: CredentialPin,
        effect: FirstEffect,
    ) -> Delivery {
        if let Some(adapter) = self.adapter.program() {
            return self
                .write_program(adapter, tool, call, permit, pin.binding, effect)
                .await;
        }
        // Approval and comparison may outlive the token, but the account and
        // reviewed binding must still be the ones pinned to this change.
        let secret = match load_credential(pin.binding.clone(), None).await {
            Ok(secret) if safe_value(&change_preview(&call), &secret, Some(&pin.secret)) => secret,
            Ok(_) => return Delivery::Unsent(withheld()),
            Err(error) => return Delivery::Unsent(error),
        };
        let previous = pin.secret;
        let pin = CredentialPin {
            binding: pin.binding,
            secret,
        };
        let wire_tool = self.adapter.wire_tool(tool);
        let write = Arc::new(WriteDispatch::new(wire_tool, call.input.clone(), effect));
        let authority = RequestAuthority {
            read: &permit,
            write: Some(&write),
        };
        let lease = match self.sessions.acquire(self, &pin, &permit).await {
            Ok(lease) => lease,
            Err(error) => return Delivery::Unsent(pin.guidance(error).await),
        };
        let line = lease.line();
        let inventory = match live_inventory(
            line,
            self.adapter.as_ref(),
            &pin.secret,
            Some(&previous),
            &permit,
        )
        .await
        {
            Ok(inventory) => inventory,
            Err(error) => {
                lease.retire_on(&error);
                return Delivery::Unsent(pin.guidance(error).await);
            }
        };
        self.note_listing(&pin.binding, &inventory);
        if !self
            .live(self.change_tools(), &pin.binding, &inventory)
            .iter()
            .any(|(candidate, _)| candidate.tool == tool)
        {
            return Delivery::Unsent(self.not_offered(tool, &pin.binding));
        }
        if let Err(error) = check_live_input(&inventory, wire_tool, &call.input).await {
            return Delivery::Unsent(error);
        }
        if let Err(error) = self
            .probe(
                line,
                &inventory,
                &pin,
                Some(&previous),
                Some(&call.input),
                authority,
            )
            .await
        {
            lease.retire_on(&error);
            return Delivery::Unsent(pin.guidance(error).await);
        }
        let deadline = tokio::time::Instant::now() + super::READ_DEADLINE;
        write.set_deadline(deadline);
        let result = tokio::time::timeout_at(
            deadline,
            call_once(line, wire_tool, call.input.clone(), authority),
        )
        .await;
        if let Ok(Err(error)) = &result {
            lease.retire_on(error);
        }
        let (started, rejected) = write.finish();
        if !started {
            let error = match (rejected, result) {
                (Some(error), _) => error,
                (None, Ok(Err(fault))) => pin.guidance(fault).await,
                _ => unavailable(),
            };
            return Delivery::Unsent(error);
        }
        let mut value = match result {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => return pin.uncertain(error).await,
            Err(_) => return Delivery::Unconfirmed,
        };
        let mut remaining_polls = 20;
        let mut original_status_input = None;
        while safe_value(&value, &pin.secret, Some(&previous))
            && let Some(poll) = self.adapter.poll_change(&call, &value)
        {
            let original: &Input = original_status_input.get_or_insert_with(|| poll.input.clone());
            if remaining_polls == 0
                || &poll.input != original
                || poll.tool == wire_tool
                || self
                    .searchable_tools()
                    .iter()
                    .any(|entry| self.adapter.wire_tool(&entry.tool) == poll.tool)
            {
                return Delivery::Unconfirmed;
            }
            remaining_polls -= 1;
            let Ok(schema) = self.hidden_schema(poll.tool, &pin.binding, &inventory) else {
                return Delivery::Unconfirmed;
            };
            if !safe_value(&poll.input, &pin.secret, Some(&previous)) {
                return Delivery::Unconfirmed;
            }
            let next = async {
                check_input(schema.input.clone(), poll.input.clone()).await?;
                check_live_input(&inventory, poll.tool, &poll.input).await?;
                tokio::time::sleep(poll.delay.max(Duration::from_secs(1))).await;
                write.allow_status(poll.tool, poll.input.clone(), deadline)?;
                call_once(line, poll.tool, poll.input, authority).await
            };
            let response = tokio::time::timeout_at(deadline, next).await;
            write.end_status();
            let response = match response {
                Ok(Ok(value)) => value,
                Ok(Err(error)) => {
                    lease.retire_on(&error);
                    return pin.uncertain(error).await;
                }
                Err(_) => return Delivery::Unconfirmed,
            };
            if !self
                .adapter
                .change_status_matches(&call, original, &response)
            {
                return Delivery::Unconfirmed;
            }
            value = response;
        }
        let safe = safe_value(&value, &pin.secret, Some(&previous))
            && self.adapter.safe_projection(&value);
        match self.adapter.project_change(&call, approved, value) {
            Ok(answer) if safe && safe_answer(&answer, &pin.secret, Some(&previous)) => {
                Delivery::Confirmed(answer)
            }
            Ok(_) => Delivery::Withheld(withheld().why.into()),
            Err(_) => Delivery::Unconfirmed,
        }
    }

    async fn attempt_read(
        &self,
        pin: &CredentialPin,
        previous: Option<&ConnectorCredential>,
        permit: &ReadPermit,
        call: Option<&PreparedRead>,
    ) -> Result<ResultOfRead, Fault> {
        if let Some(adapter) = self.adapter.program() {
            return self
                .read_program(adapter, &pin.binding, permit, call)
                .await
                .map_err(Into::into);
        }
        let lease = self.sessions.acquire(self, pin, permit).await?;
        let result = self
            .read_on_line(lease.line(), pin, previous, permit, call)
            .await;
        if let Err(error) = &result {
            lease.retire_on(error);
        }
        result
    }

    async fn read_on_line(
        &self,
        line: &RemoteLine,
        pin: &CredentialPin,
        previous: Option<&ConnectorCredential>,
        permit: &ReadPermit,
        call: Option<&PreparedRead>,
    ) -> Result<ResultOfRead, Fault> {
        let authority = RequestAuthority::read(permit);
        let inventory =
            live_inventory(line, self.adapter.as_ref(), &pin.secret, previous, permit).await?;
        self.note_listing(&pin.binding, &inventory);
        self.probe(
            line,
            &inventory,
            pin,
            previous,
            call.map(|call| &call.input),
            authority,
        )
        .await?;
        let offered = if call.is_none() {
            self.searchable_tools()
        } else {
            self.reviewed_reads()
        };
        let tools = self.live(offered, &pin.binding, &inventory);
        let Some(call) = call else {
            return Ok(ResultOfRead::Tools(
                tools
                    .into_iter()
                    .map(|(tool, schema)| self.adapter.discovered_tool(tool, &schema))
                    .collect(),
            ));
        };
        let schema = tools
            .into_iter()
            .find(|(entry, _)| entry.tool == call.tool)
            .ok_or_else(|| self.not_offered(&call.tool, &pin.binding))?
            .1;
        let input = self
            .adapter
            .read_arguments(&call.tool, &schema.input, call.input.clone())?;
        if !safe_value(&input, &pin.secret, previous) {
            return Err(withheld().into());
        }
        check_input(schema.input, input.clone()).await?;
        check_live_input(&inventory, self.adapter.wire_tool(&call.tool), &input).await?;
        let request = CallToolRequestParams::new(self.adapter.wire_tool(&call.tool).to_owned())
            .with_arguments(input);
        let response = tokio::select! {
            biased;
            error = watch_binding(&pin.binding, permit) => return Err(error.into()),
            response = call_tool_once(line, request, authority) => response,
        };
        let response = match response {
            Ok(response) => response,
            Err(ServiceError::McpError(error)) if let Some(adapter) = self.adapter.folder() => {
                let delay = error
                    .data
                    .as_ref()
                    .and_then(|data| data.get("retryAfter"))
                    .and_then(Value::as_u64)
                    .map(Duration::from_secs);
                let fault = ReadFault::from_message(&error.message, delay);
                return Err(pin
                    .hosted_read_fault(adapter, fault, previous.is_none())
                    .await);
            }
            Err(error) => return Err(service_fault(error)),
        };
        if line.service().0.load(Ordering::Acquire) {
            return Err(changed_tool().into());
        }
        let binding = pin.binding.clone();
        tokio::task::spawn_blocking(move || binding.check_current())
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| connection_changed())?;
        permit.check()?;
        let CallToolResponse::Complete(response) = response else {
            return Err(unexpected().into());
        };
        let failed = response.is_error == Some(true);
        if failed && let Some(adapter) = self.adapter.folder() {
            return Err(pin
                .hosted_read_fault(
                    adapter,
                    ReadFault::from_result(&response),
                    previous.is_none(),
                )
                .await);
        }
        let response = serde_json::to_value(response).map_err(|_| unexpected())?;
        if !safe_value(&response, &pin.secret, previous) || !self.adapter.safe_projection(&response)
        {
            return Err(withheld().into());
        }
        if failed {
            return Err(self
                .adapter
                .read_error(&response)
                .unwrap_or_else(|| ReadError {
                    code: "service_refused",
                    why: "The service could not complete this read.".into(),
                    next: "Check the inputs and the signed-in account’s access to the item.",
                })
                .into());
        }
        let answer = self.project_read_result(permit, call, response)?;
        if !safe_answer(&answer, &pin.secret, previous) {
            return Err(withheld().into());
        }
        Ok(ResultOfRead::Answer(answer))
    }

    fn project_read_result(
        &self,
        permit: &ReadPermit,
        call: &PreparedRead,
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        if permit
            .policy
            .as_ref()
            .is_some_and(|policy| policy.for_comparison)
        {
            self.adapter.project_comparison(call, result)
        } else {
            self.adapter.project_read(call, result)
        }
    }

    async fn run_read(
        &self,
        permit: &ReadPermit,
        call: Option<&PreparedRead>,
    ) -> Result<ResultOfRead, ReadError> {
        permit.check()?;
        let binding = self.credentials().await?;
        let first = CredentialPin {
            secret: load_credential(binding.clone(), None).await?,
            binding: binding.clone(),
        };
        let refused = match self.attempt_read(&first, None, permit, call).await {
            Err(Fault::Unauthorized) => Some(first.secret.clone()),
            Err(Fault::SessionEnded) => None,
            other => return other.map_err(Fault::guidance),
        };
        permit.check()?;
        let retry = CredentialPin {
            secret: load_credential(binding.clone(), refused).await?,
            binding,
        };
        match self
            .attempt_read(&retry, Some(&first.secret), permit, call)
            .await
        {
            Ok(answer) => Ok(answer),
            Err(error) => Err(retry.guidance(error).await),
        }
    }
}

fn change_preview(call: &PreparedChange) -> impl serde::Serialize + '_ {
    (
        &call.input,
        &call.place,
        &call.link,
        &call.target,
        &call.action,
        &call.preview,
    )
}

impl CredentialPin {
    async fn hosted_read_fault(
        &self,
        adapter: &crate::FolderRemote,
        fault: ReadFault,
        may_retry: bool,
    ) -> Fault {
        if fault == ReadFault::SignIn && self.secret.browser() && may_retry {
            // The shared read retry uses the exact token refused by this reply.
            return Fault::Unauthorized;
        }
        program::folder_fault(adapter, &self.binding, Some(&self.secret), fault)
            .await
            .into()
    }

    async fn guidance(&self, fault: Fault) -> ReadError {
        match fault {
            Fault::Unauthorized => {
                match load_credential(self.binding.clone(), Some(self.secret.clone())).await {
                    Ok(_) => ReadError {
                        code: "connection_unavailable",
                        why: "The service refused the sign-in used for this call.".into(),
                        next: "Check the item in the service before making another call.",
                    },
                    Err(error) => error,
                }
            }
            Fault::SessionEnded | Fault::Read(_) => fault.guidance(),
        }
    }

    async fn uncertain(&self, fault: Fault) -> Delivery {
        match fault {
            Fault::Unauthorized => Delivery::UnconfirmedWithGuidance(self.guidance(fault).await),
            Fault::Read(error) if error.code == "rate_limited" => {
                Delivery::UnconfirmedWithGuidance(ReadError {
                    next: "Check the item in the service before making another change.",
                    ..error
                })
            }
            Fault::SessionEnded | Fault::Read(_) => Delivery::Unconfirmed,
        }
    }
}

async fn call_once(
    line: &RunningService<RoleClient, InventoryClient>,
    tool: &str,
    input: Input,
    authority: RequestAuthority<'_>,
) -> Result<Value, Fault> {
    let (is_error, result) = complete_call(line, tool, input, authority).await?;
    if is_error {
        return Err(unexpected().into());
    }
    Ok(result)
}

async fn complete_call(
    line: &RunningService<RoleClient, InventoryClient>,
    tool: &str,
    input: Input,
    authority: RequestAuthority<'_>,
) -> Result<(bool, Value), Fault> {
    let result = call_tool_once(
        line,
        CallToolRequestParams::new(tool.to_owned()).with_arguments(input),
        authority,
    )
    .await
    .map_err(service_fault)?;
    let CallToolResponse::Complete(response) = result else {
        return Err(unexpected().into());
    };
    if line.service().0.load(Ordering::Acquire) {
        return Err(unexpected().into());
    }
    let is_error = response.is_error == Some(true);
    let value = serde_json::to_value(response).map_err(|_| unexpected())?;
    Ok((is_error, value))
}

pub(super) async fn check_input(schema: Value, input: Input) -> Result<(), ReadError> {
    tokio::task::spawn_blocking(move || validate_input(&schema, &input))
        .await
        .map_err(|_| unavailable())?
}

enum ResultOfRead {
    Answer(ReadAnswer),
    Tools(Vec<ReadTool>),
}

pub(crate) fn verified_tool(
    adapter: &dyn RemoteConnector,
    tool: &str,
    saved: &ToolShape,
    live: &[Tool],
) -> bool {
    let mut matches = live.iter().filter(|actual| actual.name == tool);
    let Some(actual) = matches.next() else {
        return false;
    };
    matches.next().is_none()
        && crate::setup_mcp::compatible_read_hint(actual, saved.kind)
        && (same_definition(saved, actual) || unaffected(adapter, tool, saved, actual))
}

fn same_definition(saved: &ToolShape, live: &Tool) -> bool {
    saved.input.as_object() == Some(live.input_schema.as_ref())
        && saved.output.as_ref().and_then(Value::as_object) == live.output_schema.as_deref()
}

/// A changed definition that cannot affect a request ticketd writes itself.
fn unaffected(adapter: &dyn RemoteConnector, tool: &str, saved: &ToolShape, live: &Tool) -> bool {
    let Some(sent) = adapter.sent_requests(tool, &saved.input) else {
        return false;
    };
    let input = Value::Object(live.input_schema.as_ref().clone());
    // The live definition must not make ticketd write another kind of request.
    adapter.sent_requests(tool, &input).as_ref() == Some(&sent)
        && adapter.supports_wire_tool(tool, &input)
        && fit::input_fits(&saved.input, &input, &sent)
        && fit::output_fits(saved.output.as_ref(), live.output_schema.as_deref())
}

/// A request goes out only if the live definition takes it, too.
async fn check_live_input(inventory: &[Tool], tool: &str, input: &Input) -> Result<(), ReadError> {
    let live = inventory
        .iter()
        .find(|actual| actual.name == tool)
        .ok_or_else(changed_tool)?;
    check_input(
        Value::Object(live.input_schema.as_ref().clone()),
        input.clone(),
    )
    .await
}

fn validate_input(schema: &Value, input: &Input) -> Result<(), ReadError> {
    if jsonschema::validator_for(schema)
        .map_err(|_| changed_tool())?
        .is_valid(&Value::Object(input.clone()))
    {
        Ok(())
    } else {
        Err(ReadError::invalid(
            "The input does not match the reviewed tool schema.",
        ))
    }
}

fn safe_answer(
    answer: &ReadAnswer,
    secret: &ConnectorCredential,
    previous: Option<&ConnectorCredential>,
) -> bool {
    safe_value(
        &(&answer.text, &answer.link, &answer.target),
        secret,
        previous,
    )
}

impl ReadServer for RemoteRead {
    fn approval(&self) -> Option<String> {
        self.adapter
            .folder()
            .map(|folder| folder.approved_plugin().approval_id())
    }

    fn approval_retirement(&self) -> Option<tokio::sync::watch::Receiver<()>> {
        let mut retirement = self.approval_retirement.clone()?;
        // A previous development pause does not cancel a new question after
        // the approved contents return. A closed lifetime still expires it.
        retirement.mark_unchanged();
        Some(retirement)
    }

    fn display_name(&self) -> Option<&str> {
        Some(self.adapter.service())
    }

    fn setup_status(
        &self,
        workspace: &Workspace,
    ) -> Result<Option<ticketd_core::connector_setup::PluginConnectorStatus>, ticketd_core::Error>
    {
        self.adapter.setup_status(workspace)
    }

    fn tools(&self) -> Vec<ReadTool> {
        self.reviewed_reads()
            .into_iter()
            .filter(|tool| self.tool_is_public(&tool.tool))
            .collect()
    }

    fn allows_automation_setting(&self, tool: &str) -> bool {
        // Publication through the ticket workflow needs a separate Automation grant.
        self.tool_is_public(tool)
            || (tool == "tickets_create"
                && self
                    .adapter
                    .folder()
                    .is_some_and(|folder| folder.is_source_tool(tool)))
    }

    fn comparison_tool(&self, connector: &str, name: &str) -> Option<ReadTool> {
        if self
            .adapter
            .folder()
            .is_some_and(|folder| folder.is_source_tool(name))
        {
            return None;
        }
        self.reviewed_reads()
            .into_iter()
            .find(|tool| tool.connector == connector && tool.tool == name)
    }

    fn searchable_tools(&self) -> Vec<ReadTool> {
        let mut tools = self.tools();
        if self.changes_recovered {
            tools.extend(self.change_tools());
        }
        tools
    }

    fn uses_saved_review(&self) -> bool {
        true
    }

    fn changed_by_service(&self, workspace: &Workspace) -> Vec<String> {
        credentials_for(workspace, self.adapter.as_ref())
            .map(|binding| self.sessions.refused_tools(binding.revision()))
            .unwrap_or_default()
    }

    fn policy_tools(
        &self,
        workspace: &Workspace,
    ) -> Result<Vec<ReviewedConnectorTool>, ticketd_core::Error> {
        self.policy(workspace, self.reviewed_reads())
    }

    fn validate_policy_input(
        &self,
        workspace: &Workspace,
        input: &Input,
        tool: &str,
    ) -> Result<(), ReadError> {
        let inventory = workspace
            .connector_tool_inventory(self.adapter.id(), self.adapter.binding_address())
            .map_err(|_| unavailable())?
            .unwrap_or_default();
        let wire = self.adapter.wire_tool(tool);
        let entry = inventory
            .iter()
            .find(|schema| schema.kind == ToolKind::Read && schema.name == wire)
            .ok_or_else(changed_tool)?;
        let input = self
            .adapter
            .read_arguments(tool, &entry.input, input.clone())?;
        validate_input(&entry.input, &input)
    }

    fn unavailable_policy(&self, workspace: &Workspace) -> ReadError {
        match credentials_for(workspace, self.adapter.as_ref()) {
            Ok(_) => changed_tool(),
            Err(error) => credential_error(error),
        }
    }

    fn discover<'a>(
        &'a self,
        permit: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<ReadTool>, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            match self.run_read(permit, None).await {
                Ok(ResultOfRead::Tools(tools)) => Ok(tools),
                Err(error) if error.code == "disconnected" => {
                    // Built-in reads can be found before sign-in. A folder's tools
                    // require a verified connection, and schemas always require review.
                    let tools = if self.adapter.folder().is_none() {
                        self.tools()
                            .into_iter()
                            .map(|mut tool| {
                                tool.input = Value::Null;
                                tool
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    Ok(tools)
                }
                Err(error) => Err(error),
                Ok(ResultOfRead::Answer(_)) => Err(unexpected()),
            }
        })
    }

    fn check_connection<'a>(
        &'a self,
        check: &'a super::ConnectionCheck<'a>,
    ) -> Pin<Box<dyn Future<Output = Vec<ticketd_core::plugins::CheckFinding>> + Send + 'a>> {
        Box::pin(self.check_connector(check))
    }

    fn prepare(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        self.adapter.prepare_read(tool, input)
    }

    fn read<'a>(
        &'a self,
        call: &'a PreparedRead,
        permit: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            match self.run_read(permit, Some(call)).await? {
                ResultOfRead::Answer(answer) => Ok(answer),
                ResultOfRead::Tools(_) => Err(unexpected()),
            }
        })
    }
}
