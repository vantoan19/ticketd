use std::{collections::BTreeMap, path::PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    connector_calls::{ReviewedConnectorTool, policy},
    keys::{self, Key},
    plugins::{ApprovedPlugin, PluginRegistry, ProgramPreview, ServerEntry, SignInField},
};

use super::{
    API_KEY, BROWSER_GRANT, Binding, BrowserGrant, BrowserRevocation, BrowserSignInError,
    ConnectorCredentials, ConnectorFailure, ConnectorId, PluginConnectorAccount,
    PluginConnectorSignIn, PluginConnectorStatus, ProgramAccount, ProgramConnectorSignIn, Snapshot,
    ToolShape, connector_workspace_path, contains_key, storage,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct FolderTool {
    pub shape: ToolShape,
    pub description: String,
}

/// The approved folder and most recent permission review of a saved connection.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct FolderBindingState {
    pub(super) approval: Uuid,
    pub(super) permissions: u64,
    pub(super) refresh_pending: bool,
}

impl FolderBindingState {
    pub(super) fn checked(plugin: &ApprovedPlugin) -> Self {
        Self {
            approval: plugin.generation,
            permissions: plugin.permission_generation(),
            refresh_pending: false,
        }
    }
}

impl Snapshot {
    pub(super) fn matches_folder(&self, plugin: &ApprovedPlugin) -> bool {
        self.address.as_deref() == Some(plugin.revision.as_str())
            && self.binding.as_ref().is_some_and(|binding| {
                binding.folder.is_some()
                    && binding
                        .folder_state
                        .as_ref()
                        .map_or(plugin.permission_generation() == 0, |state| {
                            state.approval == plugin.generation
                        })
            })
    }

    fn pending_rebind(&self, plugin: &ApprovedPlugin, server: &str) -> Option<Uuid> {
        let binding = self.binding.as_ref()?;
        (!binding.key_refused
            && binding.folder.is_some()
            && plugin.connector_rebinds.get(server) == Some(&binding.revision))
        .then_some(binding.revision)
    }

    pub(super) fn refresh_pending(&self) -> bool {
        self.binding.as_ref().is_some_and(|binding| {
            binding.folder_state.as_ref().map_or_else(
                // Earlier hosted bindings signaled a pending review with no
                // tools. Programs have always allowed an empty inventory.
                || self.program.is_none() && binding.folder.as_ref().is_some_and(Vec::is_empty),
                |state| state.refresh_pending,
            )
        })
    }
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

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_last_message: Option<String>,
    pub refresh_pending: bool,
    /// Device-local binding identity for matching a background refresh outcome.
    #[serde(skip)]
    pub binding_revision: Option<Uuid>,
    pub plugin_changes_pending: bool,
    pub uses_browser: bool,
    pub status: PluginConnectorStatus,
    pub account: Option<PluginConnectorAccount>,
    pub last_used_at: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_in_at: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_ended_at: Option<String>,
}

pub struct PendingFolderSignIn {
    workspace: PathBuf,
    id: ConnectorId,
    before: storage::SavedSignIn,
    plugin: ApprovedPlugin,
    server: String,
    values: BTreeMap<String, String>,
    resumed_browser: Option<ConnectorCredentials>,
}

pub struct CheckedFolderSignIn {
    pending: PendingFolderSignIn,
    tools: Vec<FolderTool>,
    browser_key: Option<Key>,
}

impl PendingFolderSignIn {
    pub fn binding_revision(&self) -> Option<Uuid> {
        self.before
            .verified()?
            .binding
            .as_ref()
            .map(|binding| binding.revision)
    }

    pub fn values(&self) -> &BTreeMap<String, String> {
        &self.values
    }

    pub fn matches(&self, plugin: &ApprovedPlugin, server: &ServerEntry) -> bool {
        self.plugin.generation == plugin.generation
            && self.plugin.revision == plugin.revision
            && self.server == server.name
            && ConnectorId::from_plugin(&plugin.folder, &server.name).as_ref() == Some(&self.id)
    }

