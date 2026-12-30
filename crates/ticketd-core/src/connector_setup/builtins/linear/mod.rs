pub(in crate::connector_setup) mod shared_source;
pub(in crate::connector_setup) mod tools;

use crate::{
    Error, Workspace,
    connector_setup::{
        Account, ConnectorCredentialError, ConnectorCredentials, PluginConnector,
        PluginConnectorId, PluginConnectorSignIn, PluginConnectorStatus, ToolShape,
        seed_connector_tools, storage,
    },
};

impl PluginConnector {
    pub(in crate::connector_setup) fn linear(
        status: PluginConnectorStatus,
        account: Option<&Account>,
        uses_browser: bool,
    ) -> Self {
        Self {
            id: PluginConnectorId::Linear,
            name: "Linear",
            description: "Issues, projects, and comments.",
            host: Some("mcp.linear.app".into()),
            opens: "One Linear workspace, limited to the data and teams your sign-in can access.",
            reads: "When Linear tools are available in a Chat, agents can search Linear and read issues, comments, projects, and teams.",
            asks: "Agents ask before creating or changing issues or posting comments. Publishing a ticket from a command counts as creating an issue.",
            sign_in: PluginConnectorSignIn::BrowserOrApiKey,
            uses_browser,
            status,
            last_used_at: None,
            account: account.map(Account::display),
        }
    }
}

pub type LinearCredentials = ConnectorCredentials;

impl Workspace {
    /// Saved, checked schema for tool policy. This does not load a key.
    pub fn linear_tool_inventory(&self, address: &str) -> Result<Option<Vec<ToolShape>>, Error> {
        self.connector_tool_inventory(PluginConnectorId::Linear, address)
    }

    pub fn linear_credentials(
        &self,
        address: &str,
    ) -> Result<LinearCredentials, ConnectorCredentialError> {
        self.connector_credentials(PluginConnectorId::Linear, address)
    }

    pub fn linear_connector(&self) -> Result<PluginConnector, Error> {
        self.plugin_connector(PluginConnectorId::Linear)
    }
}

pub(crate) fn seed_saved_linear_tools(db: &rusqlite::Connection) -> Result<(), Error> {
    let connector = PluginConnectorId::Linear;
    // A damaged local binding can still be disconnected or recovered after upgrade.
    if let Ok(saved) = storage::read(db, &connector.into())
        && let Some(binding) = saved.binding
        && saved.reference.is_some()
    {
        seed_connector_tools(db, connector, &binding, false)?;
    }
    Ok(())
}
