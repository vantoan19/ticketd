use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::{
    Error, Workspace,
    connector_calls::automation::{self, AffectedAutomationAgent},
    connector_setup::{ConnectorId, storage},
    source,
};

use super::{ApprovedPlugin, PluginRegistry};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct PluginRemoval {
    pub name: String,
    pub approval: String,
    pub agents: Vec<AffectedAutomationAgent>,
    pub tickets: usize,
}

impl Workspace {
    pub fn preview_plugin_removal(
        &self,
        registry: &PluginRegistry,
        name: &str,
    ) -> Result<PluginRemoval, Error> {
        let (plugin, providers) = registry.removal_snapshot(name)?;
        preview(&self.connection, &plugin, &providers)
    }

    /// Main window workflow. The preview names the exact installation and the
    /// affected Automation agents. A failed cleanup keeps the approval revoked.
    pub fn remove_plugin(
        &self,
        registry: &PluginRegistry,
        confirmed: &PluginRemoval,
    ) -> Result<(), Error> {
        registry.remove(
            &confirmed.name,
            |plugin, providers| {
                if preview(&self.connection, plugin, providers)? != *confirmed {
                    return Err(changed());
                }
                Ok(())
            },
            |providers| {
                let prefix = ConnectorId::plugin_prefix(&confirmed.name);
                self.keys.forget_with(&self.connection, |db| {
                    if automation::plugin_affected_agents(db, &prefix)? != confirmed.agents
                        || source::plugin_retained_tickets(db, &confirmed.name, providers)?
                            != confirmed.tickets
                    {
                        return Err(changed());
                    }
                    let mut references = storage::remove_plugin_sign_ins(db, &prefix)?;
                    references.extend(source::remove_plugin_sources(
                        db,
                        &confirmed.name,
                        providers,
                    )?);
                    automation::forget_plugin(db, &prefix)?;
                    Ok(((), references))
                })
            },
        )
    }
}

fn preview(
    db: &Connection,
    plugin: &ApprovedPlugin,
    providers: &[String],
) -> Result<PluginRemoval, Error> {
    let name = &plugin.folder.name;
    Ok(PluginRemoval {
        approval: plugin.approval_id(),
        agents: automation::plugin_affected_agents(db, &ConnectorId::plugin_prefix(name))?,
        tickets: source::plugin_retained_tickets(db, name, providers)?,
        name: name.clone(),
    })
}

fn changed() -> Error {
    Error::Chat("The plugin or what uses it changed. Review the removal again.".into())
}
