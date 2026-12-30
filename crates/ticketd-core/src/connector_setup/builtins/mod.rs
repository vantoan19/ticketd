//! Built-in identities and contracts. Only the connector crate compiles the network adapters.
use serde::{Deserialize, Serialize};

use super::{ConnectorFailure, PluginConnectorSignIn};

#[path = "../../../../builtins/atlassian/contract/mod.rs"]
pub(super) mod atlassian;
#[path = "../../../../builtins/github/contract/mod.rs"]
mod github;
#[path = "../../../../builtins/linear/contract/mod.rs"]
pub(super) mod linear;
#[path = "../../../../builtins/notion/contract/mod.rs"]
pub(super) mod notion;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginConnectorId {
    Github,
    Linear,
    Notion,
    Atlassian,
    Development,
}

impl PluginConnectorId {
    /// All wire identities, including the CLI integration and the debug-only connector.
    pub const ALL: [Self; 5] = [
        Self::Github,
        Self::Linear,
        Self::Notion,
        Self::Atlassian,
        Self::Development,
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.as_str() == name)
    }

    /// Services signed in and checked through the desktop broker, in directory order.
    pub fn hosted() -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(|id| id.require_hosted().is_ok())
    }

    pub fn from_hosted_name(name: &str) -> Option<Self> {
        Self::hosted().find(|id| id.as_str() == name)
    }

    pub(super) fn require_hosted(self) -> Result<(), ConnectorFailure> {
        match self {
            Self::Github => Err(ConnectorFailure::UseGithubCli),
            Self::Development => Err(ConnectorFailure::NoSignIn),
            Self::Linear | Self::Notion | Self::Atlassian => Ok(()),
        }
    }

    pub(super) const fn sign_in(self) -> PluginConnectorSignIn {
        match self {
            Self::Github => PluginConnectorSignIn::GithubCli,
            Self::Linear => PluginConnectorSignIn::BrowserOrApiKey,
            Self::Notion | Self::Atlassian => PluginConnectorSignIn::Browser,
            Self::Development => PluginConnectorSignIn::NoneRequired,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Linear => "linear",
            Self::Notion => "notion",
            Self::Atlassian => "atlassian",
            Self::Development => crate::connector_calls::DEVELOPMENT_CONNECTOR,
        }
    }
}
