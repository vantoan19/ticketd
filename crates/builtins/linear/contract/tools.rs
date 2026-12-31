use serde_json::{Map, Value};

use crate::connector_calls::ReviewedConnectorTool;

use crate::connector_setup::{PluginConnectorId, ToolKind, ToolShape};

pub const LINEAR_MCP_ADDRESS: &str = "https://mcp.linear.app/mcp";
pub const LINEAR_CREATE_ISSUE: &str = "create_issue";

pub struct LinearChangeTool {
    pub name: &'static str,
    pub wire: &'static str,
    pub description: &'static str,
    pub kind: ToolKind,
    fields: &'static [&'static str],
    pub comparison_read: Option<&'static str>,
}

impl LinearChangeTool {
    pub fn supports(&self, input: &serde_json::Value) -> bool {
        let Some(properties) = input
            .get("properties")
            .and_then(serde_json::Value::as_object)
        else {
            return false;
        };
        self.fields.iter().all(|field| {
            properties
                .get(*field)
                .and_then(|property| property.get("type"))
                .and_then(serde_json::Value::as_str)
                == Some("string")
        })
    }

    pub fn comparison_input(&self, issue: &str) -> Option<Map<String, Value>> {
        self.comparison_read?;
        Some(Map::from_iter([("id".into(), Value::String(issue.into()))]))
    }

    pub fn supports_comparison(&self, input: &Value) -> bool {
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
        if let Some(read) = self.comparison_read
            && !tools.iter().any(|shape| {
                shape.name == read
                    && shape.kind == ToolKind::Read
                    && self.supports_comparison(&shape.input)
            })
        {
            return None;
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
            &serde_json::json!({ "input": shape.input, "output": shape.output }),
        )
    }
}

// Linear uses one MCP tool for both operations. Keep approval to create an
// issue independent of approval to edit an existing one.
pub const LINEAR_CHANGES: &[LinearChangeTool] = &[
    LinearChangeTool {
        name: LINEAR_CREATE_ISSUE,
        wire: "save_issue",
        description: "Create an issue",
        kind: ToolKind::Change,
        fields: &["team", "title", "description"],
        comparison_read: None,
    },
    LinearChangeTool {
        name: "update_issue",
        wire: "save_issue",
        description: "Change an issue",
        kind: ToolKind::Change,
        fields: &["id", "title", "description"],
        comparison_read: Some("get_issue"),
    },
    LinearChangeTool {
        name: "create_comment",
        wire: "save_comment",
        description: "Add a comment",
        kind: ToolKind::Send,
        fields: &["issueId", "body"],
        comparison_read: None,
    },
];

pub fn linear_change_tool(name: &str) -> Option<&'static LinearChangeTool> {
    LINEAR_CHANGES.iter().find(|tool| tool.name == name)
}
