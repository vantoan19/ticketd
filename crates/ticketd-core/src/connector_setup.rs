//! Workspace workflows for inspecting, connecting and disconnecting connectors.

mod builtins;
mod credentials;
mod folder;
mod program;
pub(crate) mod storage;

pub use builtins::PluginConnectorId;
pub use builtins::atlassian::tools::{
    ATLASSIAN_ADDRESS, ATLASSIAN_RESOURCE, ATLASSIAN_TOOLS, AtlassianTool, atlassian_tool,
};
pub use builtins::linear::LinearCredentials;
pub(crate) use builtins::linear::seed_saved_linear_tools;
pub use builtins::linear::shared_source::{
    CheckedLinearSourceSignIn, LinearPublicationTool, LinearSourceChoice, PendingLinearSourceSignIn,
};
pub(crate) use builtins::linear::shared_source::{
    linear_publication_enabled, linear_publication_tool_on,
};
pub use builtins::linear::tools::{
    LINEAR_CHANGES, LINEAR_CREATE_ISSUE, LINEAR_ISSUE_READS, LINEAR_MCP_ADDRESS,
    LINEAR_READ_COMMENTS, LINEAR_READ_ISSUE, LINEAR_RETRIEVE, LinearAction, LinearChangeTool,
    LinearIssueRead, linear_change_tool, linear_issue_read,
};
pub use builtins::notion::tools::{NotionTool, notion_tool};
pub(crate) use credentials::BINDING_UNAVAILABLE;
use credentials::StoredBrowserGrant;
pub use credentials::oauth::{BrowserRevocation, secure_browser_endpoint};
pub use credentials::{ConnectorCredential, ConnectorCredentialError, ConnectorCredentials};
pub use folder::{
    CheckedFolderSignIn, FolderConnectorView, FolderTool, PendingFolderDisconnect,
    PendingFolderSignIn,
};
pub(crate) use program::SharedProgramOrigin;
pub use program::{PendingProgramSignIn, ProgramAccount, ProgramConnectorSignIn};

use std::{
    borrow::Cow, collections::BTreeMap, future::Future, path::PathBuf, pin::Pin, time::Duration,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    keys::{self, Key, KeychainError},
};

const API_KEY: &str = "api_key";
const BROWSER_GRANT: &str = "browser_grant";

/// The canonical storage identity. The desktop bridge takes a separate, closed
/// selector for built-ins. Folder identities come from a checked registration.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConnectorId(Cow<'static, str>);

impl ConnectorId {
    pub fn from_plugin(folder: &crate::plugins::Folder, server: &str) -> Option<Self> {
        let entry = folder.servers.iter().find(|entry| entry.name == server)?;
        Some(Self(Cow::Owned(format!(
            "{}{}",
            Self::plugin_prefix(&folder.name),
            entry.name
        ))))
    }

