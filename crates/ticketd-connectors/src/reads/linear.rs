//! Live reads on the address-bound, reviewed Linear connection.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use reqwest::Client;
use rmcp::{
    ClientHandler, RoleClient, ServiceError, ServiceExt,
    model::{CallToolRequestParams, CallToolResponse, ClientConfig, ProtocolVersion, Tool},
    service::{ClientInitializeError, NotificationContext, RunningService},
    transport::{
        common::client_side_sse::NeverRetry,
        streamable_http_client::{
            StreamableHttpClientTransport, StreamableHttpClientTransportConfig, StreamableHttpError,
        },
    },
};
use serde_json::{Value, json};
use ticketd_core::connector_setup::{
    ConnectorCredential, ConnectorCredentialError, LinearCredentials,
};

use super::remote::transport::GuardedClient;
use super::{
    Input, OpenWorkspace, PreparedRead, ReadAnswer, ReadError, ReadPermit, ReadServer, ReadTool,
};
use crate::{
    Linear, Server, ToolKind,
    linear::{RESPONSE_LIMIT, TOOL_COUNT_LIMIT, TOOL_PAGE_LIMIT},
};

pub const CONNECTOR: &str = "linear";
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(30);

struct KnownRead {
    name: &'static str,
    description: &'static str,
    target: &'static str,
}

const READS: &[KnownRead] = &[
    KnownRead {
        name: "search_issues",
        description: "Search for Linear issues",
        target: "issues",
    },
    KnownRead {
        name: "list_issues",
        description: "Search for Linear issues",
        target: "issues",
    },
    KnownRead {
        name: "get_issue",
        description: "Read a Linear issue",
        target: "an issue",
    },
    KnownRead {
        name: "list_comments",
        description: "Read comments on a Linear issue",
        target: "issue comments",
    },
    KnownRead {
        name: "list_projects",
        description: "Find Linear projects",
        target: "projects",
    },
    KnownRead {
        name: "get_project",
        description: "Read a Linear project",
        target: "a project",
    },
    KnownRead {
        name: "list_teams",
        description: "Find Linear teams",
        target: "teams",
    },
    KnownRead {
        name: "get_team",
        description: "Read a Linear team",
        target: "a team",
    },
];

pub(crate) fn is_reviewed_tool(name: &str) -> bool {
    READS.iter().any(|tool| tool.name == name)
}

impl KnownRead {
    fn offered(&self, input: Value) -> ReadTool {
        ReadTool {
            connector: CONNECTOR.into(),
            tool: self.name.into(),
            description: self.description.into(),
            input,
        }
    }
}

pub struct LinearRead {
    workspace: Arc<OpenWorkspace>,
    address: String,
}

impl LinearRead {
    pub fn new(workspace: Arc<OpenWorkspace>) -> Self {
        Self {
            workspace,
            address: Linear.address().into(),
        }
    }

    async fn credentials(&self) -> Result<Arc<LinearCredentials>, ReadError> {
        let workspace = self.workspace.clone();
        let address = self.address.clone();
        tokio::task::spawn_blocking(move || {
            let workspace = workspace().map_err(|_| unavailable())?;
            workspace
                .read(|current| Ok(current.linear_credentials(&address)))
                .map_err(|_| unavailable())?
                .map(Arc::new)
                .map_err(credential_error)
        })
        .await
        .map_err(|_| unavailable())?
    }

