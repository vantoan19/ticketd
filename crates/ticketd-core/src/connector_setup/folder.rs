use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    connector_calls::{ReviewedConnectorTool, policy},
    keys::{self, Key, KeychainError},
    plugins::{ApprovedPlugin, PluginRegistry, ProgramPreview, ServerEntry, SignInField},
};

use super::{
    API_KEY, Binding, ConnectorFailure, ConnectorId, PluginConnectorAccount, PluginConnectorSignIn,
    PluginConnectorStatus, Snapshot, ToolShape, connector_workspace_path, contains_key, storage,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct FolderTool {
    pub shape: ToolShape,
    pub description: String,
}

impl Binding {
    pub(super) fn inventory(self) -> Option<Vec<ToolShape>> {
        self.browser_tools
            .or_else(|| self.sign_in.map(|sign_in| sign_in.tools))
            .or_else(|| {
                self.folder
                    .map(|tools| tools.into_iter().map(|tool| tool.shape).collect())
            })
    }
}

#[derive(Serialize)]
pub struct FolderConnectorView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub plugin_name: String,
    pub server_name: String,
    pub plugin_display_name: String,
    pub host: Option<String>,
    pub opens: &'static str,
    pub reads: &'static str,
    pub asks: &'static str,
    pub sign_in: PluginConnectorSignIn,
    pub sign_in_fields: Vec<SignInField>,
    pub program: Option<ProgramPreview>,
    pub program_stopped: bool,
    pub refresh_pending: bool,
    pub plugin_changes_pending: bool,
    pub uses_browser: bool,
    pub status: PluginConnectorStatus,
    pub account: Option<PluginConnectorAccount>,
    pub last_used_at: Option<String>,
}

pub struct PendingFolderSignIn {
    workspace: PathBuf,
    id: ConnectorId,
    before: Snapshot,
    plugin: ApprovedPlugin,
    server: String,
    values: BTreeMap<String, String>,
}

pub struct CheckedFolderSignIn {
    pending: PendingFolderSignIn,
    tools: Vec<FolderTool>,
}

impl PendingFolderSignIn {
    pub fn values(&self) -> &BTreeMap<String, String> {
        &self.values
    }

    pub fn check(self, tools: Vec<FolderTool>) -> Result<CheckedFolderSignIn, Error> {
        let projection = serde_json::to_value(&tools)?;
        if tools.is_empty()
            || serde_json::to_vec(&projection)?.len() > 2 * 1024 * 1024
            || self
                .values
                .values()
                .any(|value| contains_key(&projection, value))
        {
            return Err(ConnectorFailure::Service(super::SignInError::UnexpectedReply).into());
        }
        Ok(CheckedFolderSignIn {
            pending: self,
            tools,
        })
    }
}

