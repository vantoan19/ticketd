//! Reviewed Linear requests and projections. The broker owns all service calls.

use serde_json::{Value, json};
use ticketd_core::{
    connector_calls::{ConnectorApprovalPreview, ConnectorChangePassage},
    connector_setup::{
        ConnectorId, LINEAR_CHANGES, LINEAR_CREATE_ISSUE, LINEAR_MCP_ADDRESS, PluginConnectorId,
        ToolKind, ToolShape, linear_change_tool,
    },
};
use url::Url;
use uuid::Uuid;

use super::{
    ComparisonSource, Input, PreparedChange, PreparedRead, ReadAnswer, ReadError, ReadTool,
    remote::{
        RemoteConnector,
        mcp::{changed, contradictory_change, unexpected},
    },
};

pub const CONNECTOR: &str = "linear";
const UPDATE: &str = "update_issue";
const COMMENT: &str = "create_comment";
const ISSUE: &str = "get_issue";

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
        description: "List Linear issues",
        target: "issues",
    },
    KnownRead {
        name: ISSUE,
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

pub struct LinearTools {
    address: &'static str,
}

impl Default for LinearTools {
    fn default() -> Self {
        Self {
            address: LINEAR_MCP_ADDRESS,
        }
    }
}

impl RemoteConnector for LinearTools {
    fn id(&self) -> ConnectorId {
        PluginConnectorId::Linear.into()
    }

    fn address(&self) -> &str {
        self.address
    }

    fn service(&self) -> &'static str {
        "Linear"
    }

    fn read_tools(&self) -> Vec<ReadTool> {
        READS
            .iter()
            .map(|tool| {
                tool.offered(json!({
                    "type": "object",
                    "properties": {
                        "id": {"type": "string"}, "issueId": {"type": "string"},
                        "query": {"type": "string"}, "team": {"type": "string"},
                        "project": {"type": "string"}, "state": {"type": "string"},
                        "assignee": {"type": "string"}, "label": {"type": "string"},
                        "cursor": {"type": "string"}
                    }
                }))
            })
            .collect()
    }

    fn change_tools(&self) -> Vec<ReadTool> {
        LINEAR_CHANGES
            .iter()
            .map(|tool| {
                let (fields, required): (&[&str], &[&str]) = match tool.name {
                    LINEAR_CREATE_ISSUE => (&["team", "title", "description"], &["team", "title"]),
                    UPDATE => (&["id", "title", "description", "state"], &["id"]),
                    COMMENT => (&["issueId", "body"], &["issueId", "body"]),
                    _ => (&[], &[]),
                };
                let properties: Input = fields
                    .iter()
                    .map(|field| ((*field).into(), json!({"type": "string"})))
                    .collect();
                ReadTool {
                    connector: CONNECTOR.into(),
                    tool: tool.name.into(),
                    description: tool.description.into(),
                    input: json!({"type":"object", "properties": properties,
                    "required": required, "additionalProperties": false}),
                }
            })
            .collect()
    }

    fn kind(&self, tool: &str) -> ToolKind {
        linear_change_tool(tool).map_or(ToolKind::Read, |tool| tool.kind)
    }

    fn wire_tool<'a>(&self, tool: &'a str) -> &'a str {
        linear_change_tool(tool).map_or(tool, |tool| tool.wire)
    }

    fn supports(&self, tool: &str, input: &Value) -> bool {
        linear_change_tool(tool).is_none_or(|tool| tool.supports(input))
    }

    fn discovered_tool(&self, mut tool: ReadTool, schema: &ToolShape) -> ReadTool {
        if schema.kind == ToolKind::Read {
            tool.input = schema.input.clone();
        }
        tool
    }

    fn shape_for_review(&self, shape: &ToolShape) -> Value {
        if shape.kind == ToolKind::Read {
            // Keep existing choices on upgrading to the remote broker.
            shape.input.clone()
        } else {
            json!({"input": shape.input, "output": shape.output})
        }
    }

    fn can_read_back(&self, tool: &str) -> bool {
        tool == UPDATE
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        let tool = READS
            .iter()
            .find(|entry| entry.name == tool)
            .ok_or_else(changed)?;
        Ok(PreparedRead {
            tool: tool.name.into(),
            target: tool.target.into(),
            input,
        })
    }

    fn prepare_change(&self, tool: &str, input: Input) -> Result<PreparedChange, ReadError> {
        let tool = linear_change_tool(tool).ok_or_else(changed)?;
        let mut input = input;
        for field in ["id", "issueId"] {
            if let Some(value) = input.get_mut(field)
                && let Some(uuid) = value.as_str().and_then(|id| Uuid::parse_str(id).ok())
            {
                *value = Value::String(uuid.to_string());
            }
        }
        let (target, place, comparison, preview) = match tool.name {
            LINEAR_CREATE_ISSUE => {
                allowed(&input, &["team", "title", "description"])?;
                let team = required(&input, "team")?;
                let title = required(&input, "title")?;
                let description = input
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                (
                    team.into(),
                    team.into(),
                    None,
                    Some(ConnectorApprovalPreview::Page {
                        title: title.into(),
                        markdown: description.into(),
                    }),
                )
            }
            UPDATE => {
                allowed(&input, &["id", "title", "description", "state"])?;
                let id = issue_id(&input, "id")?;
                if input.len() <= 1 {
                    return Err(ReadError::invalid(
                        "Give a new title, description, or state.",
                    ));
                }
                if input.contains_key("title") {
                    required(&input, "title")?;
                }
                if input.contains_key("state") {
                    required(&input, "state")?;
                }
                (
                    id.into(),
                    id.into(),
                    Some(ComparisonSource {
                        tool: ISSUE.into(),
                        input: Input::from_iter([("id".into(), Value::String(id.into()))]),
                    }),
                    None,
                )
            }
            COMMENT => {
                allowed(&input, &["issueId", "body"])?;
                let issue = issue_id(&input, "issueId")?;
                let body = required(&input, "body")?;
                (
                    issue.into(),
                    issue.into(),
                    None,
                    Some(ConnectorApprovalPreview::Comment {
                        markdown: body.into(),
                    }),
                )
            }
            _ => return Err(changed()),
        };
        Ok(PreparedChange {
            action: tool.description.into(),
            comparison,
            preview,
            place,
            target,
            input,
        })
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        let issue: Value = serde_json::from_str(&current.text).map_err(|_| unexpected())?;
        let id = issue_id(&change.input, "id")?;
        if !matches_issue(&issue, id) {
            return Err(unexpected());
        }
        ["title", "description", "state"]
            .into_iter()
            .filter_map(|field| {
                let after = change.input.get(field)?.as_str()?;
                let before = match field {
                    "description" if issue.get(field) == Some(&Value::Null) => Some(""),
                    "state" => issue
                        .get("status")
                        .and_then(Value::as_str)
                        .or_else(|| issue.pointer("/state/name").and_then(Value::as_str)),
                    _ => issue.get(field).and_then(Value::as_str),
                };
                Some(
                    before
                        .map(|before| ConnectorChangePassage {
                            before: before.into(),
                            after: after.into(),
                        })
                        .ok_or_else(unexpected),
                )
            })
            .collect()
    }

    fn project_read(&self, call: &PreparedRead, result: Value) -> Result<ReadAnswer, ReadError> {
        let text = text_content(&result);
        let text = if text.is_empty() {
            result
                .get("structuredContent")
                .map(Value::to_string)
                .ok_or_else(unexpected)?
        } else {
            text
        };
        Ok(ReadAnswer {
            text,
            link: None,
            target: issue_reference(call),
        })
    }

    fn project_change(
        &self,
        call: &PreparedChange,
        _: &[ConnectorChangePassage],
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        if contradictory_change(&result) {
            return Err(unexpected());
        }
        let structured = result.get("structuredContent");
        let text = text_content(&result);
        let body: Value = if text.is_empty() {
            structured.cloned().ok_or_else(unexpected)?
        } else {
            let json = serde_json::from_str(&text).map_err(|_| unexpected())?;
            if structured.is_some_and(|structured| structured != &json) {
                return Err(unexpected());
            }
            json
        };
        if contradictory_change(&body) {
            return Err(unexpected());
        }
        let id = body
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| Uuid::parse_str(id).is_ok())
            .ok_or_else(unexpected)?;
        let comment = call.input.contains_key("issueId");
        if !comment
            && call
                .input
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| !matches_issue(&body, id))
        {
            return Err(unexpected());
        }
        if let Some(team) = call.input.get("team").and_then(Value::as_str)
            && let Ok(expected) = Uuid::parse_str(team)
            && [body.get("teamId"), body.pointer("/team/id")]
                .into_iter()
                .flatten()
                .any(|value| {
                    value.as_str().and_then(|id| Uuid::parse_str(id).ok()) != Some(expected)
                })
        {
            return Err(unexpected());
        }
        if let Some(issue) = call.input.get("issueId").and_then(Value::as_str) {
            let expected_id = Uuid::parse_str(issue).ok();
            let mut seen_id = expected_id;
            for returned in [body.get("issueId"), body.pointer("/issue/id")]
                .into_iter()
                .flatten()
            {
                let actual = returned.as_str().ok_or_else(unexpected)?;
                if let Ok(actual_id) = Uuid::parse_str(actual) {
                    // An alias can coexist with a UUID, but the explicit
                    // UUIDs in one reply must identify the same issue.
                    if seen_id.is_some_and(|id| id != actual_id) {
                        return Err(unexpected());
                    }
                    seen_id = Some(actual_id);
                } else if expected_id.is_some() || actual != issue {
                    return Err(unexpected());
                }
            }
            if expected_id.is_none()
                && body
                    .pointer("/issue/identifier")
                    .is_some_and(|value| value.as_str() != Some(issue))
            {
                return Err(unexpected());
            }
        }
        for field in ["title", "description", "body"] {
            if let (Some(expected), Some(actual)) = (call.input.get(field), body.get(field))
                && expected != actual
            {
                return Err(unexpected());
            }
        }
        if let Some(expected) = call.input.get("state").and_then(Value::as_str) {
            let actual = if Uuid::parse_str(expected).is_ok() {
                body.get("stateId").or_else(|| body.pointer("/state/id"))
            } else {
                body.get("status").or_else(|| body.pointer("/state/name"))
            };
            if actual.is_some_and(|value| value.as_str() != Some(expected)) {
                return Err(unexpected());
            }
        }
        let identifier = body
            .get("identifier")
            .and_then(Value::as_str)
            .filter(|id| reference(id));
        if !comment && identifier.is_none() {
            return Err(unexpected());
        }
        let link = body
            .get("url")
            .and_then(Value::as_str)
            .and_then(linear_link);
        Ok(ReadAnswer {
            text: json!({"id": id, "identifier": identifier, "url": link}).to_string(),
            link,
            target: identifier.map(str::to_owned),
        })
    }
}