    async fn attempt(
        &self,
        credentials: Arc<LinearCredentials>,
        secret: &ConnectorCredential,
        previous: Option<&ConnectorCredential>,
        permit: &ReadPermit,
        call: Option<&PreparedRead>,
    ) -> Result<Outcome, Fault> {
        let inventory_changed = Arc::new(AtomicBool::new(false));
        let mut config = StreamableHttpClientTransportConfig::with_uri(self.address.clone())
            .auth_header(secret.access_token())
            .max_json_response_size(RESPONSE_LIMIT)
            .max_sse_event_size(RESPONSE_LIMIT)
            .max_error_response_size(0)
            .reinit_on_expired_session(false);
        config.retry_config = Arc::new(NeverRetry::default());
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| unavailable())?;
        let (line, visible) = tokio::time::timeout(DISCOVERY_TIMEOUT, async {
            let transport = StreamableHttpClientTransport::with_client(
                GuardedClient {
                    client,
                    permit: permit.clone(),
                    credentials: credentials.clone(),
                    inventory_changed: inventory_changed.clone(),
                    write: None,
                },
                config,
            );
            let line = InventoryClient(inventory_changed.clone())
                .serve(transport)
                .await
                .map_err(initialize_fault)?;
            let tools = inventory(&line).await?;
            if inventory_changed.load(Ordering::Acquire) {
                return Err(changed().into());
            }
            if !tools.iter().all(|tool| safe_value(tool, secret, previous)) {
                return Err(withheld().into());
            }
            Ok::<_, Fault>((line, reviewed(&credentials, tools)))
        })
        .await
        .map_err(|_| discovery_timeout())??;
        let outcome = if let Some(call) = call {
            tokio::select! {
                biased;
                result = watch_binding(&credentials, permit) => Err(result.into()),
                result = dispatch(&line, visible, call, secret, previous) => result,
            }
        } else {
            Ok(Outcome::Tools(visible))
        };
        // Cleanup has its own SDK deadline and must never turn a successful result into a failure.
        let _ = line.cancel().await;
        if outcome.is_ok() {
            permit.check()?;
            let current = tokio::task::spawn_blocking(move || credentials.check_current())
                .await
                .map_err(|_| unavailable())?;
            current.map_err(|error| match error {
                ConnectorCredentialError::SignInAgain | ConnectorCredentialError::Disconnected => {
                    connection_changed()
                }
                other => credential_error(other),
            })?;
        }
        outcome
    }

    async fn run(
        &self,
        credentials: Arc<LinearCredentials>,
        permit: &ReadPermit,
        call: Option<&PreparedRead>,
    ) -> Result<Outcome, ReadError> {
        permit.check()?;
        let first = load_credential(credentials.clone(), None).await?;
        match self
            .attempt(credentials.clone(), &first, None, permit, call)
            .await
        {
            Err(Fault::Unauthorized) => {
                permit.check()?;
                let new = load_credential(credentials.clone(), Some(first.clone())).await?;
                permit.check()?;
                self.attempt(credentials, &new, Some(&first), permit, call)
                    .await
                    .map_err(Fault::guidance)
            }
            Err(Fault::SessionEnded) => {
                permit.check()?;
                let new = load_credential(credentials.clone(), None).await?;
                self.attempt(credentials, &new, Some(&first), permit, call)
                    .await
                    .map_err(Fault::guidance)
            }
            other => other.map_err(Fault::guidance),
        }
    }
}

impl ReadServer for LinearRead {
    fn tools(&self) -> Vec<ReadTool> {
        READS
            .iter()
            .map(|tool| {
                tool.offered(json!({
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"},
                        "issueId": {"type": "string"},
                        "query": {"type": "string"},
                        "team": {"type": "string"},
                        "project": {"type": "string"},
                        "state": {"type": "string"},
                        "assignee": {"type": "string"},
                        "label": {"type": "string"},
                        "cursor": {"type": "string"}
                    }
                }))
            })
            .collect()
    }

    fn policy_tools(
        &self,
        workspace: &ticketd_core::Workspace,
    ) -> Vec<super::ReviewedConnectorTool> {
        let Ok(Some(tools)) = workspace.linear_tool_inventory(&self.address) else {
            return Vec::new();
        };
        READS
            .iter()
            .filter_map(|tool| {
                let saved = tools
                    .iter()
                    .find(|saved| saved.name == tool.name && saved.kind == ToolKind::Read)?;
                Some(tool.offered(saved.input.clone()).reviewed(ToolKind::Read))
            })
            .collect()
    }

    fn validate_policy_input(
        &self,
        workspace: &ticketd_core::Workspace,
        input: &Input,
        name: &str,
    ) -> Result<(), ReadError> {
        let schema = workspace
            .linear_tool_inventory(&self.address)
            .map_err(|_| unavailable())?
            .and_then(|tools| tools.into_iter().find(|tool| tool.name == name))
            .ok_or_else(changed)?;
        validate_input(&schema.input, &Value::Object(input.clone()))
    }

    fn unavailable_policy(&self, workspace: &ticketd_core::Workspace) -> ReadError {
        match workspace.linear_credentials(&self.address) {
            Err(error) => credential_error(error),
            Ok(_) => changed(),
        }
    }

    fn discover<'a>(
        &'a self,
        permit: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<ReadTool>, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            let credentials = match self.credentials().await {
                Ok(credentials) => credentials,
                Err(error) if error.code == "disconnected" => {
                    // Let agents find the built-in tools a person can connect in this Chat.
                    // We have no approved input schema until the person signs in.
                    return Ok(READS.iter().map(|tool| tool.offered(Value::Null)).collect());
                }
                Err(error) => return Err(error),
            };
            match self.run(credentials, permit, None).await? {
                Outcome::Tools(tools) => Ok(tools),
                Outcome::Answer(_) => Err(unavailable()),
            }
        })
    }

    fn prepare(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        let tool = READS
            .iter()
            .find(|entry| entry.name == tool)
            .ok_or_else(changed)?;
        // Chat Steps save local labels only. Both arguments and service replies may contain secrets.
        Ok(PreparedRead {
            tool: tool.name.into(),
            target: tool.target.into(),
            input,
        })
    }

    fn read<'a>(
        &'a self,
        call: &'a PreparedRead,
        permit: &'a ReadPermit,
    ) -> Pin<Box<dyn Future<Output = Result<ReadAnswer, ReadError>> + Send + 'a>> {
        Box::pin(async move {
            let credentials = self.credentials().await?;
            match self.run(credentials, permit, Some(call)).await? {
                Outcome::Answer(answer) => Ok(answer),
                Outcome::Tools(_) => Err(unavailable()),
            }
        })
    }
}