    pub fn uses_browser(&self) -> bool {
        self.before.verified().is_some_and(|saved| {
            saved.browser && saved.address.as_deref() == Some(self.plugin.revision.as_str())
        })
    }

    pub fn resumed_browser(&self) -> Option<&ConnectorCredentials> {
        self.resumed_browser.as_ref()
    }

    pub fn check(self, tools: Vec<FolderTool>) -> Result<CheckedFolderSignIn, Error> {
        if self.uses_browser() && self.resumed_browser.is_none() {
            return Err(ConnectorFailure::UseBrowser.into());
        }
        self.checked(tools, None)
    }

    pub fn check_browser(
        self,
        grant: BrowserGrant,
        tools: Vec<FolderTool>,
    ) -> Result<CheckedFolderSignIn, Error> {
        let resource = self
            .plugin
            .folder
            .servers
            .iter()
            .find(|server| server.name == self.server)
            .and_then(ServerEntry::browser_resource)
            .ok_or(BrowserSignInError::UnexpectedReply)?;
        let projection = serde_json::to_value(&tools)?;
        let key = serde_json::to_string(&grant)?;
        if self.resumed_browser.is_some()
            || !self.values.is_empty()
            || !grant.valid_for_folder(resource)
            || grant
                .secrets()
                .any(|value| contains_key(&projection, value))
            || key.len() > ticketd_source_sdk::VALUE_LIMIT
        {
            return Err(BrowserSignInError::UnexpectedReply.into());
        }
        self.checked(tools, Some(Key::new(key)))
    }

    fn checked(
        self,
        tools: Vec<FolderTool>,
        browser_key: Option<Key>,
    ) -> Result<CheckedFolderSignIn, Error> {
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
            browser_key,
        })
    }
}

impl Snapshot {
    fn folder_binding_revision(&self, plugin: &ApprovedPlugin) -> Option<Uuid> {
        let binding = self.binding.as_ref()?;
        self.matches_folder(plugin).then_some(binding.revision)
    }
}

/// The exact connection selected before stopping its programs. No credentials
/// or Workspace borrow are held while waiting for retirement.
pub struct PendingFolderDisconnect<'a> {
    plugin: &'a ApprovedPlugin,
    server: &'a ServerEntry,
    id: ConnectorId,
    workspace: PathBuf,
    before: storage::SavedSignIn,
}