fn text_content(result: &Value) -> String {
    result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn allowed(input: &Input, fields: &[&str]) -> Result<(), ReadError> {
    if input
        .iter()
        .any(|(name, value)| !fields.contains(&name.as_str()) || !value.is_string())
    {
        return Err(ReadError::invalid(
            "Use only the fields shown for this Linear tool.",
        ));
    }
    Ok(())
}

fn required<'a>(input: &'a Input, field: &str) -> Result<&'a str, ReadError> {
    input
        .get(field)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| ReadError::invalid("Fill in the required fields for this Linear tool."))
}

fn issue_id<'a>(input: &'a Input, field: &str) -> Result<&'a str, ReadError> {
    let id = required(input, field)?;
    if Uuid::parse_str(id).is_err() && !reference(id) {
        return Err(ReadError::invalid(
            "Give a Linear issue identifier or UUID.",
        ));
    }
    Ok(id)
}

fn matches_issue(body: &Value, target: &str) -> bool {
    match Uuid::parse_str(target) {
        Ok(target) => {
            body.get("id")
                .and_then(Value::as_str)
                .and_then(|id| Uuid::parse_str(id).ok())
                == Some(target)
        }
        Err(_) => body.get("identifier").and_then(Value::as_str) == Some(target),
    }
}

fn linear_link(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("linear.app")
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.path().contains("/issue/"))
    .then(|| url.to_string())
}

// Only a credential-checked issue reference becomes a persisted Step label.
fn issue_reference(call: &PreparedRead) -> Option<String> {
    let field = match call.tool.as_ref() {
        ISSUE => "id",
        "list_comments" => "issueId",
        _ => return None,
    };
    let id = call.input.get(field)?.as_str()?;
    reference(id).then(|| {
        if call.tool == "list_comments" {
            format!("comments on {id}")
        } else {
            id.into()
        }
    })
}

fn reference(id: &str) -> bool {
    id.split_once('-').is_some_and(|(prefix, number)| {
        (1..=16).contains(&prefix.len())
            && (1..=12).contains(&number.len())
            && prefix.bytes().all(|byte| byte.is_ascii_uppercase())
            && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests;
