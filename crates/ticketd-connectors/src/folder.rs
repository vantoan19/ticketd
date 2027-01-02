use std::time::Duration;

use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use rmcp::model::Tool;
use serde_json::Value;
use ticketd_core::{
    Error,
    connector_calls::{ConnectorApprovalPreview, ConnectorChangePassage},
    connector_setup::{
        BrowserGrant, BrowserSignInError, CheckedFolderSignIn, ConnectorCredential,
        ConnectorCredentialError, ConnectorFailure, ConnectorId, FolderTool, PendingFolderSignIn,
        ProgramConnectorSignIn, ToolKind, ToolShape,
    },
    plugins::{ApprovedPlugin, PluginRegistry, Program, Purpose, ServerEntry, StartError},
};

use crate::{
    BrowserSignIn, SignInError,
    reads::{
        ComparisonSource, Input, PreparedChange, PreparedRead, ReadAnswer, ReadError, ReadTool,
        remote::{
            RemoteConnector,
            mcp::{contradictory_result, safe_value_with_secrets},
        },
    },
    setup_mcp::InspectError,
};

pub enum FolderConnect {
    Checked(Box<CheckedFolderSignIn>),
    Browser(Box<(BrowserSignIn, PendingFolderSignIn)>),
}

pub struct FolderRemote {
    registry: PluginRegistry,
    plugin: ApprovedPlugin,
    id: ConnectorId,
    entry: ServerEntry,
    tools: Vec<FolderTool>,
    endpoint: Option<String>,
    #[cfg(test)]
    pub(crate) test_transport_endpoint: Option<String>,
    alias: String,
}

impl FolderRemote {
    pub(crate) fn approval_lease(&self) -> Option<ticketd_core::plugins::ApprovalLease> {
        self.registry.approval_lease(&self.plugin).ok().flatten()
    }

    pub fn new(
        registry: PluginRegistry,
        plugin: ApprovedPlugin,
        entry: ServerEntry,
        tools: Vec<FolderTool>,
    ) -> Option<Self> {
        let endpoint = entry.remote().map(|remote| remote.endpoint().to_string());
        let id = ConnectorId::from_plugin(&plugin.folder, &entry.name)?;
        let alias = if plugin.folder.servers.len() == 1 {
            plugin.folder.name.clone()
        } else {
            format!("{}/{}", plugin.folder.name, entry.name)
        };
        Some(Self {
            registry,
            plugin,
            id,
            entry,
            tools,
            endpoint,
            #[cfg(test)]
            test_transport_endpoint: None,
            alias,
        })
    }

    /// Explicit Connect tries anonymous MCP before starting reactive OAuth.
    pub async fn connect(&self, pending: PendingFolderSignIn) -> Result<FolderConnect, Error> {
        self.require_current(&pending)?;
        if pending.resumed_browser().is_some() {
            return Err(ConnectorFailure::Changed.into());
        }
        if pending.uses_browser() {
            return self.prepare_browser(pending, None).await;
        }
        match self.inspect_pasted_or_anonymous(&pending).await {
            Ok(inventory) => {
                let checked = pending.check(self.review_inventory(&inventory)?)?;
                Ok(FolderConnect::Checked(Box::new(checked)))
            }
            Err(InspectError::Unauthorized(challenge)) if self.browser_resource().is_some() => {
                self.prepare_browser(pending, challenge.as_deref()).await
            }
            Err(error) => Err(ConnectorFailure::Service(error.guidance()).into()),
        }
    }

    /// Open only a metadata session using the saved sign-in. Never discover OAuth here.
    pub async fn check_sign_in(
        &self,
        pending: PendingFolderSignIn,
    ) -> Result<CheckedFolderSignIn, Error> {
        self.require_current(&pending)?;
        if pending.resumed_browser().is_some() {
            let (pending, credential) = tokio::task::spawn_blocking(move || {
                let credential = pending
                    .resumed_browser()
                    .ok_or(ConnectorFailure::Changed)?
                    .read()
                    .map_err(|error| match error {
                        ConnectorCredentialError::Disconnected => ConnectorFailure::Changed,
                        ConnectorCredentialError::SignInAgain => {
                            ConnectorFailure::ProgramKeyMissing
                        }
                        ConnectorCredentialError::NotNow(guidance) => {
                            ConnectorFailure::KeychainUnavailable(guidance)
                        }
                    })?;
                Ok::<_, ConnectorFailure>((pending, credential))
            })
            .await
            .map_err(|_| ConnectorFailure::Service(SignInError::Unavailable))??;
            let resource = self.browser_resource().ok_or(ConnectorFailure::Changed)?;
            let token = credential
                .folder_browser_token(resource)
                .ok_or(ConnectorFailure::Changed)?;
            let tools = self.inspect_browser_inventory(&pending, token).await?;
            if !safe_value_with_secrets(&tools, credential.secrets()) {
                return Err(BrowserSignInError::UnexpectedReply.into());
            }
            pending.check(tools)
        } else {
            if pending.uses_browser() {
                return Err(ConnectorFailure::UseBrowser.into());
            }
            let inventory = self
                .inspect_pasted_or_anonymous(&pending)
                .await
                .map_err(|error| ConnectorFailure::Service(error.guidance()))?;
            pending.check(self.review_inventory(&inventory)?)
        }
    }

    pub async fn check_browser(
        &self,
        pending: PendingFolderSignIn,
        grant: BrowserGrant,
    ) -> Result<CheckedFolderSignIn, Error> {
        let resource = self.browser_resource().ok_or(ConnectorFailure::Changed)?;
        if pending.resumed_browser().is_some() || !grant.valid_for_folder(resource) {
            return Err(BrowserSignInError::UnexpectedReply.into());
        }
        let tools = self
            .inspect_browser_inventory(&pending, &grant.access_token)
            .await?;
        pending.check_browser(grant, tools)
    }

    fn require_current(&self, pending: &PendingFolderSignIn) -> Result<(), ConnectorFailure> {
        if !pending.matches(&self.plugin, &self.entry) || self.approval_lease().is_none() {
            return Err(ConnectorFailure::Changed);
        }
        Ok(())
    }