impl Workspace {
    pub fn folder_connector_view(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<FolderConnectorView, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let (saved, last_used_at) = self.read(|workspace| {
            Ok((
                storage::read(&workspace.connection, &id)?,
                workspace.connector_last_used_at(id.as_str())?,
            ))
        })?;
        let mut status = PluginConnectorStatus::Disconnected;
        let mut refresh_pending = false;
        if saved.address.as_deref() == Some(plugin.revision.as_str())
            && let Some(binding) = &saved.binding
            && let Some(tools) = &binding.folder
        {
            status = if binding.key_refused {
                PluginConnectorStatus::SignInAgain
            } else if tools.is_empty() && saved.program.is_none() {
                // A hosted connection survives an update while its new tool
                // listing is pending. A successful hosted check has tools.
                refresh_pending = true;
                PluginConnectorStatus::Unavailable
            } else if saved.reference.is_none() {
                PluginConnectorStatus::Connected
            } else {
                self.connector_status(&saved)
            };
            if let Some(program) = &saved.program {
                status = if binding.key_refused || program.generation != plugin.generation {
                    PluginConnectorStatus::SignInAgain
                } else {
                    match self.program_connector_sign_in(plugin, server) {
                        Ok(_)
                            if saved.program_keys.values().any(|reference| {
                                reference.get_version() == Some(uuid::Version::Custom)
                            }) =>
                        {
                            PluginConnectorStatus::SessionOnly
                        }
                        Ok(_) => PluginConnectorStatus::Connected,
                        Err(Error::ConnectorSignIn(ConnectorFailure::ProgramKeyMissing)) => {
                            PluginConnectorStatus::SignInAgain
                        }
                        Err(Error::ConnectorSignIn(ConnectorFailure::KeychainLocked(_))) => {
                            PluginConnectorStatus::KeychainLocked
                        }
                        Err(_) => PluginConnectorStatus::Unavailable,
                    }
                };
            }
        }
        let host = server.hosts.first().cloned();
        let name = plugin.folder.service_name(server).to_owned();
        Ok(FolderConnectorView {
            id: id.as_str().into(),
            name,
            description: format!("From {}", plugin.folder.display_name),
            plugin_name: plugin.folder.name.clone(),
            server_name: server.name.clone(),
            plugin_display_name: plugin.folder.display_name.clone(),
            host: host.clone(),
            opens: "The service and data available to this connector.",
            reads: "Agents can use the service’s read tools.",
            asks: "Agents ask before sending or changing anything unless you allow it.",
            sign_in: if server.sign_in_fields.is_empty() {
                PluginConnectorSignIn::NoneRequired
            } else {
                PluginConnectorSignIn::ApiKey
            },
            sign_in_fields: server.sign_in_fields.clone(),
            program: server.program.clone(),
            program_stopped: false,
            refresh_pending,
            plugin_changes_pending: false,
            uses_browser: false,
            status,
            account: (status == PluginConnectorStatus::Connected
                || status == PluginConnectorStatus::SessionOnly)
                .then(|| PluginConnectorAccount {
                    name: saved
                        .program
                        .as_ref()
                        .and_then(|program| program.account.as_ref())
                        .map_or_else(
                            || host.unwrap_or_else(|| server.name.clone()),
                            |account| account.name.clone(),
                        ),
                    details: server.address.clone(),
                }),
            last_used_at,
        })
    }

    pub fn folder_connector_tools(
        &self,
        id: &ConnectorId,
        approved_revision: &str,
    ) -> Result<Vec<FolderTool>, Error> {
        let saved = storage::read(&self.connection, id)?;
        if saved.address.as_deref() != Some(approved_revision) {
            return Ok(Vec::new());
        }
        Ok(saved
            .binding
            .and_then(|binding| binding.folder)
            .unwrap_or_default())
    }

