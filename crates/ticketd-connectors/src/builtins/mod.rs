#[path = "../../../builtins/atlassian/adapter/mod.rs"]
pub(crate) mod atlassian;
#[path = "../../../builtins/linear/adapter/mod.rs"]
pub(crate) mod linear;
#[path = "../../../builtins/notion/adapter/mod.rs"]
pub(crate) mod notion;

#[cfg(test)]
mod broker_tests;
#[cfg(test)]
mod setup_fixture;

use std::sync::Arc;

use ticketd_core::connector_setup::{
    BrowserGrant, BrowserSignInError, CheckedConnectorSignIn, ConnectorFailure,
    PendingBrowserSignIn, PluginConnectorId,
};

use self::{
    atlassian::Atlassian,
    linear::{Linear, calls::LinearTools},
    notion::Notion,
};
use crate::{BrowserSignIn, reads::remote::RemoteConnector};

/// Resolves the browser workflow for a built-in connector. The UI does not
/// supply destinations or select a different service when an attempt finishes.
#[derive(Clone, Copy)]
pub enum BrowserConnector {
    Linear,
    Notion,
    Atlassian,
}

impl BrowserConnector {
    pub(crate) fn for_id(id: PluginConnectorId) -> Result<Self, ConnectorFailure> {
        match id {
            PluginConnectorId::Github => Err(ConnectorFailure::UseGithubCli),
            PluginConnectorId::Linear => Ok(Self::Linear),
            PluginConnectorId::Notion => Ok(Self::Notion),
            PluginConnectorId::Atlassian => Ok(Self::Atlassian),
            PluginConnectorId::Development => Err(ConnectorFailure::NoSignIn),
        }
    }

    pub(crate) fn remote(self) -> Arc<dyn RemoteConnector> {
        match self {
            Self::Linear => Arc::new(LinearTools::default()),
            Self::Notion => Arc::new(Notion),
            Self::Atlassian => Arc::new(Atlassian),
        }
    }

    pub fn for_pending(pending: &PendingBrowserSignIn) -> Result<Self, ticketd_core::Error> {
        Self::for_id(pending.connector()).map_err(Into::into)
    }

    pub async fn prepare(self) -> Result<BrowserSignIn, BrowserSignInError> {
        match self {
            Self::Linear => Linear.prepare_browser().await,
            Self::Notion => Notion.prepare_browser().await,
            Self::Atlassian => Atlassian.prepare_browser().await,
        }
    }

    pub async fn check(
        self,
        pending: PendingBrowserSignIn,
        grant: BrowserGrant,
    ) -> Result<CheckedConnectorSignIn, ticketd_core::Error> {
        match self {
            Self::Linear => Linear.check_browser(pending, grant).await,
            Self::Notion => Notion.check_browser(pending, grant).await,
            Self::Atlassian => Atlassian.check_browser(pending, grant).await,
        }
    }
}
