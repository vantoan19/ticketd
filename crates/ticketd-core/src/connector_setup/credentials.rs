use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    keys::{self, KeychainError, Keys},
    plugins::{ApprovedPlugin, ServerEntry},
    workspace_storage,
};

use super::{BrowserGrant, ConnectorId, ToolShape, connector_workspace_path, storage};

pub(super) mod oauth;

const RETRY_LATER: ConnectorCredentialError =
    ConnectorCredentialError::NotNow("Could not renew the browser sign-in. Try again shortly.");
const SIGN_IN_BUSY: ConnectorCredentialError = ConnectorCredentialError::NotNow(
    "Another ticketd may be updating the browser sign-in. Try again.",
);
pub(crate) const BINDING_UNAVAILABLE: ConnectorCredentialError =
    ConnectorCredentialError::NotNow("Could not read the saved connection. Try again.");

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ConnectorCredentialError {
    #[error("Connect this service in Settings → Plugins.")]
    Disconnected,
    #[error("Sign in again in Settings → Plugins.")]
    SignInAgain,
    #[error("{0}")]
    NotNow(&'static str),
}

impl From<KeychainError> for ConnectorCredentialError {
    fn from(error: KeychainError) -> Self {
        match error {
            KeychainError::Missing => Self::SignInAgain,
            KeychainError::Locked | KeychainError::Failed => Self::NotNow(error.guidance()),
            #[cfg(any(target_os = "linux", test))]
            KeychainError::Unavailable => Self::NotNow(error.guidance()),
        }
    }
}

/// The credential for one call. Retain it with its transport until all calls
/// already using that transport have completed.
pub struct ConnectorCredential {
    reference: Option<Uuid>,
    value: CredentialValue,
}

enum CredentialValue {
    Pasted(String),
    Folder(BTreeMap<String, String>),
    Browser(BrowserGrant),
}

impl ConnectorCredential {
    pub fn access_token(&self) -> &str {
        match &self.value {
            CredentialValue::Pasted(key) => key,
            CredentialValue::Folder(_) => "",
            CredentialValue::Browser(grant) => &grant.access_token,
        }
    }

    pub fn folder_value(&self, key: &str) -> Option<&str> {
        match &self.value {
            CredentialValue::Folder(values) => values.get(key).map(String::as_str),
            CredentialValue::Pasted(_) | CredentialValue::Browser(_) => None,
        }
    }

    pub fn browser(&self) -> bool {
        matches!(&self.value, CredentialValue::Browser(_))
    }

    /// A hosted line can only be reused for the same sign-in material.
    pub fn same_transport_key(&self, other: &Self) -> bool {
        self.reference == other.reference
            && match (&self.value, &other.value) {
                (CredentialValue::Pasted(first), CredentialValue::Pasted(second)) => {
                    first == second
                }
                (CredentialValue::Folder(first), CredentialValue::Folder(second)) => {
                    first == second
                }
                (CredentialValue::Browser(first), CredentialValue::Browser(second)) => {
                    first.access_token == second.access_token
                        && first.refresh_token == second.refresh_token
                        && first.client_secret == second.client_secret
                }
                (
                    CredentialValue::Pasted(_),
                    CredentialValue::Folder(_) | CredentialValue::Browser(_),
                )
                | (
                    CredentialValue::Folder(_),
                    CredentialValue::Pasted(_) | CredentialValue::Browser(_),
                )
                | (
                    CredentialValue::Browser(_),
                    CredentialValue::Pasted(_) | CredentialValue::Folder(_),
                ) => false,
            }
    }

    pub fn folder_browser_token(&self, resource: &str) -> Option<&str> {
        match &self.value {
            CredentialValue::Browser(grant) => grant
                .valid_for_folder(resource)
                .then_some(grant.access_token.as_str()),
            CredentialValue::Pasted(_) | CredentialValue::Folder(_) => None,
        }
    }

    /// Include every secret in answer rejection and transport redaction.
    pub fn secrets(&self) -> impl Iterator<Item = &str> {
        let (refresh, client) = match &self.value {
            CredentialValue::Pasted(_) | CredentialValue::Folder(_) => (None, None),
            CredentialValue::Browser(grant) => (
                grant.refresh_token.as_deref(),
                grant.client_secret.as_deref(),
            ),
        };
        [Some(self.access_token()), refresh, client]
            .into_iter()
            .flatten()
            .chain(
                match &self.value {
                    CredentialValue::Folder(values) => Some(values.values().map(String::as_str)),
                    CredentialValue::Pasted(_) | CredentialValue::Browser(_) => None,
                }
                .into_iter()
                .flatten(),
            )
    }
}

/// An address-bound state captured under the Workspace guard. Keychain and
/// provider I/O must happen after dropping that guard.
pub struct ConnectorCredentials {
    connector: ConnectorId,
    keys: Keys,
    workspace: PathBuf,
    address: String,
    revision: Uuid,
    reference: Option<Uuid>,
    browser: bool,
    browser_resource: Option<String>,
    folder: bool,
    tools: Vec<ToolShape>,
    browser_workspace_id: Option<String>,
}

impl Workspace {
    pub fn connector_tool_inventory(
        &self,
        connector: impl Into<ConnectorId>,
        address: &str,
    ) -> Result<Option<Vec<ToolShape>>, Error> {
        let saved = storage::read(&self.connection, &connector.into())?;
        Ok(saved
            .binding
            .filter(|binding| {
                saved.address.as_deref() == Some(address)
                    && (saved.reference.is_some() || binding.folder.is_some())
            })
            .and_then(super::Binding::inventory))
    }

    pub fn connector_credentials(
        &self,
        connector: impl Into<ConnectorId>,
        address: &str,
    ) -> Result<ConnectorCredentials, ConnectorCredentialError> {
        self.credentials_for(connector.into(), address, None, None)
    }

    pub fn folder_connector_credentials(
        &self,
        plugin: &ApprovedPlugin,
        server: &ServerEntry,
    ) -> Result<ConnectorCredentials, ConnectorCredentialError> {
        let entry = plugin
            .folder
            .servers
            .iter()
            .find(|approved| approved.name == server.name)
            .ok_or(BINDING_UNAVAILABLE)?;
        let id =
            ConnectorId::from_plugin(&plugin.folder, &entry.name).ok_or(BINDING_UNAVAILABLE)?;
        self.credentials_for(id, &plugin.revision, entry.browser_resource(), Some(plugin))
    }

    fn credentials_for(
        &self,
        connector: ConnectorId,
        address: &str,
        browser_resource: Option<&str>,
        plugin: Option<&ApprovedPlugin>,
    ) -> Result<ConnectorCredentials, ConnectorCredentialError> {
        let saved = storage::read(&self.connection, &connector).map_err(|_| BINDING_UNAVAILABLE)?;
        if plugin.is_some_and(|plugin| !saved.matches_folder(plugin)) {
            return Err(ConnectorCredentialError::Disconnected);
        }
        let Some(binding) = saved.binding else {
            return Err(ConnectorCredentialError::Disconnected);
        };
        let folder = binding.folder.is_some();
        let reference = saved.reference;
        if reference.is_none() && !folder {
            return Err(ConnectorCredentialError::Disconnected);
        }
        if saved.address.as_deref() != Some(address) {
            return Err(ConnectorCredentialError::SignInAgain);
        }
        if binding.key_refused || saved.browser && folder && browser_resource.is_none() {
            return Err(ConnectorCredentialError::SignInAgain);
        }
        let revision = binding.revision;
        let browser_workspace_id = binding
            .browser_account
            .as_ref()
            .map(|account| account.workspace_id.clone());
        let tools = binding.inventory().ok_or(BINDING_UNAVAILABLE)?;
        Ok(ConnectorCredentials {
            connector,
            keys: self.keys.clone(),
            workspace: connector_workspace_path(&self.connection)
                .map_err(|_| BINDING_UNAVAILABLE)?,
            address: address.into(),
            revision,
            reference,
            browser: saved.browser,
            browser_resource: browser_resource.map(str::to_owned),
            folder,
            tools,
            browser_workspace_id,
        })
    }
}

impl ConnectorCredentials {
    pub fn connector(&self) -> &ConnectorId {
        &self.connector
    }

    pub fn tools(&self) -> &[ToolShape] {
        &self.tools
    }

    pub fn browser_workspace_id(&self) -> Option<&str> {
        self.browser_workspace_id.as_deref()
    }

    /// An authenticated session probe proved that this grant can no longer be
    /// used. Do not retire a replacement installed during the probe.
    pub fn end_browser_sign_in(
        &self,
        previous: &ConnectorCredential,
    ) -> Result<(), ConnectorCredentialError> {
        if !self.browser || previous.reference != self.reference {
            return Err(ConnectorCredentialError::SignInAgain);
        }
        let reference = self
            .reference
            .ok_or(ConnectorCredentialError::SignInAgain)?;
        let entry = keys::lock_entry(&self.workspace, reference, keys::BROWSER_ENTRY_WAIT)
            .map_err(|_| RETRY_LATER)?;
        self.check_current()?;
        let mut stored = self.stored_browser(reference)?;
        if previous.access_token() != stored.grant.access_token {
            return Err(RETRY_LATER);
        }
        stored.ended = true;
        self.store(reference, &stored)?;
        drop(entry);
        self.note_ended();
        Ok(())
    }

    /// Settings shows when a browser sign-in ended. A failed write only leaves
    /// the date out, because the saved grant already requires a new sign-in.
    fn note_ended(&self) {
        let noted = workspace_storage::try_open_current(
            &self.workspace,
            OpenFlags::SQLITE_OPEN_READ_WRITE,
            Duration::from_millis(100),
        )
        .and_then(|current| {
            crate::write_scope::run(current.connection(), |tx| {
                let saved = storage::read(tx, &self.connector)?;
                if !self.matches(&saved) {
                    return Ok(());
                }
                let Some(mut binding) = saved.binding.filter(|binding| binding.ended_at.is_none())
                else {
                    return Ok(());
                };
                binding.ended_at = super::now();
                storage::update_binding(tx, &self.connector, &binding)
            })
        });
        if let Err(error) = noted {
            tracing::debug!(
                error_kind = error.kind().code(),
                "could not note the end of a sign-in"
            );
        }
    }

    pub fn revision(&self) -> Uuid {
        self.revision
    }

    /// Recheck the revision and destination before dispatch or retry.
    pub fn check_current(&self) -> Result<(), ConnectorCredentialError> {
        let current = workspace_storage::try_open_current(
            &self.workspace,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
            Duration::ZERO,
        )
        .map_err(|_| BINDING_UNAVAILABLE)?;
        self.check_on(current.connection())
    }

    /// Guard setup and diagnostic requests which do not have tool policy.
    pub fn dispatch_current<T>(
        &self,
        effect: impl FnOnce() -> T,
    ) -> Result<T, ConnectorCredentialError> {
        let current = workspace_storage::try_open_current(
            &self.workspace,
            OpenFlags::SQLITE_OPEN_READ_WRITE,
            Duration::from_millis(100),
        )
        .map_err(|_| BINDING_UNAVAILABLE)?;
        let mut binding = Ok(());
        let dispatched = crate::dispatch::with_current(
            current.connection(),
            |db| {
                binding = self.check_on(db);
                Ok(binding.is_ok())
            },
            effect,
        );
        binding?;
        dispatched
            .map_err(|_| BINDING_UNAVAILABLE)?
            .ok_or(BINDING_UNAVAILABLE)
    }

    /// Validate inside an existing database fence without opening a second connection.
    pub(crate) fn check_on(&self, db: &Connection) -> Result<(), ConnectorCredentialError> {
        let current = storage::read(db, &self.connector).map_err(|_| BINDING_UNAVAILABLE)?;
        if self.matches(&current) {
            Ok(())
        } else {
            Err(ConnectorCredentialError::SignInAgain)
        }
    }

    /// Runs on a blocking thread so cancellation cannot discard a rotation.
    pub fn read(&self) -> Result<ConnectorCredential, ConnectorCredentialError> {
        self.read_after(None)
    }

    /// Diagnostic checks do not renew, refuse or remove a saved sign-in.
    pub fn read_for_check(&self) -> Result<ConnectorCredential, ConnectorCredentialError> {
        if !self.browser {
            return self.read();
        }
        self.check_current()?;
        let reference = self.reference.ok_or(BINDING_UNAVAILABLE)?;
        // A check cannot diagnose an older grant while another caller is
        // rotating it. Return a retryable result without waiting on the service.
        let _entry = keys::lock_entry(&self.workspace, reference, Duration::ZERO)
            .map_err(|_| SIGN_IN_BUSY)?;
        self.check_current()?;
        let stored = self.stored_browser(reference);
        self.check_current()?;
        let stored = stored?;
        if stored.ended || stored.access_refused || !access_valid_for(&stored.grant, unix_now(), 0)
        {
            return Err(ConnectorCredentialError::SignInAgain);
        }
        Ok(ConnectorCredential {
            reference: Some(reference),
            value: CredentialValue::Browser(stored.grant),
        })
    }

    /// Called after proven transport authentication refusal. A caller may
    /// retry a read once with the result. A change must never be retried here.
    pub fn refused(
        &self,
        previous: &ConnectorCredential,
    ) -> Result<ConnectorCredential, ConnectorCredentialError> {
        if previous.reference != self.reference {
            return Err(ConnectorCredentialError::SignInAgain);
        }
        if !self.browser {
            self.record_refusal(None)?;
            return Err(ConnectorCredentialError::SignInAgain);
        }
        self.read_after(Some(previous.access_token()))
    }

    fn matches(&self, current: &super::Snapshot) -> bool {
        current.reference == self.reference
            && current.address.as_deref() == Some(&self.address)
            && current
                .binding
                .as_ref()
                .is_some_and(|binding| binding.revision == self.revision && !binding.key_refused)
    }

    /// Persist an explicit plugin authentication fault for the binding that
    /// received it. An older browser token cannot retire a rotated token.
    pub fn record_folder_sign_in_refusal(
        &self,
        previous: Option<&ConnectorCredential>,
    ) -> Result<bool, ConnectorCredentialError> {
        if !self.folder {
            return Err(BINDING_UNAVAILABLE);
        }
        self.record_refusal(previous)
    }

    fn record_refusal(
        &self,
        previous: Option<&ConnectorCredential>,
    ) -> Result<bool, ConnectorCredentialError> {
        let guard = crate::MigrationGuard::from_environment();
        let workspace = Workspace::open_within(
            &self.workspace,
            crate::OpenOptions {
                create: false,
                keys: self.keys.clone(),
                ..crate::OpenOptions::new(&guard)
            },
        )
        .map_err(|_| BINDING_UNAVAILABLE)?;
        let db = &workspace.connection;
        let _writer = keys::lock_writer(db).map_err(|_| BINDING_UNAVAILABLE)?;
        let _entry = if self.browser {
            let (Some(reference), Some(previous)) = (self.reference, previous) else {
                return Err(BINDING_UNAVAILABLE);
            };
            if previous.reference != Some(reference) {
                return Ok(false);
            }
            let entry = keys::lock_entry(&self.workspace, reference, Duration::ZERO)
                .map_err(|_| SIGN_IN_BUSY)?;
            match self.check_current() {
                Ok(()) => {}
                Err(
                    ConnectorCredentialError::SignInAgain | ConnectorCredentialError::Disconnected,
                ) => {
                    return Ok(false);
                }
                Err(error) => return Err(error),
            }
            if previous.access_token() != self.stored_browser(reference)?.grant.access_token {
                return Ok(false);
            }
            Some(entry)
        } else {
            None
        };
        crate::write_scope::run(db, |tx| {
            let current = storage::read(tx, &self.connector)?;
            if !self.matches(&current) {
                return Ok(false);
            }
            let mut binding = current.binding.ok_or(super::ConnectorFailure::Damaged)?;
            binding.key_refused = true;
            binding.ended_at = super::now();
            binding.revision = Uuid::new_v4();
            // Ticket sources may own the same references. The connector's
            // refusal changes only its binding and keeps every owner intact.
            storage::record_refusal(tx, &self.connector, &binding)?;
            Ok(true)
        })
        .map_err(|_| BINDING_UNAVAILABLE)
    }

    fn read_after(
        &self,
        refused: Option<&str>,
    ) -> Result<ConnectorCredential, ConnectorCredentialError> {
        self.check_current()?;
        let result = match self.reference {
            Some(reference) if self.browser => self
                .read_browser(reference, refused)
                .map(CredentialValue::Browser),
            Some(reference) if self.folder => self
                .keys
                .read(reference)
                .map_err(ConnectorCredentialError::from)
                .and_then(|value| {
                    serde_json::from_str(&value)
                        .map(CredentialValue::Folder)
                        .map_err(|_| BINDING_UNAVAILABLE)
                }),
            Some(reference) => self
                .keys
                .read(reference)
                .map(CredentialValue::Pasted)
                .map_err(Into::into),
            None if self.folder => Ok(CredentialValue::Folder(BTreeMap::new())),
            None => Err(BINDING_UNAVAILABLE),
        };
        // Catch Disconnect or replacement while waiting on the keychain or
        // provider, including when the old keychain reference disappeared.
        self.check_current()?;
        if self.browser && matches!(result, Err(ConnectorCredentialError::SignInAgain)) {
            self.note_ended();
        }
        result.map(|value| ConnectorCredential {
            reference: self.reference,
            value,
        })
    }

    fn read_browser(
        &self,
        reference: Uuid,
        refused: Option<&str>,
    ) -> Result<BrowserGrant, ConnectorCredentialError> {
        // Until keychain replacement has been verified on each platform,
        // serialize reads with in-place replacement as well as renewal.
        let _entry = keys::lock_entry(&self.workspace, reference, keys::BROWSER_ENTRY_WAIT)
            .map_err(|_| SIGN_IN_BUSY)?;
        self.check_current()?;
        let mut stored = self.stored_browser(reference)?;
        if stored.ended {
            return Err(ConnectorCredentialError::SignInAgain);
        }
        if !stored.access_refused
            && refused.is_some_and(|previous| previous == stored.grant.access_token)
        {
            stored.access_refused = true;
            self.store(reference, &stored)?;
        }
        let grant = &stored.grant;
        let now = unix_now();
        let still_valid = access_valid_for(grant, now, 0);
        if !stored.access_refused
            && (refused.is_some() && still_valid || access_valid_for(grant, now, 60))
        {
            return Ok(stored.grant);
        }
        if grant.refresh_token.is_none() {
            return if !stored.access_refused && still_valid {
                Ok(stored.grant)
            } else {
                Err(ConnectorCredentialError::SignInAgain)
            };
        }
        let resource = self.browser_resource.as_deref().unwrap_or(&self.address);
        // A provider may consume the old refresh token before replying. Mark
        // the stored grant unusable before sending it so a lost response or
        // failed replacement cannot make it reusable after reopening.
        stored.ended = true;
        self.store(reference, &stored)?;
        match oauth::refresh(resource, &stored.grant) {
            Ok(rotated) => {
                let grant = &mut stored.grant;
                stored.access_refused &= rotated.access_token == grant.access_token;
                grant.access_token = rotated.access_token;
                if let Some(refresh_token) = rotated.refresh_token {
                    grant.refresh_token = Some(refresh_token);
                }
                grant.expires_at = rotated
                    .expires_in
                    .and_then(|lifetime| unix_now().checked_add(lifetime));
                self.finish_rotation(reference, &mut stored)?;
                if stored.access_refused || !access_valid_for(&stored.grant, unix_now(), 0) {
                    return Err(RETRY_LATER);
                }
                Ok(stored.grant)
            }
            Err(oauth::RefreshError::InvalidGrant) => {
                // If deletion fails, the saved entry already requires sign-in.
                let _ = self.keys.delete(reference);
                Err(ConnectorCredentialError::SignInAgain)
            }
            Err(oauth::RefreshError::InvalidClient | oauth::RefreshError::OutcomeUnknown) => {
                Err(ConnectorCredentialError::SignInAgain)
            }
            Err(oauth::RefreshError::Temporary) => {
                self.finish_rotation(reference, &mut stored)?;
                if !stored.access_refused && access_valid_for(&stored.grant, unix_now(), 0) {
                    Ok(stored.grant)
                } else {
                    Err(RETRY_LATER)
                }
            }
        }
    }

    fn stored_browser(
        &self,
        reference: Uuid,
    ) -> Result<StoredBrowserGrant, ConnectorCredentialError> {
        let stored = StoredBrowserGrant::parse(&self.keys.read(reference)?)?;
        if self.folder
            && !self
                .browser_resource
                .as_deref()
                .is_some_and(|resource| stored.grant.valid_for_folder(resource))
        {
            return Err(ConnectorCredentialError::SignInAgain);
        }
        Ok(stored)
    }

    fn store(
        &self,
        reference: Uuid,
        grant: &StoredBrowserGrant,
    ) -> Result<(), ConnectorCredentialError> {
        self.replace(
            reference,
            serde_json::to_string(grant).map_err(|_| RETRY_LATER)?,
        )
    }

    fn finish_rotation(
        &self,
        reference: Uuid,
        grant: &mut StoredBrowserGrant,
    ) -> Result<(), ConnectorCredentialError> {
        grant.ended = false;
        // If the write fails, the last saved grant remains unusable.
        self.store(reference, grant)
            .map_err(|_| ConnectorCredentialError::SignInAgain)
    }

    fn replace(&self, reference: Uuid, value: String) -> Result<(), ConnectorCredentialError> {
        if value.len() > ticketd_source_sdk::VALUE_LIMIT {
            return Err(RETRY_LATER);
        }
        self.keys.replace(reference, value).map_err(Into::into)
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct StoredBrowserGrant {
    #[serde(flatten)]
    pub(super) grant: BrowserGrant,
    #[serde(default)]
    ended: bool,
    #[serde(default)]
    access_refused: bool,
}

impl StoredBrowserGrant {
    pub(super) fn parse(value: &str) -> Result<Self, ConnectorCredentialError> {
        serde_json::from_str(value).map_err(|_| BINDING_UNAVAILABLE)
    }

    pub(super) fn needs_sign_in(&self) -> bool {
        self.ended
            || (self.grant.refresh_token.is_none()
                && (self.access_refused || !access_valid_for(&self.grant, unix_now(), 0)))
    }
}

fn access_valid_for(grant: &BrowserGrant, now: u64, seconds: u64) -> bool {
    grant
        .expires_at
        .is_none_or(|end| end > now.saturating_add(seconds))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