    pub fn plugin_prefix(name: &str) -> String {
        format!("plugin:{}:", name.replace('.', "-"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<PluginConnectorId> for ConnectorId {
    fn from(value: PluginConnectorId) -> Self {
        Self(Cow::Borrowed(value.as_str()))
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginConnectorSignIn {
    GithubCli,
    ApiKey,
    BrowserOrApiKey,
    Browser,
    NoneRequired,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginConnectorStatus {
    Disconnected,
    Connected,
    SessionOnly,
    SignInAgain,
    KeychainLocked,
    Unavailable,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginConnectorAccount {
    pub name: String,
    pub details: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PluginConnector {
    pub id: PluginConnectorId,
    pub name: &'static str,
    pub description: &'static str,
    pub host: Option<String>,
    pub opens: &'static str,
    pub reads: &'static str,
    pub asks: &'static str,
    pub sign_in: PluginConnectorSignIn,
    pub uses_browser: bool,
    pub status: PluginConnectorStatus,
    pub account: Option<PluginConnectorAccount>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_in_at: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sign_in_ended_at: Option<String>,
}

impl PluginConnector {
    #[cfg(debug_assertions)]
    pub fn development() -> Self {
        Self {
            id: PluginConnectorId::Development,
            name: "Development Connector",
            description: "Synthetic notes for testing connector tools.",
            host: None,
            opens: "Synthetic notes in this development build.",
            reads: "Search and read synthetic notes.",
            asks: "Change a synthetic note.",
            sign_in: PluginConnectorId::Development.sign_in(),
            uses_browser: false,
            last_used_at: None,
            signed_in_at: None,
            sign_in_ended_at: None,
            status: PluginConnectorStatus::Connected,
            account: None,
        }
    }

    fn saved(
        connector: PluginConnectorId,
        status: PluginConnectorStatus,
        saved: &Snapshot,
    ) -> Result<Self, Error> {
        let account = saved.binding.as_ref().and_then(|binding| {
            binding
                .browser_account
                .as_ref()
                .or_else(|| binding.sign_in.as_ref().map(|sign_in| &sign_in.account))
        });
        match connector {
            PluginConnectorId::Github => Err(ConnectorFailure::UseGithubCli.into()),
            PluginConnectorId::Linear => Ok(Self::linear(status, account, saved.browser)),
            PluginConnectorId::Notion => Ok(Self::notion(status, account, saved.browser)),
            PluginConnectorId::Atlassian => Ok(Self::atlassian(status, account, saved.browser)),
            PluginConnectorId::Development => Err(ConnectorFailure::NoSignIn.into()),
        }
    }
}

/// The service projected and verified this account during sign-in.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Account {
    pub id: String,
    pub name: String,
    pub workspace_id: String,
    pub workspace: String,
}

impl Account {
    fn display(&self) -> PluginConnectorAccount {
        PluginConnectorAccount {
            name: self.name.clone(),
            details: Some(self.workspace.clone()),
        }
    }

    fn valid(&self) -> bool {
        [&self.id, &self.name, &self.workspace_id, &self.workspace]
            .into_iter()
            .all(|value| {
                !value.trim().is_empty()
                    && value.len() <= 512
                    && !value.chars().any(char::is_control)
            })
    }
}

/// Store this checked tool inventory with the sign-in, before granting any use.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct SignIn {
    pub account: Account,
    pub tools: Vec<ToolShape>,
}

/// Validate a pasted API key before storing it or sending it to a service.
pub fn validate_pasted_api_key(key: &str) -> Result<(), SignInError> {
    if key.is_empty() || key.len() > 4096 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(SignInError::InvalidKey);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum SignInError {
    #[error("Paste a valid API key")]
    InvalidKey,
    #[error("Linear refused this key. Check that it is active and has Read access")]
    Refused,
    #[error("An Atlassian administrator must allow ticketd")]
    AdministratorApproval,
    #[error(
        "The service offered no compatible tools. Check for a ticketd update or contact your administrator"
    )]
    NoCompatibleTools,
    #[error("Linear is limiting requests. Wait a moment and try again")]
    RateLimited,
    #[error("Linear did not respond in time. Try again")]
    Timeout,
    #[error("Could not reach Linear. Check your connection and try again")]
    Unavailable,
    #[error("Linear sent an unexpected response. Try again")]
    UnexpectedReply,
}

impl SignInError {
    pub fn sign_in_code(self) -> &'static str {
        match self {
            Self::InvalidKey => "invalid_key",
            Self::Refused => "sign_in_refused",
            Self::AdministratorApproval => "atlassian_admin_approval",
            Self::NoCompatibleTools => "sign_in_no_compatible_tools",
            Self::RateLimited => "sign_in_rate_limited",
            Self::Timeout => "sign_in_timeout",
            Self::Unavailable => "sign_in_unavailable",
            Self::UnexpectedReply => "sign_in_unexpected_reply",
        }
    }
}

/// A checked tool inventory entry. Future calls still have to compare the
/// live shape and apply their own permission check.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct ToolShape {
    pub name: String,
    pub kind: ToolKind,
    pub input: serde_json::Value,
    pub output: Option<serde_json::Value>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Read,
    Send,
    Change,
    Delete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum BrowserSignInError {
    #[error("This service did not offer browser sign-in")]
    RequiresKey,
    #[error("The service did not provide a secure sign-in page. Try again")]
    InsecurePage,
    #[error("Could not prepare sign-in. Check your connection and try again")]
    Unavailable,
    #[error("Could not open your system browser. Try again")]
    OpenFailed,
    #[error("Sign-in was declined by you or your organization. Nothing was saved")]
    Denied,
    #[error("Ask an Atlassian administrator to allow ticketd for your organization")]
    AdministratorApproval,
    #[error(
        "The service offered no compatible tools. Check for a ticketd update or contact your administrator"
    )]
    NoCompatibleTools,
    #[error("Sign-in was cancelled")]
    Cancelled,
    #[error("Sign-in timed out. Start again")]
    Timeout,
    #[error("The service could not finish sign-in. Try again")]
    UnexpectedReply,
}

impl BrowserSignInError {
    pub fn browser_sign_in_code(self) -> &'static str {
        match self {
            Self::RequiresKey => "browser_requires_key",
            Self::InsecurePage => "browser_insecure_page",
            Self::Unavailable => "browser_sign_in_unavailable",
            Self::OpenFailed => "browser_open_failed",
            Self::Denied => "browser_sign_in_denied",
            Self::AdministratorApproval => "atlassian_admin_approval",
            Self::NoCompatibleTools => "sign_in_no_compatible_tools",
            Self::Cancelled => "browser_sign_in_cancelled",
            Self::Timeout => "browser_sign_in_timeout",
            Self::UnexpectedReply => "browser_unexpected_reply",
        }
    }
}

impl From<BrowserSignInError> for Error {
    fn from(error: BrowserSignInError) -> Self {
        ConnectorFailure::Browser(error).into()
    }
}

/// Device-local data used to authorize MCP and, when available, renew the grant.
/// The desktop bridge accepts and returns no values of this type.
#[derive(Deserialize, Serialize)]
pub struct BrowserGrant {
    pub resource: String,
    pub token_endpoint: String,
    pub revocation_endpoint: Option<String>,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub auth_method: BrowserClientAuth,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<u64>,
}

impl BrowserGrant {
    pub fn valid_for_folder(&self, resource: &str) -> bool {
        self.resource == resource
            && secure_browser_endpoint(resource, &self.token_endpoint).is_some()
            && self
                .revocation_endpoint
                .as_ref()
                .is_none_or(|endpoint| secure_browser_endpoint(resource, endpoint).is_some())
            && !self.client_id.is_empty()
            && matches!(self.auth_method, BrowserClientAuth::None) == self.client_secret.is_none()
            && self
                .access_token
                .bytes()
                .all(|byte| byte.is_ascii_graphic())
            && self.secrets().all(|secret| !secret.is_empty())
    }

    pub fn secrets(&self) -> impl Iterator<Item = &str> {
        [
            Some(self.access_token.as_str()),
            self.refresh_token.as_deref(),
            self.client_secret.as_deref(),
        ]
        .into_iter()
        .flatten()
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserClientAuth {
    None,
    ClientSecretBasic,
    ClientSecretPost,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectorFailure {
    #[error(transparent)]
    Service(#[from] SignInError),
    #[error(transparent)]
    Browser(#[from] BrowserSignInError),
    #[error("Use the GitHub CLI to manage your GitHub sign-in")]
    UseGithubCli,
    #[error("Sign in to this service in your browser")]
    UseBrowser,
    #[error("The development connector does not use a sign-in")]
    NoSignIn,
    #[error("The connection changed. Open it again and try again")]
    Changed,
    #[error(
        "The Linear ticket source changed or its saved key is no longer available. Choose the ticket source again"
    )]
    LinearSourceChanged,
    #[error(
        "This key signs in to a different Linear account or workspace. Reconnect the ticket source before sharing it"
    )]
    LinearSourceAccount,
    #[error("The Linear connection cannot create issues. Review the sign-in in Settings → Plugins")]
    LinearPublicationUnavailable,
    #[error("Could not read the saved connection. Try again")]
    Damaged,
    #[error("{0}")]
    KeychainLocked(&'static str),
    #[error("Sign in again in Settings → Plugins.")]
    ProgramKeyMissing,
    #[error("The plugin reported a different account. Sign in again in Settings → Plugins.")]
    ProgramAccountChanged,
    #[error("{0}")]
    KeychainUnavailable(&'static str),
}

impl ConnectorFailure {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Service(error) => error.sign_in_code(),
            Self::Browser(error) => error.browser_sign_in_code(),
            Self::UseGithubCli | Self::UseBrowser | Self::NoSignIn => "unsupported",
            Self::Changed => "connector_changed",
            Self::LinearSourceChanged => "linear_source_changed",
            Self::LinearSourceAccount => "linear_source_account_changed",
            Self::LinearPublicationUnavailable => "linear_publication_unavailable",
            Self::Damaged => "connector_damaged",
            Self::KeychainLocked(_) => "keychain_locked",
            Self::ProgramKeyMissing | Self::ProgramAccountChanged => "sign_in_again",
            Self::KeychainUnavailable(_) => "keychain_unavailable",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Binding {
    revision: Uuid,
    sign_in: Option<SignIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser_tools: Option<Vec<ToolShape>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser_account: Option<Account>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    key_refused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder: Option<Vec<FolderTool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    folder_state: Option<folder::FolderBindingState>,
    // Shown to the person. Neither date decides whether a sign-in works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signed_in_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended_at: Option<String>,
}

fn now() -> Option<String> {
    Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Snapshot {
    address: Option<String>,
    binding: Option<Binding>,
    reference: Option<Uuid>,
    browser: bool,
    program: Option<program::ProgramBinding>,
    program_keys: crate::keys::References,
}

/// A key and the connection state as it was when the person began signing in.
/// Its check runs after the Workspace borrow has ended.
pub struct PendingConnectorSignIn {
    context: SignInContext,
    key: Key,
}

pub struct PendingBrowserSignIn(SignInContext);

struct SignInContext {
    connector: PluginConnectorId,
    workspace: PathBuf,
    before: storage::SavedSignIn,
}

pub struct CheckedConnectorSignIn {
    context: SignInContext,
    address: String,
    binding: Binding,
    key: Key,
}

impl PendingConnectorSignIn {
    pub async fn check<S: Sync>(
        self,
        address: &str,
        server: &S,
        verify: impl for<'key> FnOnce(
            &'key S,
            &'key str,
        ) -> Pin<
            Box<dyn Future<Output = Result<SignIn, SignInError>> + Send + 'key>,
        >,
    ) -> Result<CheckedConnectorSignIn, Error> {
        let key = self.key.expose();
        let sign_in = verify(server, key).await.map_err(ConnectorFailure::from)?;
        let projection = serde_json::to_value(&sign_in)?;
        // Refuse the complete projection if any field repeats the key.
        if contains_key(&projection, key)
            || serde_json::to_vec(&projection)?.len() > 2 * 1024 * 1024
        {
            return Err(ConnectorFailure::Service(SignInError::UnexpectedReply).into());
        }
        Ok(CheckedConnectorSignIn {
            context: self.context,
            address: address.into(),
            binding: Binding::key(sign_in),
            key: self.key,
        })
    }
}

impl PendingBrowserSignIn {
    pub fn connector(&self) -> PluginConnectorId {
        self.0.connector
    }

    pub fn check(
        self,
        address: &str,
        grant: BrowserGrant,
        tools: Vec<ToolShape>,
    ) -> Result<CheckedConnectorSignIn, Error> {
        self.check_verified(address, grant, None, tools)
    }

    pub fn check_with_account(
        self,
        address: &str,
        grant: BrowserGrant,
        account: Account,
        tools: Vec<ToolShape>,
    ) -> Result<CheckedConnectorSignIn, Error> {
        self.check_verified(address, grant, Some(account), tools)
    }

    fn check_verified(
        self,
        address: &str,
        grant: BrowserGrant,
        account: Option<Account>,
        tools: Vec<ToolShape>,
    ) -> Result<CheckedConnectorSignIn, Error> {
        let service_matches = match self.0.connector {
            PluginConnectorId::Notion => account.is_some() && grant.resource == address,
            PluginConnectorId::Atlassian => {
                account.is_some()
                    && address == ATLASSIAN_ADDRESS
                    && grant.resource == ATLASSIAN_RESOURCE
            }
            PluginConnectorId::Linear
            | PluginConnectorId::Github
            | PluginConnectorId::Development => true,
        };
        if tools.is_empty()
            || !service_matches
            || account.as_ref().is_some_and(|account| !account.valid())
        {
            return Err(BrowserSignInError::UnexpectedReply.into());
        }
        let projection = serde_json::to_value((&account, &tools))?;
        let secrets = [
            Some(grant.access_token.as_str()),
            grant.refresh_token.as_deref(),
            grant.client_secret.as_deref(),
        ];
        let key = serde_json::to_string(&grant)?;
        if secrets
            .into_iter()
            .flatten()
            .any(|value| value.is_empty() || contains_key(&projection, value))
            || serde_json::to_vec(&projection)?.len() > 2 * 1024 * 1024
            || key.len() > ticketd_source_sdk::VALUE_LIMIT
        {
            return Err(BrowserSignInError::UnexpectedReply.into());
        }
        Ok(CheckedConnectorSignIn {
            context: self.0,
            address: address.into(),
            binding: Binding {
                revision: Uuid::new_v4(),
                sign_in: None,
                browser_tools: Some(tools),
                browser_account: account,
                key_refused: false,
                folder: None,
                folder_state: None,
                signed_in_at: now(),
                ended_at: None,
            },
            key: Key::new(key),
        })
    }
}

impl Binding {
    fn key(sign_in: SignIn) -> Self {
        Self {
            revision: Uuid::new_v4(),
            sign_in: Some(sign_in),
            browser_tools: None,
            browser_account: None,
            key_refused: false,
            folder: None,
            folder_state: None,
            signed_in_at: now(),
            ended_at: None,
        }
    }
}

fn contains_key(value: &serde_json::Value, key: &str) -> bool {
    match value {
        serde_json::Value::String(value) => value.contains(key),
        serde_json::Value::Array(values) => values.iter().any(|value| contains_key(value, key)),
        serde_json::Value::Object(fields) => fields
            .iter()
            .any(|(name, value)| name.contains(key) || contains_key(value, key)),
        _ => false,
    }
}

impl Workspace {
    pub fn plugin_connector(&self, connector: PluginConnectorId) -> Result<PluginConnector, Error> {
        let id = connector.into();
        let metadata = || {
            self.read(|workspace| {
                Ok((
                    storage::read_for_recovery(&workspace.connection, &id)?,
                    workspace.connector_last_used_at(connector.as_str())?,
                ))
            })
        };
        let status_for = |saved: &storage::SavedSignIn| {
            saved
                .verified()
                .map_or(PluginConnectorStatus::SignInAgain, |saved| {
                    self.connector_status(saved)
                })
        };
        let (mut saved, mut last_used_at) = metadata()?;
        let mut status = status_for(&saved);
        if status == PluginConnectorStatus::SignInAgain {
            // A concurrent sign-in can displace this reference while the
            // keychain is open. Read the new binding once before asking again.
            let (current, current_last_used_at) = metadata()?;
            if current != saved {
                status = status_for(&current);
                saved = current;
                last_used_at = current_last_used_at;
            }
        }
        let mut setup = PluginConnector::saved(
            connector,
            status,
            saved.verified().unwrap_or(&Snapshot::default()),
        )?;
        setup.last_used_at = last_used_at;
        if let Some(binding) = saved.verified().and_then(|saved| saved.binding.as_ref()) {
            setup.signed_in_at.clone_from(&binding.signed_in_at);
            if status == PluginConnectorStatus::SignInAgain {
                setup.sign_in_ended_at.clone_from(&binding.ended_at);
            }
        }
        Ok(setup)
    }

    fn connector_status(&self, saved: &Snapshot) -> PluginConnectorStatus {
        use PluginConnectorStatus::*;
        let Some(reference) = saved.reference else {
            return Disconnected;
        };
        if saved
            .binding
            .as_ref()
            .is_some_and(|binding| binding.key_refused)
        {
            return SignInAgain;
        }
        // Status reads must not observe a partially replaced browser grant.
        let _entry = if saved.browser {
            let Ok(workspace) = connector_workspace_path(&self.connection) else {
                return Unavailable;
            };
            let Ok(entry) = keys::lock_entry(&workspace, reference, Duration::ZERO) else {
                return Unavailable;
            };
            Some(entry)
        } else {
            None
        };
        match self.keys.read(reference) {
            Ok(value) if saved.browser => match StoredBrowserGrant::parse(&value) {
                Ok(grant) if grant.needs_sign_in() => SignInAgain,
                Ok(_) if reference.get_version() == Some(uuid::Version::Custom) => SessionOnly,
                Ok(_) => Connected,
                Err(_) => Unavailable,
            },
            Ok(_) if reference.get_version() == Some(uuid::Version::Custom) => SessionOnly,
            Ok(_) => Connected,
            Err(KeychainError::Missing) => SignInAgain,
            Err(KeychainError::Locked) => KeychainLocked,
            Err(KeychainError::Failed) => Unavailable,
            #[cfg(any(target_os = "linux", test))]
            Err(KeychainError::Unavailable) => Unavailable,
        }
    }

    pub fn begin_plugin_connector_sign_in(
        &self,
        connector: PluginConnectorId,
        key: String,
    ) -> Result<PendingConnectorSignIn, Error> {
        match connector.sign_in() {
            PluginConnectorSignIn::GithubCli => return Err(ConnectorFailure::UseGithubCli.into()),
            PluginConnectorSignIn::ApiKey | PluginConnectorSignIn::BrowserOrApiKey => {}
            PluginConnectorSignIn::Browser => return Err(ConnectorFailure::UseBrowser.into()),
            PluginConnectorSignIn::NoneRequired => return Err(ConnectorFailure::NoSignIn.into()),
        }
        let key = key.trim();
        validate_pasted_api_key(key).map_err(ConnectorFailure::Service)?;
        Ok(PendingConnectorSignIn {
            context: self.connector_sign_in_context(connector)?,
            key: Key::new(key.to_owned()),
        })
    }

    pub fn begin_plugin_connector_browser_sign_in(
        &self,
        connector: PluginConnectorId,
    ) -> Result<PendingBrowserSignIn, Error> {
        connector.require_hosted()?;
        Ok(PendingBrowserSignIn(
            self.connector_sign_in_context(connector)?,
        ))
    }

    fn connector_sign_in_context(
        &self,
        connector: PluginConnectorId,
    ) -> Result<SignInContext, Error> {
        Ok(SignInContext {
            connector,
            workspace: connector_workspace_path(&self.connection)?,
            before: storage::read_for_recovery(&self.connection, &connector.into())?,
        })
    }

    pub fn complete_plugin_connector_sign_in(
        &mut self,
        checked: CheckedConnectorSignIn,
    ) -> Result<PluginConnector, Error> {
        self.complete_plugin_connector_sign_in_if(checked, || true)
    }

    /// The permission to commit is checked after keychain staging, inside the
    /// same write that will replace the binding. A refusal discards the staged key.
    pub fn complete_plugin_connector_sign_in_if(
        &mut self,
        checked: CheckedConnectorSignIn,
        allow_commit: impl FnOnce() -> bool,
    ) -> Result<PluginConnector, Error> {
        let CheckedConnectorSignIn {
            context,
            address,
            binding,
            key,
        } = checked;
        if connector_workspace_path(&self.connection)? != context.workspace {
            return Err(ConnectorFailure::Changed.into());
        }
        let field = if binding.browser_tools.is_some() {
            BROWSER_GRANT
        } else {
            API_KEY
        };
        let id = context.connector.into();
        let _writer = self.keys.save_with(
            &self.connection,
            BTreeMap::from([(field.into(), key)]),
            |_, error| program::key_error(error),
            |tx, added| {
                let current = storage::read_for_recovery(tx, &id)?;
                if current != context.before {
                    return Err(ConnectorFailure::Changed.into());
                }
                let reference = added.get(field).copied().ok_or(ConnectorFailure::Damaged)?;
                if !allow_commit() {
                    return Err(BrowserSignInError::Cancelled.into());
                }
                commit_builtin_sign_in(
                    tx,
                    context.connector,
                    &address,
                    &binding,
                    (field, reference),
                    &current,
                )
            },
        )?;
        self.plugin_connector(context.connector)
    }

    pub fn disconnect_plugin_connector(
        &mut self,
        connector: PluginConnectorId,
    ) -> Result<PluginConnector, Error> {
        self.disconnect_plugin_connector_with_grant(connector)
            .map(|(connector, _)| connector)
    }

    pub fn disconnect_plugin_connector_with_grant(
        &mut self,
        connector: PluginConnectorId,
    ) -> Result<(PluginConnector, Option<BrowserRevocation>), Error> {
        connector.require_hosted()?;
        let id = connector.into();
        let before = storage::read_for_recovery(&self.connection, &id)?;
        let _writer = keys::lock_writer(&self.connection)?;
        if storage::read_for_recovery(&self.connection, &id)? != before {
            return Err(ConnectorFailure::Changed.into());
        }
        let previous = before.verified();
        let connector = self.keys.unlink_with(&self.connection, |tx| {
            let current = storage::read_for_recovery(tx, &id)?;
            if current != before {
                return Err(ConnectorFailure::Changed.into());
            }
            // Record a new revision even if the key is already absent, so a
            // check started before this disconnect cannot restore the sign-in.
            storage::replace(
                tx,
                &id,
                previous
                    .and_then(|saved| saved.address.as_deref())
                    .unwrap_or_default(),
                &Binding {
                    revision: Uuid::new_v4(),
                    sign_in: None,
                    browser_tools: None,
                    browser_account: None,
                    key_refused: false,
                    folder: None,
                    folder_state: None,
                    signed_in_at: None,
                    ended_at: None,
                },
                None,
            )?;
            crate::connector_calls::policy::forget(tx, id.as_str())?;
            Ok((
                PluginConnector::saved(
                    connector,
                    PluginConnectorStatus::Disconnected,
                    &Snapshot::default(),
                )?,
                previous
                    .and_then(|saved| saved.reference)
                    .into_iter()
                    .collect(),
            ))
        })?;
        let revoke = previous.and_then(|saved| {
            let value = self.keys.clean_pending_for_disconnect(
                &self.connection,
                saved.reference.filter(|_| saved.browser),
            )?;
            let grant = StoredBrowserGrant::parse(value.expose()).ok()?.grant;
            BrowserRevocation::new(saved.address.clone()?, grant)
        });
        Ok((connector, revoke))
    }
}

fn commit_builtin_sign_in(
    db: &rusqlite::Connection,
    connector: PluginConnectorId,
    address: &str,
    binding: &Binding,
    reference: (&str, Uuid),
    current: &storage::SavedSignIn,
) -> Result<Vec<Uuid>, Error> {
    let id: ConnectorId = connector.into();
    if current.verified().is_none() {
        crate::connector_calls::policy::require_account_review(db, id.as_str())?;
    }
    storage::replace(db, &id, address, binding, Some(reference))?;
    seed_connector_tools(db, connector, binding, true)?;
    Ok(current
        .verified()
        .and_then(|saved| saved.reference)
        .into_iter()
        .collect())
}

fn seed_connector_tools(
    db: &rusqlite::Connection,
    connector: PluginConnectorId,
    binding: &Binding,
    rotate_revision: bool,
) -> Result<(), Error> {
    let tools = binding
        .browser_tools
        .as_deref()
        .or_else(|| {
            binding
                .sign_in
                .as_ref()
                .map(|sign_in| sign_in.tools.as_slice())
        })
        .unwrap_or_default();
    let mut inventory: Vec<_> = tools
        .iter()
        .filter_map(|tool| match connector {
            // Reviewed below, one narrow read at a time.
            PluginConnectorId::Linear if tool.name == LINEAR_RETRIEVE => None,
            PluginConnectorId::Linear if tool.kind == ToolKind::Read => {
                Some(crate::connector_calls::ReviewedConnectorTool::new(
                    connector.as_str(),
                    &tool.name,
                    "",
                    tool.kind,
                    &tool.input,
                ))
            }
            PluginConnectorId::Notion => {
                notion_tool(&tool.name).map(|reviewed| reviewed.reviewed(tool))
            }
            PluginConnectorId::Atlassian => {
                atlassian_tool(&tool.name).map(|reviewed| reviewed.reviewed(tool))
            }
            PluginConnectorId::Linear
            | PluginConnectorId::Github
            | PluginConnectorId::Development => None,
        })
        .collect();
    if connector == PluginConnectorId::Linear {
        if let Some(shape) = tools
            .iter()
            .find(|tool| tool.name == LINEAR_RETRIEVE && tool.kind == ToolKind::Read)
        {
            inventory.extend(
                LINEAR_ISSUE_READS
                    .iter()
                    .filter(|read| read.supports(&shape.input))
                    .map(|read| {
                        crate::connector_calls::ReviewedConnectorTool::new(
                            connector.as_str(),
                            read.name,
                            read.description,
                            shape.kind,
                            &shape.input,
                        )
                    }),
            );
        }
        inventory.extend(
            LINEAR_CHANGES
                .iter()
                .filter_map(|tool| tool.checked_shape(tools).map(|shape| tool.reviewed(shape))),
        );
    }
    crate::connector_calls::policy::review(db, connector.as_str(), &inventory, rotate_revision)?;
    Ok(())
}

/// Whether a tool's schema names every field of these requests and accepts each of them.
pub fn accepts_requests(schema: &serde_json::Value, requests: &[serde_json::Value]) -> bool {
    let Some(properties) = schema
        .get("properties")
        .and_then(serde_json::Value::as_object)
    else {
        return false;
    };
    let Ok(validator) = jsonschema::validator_for(schema) else {
        return false;
    };
    requests.iter().all(|request| {
        request
            .as_object()
            .is_some_and(|fields| fields.keys().all(|field| properties.contains_key(field)))
            && validator.is_valid(request)
    })
}

fn connector_workspace_path(db: &rusqlite::Connection) -> Result<PathBuf, Error> {
    let path = db.path().ok_or(ConnectorFailure::Damaged)?;
    crate::workspace_lock::resolve(std::path::Path::new(path))
}

#[cfg(test)]
mod tests;
