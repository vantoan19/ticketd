//! Inventory shown in the Automation agent editor.

use std::collections::BTreeSet;

use ticketd_core::{
    Error, Workspace,
    connector_calls::{ConnectorToolKey, ToolChoice},
    connector_setup::{PluginConnectorStatus, ToolKind},
};

use super::*;

#[derive(Serialize)]
pub struct AutomationConnector {
    id: String,
    name: String,
    status: PluginConnectorStatus,
    selected: bool,
    tools: Vec<AutomationConnectorTool>,
}

#[derive(Serialize)]
struct AutomationConnectorTool {
    #[serde(flatten)]
    key: ConnectorToolKey,
    description: String,
    enabled: bool,
    blocked: bool,
    can_read_back: bool,
}

impl ReadBroker {
    pub fn automation_connectors(&self, agent: &str) -> Result<Vec<AutomationConnector>, Error> {
        let mut workspace = (self.open_workspace)()?;
        let choices = workspace.automation_connector_choices(agent)?;
        let ids: BTreeSet<_> = self
            .servers
            .keys()
            .map(String::as_str)
            .chain(choices.iter().map(|choice| choice.connector.as_str()))
            .collect();
        ids.into_iter()
            .map(|id| {
                let selected = choices
                    .iter()
                    .any(|choice| choice.connector == id && choice.tool.is_empty());
                let (name, status) = self.automation_connector_status(&workspace, id)?;
                let inventory = self.reviewed_inventory(&workspace, id);
                let tools = workspace
                    .review_connector_tools(id, &inventory)?
                    .into_iter()
                    .map(|tool| {
                        let enabled = choices.iter().any(|choice| {
                            choice.connector == id
                                && choice.tool == tool.key.tool
                                && choice.revision == tool.key.revision
                        });
                        AutomationConnectorTool {
                            can_read_back: self.changes.can_read_back(id, &tool.key.tool),
                            key: tool.key,
                            description: tool.description,
                            enabled,
                            blocked: tool.choice == ToolChoice::Block,
                        }
                    })
                    .collect();
                Ok(AutomationConnector {
                    id: id.to_owned(),
                    name,
                    status,
                    selected,
                    tools,
                })
            })
            .collect()
    }

    pub fn choose_automation_connector(
        &self,
        agent: &str,
        connector: &str,
        tool: Option<ConnectorToolKey>,
        enabled: bool,
    ) -> Result<Vec<AutomationConnector>, Error> {
        let mut workspace = (self.open_workspace)()?;
        if enabled {
            let (_, status) = self.automation_connector_status(&workspace, connector)?;
            if !matches!(
                status,
                PluginConnectorStatus::Connected | PluginConnectorStatus::SessionOnly
            ) {
                return Err(Error::Chat(
                    "Connect this service in Settings → Plugins first.".into(),
                ));
            }
        }
        if let Some(key) = tool {
            if key.connector != connector || key.kind == ToolKind::Read {
                return Err(Error::Chat(
                    "The connector tool selection is invalid.".into(),
                ));
            }
            let inventory = self.reviewed_inventory(&workspace, connector);
            let tools = workspace.review_connector_tools(connector, &inventory)?;
            if enabled && !tools.iter().any(|tool| tool.key == key) {
                return Err(Error::Chat(
                    "This connector tool changed. Open the editor again.".into(),
                ));
            }
            workspace.set_automation_connector_tool(agent, &key, enabled)?;
        } else {
            workspace.set_automation_connector(agent, connector, enabled)?;
        }
        drop(workspace);
        self.automation_connectors(agent)
    }

    fn automation_connector_status(
        &self,
        workspace: &Workspace,
        id: &str,
    ) -> Result<(String, PluginConnectorStatus), Error> {
        if !self.servers.contains_key(id) {
            return Ok((id.to_owned(), PluginConnectorStatus::Unavailable));
        }
        match id {
            linear::CONNECTOR => {
                let connector = workspace.linear_connector()?;
                Ok((connector.name.to_owned(), connector.status))
            }
            "atlassian" => {
                let connector = workspace.plugin_connector(
                    ticketd_core::connector_setup::PluginConnectorId::Atlassian,
                )?;
                Ok((connector.name.to_owned(), connector.status))
            }
            "notion" => {
                let connector = workspace
                    .plugin_connector(ticketd_core::connector_setup::PluginConnectorId::Notion)?;
                Ok((connector.name.to_owned(), connector.status))
            }
            ticketd_core::connector_calls::DEVELOPMENT_CONNECTOR => Ok((
                "Development Connector".into(),
                PluginConnectorStatus::Connected,
            )),
            _ => Ok((id.to_owned(), PluginConnectorStatus::Unavailable)),
        }
    }
}