impl Workspace {
    pub fn folder_connector_view(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<FolderConnectorView, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let mut reread = true;
        let (saved, last_used_at, mut status) = loop {
            let (saved, last_used_at) = self.read(|workspace| {
                Ok((
                    storage::read_for_recovery(&workspace.connection, &id)?.into_verified(),
                    workspace.connector_last_used_at(id.as_str())?,
                ))
            })?;
            let Some(saved) = saved else {
                break (
                    Snapshot::default(),
                    last_used_at,
                    PluginConnectorStatus::SignInAgain,
                );
            };
            let status = match self.folder_view_status(plugin, server, &saved) {
                Ok(status) => status,
                Err(Error::ConnectorSignIn(ConnectorFailure::ProgramKeyMissing)) if reread => {
                    reread = false;
                    continue;
                }
                Err(Error::ConnectorSignIn(ConnectorFailure::ProgramKeyMissing)) => {
                    PluginConnectorStatus::SignInAgain
                }
                Err(Error::ConnectorSignIn(ConnectorFailure::KeychainLocked(_))) => {
                    PluginConnectorStatus::KeychainLocked
                }
                Err(_) => PluginConnectorStatus::Unavailable,
            };
            break (saved, last_used_at, status);
        };
        let current = saved.matches_folder(plugin);
        let rebind = saved.pending_rebind(plugin, &server.name);
        let uses_browser = (current || rebind.is_some()) && saved.browser;
        let refresh_pending = (current && saved.refresh_pending()) || rebind.is_some();
        if rebind.is_some()
            || (refresh_pending
                && matches!(
                    status,
                    PluginConnectorStatus::Connected | PluginConnectorStatus::SessionOnly
                ))
        {
            status = PluginConnectorStatus::Unavailable;
        }
        let host = server.hosts.first().cloned();
        let name = plugin.folder.service_name(server).to_owned();
        let (signed_in_at, ended_at) = saved
            .binding
            .as_ref()
            .filter(|_| current || rebind.is_some())
            .map_or((None, None), |binding| {
                (binding.signed_in_at.clone(), binding.ended_at.clone())
            });
        Ok(FolderConnectorView {
            id: id.as_str().into(),
            name,
            description: plugin.folder.service_description(),
            plugin_name: plugin.folder.name.clone(),
            server_name: server.name.clone(),
            plugin_display_name: plugin.folder.display_name.clone(),
            host: host.clone(),
            opens: "The service and data available to this connector.",
            reads: "Agents can use the service’s read tools without asking by default.",
            asks: "Agents ask before sending or changing anything unless you allow it.",
            sign_in: if server.sign_in_fields.is_empty() {
                PluginConnectorSignIn::NoneRequired
            } else {
                PluginConnectorSignIn::ApiKey
            },
            sign_in_fields: server.sign_in_fields.clone(),
            program: server.program.clone(),
            program_stopped: false,
            program_last_message: None,
            refresh_pending,
            binding_revision: saved.folder_binding_revision(plugin).or(rebind),
            plugin_changes_pending: false,
            uses_browser,
            status,
            account: (!uses_browser
                && (status == PluginConnectorStatus::Connected
                    || status == PluginConnectorStatus::SessionOnly))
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
            signed_in_at,
            sign_in_ended_at: ended_at.filter(|_| status == PluginConnectorStatus::SignInAgain),
        })
    }

    fn folder_view_status(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
        saved: &Snapshot,
    ) -> Result<PluginConnectorStatus, Error> {
        if !saved.matches_folder(plugin) {
            return Ok(PluginConnectorStatus::Disconnected);
        }
        if saved
            .binding
            .as_ref()
            .is_some_and(|binding| binding.key_refused)
        {
            return Ok(PluginConnectorStatus::SignInAgain);
        }
        if let Some(program) = &saved.program {
            if program.generation != plugin.generation {
                return Ok(PluginConnectorStatus::SignInAgain);
            }
            self.read_program_secrets(server, saved)?;
            return Ok(
                if saved
                    .program_keys
                    .values()
                    .any(|reference| reference.get_version() == Some(uuid::Version::Custom))
                {
                    PluginConnectorStatus::SessionOnly
                } else {
                    PluginConnectorStatus::Connected
                },
            );
        }
        Ok(if saved.reference.is_none() {
            PluginConnectorStatus::Connected
        } else {
            self.connector_status(saved)
        })
    }

    pub fn folder_connector_binding_revision(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<Option<Uuid>, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let saved = storage::read_for_recovery(&self.connection, &id)?;
        let Some(saved) = saved.verified() else {
            return Ok(None);
        };
        Ok(saved
            .folder_binding_revision(plugin)
            .or_else(|| saved.pending_rebind(plugin, &server.name)))
    }

    /// Find an interrupted refresh without accessing saved secrets.
    pub fn folder_connector_refresh_revision(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<Option<Uuid>, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let saved = storage::read_for_recovery(&self.connection, &id)?;
        let Some(saved) = saved.verified() else {
            return Ok(None);
        };
        Ok(saved.pending_rebind(plugin, &server.name).or_else(|| {
            if saved.refresh_pending() {
                saved.folder_binding_revision(plugin)
            } else {
                None
            }
        }))
    }

