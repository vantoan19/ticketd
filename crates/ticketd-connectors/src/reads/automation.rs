//! Inventory shown in the Automation agent editor.

use std::collections::{BTreeMap, BTreeSet};

use ticketd_core::{
    Error, Workspace,
    connector_calls::{ConnectorToolKey, ToolChoice},
    connector_setup::{PluginConnectorStatus, ToolKind},
};

use super::*;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct AutomationConnector {
    id: String,
    name: String,
    status: PluginConnectorStatus,
    selected: bool,
    allowed_here: bool,
    unavailable_tools: Vec<String>,
    tools: Vec<AutomationConnectorTool>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
struct AutomationConnectorTool {
    #[serde(flatten)]
    key: ConnectorToolKey,
    description: String,
    enabled: bool,
    requested: bool,
    blocked: bool,
    can_read_back: bool,
}

impl ReadBroker {
    pub fn automation_connectors(&self, agent: &str) -> Result<Vec<AutomationConnector>, Error> {
        let workspace = (self.open_workspace)()?;
        // Keychain and registry status checks can block. Capture the display
        // status separately from the database snapshot used to project grants.
        let statuses = self
            .servers()
            .into_keys()
            .map(|id| {
                self.automation_connector_status(&workspace, &id)
                    .map(|status| (id, status))
            })
            .collect::<Result<BTreeMap<_, _>, Error>>()?;
        workspace.read(|workspace| {
            let choices = workspace.automation_connector_choices(agent)?;
            let requests = workspace.automation_connector_requests(agent)?;
            let ids: BTreeSet<_> = statuses
                .keys()
                .map(String::as_str)
                .chain(requests.iter().map(|request| request.connector.as_str()))
                .collect();
            let mut connectors = Vec::with_capacity(ids.len());
            for id in ids {
                let allowed_here = choices
                    .iter()
                    .any(|choice| choice.connector == id && choice.tool.is_empty());
                let selected = requests
                    .iter()
                    .any(|request| request.connector == id && request.tool.is_empty());
                let (name, status) = statuses
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| (id.to_owned(), PluginConnectorStatus::Unavailable));
                if !selected && status == PluginConnectorStatus::Unavailable {
                    continue;
                }
                let tools: Vec<_> = self
                    .automation_tool_settings(workspace, id)?
                    .into_iter()
                    .map(|tool| {
                        let enabled = choices.iter().any(|choice| {
                            choice.connector == id
                                && choice.tool == tool.key.tool
                                && choice.revision == tool.key.revision
                        });
                        AutomationConnectorTool {
                            can_read_back: self.changes.can_read_back(id, &tool.key.tool),
                            description: tool.description,
                            enabled,
                            requested: requests.iter().any(|request| {
                                request.connector == id && request.tool == tool.key.tool
                            }),
                            blocked: tool.choice == ToolChoice::Block,
                            key: tool.key,
                        }
                    })
                    .collect();
                let unavailable_tools = requests
                    .iter()
                    .filter(|request| {
                        request.connector == id
                            && !request.tool.is_empty()
                            && !tools.iter().any(|tool| tool.key.tool == request.tool)
                    })
                    .map(|request| request.tool.clone())
                    .collect();
                connectors.push(AutomationConnector {
                    id: id.to_owned(),
                    name,
                    status,
                    selected,
                    allowed_here,
                    unavailable_tools,
                    tools,
                });
            }
            Ok(connectors)
        })
    }

    pub fn choose_automation_connector(
        &self,
        agent: &str,
        connector: &str,
        tool: Option<ConnectorToolKey>,
        enabled: bool,
        here_only: bool,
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
        if here_only && !enabled {
            return Err(Error::Chat(
                "Choose Allow here to approve a connector on this computer.".into(),
            ));
        }
        if let Some(key) = tool {
            if key.connector != connector || key.kind == ToolKind::Read {
                return Err(Error::Chat(
                    "The connector tool selection is invalid.".into(),
                ));
            }
            if enabled
                && !self
                    .automation_tool_settings(&workspace, connector)?
                    .iter()
                    .any(|tool| tool.key == key)
            {
                return Err(Error::Chat(
                    "This connector tool changed. Open the editor again.".into(),
                ));
            }
            if here_only {
                workspace.allow_automation_connector_tool_here(agent, &key)?;
            } else {
                workspace.set_automation_connector_tool(agent, &key, enabled)?;
            }
        } else if here_only {
            workspace.allow_automation_connector_here(agent, connector)?;
        } else {
            workspace.set_automation_connector(agent, connector, enabled)?;
        }
        drop(workspace);
        self.automation_connectors(agent)
    }

    pub fn remove_automation_connector_tool(
        &self,
        agent: &str,
        connector: &str,
        tool: &str,
    ) -> Result<Vec<AutomationConnector>, Error> {
        (self.open_workspace)()?.remove_automation_connector_tool(agent, connector, tool)?;
        self.automation_connectors(agent)
    }

    fn automation_connector_status(
        &self,
        workspace: &Workspace,
        id: &str,
    ) -> Result<(String, PluginConnectorStatus), Error> {
        let Some(server) = self.server(id) else {
            return Ok((id.to_owned(), PluginConnectorStatus::Unavailable));
        };
        if let Some(status) = server.setup_status(workspace)? {
            return Ok((server.display_name().unwrap_or(id).to_owned(), status));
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
