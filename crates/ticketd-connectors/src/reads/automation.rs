//! Inventory shown in the Automation agent editor.

use std::collections::{BTreeMap, BTreeSet};

use ticketd_core::{
    Error, Workspace,
    connector_calls::{ConnectorToolKey, ToolChoice},
    connector_setup::{PluginConnectorId, PluginConnectorStatus, ToolKind},
};

use super::*;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct AutomationConnector {
    id: String,
    name: String,
    /// The plugin a connector came with, when this computer has neither.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    plugin: Option<String>,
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
                // Only a plugin's own id says where a connector we do not have came from.
                let missing = if self.server(id).is_none() {
                    id.strip_prefix("plugin:").and_then(|id| id.split_once(':'))
                } else {
                    None
                };
                let (name, status) = statuses.get(id).cloned().unwrap_or_else(|| {
                    let name = missing.map_or(id, |(_, server)| server);
                    (name.to_owned(), PluginConnectorStatus::Unavailable)
                });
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
                    plugin: missing.map(|(plugin, _)| plugin.to_owned()),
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

    pub(super) fn automation_connector_status(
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
        if let Some(hosted) = PluginConnectorId::from_hosted_name(id) {
            let connector = workspace.plugin_connector(hosted)?;
            return Ok((connector.name.to_owned(), connector.status));
        }
        if id == PluginConnectorId::Development.as_str() {
            return Ok((
                "Development Connector".into(),
                PluginConnectorStatus::Connected,
            ));
        }
        Ok((id.to_owned(), PluginConnectorStatus::Unavailable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BrowserConnector;
    use ticketd_core::{WorkspaceSession, connector_setup::ConnectorFailure};

    #[test]
    fn hosted_catalog_matches_browser_adapters_broker_and_automation_status() -> Result<(), Error> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("workspace.sqlite3");
        drop(Workspace::open(&path)?);
        let session = WorkspaceSession::for_file_with_memory_keys(path)?;
        let workspace = session.workspace()?;
        let broker = ReadBroker::new(Arc::new(move || session.workspace()), HashMap::new())
            .with_builtin_connectors(false)?;

        let registered: BTreeSet<_> = broker.servers().into_keys().collect();
        let hosted: BTreeSet<_> = PluginConnectorId::hosted()
            .map(|id| id.as_str().to_owned())
            .collect();
        assert_eq!(registered, hosted);
        for id in PluginConnectorId::hosted() {
            let name = id.as_str();
            assert_eq!(PluginConnectorId::from_hosted_name(name), Some(id));
            let pending = workspace.begin_plugin_connector_browser_sign_in(id)?;
            assert_eq!(
                BrowserConnector::for_pending(&pending)?
                    .remote()
                    .id()
                    .as_str(),
                name
            );
            let connector = workspace.plugin_connector(id)?;
            assert_eq!(
                broker.automation_connector_status(&workspace, name)?,
                (connector.name.to_owned(), connector.status),
            );
        }
        Ok(())
    }

    #[test]
    fn a_connector_requested_elsewhere_names_its_plugin_only_when_its_id_says_so()
    -> Result<(), Error> {
        use ticketd_core::{AutomationAgentSettings, SyncKind, SyncValue};

        let directory = tempfile::tempdir()?;
        let path = directory.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path)?;
        let agent = workspace.create_automation_agent(AutomationAgentSettings::default())?;
        let mut arrived = workspace.export_sync_record(SyncKind::AutomationAgent, &agent.id)?;
        arrived.fields.insert(
            "connector_requests".into(),
            SyncValue::Set(["plugin:acme-docs:search".to_owned(), "elsewhere".to_owned()].into()),
        );
        workspace.apply_sync_record(&arrived)?;
        drop(workspace);

        let session = WorkspaceSession::for_file_with_memory_keys(path)?;
        let broker = ReadBroker::new(Arc::new(move || session.workspace()), HashMap::new());
        let connectors = broker.automation_connectors(&agent.id)?;
        let connector = |id: &str| connectors.iter().find(|connector| connector.id == id);

        let plugin = connector("plugin:acme-docs:search").expect("a requested connector is listed");
        assert_eq!(plugin.plugin.as_deref(), Some("acme-docs"));
        assert_eq!(plugin.name, "search");
        assert_eq!(plugin.status, PluginConnectorStatus::Unavailable);
        assert!(plugin.selected);

        let other = connector("elsewhere").expect("a requested connector is listed");
        assert_eq!(other.plugin, None);
        assert_eq!(other.name, "elsewhere");
        Ok(())
    }

    #[test]
    fn github_and_development_are_not_hosted_adapters() {
        let github = PluginConnectorId::Github;
        assert_eq!(PluginConnectorId::from_hosted_name(github.as_str()), None);
        assert!(matches!(
            BrowserConnector::for_id(github),
            Err(ConnectorFailure::UseGithubCli)
        ));
        let development = PluginConnectorId::Development;
        assert_eq!(
            PluginConnectorId::from_hosted_name(development.as_str()),
            None
        );
        assert!(matches!(
            BrowserConnector::for_id(development),
            Err(ConnectorFailure::NoSignIn)
        ));
    }
}
