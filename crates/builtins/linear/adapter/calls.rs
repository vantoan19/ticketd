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

use crate::reads::{
    ComparisonSource, Input, ItemName, PreparedChange, PreparedRead, ReadAnswer, ReadError,
    ReadTool, named,
    remote::{
        RemoteConnector,
        mcp::{changed, contradictory_change, unexpected},
    },
};

pub const CONNECTOR: &str = "linear";
pub(in crate::builtins) const UPDATE: &str = "update_issue";
const COMMENT: &str = "create_comment";
const ISSUE: &str = "get_issue";
const LIST_ISSUES: &str = "ListIssues";
const LIST_PROJECTS: &str = "ListProjects";
const LIST_TEAMS: &str = "ListTeams";

struct KnownRead {
    name: &'static str,
    description: &'static str,
    target: &'static str,
}

const READS: &[KnownRead] = &[
    KnownRead {
        name: "search_issues",
        description: "Search issues",
        target: "issues",
    },
    KnownRead {
        name: "list_issues",
        description: "List issues",
        target: "issues",
    },
    KnownRead {
        name: ISSUE,
        description: "Read an issue",
        target: "an issue",
    },
    KnownRead {
        name: "list_comments",
        description: "Read comments",
        target: "issue comments",
    },
    KnownRead {
        name: "list_projects",
        description: "List projects",
        target: "projects",
    },
    KnownRead {
        name: "get_project",
        description: "Read a project",
        target: "a project",
    },
    KnownRead {
        name: "list_teams",
        description: "List teams",
        target: "teams",
    },
    KnownRead {
        name: "get_team",
        description: "Read a team",
        target: "a team",
    },
    KnownRead {
        name: LIST_ISSUES,
        description: "List issues",
        target: "issues",
    },
    KnownRead {
        name: LIST_PROJECTS,
        description: "List projects",
        target: "projects",
    },
    KnownRead {
        name: LIST_TEAMS,
        description: "List teams",
        target: "teams",
    },
];

pub(super) fn is_reviewed_tool(name: &str) -> bool {
    READS.iter().any(|tool| tool.name == name)
}

impl KnownRead {
    fn offered(&self) -> ReadTool {
        let input = match self.name {
            LIST_ISSUES | LIST_PROJECTS => json!({
                "type": "object",
                "properties": {"view": {
                    "type": "object",
                    "properties": {"type": {"type": "string"}},
                    "required": ["type"]
                }},
                "required": ["view"]
            }),
            LIST_TEAMS => json!({
                "type": "object",
                "properties": {"query": {"type": "string"}, "limit": {"type": "integer"}}
            }),
            _ => json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string"}, "issueId": {"type": "string"},
                    "query": {"type": "string"}, "team": {"type": "string"},
                    "project": {"type": "string"}, "state": {"type": "string"},
                    "assignee": {"type": "string"}, "label": {"type": "string"},
                    "cursor": {"type": "string"}
                }
            }),
        };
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

