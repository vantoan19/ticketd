//! Program connectors keep each key separately so an explicitly chosen
//! ticket source can share its reference without copying the key.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Duration};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    connector_calls::ReviewedConnectorTool,
    keys::{Key, KeychainError, References},
    plugins::{
        ApprovedPlugin, Given, PluginRegistry, Program, ServerEntry, programs::BindingCurrent,
    },
    source::SourceError,
};

use super::{
    Binding, ConnectorFailure, ConnectorId, FolderConnectorView, FolderTool, SignInError, Snapshot,
    connector_workspace_path, contains_key, storage,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct ProgramAccount {
    pub id: String,
    pub name: String,
}

impl ProgramAccount {
    pub async fn check(program: &Program) -> Result<Self, SourceError> {
        crate::source::plugin_tickets::check_account(program).await
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct ProgramBinding {
    pub(super) generation: Uuid,
    pub(super) settings: BTreeMap<String, String>,
    pub(super) account: Option<ProgramAccount>,
}

pub struct ProgramConnectorSignIn {
    workspace: PathBuf,
    connector: ConnectorId,
    generation: Uuid,
    settings: BTreeMap<String, String>,
    secrets: BTreeMap<String, String>,
    revision: Uuid,
}

impl ProgramConnectorSignIn {
    pub fn given(&self) -> Given<'_> {
        Given {
            settings: &self.settings,
            secrets: &self.secrets,
        }
    }

    pub fn revision(&self) -> Uuid {
        self.revision
    }

    pub(crate) fn matches_approval(&self, plugin: &ApprovedPlugin, server: &str) -> bool {
        self.generation == plugin.generation
            && ConnectorId::from_plugin(&plugin.folder, server).as_ref() == Some(&self.connector)
    }

    pub(crate) fn binding_current(&self) -> BindingCurrent {
        program_binding_current(
            self.workspace.clone(),
            self.connector.clone(),
            self.revision,
            self.generation,
        )
    }

    pub(super) fn matches_workspace(
        &self,
        db: &Connection,
        connector: &ConnectorId,
    ) -> Result<bool, Error> {
        Ok(&self.connector == connector && self.workspace == connector_workspace_path(db)?)
    }

    pub(super) fn verify_projection(
        &self,
        tools: &[FolderTool],
        account: &Option<ProgramAccount>,
    ) -> Result<(), Error> {
        verify_program_projection(tools, account, self.secrets.values())
    }
}

pub struct PendingProgramSignIn {
    workspace: PathBuf,
    id: ConnectorId,
    before: Snapshot,
    plugin: ApprovedPlugin,
    server: String,
    settings: BTreeMap<String, String>,
    secrets: BTreeMap<String, String>,
    origin: Option<crate::source::SharedSourceOrigin>,
}

impl PendingProgramSignIn {
    pub(crate) fn approved_server(&self) -> (&ApprovedPlugin, &str) {
        (&self.plugin, &self.server)
    }

    pub(crate) fn source_binding(&self) -> Option<(String, BindingCurrent)> {
        self.origin.as_ref().map(|origin| {
            (
                origin.id().to_owned(),
                origin.binding_current(self.workspace.clone()),
            )
        })
    }

    pub fn given(&self) -> Given<'_> {
        Given {
            settings: &self.settings,
            secrets: &self.secrets,
        }
    }
}

fn program_binding_current(
    workspace: PathBuf,
    connector: ConnectorId,
    revision: Uuid,
    generation: Uuid,
) -> BindingCurrent {
    Arc::new(move || {
        crate::workspace_storage::try_open_current(
            &workspace,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
            Duration::from_millis(100),
        )
        .and_then(|current| storage::read(current.connection(), &connector))
        .is_ok_and(|saved| {
            saved
                .program
                .is_some_and(|program| program.generation == generation)
                && saved
                    .binding
                    .is_some_and(|binding| binding.revision == revision && !binding.key_refused)
        })
    })
}

/// Exact credential authorization offered by a program connector. The source
/// workflow rechecks this snapshot immediately before linking the references.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SharedProgramOrigin {
    id: ConnectorId,
    before: Snapshot,
}

impl SharedProgramOrigin {
    pub(crate) fn revision(&self) -> Uuid {
        self.before
            .binding
            .as_ref()
            .map_or(Uuid::nil(), |binding| binding.revision)
    }