async fn watch_binding(credentials: &Arc<LinearCredentials>, permit: &ReadPermit) -> ReadError {
    // Renewal preserves the binding revision, so it does not end a line already
    // in use. Disconnect and replacement end it even while waiting for a reply.
    loop {
        tokio::time::sleep(Duration::from_millis(400)).await;
        if let Err(error) = permit.check() {
            return error;
        }
        let credentials = credentials.clone();
        match tokio::task::spawn_blocking(move || credentials.check_current()).await {
            Ok(Err(
                ConnectorCredentialError::SignInAgain | ConnectorCredentialError::Disconnected,
            )) => {
                return connection_changed();
            }
            Ok(_) => {}
            Err(_) => return unavailable(),
        }
    }
}

pub(super) fn connection_changed() -> ReadError {
    ReadError {
        code: "connection_changed",
        why: "The Linear connection changed during this read.".into(),
        next: "Check the Plugins page and use --again to request another read.",
    }
}

pub(super) async fn load_credential(
    credentials: Arc<LinearCredentials>,
    refused: Option<Arc<ConnectorCredential>>,
) -> Result<Arc<ConnectorCredential>, ReadError> {
    tokio::task::spawn_blocking(move || match refused {
        Some(previous) => credentials.refused(&previous),
        None => credentials.read(),
    })
    .await
    .map_err(|_| unavailable())?
    .map(Arc::new)
    .map_err(credential_error)
}

pub(super) struct InventoryClient(pub(super) Arc<AtomicBool>);

impl ClientHandler for InventoryClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default().with_protocol_version(ProtocolVersion::V_2025_11_25)
    }

    async fn on_tool_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.0.store(true, Ordering::Release);
    }
}

pub(super) async fn inventory(
    line: &RunningService<RoleClient, InventoryClient>,
) -> Result<Vec<Tool>, Fault> {
    let mut cursor = None;
    let mut tools = Vec::new();
    let mut bytes = 0;
    for _ in 0..TOOL_PAGE_LIMIT {
        let params = cursor
            .take()
            .map(|cursor| rmcp::model::PaginatedRequestParams::default().with_cursor(Some(cursor)));
        let page = line.list_tools(params).await.map_err(service_fault)?;
        if page.tools.len() > TOOL_COUNT_LIMIT - tools.len() {
            return Err(unexpected().into());
        }
        let size = serde_json::to_vec(&page.tools)
            .map_err(|_| unexpected())?
            .len();
        if size > RESPONSE_LIMIT - bytes {
            return Err(unexpected().into());
        }
        bytes += size;
        tools.extend(page.tools);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(tools);
        }
    }
    Err(unexpected().into())
}

fn reviewed(credentials: &LinearCredentials, mut live: Vec<Tool>) -> Vec<ReadTool> {
    live.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    if live.windows(2).any(|pair| pair[0].name == pair[1].name) {
        return Vec::new();
    }
    READS
        .iter()
        .filter_map(|known| {
            let approved = credentials
                .tools()
                .iter()
                .find(|tool| tool.name == known.name)?;
            let actual = live.iter().find(|tool| tool.name == known.name)?;
            let actual_input = Value::Object((*actual.input_schema).clone());
            if approved.kind != ToolKind::Read
                || actual
                    .annotations
                    .as_ref()
                    .and_then(|hints| hints.read_only_hint)
                    == Some(false)
                || approved.input != actual_input
            {
                return None;
            }
            Some(known.offered(actual_input))
        })
        .collect()
}

fn validate_input(schema: &Value, input: &Value) -> Result<(), ReadError> {
    let valid = jsonschema::validator_for(schema)
        .map_err(|_| changed())?
        .is_valid(input);
    if valid {
        Ok(())
    } else {
        Err(ReadError::invalid(
            "The input does not match the reviewed Linear tool schema.",
        ))
    }
}