#[cfg(test)]
impl LinearTools {
    pub(in crate::builtins) fn for_test(address: &'static str) -> Self {
        Self { address }
    }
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
        READS.iter().map(KnownRead::offered).collect()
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
        self.required_comparison_read(tool).is_some()
    }

    fn required_comparison_read(&self, tool: &str) -> Option<&str> {
        linear_change_tool(tool)?.comparison_read
    }

    fn supports_comparison_read(&self, change: &str, _read: &str, input: &Value) -> bool {
        linear_change_tool(change).is_some_and(|tool| tool.supports_comparison(input))
    }

    fn prepare_read(&self, tool: &str, input: Input) -> Result<PreparedRead, ReadError> {
        let tool = READS
            .iter()
            .find(|entry| entry.name == tool)
            .ok_or_else(changed)?;
        let mut call = PreparedRead {
            tool: tool.name.into(),
            place: tool.target.into(),
            target: tool.target.into(),
            input,
        };
        if let Some(issue) = issue_reference(&call) {
            call.target = issue;
        } else if tool.name == "search_issues"
            && let Some(query) = call.input.get("query").and_then(Value::as_str)
            && !query.trim().is_empty()
        {
            call.target = named(query);
        }
        Ok(call)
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
                    named(title),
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
                    issue_name(id),
                    id.into(),
                    Some(ComparisonSource {
                        snapshot_fields: Vec::new(),
                        tool: tool.comparison_read.ok_or_else(changed)?.into(),
                        input: tool.comparison_input(id).ok_or_else(changed)?,
                    }),
                    None,
                )
            }
            COMMENT => {
                allowed(&input, &["issueId", "body"])?;
                let issue = issue_id(&input, "issueId")?;
                let body = required(&input, "body")?;
                (
                    issue_name(issue),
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
            action: match tool.name {
                LINEAR_CREATE_ISSUE => "create an issue",
                COMMENT => "comment on an issue",
                _ => "change an issue",
            }
            .into(),
            comparison,
            preview,
            place,
            link: None,
            target,
            input,
        })
    }

    fn compared_item(&self, _: &PreparedChange, current: &ReadAnswer) -> Option<ItemName> {
        let observations: Vec<Value> = serde_json::from_str(&current.text).ok()?;
        let issue = observations.first()?;
        Some(ItemName {
            // A request can name the issue by its UUID.
            target: issue
                .get("identifier")
                .and_then(Value::as_str)
                .filter(|id| reference(id))
                .map(str::to_owned),
            ..ItemName::keyed(issue.get("title")?.as_str()?)?
        })
    }

    fn compare(
        &self,
        change: &PreparedChange,
        current: ReadAnswer,
    ) -> Result<Vec<ConnectorChangePassage>, ReadError> {
        let observations: Vec<Value> =
            serde_json::from_str(&current.text).map_err(|_| unexpected())?;
        let (first, others) = observations.split_first().ok_or_else(unexpected)?;
        let passages = comparison_passages(change, first)?;
        for other in others {
            if first
                .get("id")
                .zip(other.get("id"))
                .is_some_and(|(left, right)| {
                    let uuid =
                        |value: &Value| value.as_str().and_then(|id| Uuid::parse_str(id).ok());
                    uuid(left).is_none() || uuid(left) != uuid(right)
                })
                || comparison_passages(change, other)? != passages
            {
                return Err(unexpected());
            }
        }
        Ok(passages)
    }

    fn project_comparison(
        &self,
        call: &PreparedRead,
        result: Value,
    ) -> Result<ReadAnswer, ReadError> {
        // An ordinary read chooses a representation to display. Approval needs
        // evidence from every representation about the fields being changed.
        let text = text_content(&result);
        let mut observations = Vec::<Value>::with_capacity(2);
        if !text.is_empty() {
            observations.push(serde_json::from_str(&text).map_err(|_| unexpected())?);
        }
        if let Some(structured) = result.get("structuredContent") {
            observations.push(structured.clone());
        }
        Ok(ReadAnswer {
            text: serde_json::to_string(&observations).map_err(|_| unexpected())?,
            link: None,
            target: issue_reference(call),
        })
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
            && !matches_returned_ids(team, [body.get("teamId"), body.pointer("/team/id")])
        {
            return Err(unexpected());
        }
        if let Some(issue) = call.input.get("issueId").and_then(Value::as_str)
            && (!matches_returned_ids(issue, [body.get("issueId"), body.pointer("/issue/id")])
                || (Uuid::parse_str(issue).is_err()
                    && body
                        .pointer("/issue/identifier")
                        .is_some_and(|value| value.as_str() != Some(issue))))
        {
            return Err(unexpected());
        }
        for field in ["title", "description", "body"] {
            if let (Some(expected), Some(actual)) = (call.input.get(field), body.get(field))
                && expected != actual
            {
                return Err(unexpected());
            }
        }
        if let Some(state) = call.input.get("state").and_then(Value::as_str)
            && (!matches_returned_ids(state, [body.get("stateId"), body.pointer("/state/id")])
                || (Uuid::parse_str(state).is_err()
                    && [body.get("status"), body.pointer("/state/name")]
                        .into_iter()
                        .flatten()
                        .any(|value| value.as_str() != Some(state))))
        {
            return Err(unexpected());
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

fn comparison_passages(
    change: &PreparedChange,
    issue: &Value,
) -> Result<Vec<ConnectorChangePassage>, ReadError> {
    let id = issue_id(&change.input, "id")?;
    if !matches_issue(issue, id) {
        return Err(unexpected());
    }
    ["title", "description", "state"]
        .into_iter()
        .filter_map(|field| {
            let after = change.input.get(field)?.as_str()?;
            let before = match field {
                "description" if issue.get(field) == Some(&Value::Null) => Some(""),
                "state" => {
                    let status = issue.get("status").and_then(Value::as_str);
                    let state = issue.pointer("/state/name").and_then(Value::as_str);
                    if status
                        .zip(state)
                        .is_some_and(|(status, state)| status != state)
                    {
                        return Some(Err(unexpected()));
                    }
                    status.or(state)
                }
                _ => issue.get(field).and_then(Value::as_str),
            };
            Some(
                before
                    .map(|before| ConnectorChangePassage {
                        label: Some(
                            match field {
                                "title" => "Title",
                                "description" => "Description",
                                _ => "Status",
                            }
                            .into(),
                        ),
                        before: before.into(),
                        after: after.into(),
                    })
                    .ok_or_else(unexpected),
            )
        })
        .collect()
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

fn matches_returned_ids(target: &str, returned: [Option<&Value>; 2]) -> bool {
    let expected_id = Uuid::parse_str(target).ok();
    let mut seen_id = expected_id;
    returned.into_iter().flatten().all(|value| {
        let Some(actual) = value.as_str() else {
            return false;
        };
        if let Ok(actual_id) = Uuid::parse_str(actual) {
            // An alias can coexist with a UUID, but explicit UUIDs in the
            // same reply must identify the same item.
            if seen_id.is_some_and(|id| id != actual_id) {
                return false;
            }
            seen_id = Some(actual_id);
            true
        } else {
            expected_id.is_none() && actual == target
        }
    })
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

fn issue_name(id: &str) -> String {
    if reference(id) { id } else { "an issue" }.into()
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