    pub(crate) fn binding_current(&self, workspace: &Workspace) -> Result<BindingCurrent, Error> {
        Ok(program_binding_current(
            connector_workspace_path(&workspace.connection)?,
            self.id.clone(),
            self.revision(),
            self.before
                .program
                .as_ref()
                .ok_or(ConnectorFailure::Damaged)?
                .generation,
        ))
    }

    pub(crate) fn account(&self) -> Option<&ProgramAccount> {
        self.before.program.as_ref()?.account.as_ref()
    }

    pub(crate) fn settings(&self) -> Option<&BTreeMap<String, String>> {
        Some(&self.before.program.as_ref()?.settings)
    }

    pub(crate) fn references(&self) -> &References {
        &self.before.program_keys
    }

    pub(crate) fn recheck(&self, db: &Connection) -> Result<(), Error> {
        if storage::read(db, &self.id)? != self.before {
            return Err(ConnectorFailure::Changed.into());
        }
        Ok(())
    }
}

pub(super) fn key_error(error: KeychainError) -> Error {
    match error {
        KeychainError::Locked => ConnectorFailure::KeychainLocked(error.guidance()),
        KeychainError::Missing | KeychainError::Failed => {
            ConnectorFailure::KeychainUnavailable(error.guidance())
        }
        #[cfg(any(target_os = "linux", test))]
        KeychainError::Unavailable => ConnectorFailure::KeychainUnavailable(error.guidance()),
    }
    .into()
}

fn verify_program_projection<'a>(
    tools: &[FolderTool],
    account: &Option<ProgramAccount>,
    mut secrets: impl Iterator<Item = &'a String>,
) -> Result<(), Error> {
    let projection = serde_json::to_value((tools, account))?;
    if serde_json::to_vec(&projection)?.len() > 2 * 1024 * 1024
        || secrets.any(|secret| contains_key(&projection, secret))
    {
        return Err(ConnectorFailure::Service(SignInError::UnexpectedReply).into());
    }
    Ok(())
}

fn current_snapshot(plugin: &ApprovedPlugin, saved: &Snapshot) -> bool {
    saved.matches_folder(plugin)
        && saved
            .program
            .as_ref()
            .is_some_and(|program| program.generation == plugin.generation)
        && saved
            .binding
            .as_ref()
            .is_some_and(|binding| !binding.key_refused && binding.folder.is_some())
}

impl Workspace {
    pub fn begin_program_connector_sign_in(
        &self,
        plugin: ApprovedPlugin,
        server: &ServerEntry,
        values: BTreeMap<String, String>,
    ) -> Result<PendingProgramSignIn, Error> {
        self.begin_program_sign_in(plugin, server, values, None)
    }

    pub(crate) fn begin_program_sign_in(
        &self,
        plugin: ApprovedPlugin,
        server: &ServerEntry,
        mut values: BTreeMap<String, String>,
        origin: Option<crate::source::SharedSourceOrigin>,
    ) -> Result<PendingProgramSignIn, Error> {
        if server.program().is_none()
            || values.len() != server.sign_in_fields.len()
            || server.sign_in_fields.iter().any(|field| {
                values.get(&field.key).is_none_or(|value| {
                    value.trim().is_empty()
                        || value.len() > 4096
                        || value.chars().any(char::is_control)
                })
            })
            || serde_json::to_vec(&values)?.len() > ticketd_source_sdk::VALUE_LIMIT
        {
            return Err(ConnectorFailure::Service(SignInError::InvalidKey).into());
        }

        let secrets = server
            .sign_in_fields
            .iter()
            .filter(|field| field.secret)
            .filter_map(|field| {
                values
                    .remove(&field.key)
                    .map(|value| (field.key.clone(), value))
            })
            .collect();
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        Ok(PendingProgramSignIn {
            workspace: connector_workspace_path(&self.connection)?,
            before: storage::read(&self.connection, &id)?,
            plugin,
            server: server.name.clone(),
            id,
            settings: values
                .into_iter()
                .map(|(field, value)| (field, value.trim().to_owned()))
                .collect(),
            secrets,
            origin,
        })
    }

