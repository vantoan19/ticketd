//! Live reads on the address-bound, reviewed Linear connection.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use rmcp::{
    RoleClient,
    model::{CallToolRequestParams, CallToolResponse, Tool},
    service::RunningService,
};
use serde_json::{Value, json};
use ticketd_core::connector_setup::{
    ConnectorCredential, ConnectorCredentialError, LinearCredentials,
};

use super::remote::{
    mcp::{
        Fault, InventoryClient, changed, connection_changed, credential_error, load_credential,
        safe_value, service_fault, unavailable, unexpected, withheld,
    },
    open_line,
};
use super::{
    Input, OpenWorkspace, PreparedRead, ReadAnswer, ReadError, ReadPermit, ReadServer, ReadTool,
};
use crate::{Linear, Server, ToolKind};

pub const CONNECTOR: &str = "linear";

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
            tool: self.name,
            description: self.description,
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
        let (line, tools) = open_line(
            &self.address,
            credentials.clone(),
            secret,
            previous,
            permit,
            None,
        )
        .await?;
        let visible = reviewed(&credentials, tools);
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
            tool: tool.name,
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
    if line.service().0.load(std::sync::atomic::Ordering::Acquire) {
        return Err(changed().into());
    }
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
    let field = match call.tool {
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

enum Outcome {
    Tools(Vec<ReadTool>),
    Answer(ReadAnswer),
}

#[cfg(test)]
mod tests;
