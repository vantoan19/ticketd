use crate::{
    connector_setup::{
        PluginConnector, PluginConnectorAccount, PluginConnectorId, PluginConnectorStatus,
    },
    source::{GithubHost, GithubReadiness},
};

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
            sign_in: PluginConnectorId::Github.sign_in(),
            uses_browser: false,
            status: match readiness.state {
                Connected => PluginConnectorStatus::Connected,
                NotSignedIn => PluginConnectorStatus::Disconnected,
                NotInstalled | Unavailable => PluginConnectorStatus::Unavailable,
            },
            last_used_at: None,
            signed_in_at: None,
            sign_in_ended_at: None,
            account: readiness.login.map(|name| PluginConnectorAccount {
                name,
                details: Some(readiness.host),
            }),
        }
    }
}
