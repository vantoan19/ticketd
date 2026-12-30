use crate::connector_calls::ReviewedConnectorTool;
use crate::connector_setup::{PluginConnectorId, ToolKind, ToolShape};

pub const ATLASSIAN_ADDRESS: &str = "https://mcp.atlassian.com/v2/mcp?tools=all";
pub const ATLASSIAN_RESOURCE: &str = "https://mcp.atlassian.com/v2/mcp";

pub struct AtlassianTool {
    pub name: &'static str,
    pub description: &'static str,
    pub kind: ToolKind,
}

impl AtlassianTool {
    pub(in crate::connector_setup) fn reviewed(&self, shape: &ToolShape) -> ReviewedConnectorTool {
        ReviewedConnectorTool::new(
            PluginConnectorId::Atlassian.as_str(),
            self.name,
            self.description,
            self.kind,
            &serde_json::json!({"input": shape.input, "output": shape.output}),
        )
    }
}

/// Closed list of named tools. General actions, credit-spending tools and
/// account or site checks are never offered here.
pub const ATLASSIAN_TOOLS: &[AtlassianTool] = &[
    AtlassianTool {
        name: "searchJiraIssuesUsingJql",
        description: "Search Jira issues",
        kind: ToolKind::Read,
    },
    AtlassianTool {
        name: "getJiraIssue",
        description: "Read a Jira issue",
        kind: ToolKind::Read,
    },
    AtlassianTool {
        name: "listJiraIssueComments",
        description: "Read Jira issue comments",
        kind: ToolKind::Read,
    },
    AtlassianTool {
        name: "searchConfluence",
        description: "Search Confluence pages",
        kind: ToolKind::Read,
    },
    AtlassianTool {
        name: "getConfluenceContent",
        description: "Read a Confluence page",
        kind: ToolKind::Read,
    },
    AtlassianTool {
        name: "listConfluenceComments",
        description: "Read Confluence page comments",
        kind: ToolKind::Read,
    },
    AtlassianTool {
        name: "createJiraIssue",
        description: "Create a Jira issue",
        kind: ToolKind::Change,
    },
    AtlassianTool {
        name: "editJiraIssue",
        description: "Change a Jira issue",
        kind: ToolKind::Change,
    },
    AtlassianTool {
        name: "transitionJiraIssue",
        description: "Change a Jira issue’s status",
        kind: ToolKind::Change,
    },
    AtlassianTool {
        name: "createConfluenceContent",
        description: "Create a Confluence page",
        kind: ToolKind::Change,
    },
    AtlassianTool {
        name: "updateConfluenceContent",
        description: "Change Confluence page passages",
        kind: ToolKind::Change,
    },
    AtlassianTool {
        name: "addOrEditJiraIssueComment",
        description: "Add a Jira issue comment",
        kind: ToolKind::Send,
    },
    AtlassianTool {
        name: "createConfluenceComment",
        description: "Add a Confluence page comment",
        kind: ToolKind::Send,
    },
];

pub fn atlassian_tool(name: &str) -> Option<&'static AtlassianTool> {
    ATLASSIAN_TOOLS.iter().find(|tool| tool.name == name)
}
