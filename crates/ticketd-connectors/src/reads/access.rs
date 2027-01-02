//! The connected services an Agent in a Chat can call now, for a person who wants to
//! know before an Agent takes the Chat over.

use ticketd_core::{
    Error, connector_calls::ConnectorToolSetting, connector_setup::PluginConnectorStatus,
};

use super::*;

pub struct ChatService {
    pub connector: String,
    /// The name people know the service by. Never an account.
    pub name: String,
    pub status: PluginConnectorStatus,
    /// The tools a call by name would reach, each with the choice that would apply.
    pub tools: Vec<ConnectorToolSetting>,
}

impl ReadBroker {
    /// Read with the same lookups that answer a call: the tools a call finds, and the
    /// saved review that decides it. A service that was never connected, or that offers
    /// no tool, is not listed. One whose sign-in ended is: calls to it fail.
    pub fn chat_services(&self) -> Result<Vec<ChatService>, Error> {
        let mut connectors: Vec<String> = self.servers().into_keys().collect();
        connectors.sort();
        let mut services = Vec::new();
        for connector in connectors {
            let tools: Vec<_> = self
                .tool_settings(&connector)?
                .into_iter()
                .filter(|setting| self.callable(&connector, &setting.key.tool))
                .collect();
            if tools.is_empty() {
                continue;
            }
            let workspace = (self.open_workspace)()?;
            let (name, status) = self.automation_connector_status(&workspace, &connector)?;
            if status != PluginConnectorStatus::Disconnected {
                services.push(ChatService {
                    connector,
                    name,
                    status,
                    tools,
                });
            }
        }
        Ok(services)
    }

    fn callable(&self, connector: &str, tool: &str) -> bool {
        self.changes.shape(connector, tool).is_some()
            || self
                .server(connector)
                .is_some_and(|server| read_shape(server.as_ref(), connector, tool).is_some())
    }
}