    pub fn begin_folder_connector_sign_in(
        &self,
        plugin: ApprovedPlugin,
        server: &ServerEntry,
        values: BTreeMap<String, String>,
    ) -> Result<PendingFolderSignIn, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        validate_values(server, &values)?;
        Ok(PendingFolderSignIn {
            workspace: connector_workspace_path(&self.connection)?,
            before: storage::read(&self.connection, &id)?,
            id,
            plugin,
            server: server.name.clone(),
            values,
        })
    }

    pub fn complete_folder_connector_sign_in(
        &mut self,
        checked: CheckedFolderSignIn,
        registry: &PluginRegistry,
    ) -> Result<FolderConnectorView, Error> {
        let CheckedFolderSignIn { pending, tools } = checked;
        if connector_workspace_path(&self.connection)? != pending.workspace {
            return Err(ConnectorFailure::Changed.into());
        }
        let values = if pending.values.is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([(
                API_KEY.to_owned(),
                Key::new(serde_json::to_string(&pending.values)?),
            )])
        };
        let reviewed = tools
            .iter()
            .map(|tool| {
                ReviewedConnectorTool::new(
                    pending.id.as_str(),
                    &tool.shape.name,
                    &tool.description,
                    tool.shape.kind,
                    &serde_json::json!({"input": tool.shape.input, "output": tool.shape.output}),
                )
            })
            .collect::<Vec<_>>();
        let binding = Binding {
            revision: Uuid::new_v4(),
            sign_in: None,
            browser_tools: None,
            browser_account: None,
            key_refused: false,
            folder: Some(tools),
        };
        let _writer = registry
            .with_current(&pending.plugin, || {
                self.keys.save_with(
                    &self.connection,
                    values,
                    |_, error| match error {
                        KeychainError::Locked => {
                            ConnectorFailure::KeychainLocked(error.guidance()).into()
                        }
                        _ => ConnectorFailure::KeychainUnavailable(error.guidance()).into(),
                    },
                    |tx, staged| {
                        let current = storage::read(tx, &pending.id)?;
                        if current != pending.before {
                            return Err(ConnectorFailure::Changed.into());
                        }
                        let reference = staged.get(API_KEY).map(|reference| (API_KEY, *reference));
                        storage::replace(
                            tx,
                            &pending.id,
                            &pending.plugin.revision,
                            &binding,
                            reference,
                        )?;
                        policy::review_plugin(
                            tx,
                            pending.id.as_str(),
                            &reviewed,
                            true,
                            pending.plugin.added_tools(&pending.server),
                        )?;
                        Ok(current.into_references())
                    },
                )
            })
            .map_err(|_| ConnectorFailure::Damaged)?
            .ok_or(ConnectorFailure::Changed)??;
        let server = pending
            .plugin
            .folder
            .servers
            .iter()
            .find(|server| server.name == pending.server)
            .ok_or(ConnectorFailure::Damaged)?;
        self.folder_connector_view(&pending.plugin, server)
    }

    /// Rebind the saved sign-in to an approved update. This does not read or
    /// copy its secrets. No tool is available until its new inventory is checked.
    pub fn resume_plugin_connector(
        &mut self,
        registry: &PluginRegistry,
        previous: &ApprovedPlugin,
        updated: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<bool, Error> {
        let id = ConnectorId::from_plugin(&updated.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        registry
            .with_current(updated, || {
                let _writer = keys::lock_writer(&self.connection)?;
                let tx = crate::write_scope::begin_immediate(&self.connection)?;
                policy::mark_plugin_changes(&tx, id.as_str(), updated.changed_tools(&server.name))?;
                if !updated.can_resume(previous, server) {
                    tx.commit()?;
                    return Ok(false);
                }
                let saved = storage::read(&tx, &id)?;
                if saved.address.as_deref() != Some(previous.revision.as_str()) {
                    tx.commit()?;
                    return Ok(false);
                }
                let Some(mut binding) = saved.binding else {
                    tx.commit()?;
                    return Ok(false);
                };
                if binding.key_refused || binding.folder.is_none() {
                    tx.commit()?;
                    return Ok(false);
                }
                binding.revision = Uuid::new_v4();
                binding.folder = Some(Vec::new());
                if let Some(mut program) = saved.program {
                    if program.generation != previous.generation {
                        tx.commit()?;
                        return Ok(false);
                    }
                    program.generation = updated.generation;
                    storage::replace_program(
                        &tx,
                        &id,
                        &updated.revision,
                        &binding,
                        &program,
                        &saved.program_keys,
                    )?;
                } else {
                    storage::replace(
                        &tx,
                        &id,
                        &updated.revision,
                        &binding,
                        saved.reference.map(|key| (API_KEY, key)),
                    )?;
                }
                tx.commit()?;
                Ok(true)
            })
            .map_err(|_| ConnectorFailure::Damaged)?
            .ok_or(ConnectorFailure::Changed)?
    }

    /// Load the values for an already connected online server's metadata check.
    pub fn resumed_folder_sign_in(
        &self,
        plugin: ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<PendingFolderSignIn, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let saved = storage::read(&self.connection, &id)?;
        if saved.address.as_deref() != Some(plugin.revision.as_str())
            || saved.program.is_some()
            || saved
                .binding
                .as_ref()
                .is_none_or(|binding| binding.key_refused || binding.folder.is_none())
        {
            return Err(ConnectorFailure::Changed.into());
        }
        let values = match saved.reference {
            Some(reference) => {
                let value = self
                    .keys
                    .read(reference)
                    .map_err(super::program::key_error)?;
                serde_json::from_str(&value).map_err(|_| ConnectorFailure::Damaged)?
            }
            None => BTreeMap::new(),
        };
        validate_values(server, &values)?;
        if saved != storage::read(&self.connection, &id)? {
            return Err(ConnectorFailure::Changed.into());
        }
        Ok(PendingFolderSignIn {
            workspace: connector_workspace_path(&self.connection)?,
            before: saved,
            id,
            plugin,
            server: server.name.clone(),
            values,
        })
    }

    pub fn refresh_resumed_folder_tools(
        &mut self,
        registry: &PluginRegistry,
        checked: CheckedFolderSignIn,
    ) -> Result<(), Error> {
        let CheckedFolderSignIn { pending, tools } = checked;
        if connector_workspace_path(&self.connection)? != pending.workspace {
            return Err(ConnectorFailure::Changed.into());
        }
        self.refresh_resumed_plugin_tools(
            registry,
            &pending.plugin,
            &pending.server,
            &pending.id,
            pending.before,
            tools,
        )
    }

    pub fn refresh_resumed_program_tools(
        &mut self,
        registry: &PluginRegistry,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
        revision: Uuid,
        tools: Vec<FolderTool>,
    ) -> Result<(), Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let saved = storage::read(&self.connection, &id)?;
        if saved
            .binding
            .as_ref()
            .is_none_or(|binding| binding.revision != revision)
            || saved
                .program
                .as_ref()
                .is_none_or(|program| program.generation != plugin.generation)
        {
            return Err(ConnectorFailure::Changed.into());
        }
        self.refresh_resumed_plugin_tools(registry, plugin, &server.name, &id, saved, tools)
    }

    fn refresh_resumed_plugin_tools(
        &mut self,
        registry: &PluginRegistry,
        plugin: &ApprovedPlugin,
        server: &str,
        id: &ConnectorId,
        saved: Snapshot,
        tools: Vec<FolderTool>,
    ) -> Result<(), Error> {
        registry
            .with_current(plugin, || {
                let _writer = keys::lock_writer(&self.connection)?;
                let tx = crate::write_scope::begin_immediate(&self.connection)?;
                if storage::read(&tx, id)? != saved {
                    return Err(ConnectorFailure::Changed.into());
                }
                let reviewed = tools.iter().map(|tool| {
                ReviewedConnectorTool::new(
                    id.as_str(), &tool.shape.name, &tool.description, tool.shape.kind,
                    &serde_json::json!({"input": tool.shape.input, "output": tool.shape.output}),
                )
            }).collect::<Vec<_>>();
                let mut binding = saved.binding.ok_or(ConnectorFailure::Damaged)?;
                binding.folder = Some(tools);
                if let Some(program) = saved.program {
                    storage::replace_program(
                        &tx,
                        id,
                        &plugin.revision,
                        &binding,
                        &program,
                        &saved.program_keys,
                    )?;
                } else {
                    storage::replace(
                        &tx,
                        id,
                        &plugin.revision,
                        &binding,
                        saved.reference.map(|key| (API_KEY, key)),
                    )?;
                }
                policy::review_plugin(
                    &tx,
                    id.as_str(),
                    &reviewed,
                    true,
                    plugin.added_tools(server),
                )?;
                tx.commit()?;
                Ok(())
            })
            .map_err(|_| ConnectorFailure::Damaged)?
            .ok_or(ConnectorFailure::Changed)?
    }

    pub fn disconnect_folder_connector(
        &mut self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<FolderConnectorView, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let before = storage::read(&self.connection, &id)?;
        let _writer = keys::lock_writer(&self.connection)?;
        self.keys.unlink_with(&self.connection, |tx| {
            let current = storage::read(tx, &id)?;
            if current != before {
                return Err(ConnectorFailure::Changed.into());
            }
            // A new disconnected revision prevents an in-flight Connect from
            // restoring this connection after Disconnect.
            let binding = Binding {
                revision: Uuid::new_v4(),
                sign_in: None,
                browser_tools: None,
                browser_account: None,
                key_refused: false,
                folder: None,
            };
            storage::replace(tx, &id, &plugin.revision, &binding, None)?;
            policy::forget(tx, id.as_str())?;
            Ok(((), current.into_references()))
        })?;
        self.keys.clean_pending(&self.connection);
        self.folder_connector_view(plugin, server)
    }
}

fn validate_values(server: &ServerEntry, values: &BTreeMap<String, String>) -> Result<(), Error> {
    if values.len() != server.sign_in_fields.len()
        || server.sign_in_fields.iter().any(|field| {
            values.get(&field.key).is_none_or(|value| {
                value.trim().is_empty() || value.len() > 4096 || value.chars().any(char::is_control)
            })
        })
        || serde_json::to_vec(values)?.len() > ticketd_source_sdk::VALUE_LIMIT
    {
        return Err(ConnectorFailure::Service(super::SignInError::InvalidKey).into());
    }
    Ok(())
}