async fn dispatch(
    line: &RunningService<RoleClient, InventoryClient>,
    tools: Vec<ReadTool>,
    call: &PreparedRead,
    secret: &ConnectorCredential,
    previous: Option<&ConnectorCredential>,
) -> Result<Outcome, Fault> {
    let tool = tools
        .iter()
        .find(|tool| tool.tool == call.tool)
        .ok_or_else(changed)?;
    let input = Value::Object(call.input.clone());
    if !safe_value(&input, secret, previous) {
        return Err(withheld().into());
    }
    let schema = tool.input.clone();
    tokio::task::spawn_blocking(move || validate_input(&schema, &input))
        .await
        .map_err(|_| unavailable())??;
    let response = line
        .call_tool_once(CallToolRequestParams::new(tool.tool).with_arguments(call.input.clone()))
        .await
        .map_err(service_fault)?;
    let CallToolResponse::Complete(response) = response else {
        return Err(unexpected().into());
    };
    if !safe_value(&response, secret, previous) {
        return Err(withheld().into());
    }
    if response.is_error == Some(true) {
        return Err(ReadError {
            code: "service_refused",
            why: "Linear could not complete this read.".into(),
            next: "Check the inputs and the signed-in account’s access to the item.",
        }
        .into());
    }
    let mut text = response
        .content
        .iter()
        .filter_map(|part| part.as_text())
        .map(|part| part.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.is_empty() {
        text = response
            .structured_content
            .as_ref()
            .map(Value::to_string)
            .ok_or_else(unexpected)?;
    }
    if !safe_value(&text, secret, previous) {
        return Err(withheld().into());
    }
    Ok(Outcome::Answer(ReadAnswer {
        text,
        link: None,
        target: issue_reference(call),
    }))
}

// Only the credential-checked argument of a completed read becomes a label.
fn issue_reference(call: &PreparedRead) -> Option<String> {
    let field = match call.tool.as_ref() {
        "get_issue" => "id",
        "list_comments" => "issueId",
        _ => return None,
    };
    let reference = call.input.get(field)?.as_str()?;
    let (prefix, number) = reference.split_once('-')?;
    if !(1..=16).contains(&prefix.len())
        || !(1..=12).contains(&number.len())
        || !prefix.bytes().all(|byte| byte.is_ascii_uppercase())
        || !number.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some(if call.tool == "list_comments" {
        format!("comments on {reference}")
    } else {
        reference.into()
    })
}

pub(super) fn safe_value(
    value: &impl serde::Serialize,
    current: &ConnectorCredential,
    previous: Option<&ConnectorCredential>,
) -> bool {
    let Ok(value) = serde_json::to_value(value) else {
        return false;
    };
    fn contains(value: &Value, secret: &str) -> bool {
        match value {
            Value::String(text) => text.contains(secret),
            Value::Object(fields) => fields
                .iter()
                .any(|(key, value)| key.contains(secret) || contains(value, secret)),
            Value::Array(items) => items.iter().any(|value| contains(value, secret)),
            _ => false,
        }
    }
    !current
        .secrets()
        .chain(previous.into_iter().flat_map(ConnectorCredential::secrets))
        .filter(|secret| !secret.is_empty())
        .any(|secret| contains(&value, secret))
}

enum Outcome {
    Tools(Vec<ReadTool>),
    Answer(ReadAnswer),
}

pub(super) enum Fault {
    Unauthorized,
    SessionEnded,
    Read(ReadError),
}

impl From<ReadError> for Fault {
    fn from(error: ReadError) -> Self {
        Self::Read(error)
    }
}

impl Fault {
    pub(super) fn guidance(self) -> ReadError {
        match self {
            Self::Read(error) => error,
            Self::Unauthorized => ReadError {
                code: "service_refused",
                why: "Linear still refused the saved sign-in.".into(),
                next: "Check the account in Settings → Plugins before trying again.",
            },
            Self::SessionEnded => ReadError {
                code: "session_ended",
                why: "Linear ended the connection before returning the result.".into(),
                next: "Use --again to request another read.",
            },
        }
    }
}

pub(super) fn initialize_fault(error: ClientInitializeError) -> Fault {
    match error {
        ClientInitializeError::TransportError { error, .. } => transport_fault(&error),
        _ => unexpected().into(),
    }
}

pub(super) fn service_fault(error: ServiceError) -> Fault {
    match error {
        ServiceError::TransportSend(error) => transport_fault(&error),
        _ => unexpected().into(),
    }
}

fn transport_fault(error: &rmcp::transport::DynamicTransportError) -> Fault {
    match error
        .error
        .downcast_ref::<StreamableHttpError<reqwest::Error>>()
    {
        Some(StreamableHttpError::AuthRequired(_)) => Fault::Unauthorized,
        Some(StreamableHttpError::SessionExpired | StreamableHttpError::UnexpectedEndOfStream) => {
            Fault::SessionEnded
        }
        Some(StreamableHttpError::InsufficientScope(_)) => forbidden().into(),
        Some(StreamableHttpError::HttpStatus(status)) if status.status == 429 => {
            limited(status.retry_after.as_deref()).into()
        }
        Some(StreamableHttpError::HttpStatus(status)) if status.status >= 500 => {
            unavailable().into()
        }
        // reqwest's MCP adapter currently retains unchallenged 401/403 on POST
        // as a status prefix it creates itself. The error body limit above is zero.
        Some(StreamableHttpError::UnexpectedServerResponse(status))
            if status.starts_with("HTTP 401 ") =>
        {
            Fault::Unauthorized
        }
        Some(StreamableHttpError::UnexpectedServerResponse(status))
            if status.starts_with("HTTP 403 ") =>
        {
            forbidden().into()
        }
        Some(StreamableHttpError::Client(error))
            if error.status() == Some(reqwest::StatusCode::UNAUTHORIZED) =>
        {
            Fault::Unauthorized
        }
        Some(StreamableHttpError::Client(error))
            if error.status() == Some(reqwest::StatusCode::FORBIDDEN) =>
        {
            forbidden().into()
        }
        Some(StreamableHttpError::Client(_)) => unavailable().into(),
        Some(StreamableHttpError::Io(error)) => error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<ReadError>())
            .cloned()
            .unwrap_or_else(unavailable)
            .into(),
        _ => unexpected().into(),
    }
}

