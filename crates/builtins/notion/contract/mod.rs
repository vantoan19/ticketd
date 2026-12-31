pub(in crate::connector_setup) mod tools;

use crate::connector_setup::{Account, PluginConnector, PluginConnectorId, PluginConnectorStatus};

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
            opens: "In the workspace you pick, private pages too.",
            reads: "Search, read a page, read a database, read comments",
            asks: "Create a page, change a page, add a comment",
            sign_in: PluginConnectorId::Notion.sign_in(),
            uses_browser,
            status,
            last_used_at: None,
            signed_in_at: None,
            sign_in_ended_at: None,
            account: account.map(Account::display),
        }
    }
}