    fn browser_resource(&self) -> Option<&str> {
        let resource = self
            .plugin
            .folder
            .servers
            .iter()
            .find(|approved| approved.name == self.entry.name)?
            .browser_resource()?;
        (self.entry.browser_resource() == Some(resource) && self.address() == resource)
            .then_some(resource)
    }

    async fn prepare_browser(
        &self,
        pending: PendingFolderSignIn,
        challenge: Option<&str>,
    ) -> Result<FolderConnect, Error> {
        self.require_current(&pending)?;
        let resource = self.browser_resource().ok_or(ConnectorFailure::Changed)?;
        let browser = BrowserSignIn::prepare_folder(resource, challenge).await?;
        self.require_current(&pending)?;
        Ok(FolderConnect::Browser(Box::new((browser, pending))))
    }

    async fn inspect_pasted_or_anonymous(
        &self,
        pending: &PendingFolderSignIn,
    ) -> Result<Vec<Tool>, InspectError> {
        let headers = self
            .request_headers(|key| pending.values().get(key).map(String::as_str))
            .map_err(|_| SignInError::InvalidKey)?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .default_headers(headers)
            .build()
            .map_err(|_| SignInError::Unavailable)?;
        crate::setup_mcp::inspect_folder(&client, self.address(), None).await
    }

    async fn inspect_browser_inventory(
        &self,
        pending: &PendingFolderSignIn,
        token: &str,
    ) -> Result<Vec<FolderTool>, Error> {
        self.require_current(pending)?;
        let inventory = crate::setup_mcp::check_browser(async {
            let client = crate::setup_mcp::setup_client()?;
            crate::setup_mcp::inspect_folder(&client, self.address(), Some(token))
                .await
                .map_err(InspectError::guidance)
        })
        .await?;
        self.require_current(pending)?;
        self.review_inventory(&inventory)
    }

    pub fn review_inventory(&self, inventory: &[Tool]) -> Result<Vec<FolderTool>, Error> {
        verify_listing(&self.entry, inventory)?;
        let mut tools = Vec::with_capacity(inventory.len());
        for tool in inventory {
            let projection = serde_json::to_value(tool)?;
            if !self.safe_projection(&projection) {
                return Err(ConnectorFailure::Service(SignInError::UnexpectedReply).into());
            }
            let kind = classify(&self.entry, tool);
            tools.push(FolderTool {
                description: tool.description.as_deref().unwrap_or_default().to_owned(),
                shape: ToolShape {
                    name: tool.name.to_string(),
                    kind,
                    input: Value::Object((*tool.input_schema).clone()),
                    output: tool
                        .output_schema
                        .as_deref()
                        .map(|schema| Value::Object(schema.clone())),
                },
            });
        }
        Ok(tools)
    }

    pub(crate) fn check_inventory(&self, inventory: &[Tool]) -> Result<(), Error> {
        self.review_inventory(inventory).map(|_| ())
    }

    pub(crate) fn approved_plugin(&self) -> &ApprovedPlugin {
        &self.plugin
    }

    pub(crate) fn approved_program(&self) -> (&ApprovedPlugin, &ServerEntry) {
        (&self.plugin, &self.entry)
    }

    pub(crate) async fn open_program(
        &self,
        sign_in: &ProgramConnectorSignIn,
    ) -> Result<Program, StartError> {
        self.registry
            .signed_in_program_at_approval(&self.plugin, &self.entry.name, sign_in)
            .await
    }

    pub(crate) async fn check_trial(
        &self,
        purpose: Purpose,
        sign_in: &ProgramConnectorSignIn,
    ) -> Result<ticketd_core::plugins::ProgramTrial, StartError> {
        self.registry
            .try_signed_in_program_at_approval(&self.plugin, &self.entry.name, purpose, sign_in)
            .await
    }

    fn request_headers<'a>(
        &self,
        field_value: impl Fn(&str) -> Option<&'a str>,
    ) -> Result<HeaderMap, ReadError> {
        let Some(remote) = self.entry.remote() else {
            return Err(invalid_header());
        };
        let mut supplied = HeaderMap::new();
        for field in &self.entry.sign_in_fields {
            let value = field_value(&field.key).ok_or_else(invalid_header)?;
            let (name, value) = if let Some(header) = field.header() {
                let (name, template) = header.split_once(':').ok_or_else(invalid_header)?;
                let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid_header())?;
                (name, template.trim_start().replace("{value}", value))
            } else if field.secret {
                (AUTHORIZATION, format!("Bearer {value}"))
            } else {
                return Err(invalid_header());
            };
            let mut value = HeaderValue::from_str(&value).map_err(|_| invalid_header())?;
            value.set_sensitive(true);
            if supplied.insert(name, value).is_some() {
                return Err(invalid_header());
            }
        }
        let mut headers = remote.headers().clone();
        headers.extend(supplied);
        Ok(headers)
    }

    fn tools(&self, reads: bool) -> Vec<ReadTool> {
        self.tools
            .iter()
            .filter(|tool| (tool.shape.kind == ToolKind::Read) == reads)
            .map(|tool| ReadTool {
                connector: self.id.as_str().to_owned().into(),
                tool: tool.shape.name.clone().into(),
                description: tool.description.clone().into(),
                input: tool.shape.input.clone(),
            })
            .collect()
    }

    pub(crate) fn is_public_tool(&self, name: &str) -> bool {
        !source_tool(&self.entry, name)
            && (self.entry.tools.contains_key(name)
                || !self
                    .entry
                    .tools
                    .values()
                    .any(|tool| tool.now.as_deref() == Some(name)))
    }

    pub(crate) fn is_source_tool(&self, name: &str) -> bool {
        source_tool(&self.entry, name)
    }

    fn comparison_read(&self, source: &str) -> Option<&FolderTool> {
        if self.is_source_tool(source) {
            return None;
        }
        self.tools
            .iter()
            .find(|tool| tool.shape.name == source && tool.shape.kind == ToolKind::Read)
    }

    fn comparison(&self, name: &str, input: &Input) -> Result<Option<ComparisonSource>, ReadError> {
        let Some(source) = self
            .entry
            .tools
            .get(name)
            .and_then(|tool| tool.now.as_ref())
        else {
            return Ok(None);
        };
        let read = self
            .comparison_read(source)
            .ok_or_else(comparison_unavailable)?;
        let properties = read.shape.input["properties"].as_object();
        let args: Input = input
            .iter()
            .filter(|(key, _)| properties.is_some_and(|properties| properties.contains_key(*key)))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let validator =
            jsonschema::validator_for(&read.shape.input).map_err(|_| comparison_unavailable())?;
        if !validator.is_valid(&Value::Object(args.clone())) {
            return Err(ReadError::invalid(
                "These inputs do not give the comparison tool the values it needs to read the item.",
            ));
        }
        let snapshot_fields = if self.kind(name) == ToolKind::Change {
            input
                .keys()
                .filter(|field| !args.contains_key(*field))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        Ok(Some(ComparisonSource {
            tool: source.clone().into(),
            input: args,
            snapshot_fields,
            names_only: false,
        }))
    }
}

