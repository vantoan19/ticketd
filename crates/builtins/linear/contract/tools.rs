use serde_json::{Map, Value, json};

use crate::connector_calls::ReviewedConnectorTool;

use crate::connector_setup::{PluginConnectorId, ToolKind, ToolShape};

pub const LINEAR_MCP_ADDRESS: &str = "https://mcp.linear.app/mcp";
pub const LINEAR_CREATE_ISSUE: &str = "create_issue";
/// Linear's current service reads every kind of record with this one tool.
/// ticketd offers it only through [`LINEAR_ISSUE_READS`].
pub const LINEAR_RETRIEVE: &str = "RetrieveEntities";
pub const LINEAR_READ_ISSUE: &str = "ReadIssue";
pub const LINEAR_READ_COMMENTS: &str = "ReadIssueComments";
const COMMENTS_PER_READ: u32 = 50;

/// One narrow use of [`LINEAR_RETRIEVE`]: a single issue and a fixed set of fields.
pub struct LinearIssueRead {
    pub name: &'static str,
    pub description: &'static str,
    /// The public input that names the issue.
    pub issue: &'static str,
    pub fields: &'static [&'static str],
}

pub const LINEAR_ISSUE_READS: &[LinearIssueRead] = &[
    LinearIssueRead {
        name: LINEAR_READ_ISSUE,
        description: "Read an issue",
        issue: "id",
        fields: &[
            "id",
            "identifier",
            "title",
            "description",
            "status",
            "statusType",
            "priority",
            "estimate",
            "dueDate",
            "team",
            "project",
            "projectMilestone",
            "cycle",
            "parentIssue",
            "assignee",
            "creator",
            "labels",
            "createdAt",
            "updatedAt",
            "url",
            "trashed",
        ],
    },
    LinearIssueRead {
        name: LINEAR_READ_COMMENTS,
        description: "Read comments",
        issue: "issueId",
        fields: &["id", "identifier", "title", "comments"],
    },
];

pub fn linear_issue_read(name: &str) -> Option<&'static LinearIssueRead> {
    LINEAR_ISSUE_READS.iter().find(|read| read.name == name)
}

impl LinearIssueRead {
    /// The whole request sent to Linear. A caller chooses the issue and where
    /// its comments start, never the kind of record or its fields.
    pub fn request(&self, input: &Map<String, Value>) -> Option<Map<String, Value>> {
        let issue = input.get(self.issue)?.as_str()?;
        let fields: Map<_, _> = self
            .fields
            .iter()
            .map(|field| {
                let selection = if *field == "comments" {
                    let first = input
                        .get("offset")
                        .and_then(Value::as_u64)
                        .unwrap_or_default();
                    json!({"limit": COMMENTS_PER_READ, "offset": first})
                } else {
                    Value::Bool(true)
                };
                ((*field).to_owned(), selection)
            })
            .collect();
        Some(Map::from_iter([
            ("entities".into(), json!([{"type": "Issue", "id": issue}])),
            ("selectByType".into(), json!({"Issue": fields})),
        ]))
    }

    pub fn supports(&self, input: &Value) -> bool {
        self.request(&Map::from_iter([(self.issue.into(), json!("TEAM-12"))]))
            .is_some_and(|request| accepts(input, &[Value::Object(request)]))
    }
}

/// What a change does, whichever name Linear gives its tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinearAction {
    CreateIssue,
    UpdateIssue,
    Comment,
}

enum Request {
    /// These text inputs, sent as they are given.
    Texts(&'static [&'static str]),
    /// Nested destinations. The tool must accept each of these whole requests.
    Nested(&'static [&'static str]),
}

pub struct LinearChangeTool {
    pub name: &'static str,
    pub wire: &'static str,
    pub action: LinearAction,
    pub description: &'static str,
    pub kind: ToolKind,
    request: Request,
    pub comparison_read: Option<&'static str>,
}

impl LinearChangeTool {
    /// Whether Linear takes the destination of this change as an object.
    pub fn nested(&self) -> bool {
        matches!(self.request, Request::Nested(_))
    }