    pub fn complete_program_connector_sign_in(
        &mut self,
        pending: PendingProgramSignIn,
        registry: &PluginRegistry,
        tools: Vec<FolderTool>,
        account: Option<ProgramAccount>,
    ) -> Result<FolderConnectorView, Error> {
        if connector_workspace_path(&self.connection)? != pending.workspace {
            return Err(ConnectorFailure::Changed.into());
        }
        verify_program_projection(&tools, &account, pending.secrets.values())?;
        let server = pending
            .plugin
            .folder
            .servers
            .iter()
            .find(|server| server.name == pending.server)
            .ok_or(ConnectorFailure::Damaged)?;
        if server.tickets.is_some() != account.is_some()
            || pending.origin.as_ref().is_some_and(|origin| {
                account
                    .as_ref()
                    .is_none_or(|account| account.id != origin.account_id())
            })
        {
            return Err(ConnectorFailure::Changed.into());
        }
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
            folder_state: Some(super::folder::FolderBindingState::checked(&pending.plugin)),
        };
        let program = ProgramBinding {
            generation: pending.plugin.generation,
            settings: pending.settings,
            account,
        };
        let typed = if pending.origin.is_some() {
            BTreeMap::new()
        } else {
            pending
                .secrets
                .into_iter()
                .map(|(field, value)| (field, Key::new(value)))
                .collect()
        };
        let _writer = registry
            .with_current(&pending.plugin, || {
                self.keys.save_with(
                    &self.connection,
                    typed,
                    |_, error| key_error(error),
                    |tx, staged| {
                        let current = storage::read(tx, &pending.id)?;
                        if current != pending.before {
                            return Err(ConnectorFailure::Changed.into());
                        }
                        let references = match &pending.origin {
                            Some(origin) => {
                                origin.recheck(tx)?;
                                origin.references()
                            }
                            None => staged,
                        };
                        storage::replace_program(
                            tx,
                            &pending.id,
                            &pending.plugin.revision,
                            &binding,
                            &program,
                            references,
                        )?;
                        super::folder::review_folder_permissions(
                            tx,
                            &pending.plugin,
                            &pending.server,
                            &pending.id,
                            &current,
                            &reviewed,
                        )?;
                        Ok(current.into_references())
                    },
                )
            })
            .map_err(|_| ConnectorFailure::Damaged)?
            .ok_or(ConnectorFailure::Changed)??;
        self.keys.clean_pending(&self.connection);
        self.folder_connector_view(&pending.plugin, server)
    }

    pub fn program_connector_revision(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<Uuid, Error> {
        let (_, saved) = self.program_connector_snapshot(plugin, server)?;
        Ok(saved.binding.ok_or(ConnectorFailure::Damaged)?.revision)
    }

    pub fn program_connector_sign_in(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<ProgramConnectorSignIn, Error> {
        match self.read_program_sign_in(plugin, server) {
            Err(Error::ConnectorSignIn(ConnectorFailure::ProgramKeyMissing)) => {
                self.read_program_sign_in(plugin, server)
            }
            result => result,
        }
    }

    fn read_program_sign_in(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<ProgramConnectorSignIn, Error> {
        let (connector, saved) =
            self.read(|workspace| workspace.program_connector_snapshot(plugin, server))?;
        let secrets = self.read_program_secrets(server, &saved)?;
        let program = saved.program.ok_or(ConnectorFailure::Damaged)?;
        Ok(ProgramConnectorSignIn {
            workspace: connector_workspace_path(&self.connection)?,
            connector,
            generation: program.generation,
            settings: program.settings,
            secrets,
            revision: saved.binding.ok_or(ConnectorFailure::Damaged)?.revision,
        })
    }

    pub(super) fn read_program_secrets(
        &self,
        server: &ServerEntry,
        saved: &Snapshot,
    ) -> Result<BTreeMap<String, String>, Error> {
        let mut secrets = BTreeMap::new();
        for field in server.sign_in_fields.iter().filter(|field| field.secret) {
            let reference = saved
                .program_keys
                .get(&field.key)
                .ok_or(ConnectorFailure::ProgramKeyMissing)?;
            let value = self.keys.read(*reference).map_err(|error| match error {
                KeychainError::Missing => ConnectorFailure::ProgramKeyMissing.into(),
                KeychainError::Locked | KeychainError::Failed => key_error(error),
                #[cfg(any(target_os = "linux", test))]
                KeychainError::Unavailable => key_error(error),
            })?;
            secrets.insert(field.key.clone(), value);
        }
        Ok(secrets)
    }

    fn program_connector_snapshot(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<(ConnectorId, Snapshot), Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let saved = storage::read(&self.connection, &id)?;
        if !current_snapshot(plugin, &saved) {
            return Err(ConnectorFailure::Changed.into());
        }
        Ok((id, saved))
    }

    pub(crate) fn shared_program_origin(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<SharedProgramOrigin, Error> {
        let (id, before) = self.program_connector_snapshot(plugin, server)?;
        if before.refresh_pending() {
            return Err(ConnectorFailure::Changed.into());
        }
        Ok(SharedProgramOrigin { id, before })
    }
}