fn limited(retry_after: Option<&str>) -> ReadError {
    let retry = retry_after.and_then(|header| {
        header.trim().parse::<u64>().ok().or_else(|| {
            httpdate::parse_http_date(header).ok().map(|when| {
                when.duration_since(SystemTime::now())
                    .unwrap_or_default()
                    .as_secs()
            })
        })
    });
    let why = match retry {
        Some(seconds) => {
            format!("Linear’s rate limit was reached. Try again in {seconds} seconds.").into()
        }
        None => "Linear’s rate limit was reached. Linear didn’t say when it will reset.".into(),
    };
    ReadError {
        code: "rate_limited",
        why,
        next: "Use --again when you retry the read.",
    }
}

pub(super) fn credential_error(error: ConnectorCredentialError) -> ReadError {
    match error {
        ConnectorCredentialError::Disconnected => ReadError {
            code: "disconnected",
            why: "Linear isn’t connected.".into(),
            next: "The person can connect Linear in the Chat or in Settings → Plugins.",
        },
        ConnectorCredentialError::SignInAgain => ReadError {
            code: "sign_in_again",
            why: "The Linear sign-in ended.".into(),
            next: "The person can sign in again in the Chat or in Settings → Plugins.",
        },
        ConnectorCredentialError::NotNow(why) => ReadError {
            code: "connection_unavailable",
            why: why.into(),
            next: "Continue with the rest of the task while the sign-in is unavailable.",
        },
    }
}

pub(super) fn changed() -> ReadError {
    ReadError {
        code: "blocked",
        why: "This Linear tool is missing or differs from the reviewed version.".into(),
        next: "Ask the person to check the Linear connection in Settings → Plugins.",
    }
}

pub(super) fn withheld() -> ReadError {
    ReadError {
        code: "answer_withheld",
        why: "The Linear read was withheld because it contained sign-in information.".into(),
        next: "Continue without using this connector result.",
    }
}

fn forbidden() -> ReadError {
    ReadError {
        code: "forbidden",
        why: "The signed-in account doesn’t have access to this Linear read.".into(),
        next: "Check the account’s permissions before trying again.",
    }
}

pub(super) fn unavailable() -> ReadError {
    ReadError {
        code: "service_unavailable",
        why: "Couldn’t reach Linear for this read.".into(),
        next: "Check the connection and use --again to request another read.",
    }
}

pub(super) fn unexpected() -> ReadError {
    ReadError {
        code: "unexpected_reply",
        why: "Linear returned a response ticketd couldn’t use.".into(),
        next: "Check the service before trying again.",
    }
}

pub(super) fn discovery_timeout() -> ReadError {
    ReadError {
        code: "timeout",
        why: "Linear did not list its tools within 30 seconds.".into(),
        next: "Check the service and use --again to request another read.",
    }
}

#[cfg(test)]
mod tests;