    /// The name this action has in Linear's other set of tools.
    pub fn other_name(&self) -> Option<&'static str> {
        LINEAR_CHANGES
            .iter()
            .find(|tool| tool.action == self.action && tool.name != self.name)
            .map(|tool| tool.name)
    }

    pub fn supports(&self, input: &Value) -> bool {
        match self.request {
            Request::Texts(fields) => {
                let Some(properties) = input.get("properties").and_then(Value::as_object) else {
                    return false;
                };
                fields.iter().all(|field| {
                    properties
                        .get(*field)
                        .and_then(|property| property.get("type"))
                        .and_then(Value::as_str)
                        == Some("string")
                })
            }
            Request::Nested(examples) => examples
                .iter()
                .map(|example| serde_json::from_str(example))
                .collect::<Result<Vec<Value>, _>>()
                .is_ok_and(|examples| accepts(input, &examples)),
        }
    }

    pub fn comparison_input(&self, issue: &str) -> Option<Map<String, Value>> {
        self.comparison_read?;
        Some(Map::from_iter([("id".into(), Value::String(issue.into()))]))
    }

    pub fn supports_comparison(&self, input: &Value) -> bool {
        if let Some(read) = self.comparison_read.and_then(linear_issue_read) {
            return read.supports(input);
        }
        let Ok(validator) = jsonschema::validator_for(input) else {
            return false;
        };
        ["TEAM-12", "c3667537-ef48-490f-9e0a-2765ccd6f796"]
            .into_iter()
            .any(|issue| {
                self.comparison_input(issue)
                    .is_some_and(|input| validator.is_valid(&Value::Object(input)))
            })
    }

    /// The reviewed wire shape for this public action and its required read.
    pub fn checked_shape<'a>(&self, tools: &'a [ToolShape]) -> Option<&'a ToolShape> {
        if let Some(read) = self.comparison_read {
            let wire = linear_issue_read(read).map_or(read, |_| LINEAR_RETRIEVE);
            if !tools.iter().any(|shape| {
                shape.name == wire
                    && shape.kind == ToolKind::Read
                    && self.supports_comparison(&shape.input)
            }) {
                return None;
            }
        }
        tools.iter().find(|shape| {
            shape.name == self.wire && shape.kind == self.kind && self.supports(&shape.input)
        })
    }

    pub fn reviewed(&self, shape: &ToolShape) -> ReviewedConnectorTool {
        ReviewedConnectorTool::new(
            PluginConnectorId::Linear.as_str(),
            self.name,
            self.description,
            self.kind,
            &json!({ "input": shape.input, "output": shape.output }),
        )
    }
}

/// Whether a schema names every field of these requests and accepts each of them.
fn accepts(schema: &Value, requests: &[Value]) -> bool {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return false;
    };
    let Ok(validator) = jsonschema::validator_for(schema) else {
        return false;
    };
    requests.iter().all(|request| {
        request
            .as_object()
            .is_some_and(|fields| fields.keys().all(|field| properties.contains_key(field)))
            && validator.is_valid(request)
    })
}

// Linear's earlier service uses one MCP tool to create and to edit. Keep
// approval to create an issue independent of approval to edit an existing one.
// Its current service renamed the tools and nested their destinations. Both sets
// stay, because an account may still be served by either.
pub const LINEAR_CHANGES: &[LinearChangeTool] = &[
    LinearChangeTool {
        name: LINEAR_CREATE_ISSUE,
        wire: "save_issue",
        action: LinearAction::CreateIssue,
        description: "Create an issue",
        kind: ToolKind::Change,
        request: Request::Texts(&["team", "title", "description"]),
        comparison_read: None,
    },
    LinearChangeTool {
        name: "update_issue",
        wire: "save_issue",
        action: LinearAction::UpdateIssue,
        description: "Change an issue",
        kind: ToolKind::Change,
        request: Request::Texts(&["id", "title", "description"]),
        comparison_read: Some("get_issue"),
    },
    LinearChangeTool {
        name: "create_comment",
        wire: "save_comment",
        action: LinearAction::Comment,
        description: "Add a comment",
        kind: ToolKind::Send,
        request: Request::Texts(&["issueId", "body"]),
        comparison_read: None,
    },
    LinearChangeTool {
        name: "CreateIssue",
        wire: "CreateIssue",
        action: LinearAction::CreateIssue,
        description: "Create an issue",
        kind: ToolKind::Change,
        request: Request::Nested(&[
            r#"{"title":"Title","description":"Text","team":{"key":"TEAM"}}"#,
            r#"{"title":"Title","team":{"id":"c3667537-ef48-490f-9e0a-2765ccd6f796"}}"#,
        ]),
        comparison_read: None,
    },
    LinearChangeTool {
        name: "UpdateIssue",
        wire: "UpdateIssue",
        action: LinearAction::UpdateIssue,
        description: "Change an issue",
        kind: ToolKind::Change,
        request: Request::Nested(&[
            r#"{"issue":{"id":"c3667537-ef48-490f-9e0a-2765ccd6f796"},"title":"Title","description":"","state":{"name":"Done"}}"#,
        ]),
        comparison_read: Some(LINEAR_READ_ISSUE),
    },
    LinearChangeTool {
        name: "PostComment",
        wire: "PostComment",
        action: LinearAction::Comment,
        description: "Add a comment",
        kind: ToolKind::Send,
        request: Request::Nested(&[
            r#"{"target":{"type":"Issue","id":"c3667537-ef48-490f-9e0a-2765ccd6f796"},"body":"Text"}"#,
        ]),
        // This tool takes only an issue's UUID. The read names the issue.
        comparison_read: Some(LINEAR_READ_ISSUE),
    },
];

pub fn linear_change_tool(name: &str) -> Option<&'static LinearChangeTool> {
    LINEAR_CHANGES.iter().find(|tool| tool.name == name)
}