    pub fn folder_connector_tools(
        &self,
        id: &ConnectorId,
        approved_revision: &str,
    ) -> Result<Vec<FolderTool>, Error> {
        let saved = storage::read_for_recovery(&self.connection, id)?;
        let Some(saved) = saved.into_verified() else {
            return Ok(Vec::new());
        };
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
        let approved = plugin
            .folder
            .servers
            .iter()
            .find(|approved| approved.name == server.name && approved.remote().is_some())
            .ok_or(ConnectorFailure::Changed)?;
        validate_values(approved, &values)?;
        Ok(PendingFolderSignIn {
            workspace: connector_workspace_path(&self.connection)?,
            before: storage::read_for_recovery(&self.connection, &id)?,
            id,
            plugin,
            server: server.name.clone(),
            values,
            resumed_browser: None,
        })
    }

    pub fn complete_folder_connector_sign_in(
        &mut self,
        checked: CheckedFolderSignIn,
        registry: &PluginRegistry,
    ) -> Result<FolderConnectorView, Error> {
        self.complete_folder_connector_sign_in_if(checked, registry, || true)
    }

    pub fn complete_folder_connector_sign_in_if(
        &mut self,
        checked: CheckedFolderSignIn,
        registry: &PluginRegistry,
        allow_commit: impl FnOnce() -> bool,
    ) -> Result<FolderConnectorView, Error> {
        let CheckedFolderSignIn {
            pending,
            tools,
            browser_key,
        } = checked;
        if pending.resumed_browser.is_some()
            || connector_workspace_path(&self.connection)? != pending.workspace
        {
            return Err(ConnectorFailure::Changed.into());
        }
        let browser = browser_key.is_some();
        let field = if browser { BROWSER_GRANT } else { API_KEY };
        let values = if let Some(key) = browser_key {
            BTreeMap::from([(field.to_owned(), key)])
        } else if pending.values.is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([(
                API_KEY.to_owned(),
                Key::new(serde_json::to_string(&pending.values)?),
            )])
        };
        let reviewed = reviewed_folder_tools(&pending.id, &tools);
        let binding = Binding {
            revision: Uuid::new_v4(),
            sign_in: None,
            browser_tools: None,
            browser_account: None,
            key_refused: false,
            folder: Some(tools),
            folder_state: Some(FolderBindingState::checked(&pending.plugin)),
            signed_in_at: super::now(),
            ended_at: None,
        };
        let _writer = registry
            .with_current(&pending.plugin, || {
                self.keys.save_with(
                    &self.connection,
                    values,
                    |_, error| super::program::key_error(error),
                    |tx, staged| {
                        let current = storage::read_for_recovery(tx, &pending.id)?;
                        if current != pending.before {
                            return Err(ConnectorFailure::Changed.into());
                        }
                        let reference = staged.get(field).map(|reference| (field, *reference));
                        if !allow_commit() {
                            return Err(BrowserSignInError::Cancelled.into());
                        }
                        storage::replace(
                            tx,
                            &pending.id,
                            &pending.plugin.revision,
                            &binding,
                            reference,
                        )?;
                        let previous = current.into_verified();
                        if previous
                            .as_ref()
                            .is_some_and(|saved| browser || saved.browser)
                        {
                            policy::forget_account_grants(tx, pending.id.as_str())?;
                        }
                        review_folder_permissions(
                            tx,
                            &pending.plugin,
                            &pending.server,
                            &pending.id,
                            previous.as_ref(),
                            &reviewed,
                        )?;
                        Ok(previous.unwrap_or_default().into_references())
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

    pub(crate) fn folder_connector_rebind_candidate(
        &self,
        plugin: &ApprovedPlugin,
        server: &str,
    ) -> Result<Option<Uuid>, Error> {
        let id =
            ConnectorId::from_plugin(&plugin.folder, server).ok_or(ConnectorFailure::Damaged)?;
        let candidate = storage::read_for_recovery(&self.connection, &id)?;
        let Some(saved) = candidate.verified() else {
            return Ok(None);
        };
        let current = saved.binding.as_ref().and_then(|binding| {
            (!binding.key_refused
                && saved.matches_folder(plugin)
                && saved
                    .program
                    .as_ref()
                    .is_none_or(|program| program.generation == plugin.generation))
            .then_some(binding.revision)
        });
        Ok(current.or_else(|| saved.pending_rebind(plugin, server)))
    }

    /// Rebind only the saved sign-in recorded by this approval. No tool is
    /// available until the new inventory is checked.
    pub fn resume_plugin_connector(
        &mut self,
        registry: &PluginRegistry,
        updated: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<Option<Uuid>, Error> {
        if !updated.connector_rebinds.contains_key(&server.name) {
            return Ok(None);
        }
        let id = ConnectorId::from_plugin(&updated.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        registry
            .with_current(updated, || {
                let _writer = keys::lock_writer(&self.connection)?;
                let tx = crate::write_scope::begin_immediate(&self.connection)?;
                let saved = storage::read(&tx, &id)?;
                if saved.pending_rebind(updated, &server.name).is_none() {
                    tx.commit()?;
                    return Ok(None);
                }
                let reference = saved.credential_reference();
                let mut binding = saved.binding.ok_or(ConnectorFailure::Damaged)?;
                binding.revision = Uuid::new_v4();
                binding.folder = Some(Vec::new());
                binding.folder_state = Some(FolderBindingState {
                    approval: updated.generation,
                    permissions: binding.folder_state.map_or(0, |state| state.permissions),
                    refresh_pending: true,
                });
                if let Some(mut program) = saved.program {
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
                    storage::replace(&tx, &id, &updated.revision, &binding, reference)?;
                }
                tx.commit()?;
                Ok(Some(binding.revision))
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
        let before = storage::read_for_recovery(&self.connection, &id)?;
        let saved = before.verified().ok_or(ConnectorFailure::Damaged)?;
        if !saved.matches_folder(&plugin)
            || saved.program.is_some()
            || saved
                .binding
                .as_ref()
                .is_none_or(|binding| binding.key_refused || binding.folder.is_none())
        {
            return Err(ConnectorFailure::Changed.into());
        }
        let resumed_browser = if saved.browser {
            Some(
                self.folder_connector_credentials(&plugin, server)
                    .map_err(folder_credential_error)?,
            )
        } else {
            None
        };
        let values = match saved.reference {
            Some(reference) if !saved.browser => {
                let value = self
                    .keys
                    .read(reference)
                    .map_err(super::program::key_error)?;
                serde_json::from_str(&value).map_err(|_| ConnectorFailure::Damaged)?
            }
            _ => BTreeMap::new(),
        };
        validate_values(server, &values)?;
        if before != storage::read_for_recovery(&self.connection, &id)? {
            return Err(ConnectorFailure::Changed.into());
        }
        Ok(PendingFolderSignIn {
            workspace: connector_workspace_path(&self.connection)?,
            before,
            id,
            plugin,
            server: server.name.clone(),
            values,
            resumed_browser,
        })
    }

    pub fn refresh_resumed_folder_tools(
        &mut self,
        registry: &PluginRegistry,
        checked: CheckedFolderSignIn,
    ) -> Result<Uuid, Error> {
        let CheckedFolderSignIn {
            pending,
            tools,
            browser_key,
        } = checked;
        if browser_key.is_some() || connector_workspace_path(&self.connection)? != pending.workspace
        {
            return Err(ConnectorFailure::Changed.into());
        }
        self.refresh_resumed_plugin_tools(
            registry,
            &pending.plugin,
            &pending.server,
            pending
                .before
                .into_verified()
                .ok_or(ConnectorFailure::Damaged)?,
            tools,
            None,
        )
    }

    pub fn refresh_resumed_program_tools(
        &mut self,
        registry: &PluginRegistry,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
        sign_in: &ProgramConnectorSignIn,
        tools: Vec<FolderTool>,
        account: Option<ProgramAccount>,
    ) -> Result<Uuid, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let saved = storage::read(&self.connection, &id)?;
        let previous = saved.program.as_ref().ok_or(ConnectorFailure::Changed)?;
        if !sign_in.matches_workspace(&self.connection, &id)?
            || !saved.matches_folder(plugin)
            || saved
                .binding
                .as_ref()
                .is_none_or(|binding| binding.revision != sign_in.revision() || binding.key_refused)
            || previous.generation != plugin.generation
            || server.tickets.is_some() != account.is_some()
        {
            return Err(ConnectorFailure::Changed.into());
        }
        if let (Some(previous), Some(checked)) = (&previous.account, &account)
            && previous.id != checked.id
        {
            return Err(ConnectorFailure::ProgramAccountChanged.into());
        }
        sign_in.verify_projection(&tools, &account)?;
        self.refresh_resumed_plugin_tools(registry, plugin, &server.name, saved, tools, account)
    }

    fn refresh_resumed_plugin_tools(
        &mut self,
        registry: &PluginRegistry,
        plugin: &ApprovedPlugin,
        server: &str,
        saved: Snapshot,
        tools: Vec<FolderTool>,
        account: Option<ProgramAccount>,
    ) -> Result<Uuid, Error> {
        let id =
            ConnectorId::from_plugin(&plugin.folder, server).ok_or(ConnectorFailure::Damaged)?;
        registry
            .with_current(plugin, || {
                let _writer = keys::lock_writer(&self.connection)?;
                let tx = crate::write_scope::begin_immediate(&self.connection)?;
                if storage::read(&tx, &id)? != saved {
                    return Err(ConnectorFailure::Changed.into());
                }
                let reviewed = reviewed_folder_tools(&id, &tools);
                let reference = saved.credential_reference();
                review_folder_permissions(&tx, plugin, server, &id, Some(&saved), &reviewed)?;
                let mut binding = saved.binding.ok_or(ConnectorFailure::Damaged)?;
                binding.revision = Uuid::new_v4();
                binding.folder = Some(tools);
                binding.folder_state = Some(FolderBindingState::checked(plugin));
                if let Some(mut program) = saved.program {
                    program.account = account.or(program.account);
                    storage::replace_program(
                        &tx,
                        &id,
                        &plugin.revision,
                        &binding,
                        &program,
                        &saved.program_keys,
                    )?;
                } else {
                    storage::replace(&tx, &id, &plugin.revision, &binding, reference)?;
                }
                tx.commit()?;
                Ok(binding.revision)
            })
            .map_err(|_| ConnectorFailure::Damaged)?
            .ok_or(ConnectorFailure::Changed)?
    }

    pub fn begin_folder_disconnect<'a>(
        &self,
        plugin: &'a ApprovedPlugin,
        server: &'a ServerEntry,
    ) -> Result<PendingFolderDisconnect<'a>, Error> {
        let id = ConnectorId::from_plugin(&plugin.folder, &server.name)
            .ok_or(ConnectorFailure::Damaged)?;
        let before = storage::read_for_recovery(&self.connection, &id)?;
        if before.verified().is_some_and(|saved| {
            saved
                .binding
                .as_ref()
                .is_some_and(|binding| binding.folder.is_some())
                && !saved.matches_folder(plugin)
                && saved.pending_rebind(plugin, &server.name).is_none()
        }) {
            return Err(ConnectorFailure::Changed.into());
        }
        Ok(PendingFolderDisconnect {
            plugin,
            server,
            id,
            before,
            workspace: connector_workspace_path(&self.connection)?,
        })
    }

    pub fn complete_folder_disconnect(
        &mut self,
        pending: PendingFolderDisconnect<'_>,
        registry: &PluginRegistry,
    ) -> Result<(FolderConnectorView, Option<BrowserRevocation>), Error> {
        let PendingFolderDisconnect {
            plugin,
            server,
            id,
            workspace,
            before,
        } = pending;
        if connector_workspace_path(&self.connection)? != workspace {
            return Err(ConnectorFailure::Changed.into());
        }
        let approval = registry
            .approval_lease(plugin)
            .map_err(|_| ConnectorFailure::Damaged)?
            .ok_or(ConnectorFailure::Changed)?;
        let _writer = keys::lock_writer(&self.connection)?;
        if storage::read_for_recovery(&self.connection, &id)? != before {
            return Err(ConnectorFailure::Changed.into());
        }
        let previous = before.verified();
        let resource = plugin
            .folder
            .servers
            .iter()
            .find(|approved| approved.name == server.name)
            .and_then(ServerEntry::browser_resource)
            .filter(|_| {
                previous.is_some_and(|saved| {
                    saved.matches_folder(plugin)
                        || saved.pending_rebind(plugin, &server.name).is_some()
                })
            });
        self.keys.unlink_with(&self.connection, |tx| {
            let current = storage::read_for_recovery(tx, &id)?;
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
                folder_state: None,
                signed_in_at: None,
                ended_at: None,
            };
            storage::replace(tx, &id, &plugin.revision, &binding, None)?;
            policy::forget(tx, id.as_str())?;
            Ok((
                (),
                current
                    .into_verified()
                    .unwrap_or_default()
                    .into_references(),
            ))
        })?;
        drop(approval);
        let revoke = previous.and_then(|saved| {
            let value = self.keys.clean_pending_for_disconnect(
                &self.connection,
                saved
                    .reference
                    .filter(|_| saved.browser && resource.is_some()),
            )?;
            let resource = resource?;
            let grant = super::StoredBrowserGrant::parse(value.expose()).ok()?.grant;
            grant
                .valid_for_folder(resource)
                .then(|| BrowserRevocation::new(resource.to_owned(), grant))
                .flatten()
        });
        Ok((self.folder_connector_view(plugin, server)?, revoke))
    }
}

pub(super) fn review_folder_permissions(
    db: &rusqlite::Connection,
    plugin: &ApprovedPlugin,
    server: &str,
    id: &ConnectorId,
    saved: Option<&Snapshot>,
    reviewed: &[ReviewedConnectorTool],
) -> Result<(), Error> {
    if saved.is_none() {
        policy::require_account_review(db, id.as_str())?;
    }
    let previous = saved
        .and_then(|snapshot| snapshot.binding.as_ref())
        .and_then(|binding| binding.folder_state.as_ref())
        .map_or(0, |state| state.permissions);
    let (connection, mut tools) = plugin.permission_changes_since(server, previous);
    policy::mark_plugin_changes(db, id.as_str(), connection, &tools)?;
    tools.extend_from_slice(plugin.added_tools(server));
    // A prior successful sign-in may have listed zero tools. Its binding
    // survives a pending refresh even when there are no policy rows.
    // None denotes a damaged snapshot. A fresh connection has a verified
    // empty snapshot. Only the latter can receive first-use defaults.
    let connected = saved.is_none_or(|snapshot| {
        snapshot
            .binding
            .as_ref()
            .is_some_and(|binding| binding.folder.is_some())
    });
    policy::review_plugin(db, id.as_str(), reviewed, true, |name| {
        connected || tools.iter().any(|added| added == name)
    })?;
    Ok(())
}

fn folder_credential_error(error: super::ConnectorCredentialError) -> ConnectorFailure {
    use super::ConnectorCredentialError;
    match error {
        ConnectorCredentialError::Disconnected => ConnectorFailure::Changed,
        ConnectorCredentialError::SignInAgain => ConnectorFailure::ProgramKeyMissing,
        ConnectorCredentialError::NotNow(guidance) => {
            ConnectorFailure::KeychainUnavailable(guidance)
        }
    }
}

pub(super) fn reviewed_folder_tools(
    id: &ConnectorId,
    tools: &[FolderTool],
) -> Vec<ReviewedConnectorTool> {
    tools
        .iter()
        .map(|tool| {
            ReviewedConnectorTool::new(
                id.as_str(),
                &tool.shape.name,
                &tool.description,
                tool.shape.kind,
                &serde_json::json!({"input": tool.shape.input, "output": tool.shape.output}),
            )
        })
        .collect()
}

pub(super) fn validate_values(
    server: &ServerEntry,
    values: &BTreeMap<String, String>,
) -> Result<(), Error> {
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
