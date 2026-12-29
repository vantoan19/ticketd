//! Connector service endpoints. A sign-in check cannot call a changing tool.

mod atlassian;
pub use atlassian::Atlassian;
mod browser;
mod folder;
pub use browser::{BrowserConnector, BrowserSignIn};
pub use folder::{FolderConnect, FolderRemote};
mod linear;
mod notion;
pub mod reads;
mod setup_mcp;

pub use linear::Linear;
pub use notion::Notion;
use std::future::Future;
pub use ticketd_core::connector_setup::{Account, SignIn, SignInError, ToolKind, ToolShape};

pub trait Server: Send + Sync {
    fn address(&self) -> &'static str;
    fn sign_in(&self, key: &str) -> impl Future<Output = Result<SignIn, SignInError>> + Send;
}

/// Check a pending Workspace sign-in with a service, without borrowing the Workspace.
pub async fn check_sign_in(
    pending: ticketd_core::connector_setup::PendingConnectorSignIn,
    server: &impl Server,
) -> Result<ticketd_core::connector_setup::CheckedConnectorSignIn, ticketd_core::Error> {
    pending
        .check(server.address(), server, |server, key| {
            Box::pin(server.sign_in(key))
        })
        .await
}

#[cfg(test)]
mod read_tests;

#[cfg(all(test, debug_assertions))]
mod change_tests;