impl RemoteConnector for FolderRemote {
    fn id(&self) -> ConnectorId {
        self.id.clone()
    }

    fn address(&self) -> &str {
        self.endpoint.as_deref().unwrap_or_default()
    }

    fn folder(&self) -> Option<&FolderRemote> {
        Some(self)
    }

    fn program(&self) -> Option<&FolderRemote> {
        self.entry.program().map(|_| self)
    }

    fn binding_address(&self) -> &str {
        &self.plugin.revision
    }

    fn alias(&self) -> Option<&str> {
        Some(&self.alias)
    }

    fn service(&self) -> &str {
        self.plugin.folder.service_name(&self.entry)
    }

    fn setup_status(
        &self,
        workspace: &ticketd_core::Workspace,
    ) -> Result<Option<ticketd_core::connector_setup::PluginConnectorStatus>, Error> {
        if self.approval_lease().is_none() {
            return Ok(Some(
                ticketd_core::connector_setup::PluginConnectorStatus::Unavailable,
            ));
        }
        Ok(Some(
            workspace
                .folder_connector_view(&self.plugin, &self.entry)?
                .status,
        ))
    }

    fn uses_bearer(&self) -> bool {
        false
    }

    fn headers(&self, secret: &ConnectorCredential) -> Result<HeaderMap, ReadError> {
        if secret.browser() {
            let resource = self.browser_resource().ok_or_else(invalid_header)?;
            let token = secret
                .folder_browser_token(resource)
                .ok_or_else(invalid_header)?;
            let mut value =
                HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| invalid_header())?;
            value.set_sensitive(true);
            let mut headers = HeaderMap::new();
            headers.insert(AUTHORIZATION, value);
            return Ok(headers);
        }
        self.request_headers(|key| secret.folder_value(key))
    }

    fn classify_live(&self, tool: &Tool) -> Option<ToolKind> {
        Some(classify(&self.entry, tool))
    }

    fn safe_projection(&self, value: &Value) -> bool {
        let Some(remote) = self.entry.remote() else {
            return true;
        };
        let headers = remote
            .headers()
            .values()
            .filter_map(|value| value.to_str().ok());
        let header_secrets = headers
            .flat_map(|header| [Some(header), header.split_once(' ').map(|(_, value)| value)])
            .flatten()
            .filter(|value| !value.is_empty());
        let query_secrets = remote
            .endpoint()
            .query_pairs()
            .map(|(_, value)| value)
            .filter(|value| !value.is_empty());
        !header_secrets
            .into_iter()
            .any(|secret| contains(value, secret))
            && !query_secrets
                .into_iter()
                .any(|secret| contains(value, secret.as_ref()))
    }

    fn read_tools(&self) -> Vec<ReadTool> {
        self.tools(true)
    }

    fn change_tools(&self) -> Vec<ReadTool> {
        self.tools(false)
    }

    fn kind(&self, name: &str) -> ToolKind {
        self.tools
            .iter()
            .find(|tool| tool.shape.name == name)
            .map_or(ToolKind::Change, |tool| tool.shape.kind)
    }

    fn can_read_back(&self, name: &str) -> bool {
        self.entry
            .tools
            .get(name)
            .and_then(|tool| tool.now.as_deref())
            .is_some_and(|source| self.comparison_read(source).is_some())
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        if self.is_source_tool(tool) {
            return Err(ReadError::invalid(
                "This tool is reserved for the plugin’s ticket source.",
            ));
        }
        Ok(PreparedRead {
            tool: tool.to_owned().into(),
            place: self.service().to_owned(),
            target: self.service().to_owned(),
            input,
        })
    }

    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError> {
        if !self.is_public_tool(tool) {
            return Err(ReadError::invalid("This tool is reserved for the plugin."));
        }
        let comparison = self.comparison(tool, &input)?;
        let preview = match self.kind(tool) {
            ToolKind::Delete => comparison
                .is_none()
                .then_some(ConnectorApprovalPreview::Delete),
            ToolKind::Change => comparison
                .is_none()
                .then(|| ConnectorApprovalPreview::Change {
                    replacement: Value::Object(input.clone()).to_string(),
                }),
            ToolKind::Read | ToolKind::Send => None,
        };
        let action = tool.replace('_', " ");
        let target = self.service().to_owned();
        let place = self.plugin.folder.change_place(&self.entry);
        Ok(PreparedChange {
            action,
            place,
            link: None,
            target,
            input,
            comparison,
            preview,
        })
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        let source = change
            .comparison
            .as_ref()
            .ok_or_else(comparison_unavailable)?;
        if !source.snapshot_fields.is_empty() {
            let snapshot: Value =
                serde_json::from_str(&current.text).map_err(|_| comparison_unavailable())?;
            let complete = |item: &Value| {
                source
                    .snapshot_fields
                    .iter()
                    .all(|field| item.get(field).is_some())
            };
            let structured = &snapshot["structuredContent"];
            let has_fields = if structured.is_object() {
                complete(structured)
            } else {
                snapshot["text"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter_map(|part| serde_json::from_str::<Value>(part).ok())
                    .any(|item| complete(&item))
            };
            if !has_fields {
                return Err(comparison_unavailable());
            }
        }
        Ok(vec![ConnectorChangePassage {
            label: None,
            before: current.text,
            after: Value::Object(change.input.clone()).to_string(),
        }])
    }

    fn project_read(&self, _: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
        Ok(project(result))
    }

    fn project_comparison(&self, _: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
        // Compare the full supported result. The ordinary read display prefers
        // text and can show a constant label while the structured item changes.
        let parts = result
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(comparison_unavailable)?;
        let text = parts
            .iter()
            .map(|part| {
                (part.get("type")?.as_str()? == "text")
                    .then(|| part.get("text")?.as_str())
                    .flatten()
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(comparison_unavailable)?;
        let structured = result.get("structuredContent");
        // The MCP envelope signals read failures. Item fields such as
        // status describe the current value, including failed or canceled.
        if result.get("isError").and_then(Value::as_bool) == Some(true)
            || structured.is_some_and(|item| item.as_object().is_none_or(Input::is_empty))
            || (structured.is_none() && !text.iter().any(|part| !part.trim().is_empty()))
        {
            return Err(comparison_unavailable());
        }
        let comparison = serde_json::json!({
            "structuredContent": structured,
            "text": text,
        });
        Ok(ReadAnswer {
            text: serde_json::to_string_pretty(&comparison)
                .map_err(|_| comparison_unavailable())?,
            link: None,
            target: None,
        })
    }

    fn project_change(
        &self,
        _: &PreparedChange,
        _: &[ConnectorChangePassage],
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        if contradictory_result(&result) {
            return Err(ReadError {
                code: "unexpected_reply",
                why: "The plugin returned conflicting information about the change.".into(),
                next: "Open the affected item to verify its current state.",
            });
        }
        Ok(project(result))
    }
}

fn comparison_unavailable() -> ReadError {
    ReadError {
        code: "comparison_unavailable",
        why: "The plugin’s comparison read could not provide a complete item snapshot.".into(),
        next: "Check the plugin and review its tools in Settings → Plugins.",
    }
}

fn source_tool(entry: &ServerEntry, name: &str) -> bool {
    entry.tickets.is_some() && name.starts_with("tickets_")
}

fn verify_listing(entry: &ServerEntry, inventory: &[Tool]) -> Result<(), Error> {
    let invalid = || ConnectorFailure::Service(SignInError::UnexpectedReply);
    for (name, declared) in &entry.tools {
        let action = inventory
            .iter()
            .find(|tool| tool.name == name.as_str())
            .ok_or_else(invalid)?;
        if declared.kind.as_deref() == Some("read") && classify(entry, action) != ToolKind::Read {
            return Err(invalid().into());
        }
        if let Some(preview) = &declared.now {
            let preview = inventory
                .iter()
                .find(|tool| tool.name == preview.as_str())
                .ok_or_else(invalid)?;
            if source_tool(entry, &preview.name)
                || classify(entry, preview) != ToolKind::Read
                || jsonschema::validator_for(&Value::Object((*preview.input_schema).clone()))
                    .is_err()
            {
                return Err(invalid().into());
            }
            let action_fields = action
                .input_schema
                .get("properties")
                .and_then(Value::as_object);
            let preview_fields = preview
                .input_schema
                .get("properties")
                .and_then(Value::as_object);
            let known = |key: &str| action_fields.is_some_and(|fields| fields.contains_key(key));
            if preview_fields.is_some_and(|fields| fields.keys().any(|key| !known(key)))
                || preview
                    .input_schema
                    .get("required")
                    .and_then(Value::as_array)
                    .is_some_and(|fields| fields.iter().any(|key| !key.as_str().is_some_and(known)))
            {
                return Err(invalid().into());
            }
        }
    }
    Ok(())
}

fn contains(value: &Value, secret: &str) -> bool {
    match value {
        Value::String(value) => value.contains(secret),
        Value::Array(values) => values.iter().any(|value| contains(value, secret)),
        Value::Object(fields) => fields
            .iter()
            .any(|(key, value)| key.contains(secret) || contains(value, secret)),
        _ => false,
    }
}

fn invalid_header() -> ReadError {
    ReadError {
        code: "invalid_key",
        why: "The supplied values cannot be used in this service’s headers.".into(),
        next: "Review the values in Settings → Plugins.",
    }
}

fn classify(entry: &ServerEntry, tool: &Tool) -> ToolKind {
    if entry.tickets.is_some() && tool.name == "tickets_create" {
        return ToolKind::Change;
    }
    let annotations = tool.annotations.as_ref();
    let read = annotations.and_then(|hints| hints.read_only_hint);
    let declared = entry
        .tools
        .get(tool.name.as_ref())
        .and_then(|tool| tool.kind.as_deref());
    match declared {
        Some("delete") => ToolKind::Delete,
        Some("send") => ToolKind::Send,
        Some("change") => ToolKind::Change,
        Some("read") if read != Some(false) => ToolKind::Read,
        None if read == Some(true) => ToolKind::Read,
        _ if annotations.and_then(|hints| hints.destructive_hint) == Some(false) => ToolKind::Send,
        _ => ToolKind::Change,
    }
}

fn content_parts(result: &Value) -> impl Iterator<Item = &Value> {
    result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn text_parts(result: &Value) -> impl Iterator<Item = &str> {
    content_parts(result)
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
}

fn project(result: Value) -> ReadAnswer {
    let mut text = text_parts(&result).collect::<Vec<_>>().join("\n\n");
    if text.is_empty()
        && let Some(structured) = result.get("structuredContent")
    {
        text = serde_json::to_string_pretty(structured).unwrap_or_default();
    }
    if content_parts(&result).any(|part| part.get("type").and_then(Value::as_str) != Some("text")) {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str("[Non-text content omitted.]");
    }
    ReadAnswer {
        text,
        link: None,
        target: None,
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, fs, sync::Arc};

    use serde_json::json;
    use ticketd_core::{
        Workspace, WorkspaceSession, connector_setup::PluginConnectorStatus,
        source::ExtensionRegistry,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    #[cfg(unix)]
    mod check_tests;

    #[tokio::test]
    async fn a_folder_connects_through_metadata_and_classifies_every_tool() {
        let fixture = tempfile::tempdir().unwrap();
        let folder = fixture.path().join("acme");
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("plugin.json"),
            json!({
                "$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
                "name": "acme.docs",
                "author": {"name": "Acme"},
                "displayName": "Acme Docs",
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            folder.join("mcp.json"),
            json!({
                "$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
                "mcpServers": {"Docs": {
                    "type": "streamable-http", "url": "https://docs.example/mcp",
                    "headers": {"X-Product": "fixture-product"},
                    "extensions": {"dev.ticketd": {"tools": {
                        "explicit_deletion": {"kind": "delete"}
                    }}}
                }},
            })
            .to_string(),
        )
        .unwrap();
        let registry = ExtensionRegistry::new(fixture.path().join("extensions")).plugins();
        let prepared = registry.prepare(&folder).unwrap();
        assert!(registry.list().unwrap().is_empty());
        let db = fixture.path().join("workspace.sqlite3");
        let workspace = Workspace::open(&db).unwrap();
        let approved = registry.add(prepared, &workspace).unwrap();
        drop(workspace);
        let entry = approved.folder.servers[0].clone();

        let session = WorkspaceSession::for_file_with_memory_keys(db.clone()).unwrap();
        assert_eq!(
            session
                .read(|workspace| workspace.folder_connector_view(&approved, &entry))
                .unwrap()
                .status,
            PluginConnectorStatus::Disconnected
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/mcp", listener.local_addr().unwrap());
        let network = tokio::spawn(serve_fixture(listener, false, false));
        let mut adapter = FolderRemote::new(
            registry.clone(),
            approved.clone(),
            entry.clone(),
            Vec::new(),
        )
        .unwrap();
        // The production folder still requires HTTPS. This test sends the same
        // protocol and headers to a synthetic loopback endpoint.
        adapter.endpoint = Some(address);
        let pending = session
            .read(|workspace| {
                workspace.begin_folder_connector_sign_in(approved.clone(), &entry, BTreeMap::new())
            })
            .unwrap();
        let mut invalid_entry = entry.clone();
        invalid_entry
            .tools
            .get_mut("explicit_deletion")
            .unwrap()
            .now = Some("missing_read".into());
        let invalid = FolderRemote::new(
            registry.clone(),
            approved.clone(),
            invalid_entry,
            Vec::new(),
        )
        .unwrap();
        let listed = serde_json::from_value::<Tool>(json!({
            "name":"explicit_deletion", "inputSchema":{"type":"object"}
        }))
        .unwrap();
        assert!(invalid.review_inventory(&[listed]).is_err());
        let checked = adapter.check_sign_in(pending).await.unwrap();
        let view = session
            .write(|workspace| workspace.complete_folder_connector_sign_in(checked, &registry))
            .unwrap();
        assert_eq!(view.status, PluginConnectorStatus::Connected);
        assert_eq!(view.plugin_display_name, "Acme Docs");
        let tools = session
            .read(|workspace| workspace.folder_connector_tools(&adapter.id, &approved.revision))
            .unwrap();
        let kinds = tools
            .iter()
            .map(|tool| (tool.shape.name.as_str(), tool.shape.kind))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            kinds,
            BTreeMap::from([
                ("default", ToolKind::Change),
                ("explicit_deletion", ToolKind::Delete),
                ("folder_read", ToolKind::Change),
                ("tickets_service_read", ToolKind::Read),
                ("service_send", ToolKind::Send),
            ])
        );
        let broker_session = Arc::clone(&session);
        let broker = crate::reads::ReadBroker::new(
            Arc::new(move || broker_session.workspace()),
            Default::default(),
        );
        adapter.tools = tools;
        let deletion = adapter
            .prepare_change("explicit_deletion", Input::new())
            .unwrap();
        assert_eq!(deletion.preview, Some(ConnectorApprovalPreview::Delete));
        assert!(deletion.comparison.is_none());
        let edit = adapter.prepare_change("default", Input::new()).unwrap();
        assert_eq!(
            edit.preview,
            Some(ConnectorApprovalPreview::Change {
                replacement: "{}".into()
            }),
        );
        assert!(edit.comparison.is_none());
        let adapter = Arc::new(adapter);
        let id = adapter.id().as_str().to_owned();
        broker.register_remote_connector(adapter.clone(), true);
        let settings = broker.tool_settings(&id).unwrap();
        assert_eq!(settings.len(), 5);
        let send = settings
            .iter()
            .find(|setting| setting.key.tool == "service_send")
            .unwrap();
        broker
            .choose_tools(
                &id,
                ToolKind::Send,
                Some(send.key.clone()),
                ticketd_core::connector_calls::ToolChoice::Block,
            )
            .unwrap();

        let partial_session = Arc::clone(&session);
        let partial = crate::reads::ReadBroker::new(
            Arc::new(move || partial_session.workspace()),
            Default::default(),
        );
        partial.register_remote_connector(adapter, false);
        assert_eq!(partial.tool_settings(&id).unwrap().len(), 1);

        let current = broker.tool_settings(&id).unwrap();
        let current = current
            .iter()
            .find(|setting| setting.key.tool == "service_send")
            .unwrap();
        assert_eq!(current.key, send.key);
        assert!(current.review.is_none());
        assert_eq!(
            current.choice,
            ticketd_core::connector_calls::ToolChoice::Block
        );
        let agent = session
            .write(|workspace| {
                let agent = workspace.create_new_automation_agent()?;
                workspace.set_automation_connector(&agent.id, &id, true)?;
                workspace.set_automation_connector(&agent.id, "other-computer", true)?;
                Ok(agent.id)
            })
            .unwrap();
        let inventory =
            || serde_json::to_value(broker.automation_connectors(&agent).unwrap()).unwrap();
        assert!(
            inventory()
                .as_array()
                .unwrap()
                .iter()
                .any(|choice| choice["id"] == id)
        );
        // Approval keeps the existing online sign-in and choices even if
        // the server fails to return the new tool list.
        network.await.unwrap();
        let manifest = folder.join("plugin.json");
        let contents = fs::read_to_string(&manifest).unwrap();
        fs::write(&manifest, contents.replace("Acme Docs", "Acme Documents")).unwrap();
        let (prepared, _) = registry.prepare_update(&approved.folder.name).unwrap();
        let workspace = session.workspace().unwrap();
        let updated = registry.add(prepared, &workspace).unwrap();
        drop(workspace);
        let entry = updated.folder.servers[0].clone();
        assert!(
            session
                .write(|workspace| {
                    workspace.resume_plugin_connector(&registry, &updated, &entry)
                })
                .unwrap()
                .is_some()
        );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut refreshed =
            FolderRemote::new(registry.clone(), updated.clone(), entry.clone(), Vec::new())
                .unwrap();
        refreshed.endpoint = Some(format!("http://{}/mcp", listener.local_addr().unwrap()));
        let offline = tokio::spawn(async move {
            // Accept the connection, then close it before it returns metadata.
            let _ = listener.accept().await.unwrap();
        });
        let pending = session
            .read(|workspace| workspace.resumed_folder_sign_in(updated.clone(), &entry))
            .unwrap();
        assert!(refreshed.check_sign_in(pending).await.is_err());
        offline.await.unwrap();

        let reopened = WorkspaceSession::for_file_with_memory_keys(db).unwrap();
        let view = reopened
            .read(|workspace| workspace.folder_connector_view(&updated, &entry))
            .unwrap();
        assert!(view.refresh_pending);
        assert_eq!(view.status, PluginConnectorStatus::Unavailable);
        assert!(
            reopened.read(|workspace| workspace.folder_connector_tools(&refreshed.id, &updated.revision))
                .unwrap().is_empty()
        );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        refreshed.endpoint = Some(format!("http://{}/mcp", listener.local_addr().unwrap()));
        let online = tokio::spawn(serve_fixture(listener, false, false));
        let pending = reopened
            .read(|workspace| workspace.resumed_folder_sign_in(updated.clone(), &entry))
            .unwrap();
        let checked = refreshed.check_sign_in(pending).await.unwrap();
        reopened
            .write(|workspace| workspace.refresh_resumed_folder_tools(&registry, checked))
            .unwrap();
        online.await.unwrap();
        let view = reopened
            .read(|workspace| workspace.folder_connector_view(&updated, &entry))
            .unwrap();
        assert!(!view.refresh_pending);
        assert_eq!(view.status, PluginConnectorStatus::Connected);
        refreshed.tools = reopened
            .read(|workspace| workspace.folder_connector_tools(&refreshed.id, &updated.revision))
            .unwrap();
        broker.register_remote_connector(Arc::new(refreshed), true);
        let recovered = broker.tool_settings(&id).unwrap();
        let recovered = recovered
            .iter()
            .find(|setting| setting.key.tool == "service_send")
            .unwrap();
        assert_eq!(
            recovered.choice,
            ticketd_core::connector_calls::ToolChoice::Block
        );

        let confirmation = session
            .write(|workspace| {
                let confirmation =
                    workspace.preview_plugin_removal(&registry, &approved.folder.name)?;
                workspace.remove_plugin(&registry, &confirmation)?;
                Ok(confirmation)
            })
            .unwrap();
        broker.unregister_plugin_connectors(&confirmation.name, &confirmation.approval);
        assert!(broker.tool_settings(&id).unwrap().is_empty());
        let choices = inventory();
        let choices = choices.as_array().unwrap();
        assert!(choices.iter().all(|choice| choice["id"] != id));
        assert!(choices.iter().any(|choice| {
            choice["id"] == "other-computer"
                && choice["status"] == "unavailable"
                && choice["selected"] == true
        }));
    }

    #[tokio::test]
    async fn installed_remote_sign_in_and_sample_send_the_default_bearer_key() {
        use crate::reads::{ReadAdmission, ReadCaller};
        use ticketd_core::{
            ChatItem, ChatObservation, NewChat,
            app_channel::AppReply,
            connector_calls::{CallStep, ConnectorAction, ReadRecovery, STEP_RECORD},
            plugins::CheckState,
        };

        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("plugin");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("plugin.json"), r#"{
          "$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"remote-fixture"
        }"#).unwrap();
        fs::write(
            folder.join("mcp.json"),
            r#"{
          "$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
          "mcpServers":{"Docs":{"type":"streamable-http","url":"https://docs.example/mcp",
            "headers":{"X-Product":"fixture-product"},
            "extensions":{"dev.ticketd":{"tools":{"explicit_deletion":{"kind":"delete"}}, "signIn":{"DOCS_KEY":{"title":"Key", "secret":true}}}}
          }}
        }"#,
        )
        .unwrap();
        let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
        let db = root.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&db).unwrap();
        let approved = registry
            .add(registry.prepare(&folder).unwrap(), &workspace)
            .unwrap();
        let entry = approved.folder.servers[0].clone();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: root.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        workspace
            .record_chat_observations(
                &chat.id,
                vec![ChatObservation::TurnStarted {
                    turn_id: "plugin-sign-in".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                }],
            )
            .unwrap();
        drop(workspace);
        let session = WorkspaceSession::for_file_with_memory_keys(db).unwrap();
        let mut adapter = FolderRemote::new(
            registry.clone(),
            approved.clone(),
            entry.clone(),
            Vec::new(),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        adapter.endpoint = Some(format!("http://{}/mcp", listener.local_addr().unwrap()));
        let discovery = tokio::spawn(serve_fixture(listener, false, true));
        let pending = session
            .read(|workspace| {
                workspace.begin_folder_connector_sign_in(
                    approved.clone(),
                    &entry,
                    BTreeMap::from([("DOCS_KEY".into(), "fixture-bearer-key".into())]),
                )
            })
            .unwrap();
        let FolderConnect::Checked(checked) = adapter.connect(pending).await.unwrap() else {
            panic!("a declared key should connect directly");
        };
        session
            .write(|workspace| workspace.complete_folder_connector_sign_in(*checked, &registry))
            .unwrap();
        discovery.await.unwrap();
        adapter.tools = session
            .read(|workspace| workspace.folder_connector_tools(&adapter.id, &approved.revision))
            .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        adapter.endpoint = Some(format!("http://{}/mcp", listener.local_addr().unwrap()));
        let server = tokio::spawn(serve_fixture(listener, true, true));
        let id = adapter.id().as_str().to_owned();
        let broker_session = session.clone();
        let broker = Arc::new(crate::reads::ReadBroker::new(
            Arc::new(move || broker_session.workspace()),
            Default::default(),
        ));
        broker.register_remote_connector(Arc::new(adapter), true);
        let findings = broker
            .check_connection(&id, Some(&approved.approval_id()), None)
            .await;
        assert!(
            findings.iter().all(|item| item.state == CheckState::Passed),
            "{findings:?}"
        );
        let sampled = findings
            .iter()
            .filter_map(|item| item.tool.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(sampled, ["tickets_service_read"]);
        assert!(
            !serde_json::to_string(&findings)
                .unwrap()
                .contains("private-fixture-content")
        );
        let reply = broker
            .answers(
                ReadAdmission {
                    caller: ReadCaller {
                        chat_id: chat.id.clone(),
                        participant_id: None,
                        run_id: None,
                        agent_id: None,
                        turn_id: None,
                        advice_lead_chat_id: None,
                    },
                    change_approval: None,
                    unattended_refusal: None,
                    while_current: Arc::new(|effect| {
                        effect();
                        true
                    }),
                },
                ConnectorAction::Call {
                    connector: id,
                    tool: "tickets_service_read".into(),
                    input: Input::new(),
                    set: Vec::new(),
                    again: false,
                }
                .command()
                .unwrap(),
            )
            .await;
        assert!(matches!(reply, AppReply::Success { output } if output["state"] == "not_made"));
        assert_eq!(
            session
                .read(|workspace| workspace.folder_connector_view(&approved, &entry))
                .unwrap()
                .status,
            PluginConnectorStatus::SignInAgain,
        );
        let snapshot = session
            .read(|workspace| workspace.chat_snapshot(&chat.id, 10))
            .unwrap();
        let step = snapshot
            .items
            .into_iter()
            .find_map(|item| match item {
                ChatItem::Tool(tool) if tool.name == STEP_RECORD => {
                    Some(serde_json::from_str::<CallStep>(&tool.input).unwrap())
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(step.recovery, Some(ReadRecovery::SignInAgain));
        server.await.unwrap();
    }

    #[test]
    fn plugin_answer_keeps_only_text_and_can_represent_image_only_replies() {
        let image = json!({"type":"image","mimeType":"image/png","data":"fixture-image"});
        let file =
            json!({"type":"resource","resource":{"uri":"file:///example","blob":"fixture-data"}});
        let mixed = project(json!({"content":[
            {"type":"text","text":"Current body"}, image, file
        ]}));
        assert_eq!(mixed.text, "Current body\n\n[Non-text content omitted.]");
        assert_eq!(
            project(json!({"content":[image]})).text,
            "[Non-text content omitted.]"
        );
        let structured = project(json!({"structuredContent":{"count":2},"content":[file]}));
        assert_eq!(
            structured.text,
            "{\n  \"count\": 2\n}\n\n[Non-text content omitted.]"
        );
    }

    #[tokio::test]
    async fn a_hosted_browser_read_retries_once_when_the_service_marks_sign_in() {
        use crate::reads::{ReadAdmission, ReadBroker, ReadCaller};
        use ticketd_core::{
            ChatObservation, NewChat,
            app_channel::AppReply,
            connector_calls::ConnectorAction,
            connector_setup::{BrowserClientAuth, BrowserGrant},
        };

        for refuse_retry in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let folder = root.path().join("fixture");
            fs::create_dir(&folder).unwrap();
            fs::write(
                folder.join("plugin.json"),
                json!({
                    "$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
                    "name": "browser-fixture"
                })
                .to_string(),
            )
            .unwrap();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let resource = format!("https://{address}/mcp");
            fs::write(
                folder.join("mcp.json"),
                json!({
                    "$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
                    "mcpServers": {"Docs": {"type": "streamable-http", "url": resource}}
                })
                .to_string(),
            )
            .unwrap();
            let db = root.path().join("workspace.sqlite3");
            let mut workspace = Workspace::open(&db).unwrap();
            let registry = ExtensionRegistry::new(root.path().join("extensions")).plugins();
            let plugin = registry
                .add(registry.prepare(&folder).unwrap(), &workspace)
                .unwrap();
            let chat = workspace
                .create_chat(
                    None,
                    NewChat {
                        title: None,
                        harness: "codex".into(),
                        execution_folder: root.path().display().to_string(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                )
                .unwrap();
            workspace
                .record_chat_observations(
                    &chat.id,
                    vec![ChatObservation::TurnStarted {
                        turn_id: "browser-fixture".into(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    }],
                )
                .unwrap();
            drop(workspace);
            let session = WorkspaceSession::for_file_with_memory_keys(db).unwrap();
            let entry = &plugin.folder.servers[0];
            let mut adapter =
                FolderRemote::new(registry.clone(), plugin.clone(), entry.clone(), Vec::new())
                    .unwrap();
            adapter.test_transport_endpoint = Some(format!("http://{address}/mcp"));
            let inventory = json!({
                "name": "fixture_read",
                "annotations": {"readOnlyHint": true},
                "inputSchema": {"type": "object"}
            });
            let reviewed = adapter
                .review_inventory(&[serde_json::from_value(inventory.clone()).unwrap()])
                .unwrap();
            session
                .write(|workspace| {
                    let pending = workspace.begin_folder_connector_sign_in(
                        plugin.clone(),
                        entry,
                        BTreeMap::new(),
                    )?;
                    let checked = pending.check_browser(
                        BrowserGrant {
                            resource: resource.clone(),
                            token_endpoint: format!("http://{address}/token"),
                            revocation_endpoint: None,
                            client_id: "browser-fixture-client".into(),
                            client_secret: None,
                            auth_method: BrowserClientAuth::None,
                            access_token: "old-fixture-token".into(),
                            refresh_token: Some("fixture-refresh-token".into()),
                            expires_at: None,
                        },
                        reviewed.clone(),
                    )?;
                    workspace.complete_folder_connector_sign_in(checked, &registry)
                })
                .unwrap();
            adapter.tools = reviewed;
            let id = adapter.id().as_str().to_owned();
            let broker_session = session.clone();
            let broker = Arc::new(ReadBroker::new(
                Arc::new(move || broker_session.workspace()),
                Default::default(),
            ));
            broker.register_remote_connector(Arc::new(adapter), true);

            let server = tokio::spawn(serve_browser_reads(listener, inventory, refuse_retry));
            let command = ConnectorAction::Call {
                connector: id,
                tool: "fixture_read".into(),
                input: Input::new(),
                set: Vec::new(),
                again: false,
            }
            .command()
            .unwrap();
            let reply = broker
                .answers(
                    ReadAdmission {
                        caller: ReadCaller {
                            chat_id: chat.id,
                            participant_id: None,
                            run_id: None,
                            agent_id: None,
                            turn_id: None,
                            advice_lead_chat_id: None,
                        },
                        change_approval: None,
                        unattended_refusal: None,
                        while_current: Arc::new(|effect| {
                            effect();
                            true
                        }),
                    },
                    command,
                )
                .await;
            let AppReply::Success { output } = reply else {
                panic!("expected a connector outcome");
            };
            assert_eq!(
                output["state"],
                if refuse_retry { "not_made" } else { "made" }
            );
            assert_eq!(
                session
                    .read(|workspace| workspace.folder_connector_view(&plugin, entry))
                    .unwrap()
                    .status,
                if refuse_retry {
                    PluginConnectorStatus::SignInAgain
                } else {
                    PluginConnectorStatus::Connected
                },
            );
            tokio::time::timeout(std::time::Duration::from_secs(5), server)
                .await
                .unwrap()
                .unwrap();
        }
    }

    async fn serve_browser_reads(listener: TcpListener, inventory: Value, refuse_retry: bool) {
        let mut reads = 0;
        let mut renewals = 0;
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (headers, body) = fixture_request(&mut stream).await;
            let (status, response) = if headers.starts_with("post /token ") {
                renewals += 1;
                assert_eq!((reads, renewals), (1, 1));
                assert!(
                    String::from_utf8_lossy(&body).contains("refresh_token=fixture-refresh-token")
                );
                (
                    "200 OK",
                    json!({
                        "access_token": "new-fixture-token",
                        "token_type": "Bearer",
                        "expires_in": 600,
                    })
                    .to_string(),
                )
            } else if headers.starts_with("get ") {
                ("405 Method Not Allowed", String::new())
            } else {
                let call: Value = serde_json::from_slice(&body).unwrap();
                let result = match call["method"].as_str().unwrap() {
                    "initialize" => Some(json!({
                        "protocolVersion": "2025-11-25",
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "fixture", "version": "1"},
                    })),
                    "notifications/initialized" => None,
                    "tools/list" => Some(json!({"tools": [inventory]})),
                    "tools/call" => {
                        reads += 1;
                        assert_eq!(call["params"]["name"], "fixture_read");
                        let expected = if reads == 1 {
                            "old-fixture-token"
                        } else {
                            "new-fixture-token"
                        };
                        assert!(
                            headers
                                .lines()
                                .any(|line| line == format!("authorization: bearer {expected}"))
                        );
                        Some(if reads == 1 || refuse_retry {
                            json!({"isError": true, "content": [{"type": "text", "text": "[sign in] Credential refused."}]})
                        } else {
                            json!({"content": [{"type": "text", "text": "The requested item."}]})
                        })
                    }
                    method => panic!("The connector attempted unexpected method {method}"),
                };
                result.map_or(("202 Accepted", String::new()), |result| {
                    (
                        "200 OK",
                        json!({"jsonrpc": "2.0", "id": call["id"], "result": result}).to_string(),
                    )
                })
            };
            stream.write_all(format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{response}",
                response.len()
            ).as_bytes()).await.unwrap();
            if reads == 2 {
                assert_eq!(renewals, 1);
                return;
            }
        }
    }

    async fn fixture_request(stream: &mut tokio::net::TcpStream) -> (String, Vec<u8>) {
        let mut request = Vec::new();
        loop {
            let mut chunk = [0; 4096];
            let read = stream.read(&mut chunk).await.unwrap();
            assert_ne!(read, 0);
            request.extend_from_slice(&chunk[..read]);
            if let Some(offset) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..offset]).to_ascii_lowercase();
                let len = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .and_then(|len| len.parse::<usize>().ok())
                    .unwrap_or(0);
                let body = offset + 4;
                if request.len() >= body + len {
                    return (headers, request[body..body + len].to_vec());
                }
            }
        }
    }

    async fn serve_fixture(listener: TcpListener, sample: bool, bearer: bool) {
        let mut listed = false;
        let mut initialized = false;
        let mut samples = 0;
        while !listed || !initialized || (sample && samples < 2) {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (headers, body) = fixture_request(&mut stream).await;
            assert!(headers.contains("x-product: fixture-product"));
            if bearer {
                assert!(
                    headers
                        .lines()
                        .any(|line| line == "authorization: bearer fixture-bearer-key")
                );
            }
            let (status, response) = if headers.starts_with("get ") {
                ("405 Method Not Allowed", String::new())
            } else {
                let call: Value = serde_json::from_slice(&body).unwrap();
                let result = match call["method"].as_str().unwrap() {
                    "initialize" => Some(json!({
                        "protocolVersion": "2025-11-25",
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "fixture", "version": "1"},
                    })),
                    "notifications/initialized" => {
                        initialized = true;
                        None
                    }
                    "tools/list" => {
                        listed = true;
                        let tools = [
                            ("default", json!({})),
                            ("explicit_deletion", json!({"readOnlyHint": true})),
                            ("folder_read", json!({"readOnlyHint": false})),
                            ("tickets_service_read", json!({"readOnlyHint": true})),
                            ("service_send", json!({"destructiveHint": false})),
                        ].map(|(name, annotations)| json!({
                            "name": name, "annotations": annotations, "inputSchema": {"type": "object"}
                        }));
                        Some(json!({"tools": tools}))
                    }
                    "tools/call" if sample => {
                        assert_eq!(call["params"]["name"], "tickets_service_read");
                        assert_eq!(call["params"]["arguments"], json!({}));
                        samples += 1;
                        Some(if samples == 1 {
                            json!({"content":[{"type":"text","text":"private-fixture-content"}]})
                        } else {
                            json!({
                                "isError": true,
                                "content": [{"type": "text", "text": "[sign in] The key expired."}],
                            })
                        })
                    }
                    method => panic!("The connector attempted unexpected method {method}"),
                };
                result.map_or(("202 Accepted", String::new()), |result| {
                    (
                        "200 OK",
                        json!({"jsonrpc": "2.0", "id": call["id"], "result": result}).to_string(),
                    )
                })
            };
            stream.write_all(format!(
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{response}",
                response.len()
            ).as_bytes()).await.unwrap();
        }
    }
}
