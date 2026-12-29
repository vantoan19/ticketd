use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use rmcp::model::Tool;
use serde_json::Value;
use ticketd_core::{
    Error,
    connector_calls::ConnectorChangePassage,
    connector_setup::{
        CheckedFolderSignIn, ConnectorCredential, ConnectorFailure, ConnectorId, FolderTool,
        PendingFolderSignIn, ToolKind, ToolShape,
    },
    plugins::{ApprovedPlugin, PluginRegistry, ServerEntry},
};

use crate::{
    SignInError,
    reads::{
        ComparisonSource, Input, PreparedChange, PreparedRead, ReadAnswer, ReadError, ReadTool,
        remote::RemoteConnector,
    },
};

pub struct FolderRemote {
    registry: PluginRegistry,
    plugin: ApprovedPlugin,
    id: ConnectorId,
    entry: ServerEntry,
    tools: Vec<FolderTool>,
    endpoint: String,
    alias: String,
}

impl FolderRemote {
    pub fn new(
        registry: PluginRegistry,
        plugin: ApprovedPlugin,
        entry: ServerEntry,
        tools: Vec<FolderTool>,
    ) -> Option<Self> {
        let endpoint = entry.remote()?.endpoint().to_string();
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
            alias,
        })
    }

    /// Open only a metadata session. No tool is run when connecting.
    pub async fn check_sign_in(
        &self,
        pending: PendingFolderSignIn,
    ) -> Result<CheckedFolderSignIn, Error> {
        match self.registry.with_current(&self.plugin, || ()) {
            Ok(Some(())) => {}
            _ => return Err(ConnectorFailure::Changed.into()),
        }
        let headers = self
            .request_headers(|key| pending.values().get(key).map(String::as_str))
            .map_err(|_| ConnectorFailure::Service(SignInError::InvalidKey))?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(5))
            .default_headers(headers)
            .build()
            .map_err(|_| ConnectorFailure::Service(SignInError::Unavailable))?;
        let inventory = crate::setup_mcp::inspect_folder(&client, self.address())
            .await
            .map_err(ConnectorFailure::Service)?;
        let mut tools = Vec::with_capacity(inventory.len());
        for tool in inventory {
            let projection = serde_json::to_value(&tool)?;
            if !self.safe_projection(&projection) {
                return Err(ConnectorFailure::Service(SignInError::UnexpectedReply).into());
            }
            let kind = classify(&self.entry, &tool);
            tools.push(FolderTool {
                description: tool
                    .description
                    .map_or_else(String::new, |text| text.into_owned()),
                shape: ToolShape {
                    name: tool.name.into_owned(),
                    kind,
                    input: Value::Object((*tool.input_schema).clone()),
                    output: tool
                        .output_schema
                        .map(|schema| Value::Object((*schema).clone())),
                },
            });
        }
        pending.check(tools)
    }

    fn request_headers<'a>(
        &self,
        field_value: impl Fn(&str) -> Option<&'a str>,
    ) -> Result<HeaderMap, ReadError> {
        let Some(remote) = self.entry.remote() else {
            return Err(invalid_header());
        };
        let mut headers = remote.headers().clone();
        for field in &self.entry.sign_in_fields {
            let Some((name, template)) = field.header().and_then(|header| header.split_once(':'))
            else {
                continue;
            };
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid_header())?;
            let value = field_value(&field.key).ok_or_else(invalid_header)?;
            let mut value = HeaderValue::from_str(&template.trim_start().replace("{value}", value))
                .map_err(|_| invalid_header())?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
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

    fn comparison(&self, name: &str, input: &Input) -> Option<ComparisonSource> {
        let source = self.entry.tools.get(name)?.now.as_ref()?;
        let read = self
            .tools
            .iter()
            .find(|tool| tool.shape.name == *source && tool.shape.kind == ToolKind::Read)?;
        let properties = read.shape.input["properties"].as_object()?;
        let args: Input = input
            .iter()
            .filter(|(key, _)| properties.contains_key(*key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let validator = jsonschema::validator_for(&read.shape.input).ok()?;
        validator
            .is_valid(&Value::Object(args.clone()))
            .then(|| ComparisonSource {
                tool: source.clone().into(),
                input: args,
            })
    }
}

impl RemoteConnector for FolderRemote {
    fn id(&self) -> ConnectorId {
        self.id.clone()
    }

    fn address(&self) -> &str {
        &self.endpoint
    }

    fn binding_address(&self) -> &str {
        &self.plugin.revision
    }

    fn alias(&self) -> Option<&str> {
        Some(&self.alias)
    }

    fn service(&self) -> &str {
        if self.plugin.folder.servers.len() == 1 {
            &self.plugin.folder.display_name
        } else {
            &self.entry.name
        }
    }

    fn uses_bearer(&self) -> bool {
        false
    }

    fn headers(&self, secret: &ConnectorCredential) -> Result<HeaderMap, ReadError> {
        self.request_headers(|key| secret.folder_value(key))
    }

    fn while_approved(&self, effect: &mut dyn FnMut()) -> bool {
        self.registry
            .with_current(&self.plugin, effect)
            .ok()
            .flatten()
            .is_some()
    }

    fn classify_live(&self, tool: &Tool) -> Option<ToolKind> {
        Some(classify(&self.entry, tool))
    }

    fn safe_projection(&self, value: &Value) -> bool {
        let Some(remote) = self.entry.remote() else {
            return false;
        };
        let text = value.to_string();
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
            .any(|secret| text.contains(secret))
            && !query_secrets
                .into_iter()
                .any(|secret| text.contains(secret.as_ref()))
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
            .is_some_and(|source| self.kind(source) == ToolKind::Read)
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        Ok(PreparedRead {
            tool: tool.to_owned().into(),
            target: self.service().to_owned(),
            input,
        })
    }

    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError> {
        let comparison = self.comparison(tool, &input);
        let action = tool.replace('_', " ");
        let target = self.service().to_owned();
        let place = self
            .entry
            .hosts
            .first()
            .cloned()
            .unwrap_or_else(|| target.clone());
        Ok(PreparedChange {
            action,
            place,
            target,
            input,
            comparison,
            preview: None,
        })
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        Ok(vec![ConnectorChangePassage {
            before: current.text,
            after: Value::Object(change.input.clone()).to_string(),
        }])
    }

    fn project_read(&self, _: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
        Ok(project(result))
    }

    fn project_change(&self, _: &PreparedChange, result: Value) -> Result<ReadAnswer, ReadError> {
        Ok(project(result))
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

fn project(mut result: Value) -> ReadAnswer {
    let value = result
        .as_object_mut()
        .and_then(|result| {
            result
                .remove("structuredContent")
                .or_else(|| result.remove("content"))
        })
        .unwrap_or(Value::Null);
    let text = serde_json::to_string_pretty(&value).unwrap_or_default();
    ReadAnswer {
        text,
        link: None,
        target: None,
    }
}
