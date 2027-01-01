//! Reviewed Linear requests and projections. The broker owns all service calls.

use serde_json::{Value, json};
use ticketd_core::{
    connector_calls::{ConnectorApprovalPreview, ConnectorChangePassage},
    connector_setup::{
        ConnectorId, LINEAR_CHANGES, LINEAR_ISSUE_READS, LINEAR_MCP_ADDRESS, LINEAR_READ_COMMENTS,
        LINEAR_READ_ISSUE, LINEAR_RETRIEVE, LinearAction, PluginConnectorId, ToolKind, ToolShape,
        linear_change_tool, linear_issue_read,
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
const ISSUE: &str = "get_issue";
const LIST_COMMENTS: &str = "list_comments";
const LIST_ISSUES: &str = "ListIssues";
const LIST_PROJECTS: &str = "ListProjects";
const LIST_TEAMS: &str = "ListTeams";

const ISSUE_INPUT: &str = "The issue's key, such as APP-12, or its UUID.";
const ISSUE_UUID: &str = "The issue's UUID. Read the issue to get it.";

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
        name: LIST_COMMENTS,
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
        name: LINEAR_READ_ISSUE,
        description: "Read an issue",
        target: "an issue",
    },
    KnownRead {
        name: LINEAR_READ_COMMENTS,
        description: "Read comments",
        target: "issue comments",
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

/// Whether Linear lists a tool that ticketd uses only to read.
pub(super) fn is_reviewed_tool(name: &str) -> bool {
    name == LINEAR_RETRIEVE
        || (linear_issue_read(name).is_none() && READS.iter().any(|tool| tool.name == name))
}

/// Whether ticketd can offer at least one narrow read through this tool.
pub(super) fn offers_issue_reads(input: &Value) -> bool {
    LINEAR_ISSUE_READS.iter().any(|read| read.supports(input))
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
            LINEAR_READ_ISSUE => json!({
                "type": "object",
                "properties": {"id": {"type": "string", "description": ISSUE_INPUT}},
                "required": ["id"],
                "additionalProperties": false
            }),
            LINEAR_READ_COMMENTS => json!({
                "type": "object",
                "properties": {
                    "issueId": {"type": "string", "description": ISSUE_INPUT},
                    "offset": {
                        "type": "integer", "minimum": 0,
                        "description": "How many comments to skip. One read returns up to 50."
                    }
                },
                "required": ["issueId"],
                "additionalProperties": false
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

const SAMPLE_ISSUE: &str = "c3667537-ef48-490f-9e0a-2765ccd6f796";

/// What an agent gives ticketd for a change, as every input it may fill in
/// and then as the least it may give.
fn sample_inputs(action: LinearAction) -> Vec<Input> {
    let inputs = match action {
        LinearAction::CreateIssue => vec![
            json!({"team": "TEAM", "title": "Title", "description": "Text"}),
            json!({"team": SAMPLE_ISSUE, "title": "Title"}),
        ],
        LinearAction::UpdateIssue => vec![
            json!({"id": SAMPLE_ISSUE, "title": "Title", "description": "Text", "state": "Done"}),
            json!({"id": SAMPLE_ISSUE, "title": "Title"}),
            json!({"id": SAMPLE_ISSUE, "description": "Text"}),
        ],
        LinearAction::Comment => vec![json!({"issueId": SAMPLE_ISSUE, "body": "Text"})],
    };
    inputs
        .into_iter()
        .filter_map(|input| input.as_object().cloned())
        .collect()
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
                let (fields, required): (&[&str], &[&str]) = match tool.action {
                    LinearAction::CreateIssue => {
                        (&["team", "title", "description"], &["team", "title"])
                    }
                    LinearAction::UpdateIssue => {
                        (&["id", "title", "description", "state"], &["id"])
                    }
                    LinearAction::Comment => (&["issueId", "body"], &["issueId", "body"]),
                };
                let properties: Input = fields
                    .iter()
                    .map(|field| {
                        let guidance = match *field {
                            "id" | "issueId" => ISSUE_UUID,
                            "team" => "The team's key, such as APP, or its UUID.",
                            "state" => "The name of the status, such as In Progress.",
                            _ => "",
                        };
                        let mut property = json!({"type": "string"});
                        if tool.nested() && !guidance.is_empty() {
                            property["description"] = guidance.into();
                        }
                        ((*field).into(), property)
                    })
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
        if linear_issue_read(tool).is_some() {
            return LINEAR_RETRIEVE;
        }
        linear_change_tool(tool).map_or(tool, |tool| tool.wire)
    }

    fn supports(&self, tool: &str, input: &Value) -> bool {
        if let Some(read) = linear_issue_read(tool) {
            return read.supports(input);
        }
        linear_change_tool(tool).is_none_or(|tool| tool.supports(input))
    }

    fn sent_requests(&self, wire_tool: &str, _: &Value) -> Option<Vec<Input>> {
        // Every other read hands the service's own schema to the agent.
        if wire_tool == LINEAR_RETRIEVE {
            return Some(
                LINEAR_ISSUE_READS
                    .iter()
                    .filter_map(|read| {
                        read.request(&Input::from_iter([(
                            read.issue.into(),
                            json!(SAMPLE_ISSUE),
                        )]))
                    })
                    .collect(),
            );
        }
        let mut requests = Vec::new();
        for tool in LINEAR_CHANGES.iter().filter(|tool| tool.wire == wire_tool) {
            for fields in sample_inputs(tool.action) {
                requests.push(self.prepare_change(tool.name, fields).ok()?.input);
            }
        }
        (!requests.is_empty()).then_some(requests)
    }

    fn discovered_tool(&self, mut tool: ReadTool, schema: &ToolShape) -> ReadTool {
        // The current service's own schema describes reads ticketd never sends.
        if schema.kind == ToolKind::Read && linear_issue_read(&tool.tool).is_none() {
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
        if let Some(read) = linear_issue_read(tool.name) {
            issue_id(&input, read.issue)?;
            let known = |(name, value): (&String, &Value)| {
                name == read.issue
                    || (tool.name == LINEAR_READ_COMMENTS && name == "offset" && value.is_u64())
            };
            if !input.iter().all(known) {
                return Err(ReadError::invalid(
                    "Use only the fields shown for this Linear tool.",
                ));
            }
        }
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

    fn read_arguments(&self, tool: &str, _: &Value, input: Input) -> Result<Input, ReadError> {
        match linear_issue_read(tool) {
            Some(read) => read.request(&input).ok_or_else(changed),
            None => Ok(input),
        }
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
        let compare = |issue: &str, names_only| {
            Ok::<_, ReadError>(ComparisonSource {
                snapshot_fields: Vec::new(),
                names_only,
                tool: tool.comparison_read.ok_or_else(changed)?.into(),
                input: tool.comparison_input(issue).ok_or_else(changed)?,
            })
        };
        let (target, place, comparison, preview) = match tool.action {
            LinearAction::CreateIssue => {
                allowed(&input, &["team", "title", "description"])?;
                let team = required(&input, "team")?;
                let title = required(&input, "title")?;
                let description = input
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                (
                    named(title),
                    team.to_owned(),
                    None,
                    Some(ConnectorApprovalPreview::Page {
                        title: title.into(),
                        markdown: description.into(),
                    }),
                )
            }
            LinearAction::UpdateIssue => {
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
                    id.to_owned(),
                    Some(compare(id, false)?),
                    None,
                )
            }
            LinearAction::Comment => {
                allowed(&input, &["issueId", "body"])?;
                let issue = issue_id(&input, "issueId")?;
                let body = required(&input, "body")?;
                let comparison = tool.nested().then(|| compare(issue, true)).transpose()?;
                (
                    issue_name(issue),
                    issue.to_owned(),
                    comparison,
                    Some(ConnectorApprovalPreview::Comment {
                        markdown: body.into(),
                    }),
                )
            }
        };
        Ok(PreparedChange {
            action: match tool.action {
                LinearAction::CreateIssue => "create an issue",
                LinearAction::UpdateIssue => "change an issue",
                LinearAction::Comment => "comment on an issue",
            }
            .into(),
            comparison,
            preview,
            place,
            link: None,
            target,
            input: if tool.nested() {
                nested(tool.action, input)?
            } else {
                input
            },
        })
    }

    fn compared_item(&self, _: &PreparedChange, current: &ReadAnswer) -> Option<ItemName> {
        let observations: Vec<Value> = serde_json::from_str(&current.text).ok()?;
        let issue = observations.first()?;
        // A request can name the issue by its UUID.
        let key = issue
            .get("identifier")
            .and_then(Value::as_str)
            .filter(|id| reference(id))
            .map(str::to_owned);
        Some(ItemName {
            target: key.clone(),
            key,
            link: issue
                .get("url")
                .and_then(Value::as_str)
                .and_then(linear_link),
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
        if change
            .comparison
            .as_ref()
            .is_some_and(|source| source.names_only)
        {
            // A person approves the comment by this key and title.
            let named = self
                .compared_item(change, &current)
                .is_some_and(|item| item.key.is_some());
            let id = destination(&change.input).ok_or_else(unexpected)?;
            return if named && matches_issue(first, id) {
                Ok(Vec::new())
            } else {
                Err(unexpected())
            };
        }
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
        if linear_issue_read(&call.tool).is_some() {
            let issue = retrieved_issue(call, &result)?;
            return Ok(ReadAnswer {
                text: json!([issue]).to_string(),
                link: None,
                target: issue_reference(call),
            });
        }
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
        if linear_issue_read(&call.tool).is_some() {
            let issue = retrieved_issue(call, &result)?;
            let text_of = |field| issue.get(field).and_then(Value::as_str);
            return Ok(ReadAnswer {
                link: text_of("url").and_then(linear_link),
                // Linear also finds an issue by a key it had before it moved.
                target: text_of("identifier")
                    .filter(|key| reference(key))
                    .map(|key| read_target(call, key)),
                text: issue.to_string(),
            });
        }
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
        if is_nested(&call.input) {
            return project_nested_change(&call.input, structured.ok_or_else(unexpected)?);
        }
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
    let id = destination(&change.input).ok_or_else(unexpected)?;
    if !matches_issue(issue, id) {
        return Err(unexpected());
    }
    ["title", "description", "state"]
        .into_iter()
        .filter_map(|field| {
            let after = change.input.get(field)?;
            // Linear's current service takes a status as an object.
            let after = after.get("name").unwrap_or(after).as_str()?;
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
        ISSUE | LINEAR_READ_ISSUE => "id",
        LIST_COMMENTS | LINEAR_READ_COMMENTS => "issueId",
        _ => return None,
    };
    let id = call.input.get(field)?.as_str()?;
    reference(id).then(|| read_target(call, id))
}

fn read_target(call: &PreparedRead, key: &str) -> String {
    if matches!(call.tool.as_ref(), LIST_COMMENTS | LINEAR_READ_COMMENTS) {
        format!("comments on {key}")
    } else {
        key.into()
    }
}

/// Build a request for Linear's current service from ticketd's flat inputs. Its
/// changes accept only a UUID for an issue.
fn nested(action: LinearAction, mut input: Input) -> Result<Input, ReadError> {
    let mut take = |field: &str| input.remove(field).unwrap_or_default();
    let (field, destination) = match action {
        LinearAction::CreateIssue => {
            let team = take("team");
            let key = if is_uuid(&team) { "id" } else { "key" };
            ("team", json!({key: team}))
        }
        LinearAction::UpdateIssue => ("issue", json!({"id": take("id")})),
        LinearAction::Comment => ("target", json!({"type": "Issue", "id": take("issueId")})),
    };
    if action != LinearAction::CreateIssue && !is_uuid(&destination["id"]) {
        return Err(ReadError::invalid(
            "Give the issue's UUID. Read the issue first to get it.",
        ));
    }
    if let Some(state) = input.get_mut("state") {
        if is_uuid(state) {
            return Err(ReadError::invalid(
                "Give the name of the status, such as In Progress.",
            ));
        }
        *state = json!({"name": state.take()});
    }
    input.insert(field.into(), destination);
    Ok(input)
}

fn is_uuid(value: &Value) -> bool {
    value.as_str().is_some_and(|id| Uuid::parse_str(id).is_ok())
}

fn is_nested(input: &Input) -> bool {
    ["team", "issue", "target"]
        .into_iter()
        .any(|field| input.get(field).is_some_and(Value::is_object))
}

/// The issue a change affects, in either form of request.
fn destination(input: &Input) -> Option<&str> {
    ["issue", "target"]
        .into_iter()
        .find_map(|field| input.get(field)?.get("id"))
        .or_else(|| input.get("id"))
        .or_else(|| input.get("issueId"))?
        .as_str()
}

/// The one issue a narrow read asked for, with only the fields it asked for.
fn retrieved_issue(call: &PreparedRead, result: &Value) -> Result<Value, ReadError> {
    let read = linear_issue_read(&call.tool).ok_or_else(changed)?;
    let id = issue_id(&call.input, read.issue)?;
    let found = result
        .pointer("/structuredContent/entities")
        .and_then(Value::as_array)
        .ok_or_else(unexpected)?;
    let issue = match found.as_slice() {
        [issue] => issue.as_object().ok_or_else(unexpected)?,
        // Linear leaves out an issue it cannot show instead of refusing the read.
        [] => {
            return Err(ReadError {
                code: "service_refused",
                why: "Linear did not find this issue.".into(),
                next: "Check the issue’s key and the signed-in account’s access to it.",
            });
        }
        _ => return Err(unexpected()),
    };
    let same_id = Uuid::parse_str(id).is_err() || matches_issue(&Value::Object(issue.clone()), id);
    if issue.get("type").and_then(Value::as_str) != Some("Issue") || !same_id {
        return Err(unexpected());
    }
    Ok(issue
        .iter()
        .filter(|(field, _)| read.fields.contains(&field.as_str()))
        .map(|(field, value)| (field.clone(), value.clone()))
        .collect())
}

/// Linear's current service confirms a change with the item's identity alone.
fn project_nested_change(input: &Input, body: &Value) -> Result<ReadAnswer, ReadError> {
    let text_of = |item: &Value, field: &str| {
        item.get(field)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(unexpected)
    };
    if contradictory_change(body) {
        return Err(unexpected());
    }
    if input.contains_key("target") {
        let comment = body.get("comment").ok_or_else(unexpected)?;
        let parent = comment.get("parent").ok_or_else(unexpected)?;
        let issue = destination(input).ok_or_else(unexpected)?;
        if !is_uuid(&comment["id"])
            || text_of(parent, "type")? != "Issue"
            || !matches_issue(parent, issue)
        {
            return Err(unexpected());
        }
        return Ok(ReadAnswer {
            text: json!({"id": comment["id"], "issueId": issue}).to_string(),
            link: None,
            target: None,
        });
    }
    let issue = body.get("issue").ok_or_else(unexpected)?;
    let identifier = text_of(issue, "identifier")?;
    let same_place = match destination(input) {
        Some(id) => matches_issue(issue, id),
        // An issue's key starts with the key of its team.
        None => input
            .get("team")
            .and_then(|team| team.get("key"))
            .and_then(Value::as_str)
            .is_none_or(|team| {
                identifier
                    .split_once('-')
                    .is_some_and(|(prefix, _)| prefix.eq_ignore_ascii_case(team))
            }),
    };
    // Linear trims a title and joins the spaces inside it.
    let words = |title: &str| title.split_whitespace().collect::<Vec<_>>().join(" ");
    let same_title = match input.get("title").and_then(Value::as_str) {
        Some(title) => words(&text_of(issue, "title")?) == words(title),
        None => true,
    };
    if !is_uuid(&issue["id"]) || !reference(&identifier) || !same_place || !same_title {
        return Err(unexpected());
    }
    Ok(ReadAnswer {
        text: json!({"id": issue["id"], "identifier": identifier}).to_string(),
        link: None,
        target: Some(identifier),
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
pub(in crate::builtins) mod tests;
