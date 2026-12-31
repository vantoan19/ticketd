pub(in crate::connector_setup) mod tools;

use crate::connector_setup::{Account, PluginConnector, PluginConnectorId, PluginConnectorStatus};

impl PluginConnector {
    pub(in crate::connector_setup) fn atlassian(
        status: PluginConnectorStatus,
        account: Option<&Account>,
        uses_browser: bool,
    ) -> Self {
        Self {
            id: PluginConnectorId::Atlassian,
            name: "Jira and Confluence",
            description: "Find, read and write issues and pages.",
            host: Some("mcp.atlassian.com".into()),
            opens: "On the sites you pick.",
            reads: "Search issues, read an issue, search pages, read a page, read comments",
            asks: "Create an issue, change an issue, create a page, change a page, add a comment",
            sign_in: PluginConnectorId::Atlassian.sign_in(),
            uses_browser,
            status,
            account: account.map(Account::display),
            last_used_at: None,
            signed_in_at: None,
            sign_in_ended_at: None,
        }
    }
}
