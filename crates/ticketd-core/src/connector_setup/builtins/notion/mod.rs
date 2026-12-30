pub(in crate::connector_setup) mod tools;

use crate::connector_setup::{
    Account, PluginConnector, PluginConnectorId, PluginConnectorSignIn, PluginConnectorStatus,
};

impl PluginConnector {
    pub(in crate::connector_setup) fn notion(
        status: PluginConnectorStatus,
        account: Option<&Account>,
        uses_browser: bool,
    ) -> Self {
        Self {
            id: PluginConnectorId::Notion,
            name: "Notion",
            description: "Pages, databases, and comments.",
            host: Some("mcp.notion.com".into()),
            opens: "Everything you can open in one Notion workspace, including your private pages.",
            reads: "Agents can search Notion and read its pages, databases, and comments.",
            asks: "Agents ask before creating or changing a page or adding a comment.",
            sign_in: PluginConnectorSignIn::Browser,
            uses_browser,
            status,
            last_used_at: None,
            account: account.map(Account::display),
        }
    }
}
