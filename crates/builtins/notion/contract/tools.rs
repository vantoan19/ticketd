use crate::connector_calls::ReviewedConnectorTool;

use crate::connector_setup::{PluginConnectorId, ToolKind, ToolShape};

pub struct NotionTool {
    pub name: &'static str,
    pub description: &'static str,
    pub kind: ToolKind,
}

impl NotionTool {
    pub fn reviewed(&self, shape: &ToolShape) -> ReviewedConnectorTool {
        ReviewedConnectorTool::new(
            PluginConnectorId::Notion.as_str(),
            self.name,
            self.description,
            self.kind,
            &serde_json::json!({ "input": shape.input, "output": shape.output }),
        )
    }
}

/// Only these tools are available to Agents. The account and asynchronous
/// operation checks are service interactions for ticketd itself.
pub fn notion_tool(name: &str) -> Option<NotionTool> {
    let (name, description, kind) = match name {
        "notion-search" => ("notion-search", "Search", ToolKind::Read),
        "notion-fetch" => ("notion-fetch", "Read a page", ToolKind::Read),
        "notion-query-data-sources" => (
            "notion-query-data-sources",
            "Read a database",
            ToolKind::Read,
        ),
        "notion-get-comments" => ("notion-get-comments", "Read comments", ToolKind::Read),
        "notion-create-pages" => ("notion-create-pages", "Create a page", ToolKind::Change),
        "notion-update-page" => ("notion-update-page", "Change a page", ToolKind::Change),
        "notion-create-comment" => ("notion-create-comment", "Add a comment", ToolKind::Send),
        _ => return None,
    };
    Some(NotionTool {
        name,
        description,
        kind,
    })
}
