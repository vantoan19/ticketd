//! Workspace workflows for inspecting, connecting and disconnecting connectors.

mod storage;

use std::{collections::BTreeMap, future::Future, path::PathBuf, pin::Pin};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    keys::{Key, KeychainError},
    source::{GithubHost, GithubReadiness},
};

const API_KEY: &str = "api_key";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginConnectorId {
    Github,
    Linear,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginConnectorSignIn {
    GithubCli,
    ApiKey,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginConnectorStatus {
    Disconnected,
    Connected,
    SessionOnly,
    SignInAgain,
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
    pub status: PluginConnectorStatus,
    pub account: Option<PluginConnectorAccount>,
}

impl PluginConnector {
    pub fn github(readiness: GithubHost) -> Self {
        use GithubReadiness::{Connected, NotInstalled, NotSignedIn, Unavailable};
        Self {
            id: PluginConnectorId::Github,
            name: "GitHub",
            description: "Issues and pull requests from the GitHub CLI.",
            host: Some(readiness.host.clone()),
            opens: "The repositories and organizations your GitHub CLI account can access.",
            reads: "GitHub access follows the permissions of your GitHub CLI account.",
            asks: "GitHub commands follow the agent's existing approval settings.",
            sign_in: PluginConnectorSignIn::GithubCli,
            status: match readiness.state {
                Connected => PluginConnectorStatus::Connected,
                NotSignedIn => PluginConnectorStatus::Disconnected,
                NotInstalled | Unavailable => PluginConnectorStatus::Unavailable,
            },
            account: readiness.login.map(|name| PluginConnectorAccount {
                name,
                details: Some(readiness.host),
            }),
        }
    }

    fn linear(status: PluginConnectorStatus, sign_in: Option<&SignIn>) -> Self {
        Self {
            id: PluginConnectorId::Linear,
            name: "Linear",
            description: "Issues, projects, and comments.",
            host: Some("mcp.linear.app".into()),
            opens: "One Linear workspace, limited to the data and teams the API key can access.",
            reads: "When Linear tools are available in a Chat, agents can find and read issues, projects, and comments.",
            asks: "Agents ask before creating or changing issues or posting comments.",
            sign_in: PluginConnectorSignIn::ApiKey,
            status,
            account: sign_in.map(|verified| PluginConnectorAccount {
                name: verified.account.name.clone(),
                details: Some(verified.account.workspace.clone()),
            }),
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

/// Store this checked tool inventory with the sign-in, before granting any use.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct SignIn {
    pub account: Account,
    pub tools: Vec<ToolShape>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum SignInError {
    #[error("Paste a valid API key")]
    InvalidKey,
    #[error("Linear refused this key. Check that it is active and has Read access")]
    Refused,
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

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Read,
    Change,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectorFailure {
    #[error(transparent)]
    Service(#[from] SignInError),
    #[error("Use the GitHub CLI to manage your GitHub sign-in")]
    UseGithubCli,
    #[error("The Linear connection changed. Open it again and try again")]
    Changed,
    #[error("Could not read the saved Linear connection. Try again")]
    Damaged,
    #[error("{0}")]
    KeychainLocked(&'static str),
    #[error("{0}")]
    KeychainUnavailable(&'static str),
}

impl ConnectorFailure {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Service(error) => error.sign_in_code(),
            Self::UseGithubCli => "unsupported",
            Self::Changed => "connector_changed",
            Self::Damaged => "connector_damaged",
            Self::KeychainLocked(_) => "keychain_locked",
            Self::KeychainUnavailable(_) => "keychain_unavailable",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Binding {
    revision: Uuid,
    sign_in: Option<SignIn>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Snapshot {
    address: Option<String>,
    binding: Option<Binding>,
    reference: Option<Uuid>,
}

/// A key and the connection state as it was when the person began signing in.
/// Its check runs after the Workspace borrow has ended.
pub struct PendingConnectorSignIn {
    workspace: PathBuf,
    before: Snapshot,
    key: Key,
}

pub struct CheckedConnectorSignIn {
    pending: PendingConnectorSignIn,
    address: &'static str,
    sign_in: SignIn,
}

impl PendingConnectorSignIn {
    pub async fn check<S: Sync>(
        self,
        address: &'static str,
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
            pending: self,
            address,
            sign_in,
        })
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
    pub fn linear_connector(&self) -> Result<PluginConnector, Error> {
        let mut saved = storage::linear(&self.connection)?;
        let mut status = self.linear_status(saved.reference);
        if status == PluginConnectorStatus::SignInAgain {
            // A concurrent sign-in can displace this reference while the
            // keychain is open. Read the new binding once before asking again.
            let current = storage::linear(&self.connection)?;
            if current != saved {
                status = self.linear_status(current.reference);
                saved = current;
            }
        }
        Ok(PluginConnector::linear(
            status,
            saved
                .binding
                .as_ref()
                .and_then(|binding| binding.sign_in.as_ref()),
        ))
    }

    fn linear_status(&self, reference: Option<Uuid>) -> PluginConnectorStatus {
        use PluginConnectorStatus::*;
        let Some(reference) = reference else {
            return Disconnected;
        };
        match self.keys.read(reference) {
            Ok(_) if reference.get_version() == Some(uuid::Version::Custom) => SessionOnly,
            Ok(_) => Connected,
            Err(KeychainError::Missing) => SignInAgain,
            Err(_) => Unavailable,
        }
    }

    pub fn begin_plugin_connector_sign_in(
        &self,
        connector: PluginConnectorId,
        key: String,
    ) -> Result<PendingConnectorSignIn, Error> {
        if connector == PluginConnectorId::Github {
            return Err(ConnectorFailure::UseGithubCli.into());
        }
        let key = key.trim();
        if key.is_empty() || key.len() > 4096 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(ConnectorFailure::Service(SignInError::InvalidKey).into());
        }
        Ok(PendingConnectorSignIn {
            workspace: connector_workspace_path(&self.connection)?,
            before: storage::linear(&self.connection)?,
            key: Key::new(key.to_owned()),
        })
    }

    pub fn complete_plugin_connector_sign_in(
        &self,
        checked: CheckedConnectorSignIn,
    ) -> Result<PluginConnector, Error> {
        let CheckedConnectorSignIn {
            pending,
            address,
            sign_in,
        } = checked;
        if connector_workspace_path(&self.connection)? != pending.workspace {
            return Err(ConnectorFailure::Changed.into());
        }
        let binding = Binding {
            revision: Uuid::new_v4(),
            sign_in: Some(sign_in),
        };
        let _writer = self.keys.save_with(
            &self.connection,
            BTreeMap::from([(API_KEY.into(), pending.key)]),
            |_, error| match error {
                KeychainError::Locked => ConnectorFailure::KeychainLocked(error.guidance()).into(),
                _ => ConnectorFailure::KeychainUnavailable(error.guidance()).into(),
            },
            |tx, added| {
                let current = storage::linear(tx)?;
                if current != pending.before {
                    return Err(ConnectorFailure::Changed.into());
                }
                let reference = added
                    .get(API_KEY)
                    .copied()
                    .ok_or(ConnectorFailure::Damaged)?;
                storage::replace_linear(tx, address, &binding, Some(reference))?;
                Ok(current.reference.into_iter().collect())
            },
        )?;
        self.linear_connector()
    }

    pub fn disconnect_plugin_connector(
        &self,
        connector: PluginConnectorId,
    ) -> Result<PluginConnector, Error> {
        if connector == PluginConnectorId::Github {
            return Err(ConnectorFailure::UseGithubCli.into());
        }
        let before = storage::linear(&self.connection)?;
        self.keys.forget_with(&self.connection, |tx| {
            let current = storage::linear(tx)?;
            if current != before {
                return Err(ConnectorFailure::Changed.into());
            }
            // Record a new revision even if the key is already absent, so a
            // check started before this disconnect cannot restore the sign-in.
            storage::replace_linear(
                tx,
                before.address.as_deref().unwrap_or_default(),
                &Binding {
                    revision: Uuid::new_v4(),
                    sign_in: None,
                },
                None,
            )?;
            Ok((
                PluginConnector::linear(PluginConnectorStatus::Disconnected, None),
                current.reference.into_iter().collect(),
            ))
        })
    }
}

fn connector_workspace_path(db: &rusqlite::Connection) -> Result<PathBuf, Error> {
    let path = db.path().ok_or(ConnectorFailure::Damaged)?;
    crate::workspace_lock::resolve(std::path::Path::new(path))
}

#[cfg(test)]
mod tests;
