pub(in crate::connector_setup) mod tools;

use crate::connector_setup::{
    Account, PluginConnector, PluginConnectorId, PluginConnectorSignIn, PluginConnectorStatus,
};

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
            opens: "Everything you can open on the sites you select at Atlassian.",
            reads: "Agents can search and read Jira issues, Confluence pages and comments.",
            asks: "Agents ask before creating or changing an issue or page, or adding a comment.",
            sign_in: PluginConnectorSignIn::Browser,
            uses_browser,
            status,
            account: account.map(Account::display),
            last_used_at: None,
        }
    }
}
