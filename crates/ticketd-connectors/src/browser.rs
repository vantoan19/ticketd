use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use oauth2::{TokenResponse, basic::BasicTokenType};
use rmcp::transport::auth::{AuthorizationManager, AuthorizationRequest, AuthorizationSession};
use ticketd_core::{
    connector_setup::{
        BrowserClientAuth, BrowserGrant, BrowserSignInError, CheckedConnectorSignIn,
        ConnectorFailure, PendingBrowserSignIn, PluginConnectorId, secure_browser_endpoint,
    },
    loopback::{Loopback, LoopbackError},
};
use tracing::{instrument::WithSubscriber, subscriber::NoSubscriber};
use url::Url;

const PREPARE_TIMEOUT: Duration = Duration::from_secs(25);
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(180);
const TOKEN_TIMEOUT: Duration = Duration::from_secs(15);

/// Resolves the browser workflow for a built-in connector. The UI does not
/// supply destinations or select a different service when an attempt finishes.
#[derive(Clone, Copy)]
pub enum BrowserConnector {
    Linear,
    Notion,
    Atlassian,
}

impl BrowserConnector {
    pub fn for_pending(pending: &PendingBrowserSignIn) -> Result<Self, ticketd_core::Error> {
        match pending.connector() {
            PluginConnectorId::Github => Err(ConnectorFailure::UseGithubCli.into()),
            PluginConnectorId::Linear => Ok(Self::Linear),
            PluginConnectorId::Notion => Ok(Self::Notion),
            PluginConnectorId::Atlassian => Ok(Self::Atlassian),
            PluginConnectorId::Development => Err(ConnectorFailure::NoSignIn.into()),
        }
    }

    pub async fn prepare(self) -> Result<BrowserSignIn, BrowserSignInError> {
        match self {
            Self::Linear => crate::Linear.prepare_browser().await,
            Self::Notion => crate::Notion.prepare_browser().await,
            Self::Atlassian => crate::Atlassian.prepare_browser().await,
        }
    }

    pub async fn check(
        self,
        pending: PendingBrowserSignIn,
        grant: BrowserGrant,
    ) -> Result<CheckedConnectorSignIn, ticketd_core::Error> {
        match self {
            Self::Linear => crate::Linear.check_browser(pending, grant).await,
            Self::Notion => crate::Notion.check_browser(pending, grant).await,
            Self::Atlassian => crate::Atlassian.check_browser(pending, grant).await,
        }
    }
}

/// A prepared browser sign-in. A caller displays its host before opening
/// authorization_url() in the system browser and waits for finish().
pub struct BrowserSignIn {
    loopback: Loopback,
    authorization_url: Url,
    session: AuthorizationSession,
    grant: BrowserGrant,
}

#[derive(Default)]
struct SignInOptions<'a> {
    client_metadata_url: Option<&'a str>,
    expected_issuer: Option<&'a str>,
    exact_resource: bool,
    challenge: Option<&'a str>,
    requested_scopes: &'a [&'a str],
}

impl BrowserSignIn {
    pub async fn prepare(
        address: &str,
        client_metadata_url: Option<&str>,
    ) -> Result<Self, BrowserSignInError> {
        Self::prepare_bounded(
            address,
            SignInOptions {
                client_metadata_url,
                ..Default::default()
            },
        )
        .await
    }

    pub(crate) async fn prepare_with_issuer(
        address: &str,
        issuer: &str,
        scopes: &[&str],
    ) -> Result<Self, BrowserSignInError> {
        Self::prepare_bounded(
            address,
            SignInOptions {
                expected_issuer: Some(issuer),
                requested_scopes: scopes,
                ..Default::default()
            },
        )
        .await
    }

    pub(crate) async fn prepare_folder(
        address: &str,
        challenge: Option<&str>,
    ) -> Result<Self, BrowserSignInError> {
        Self::prepare_bounded(
            address,
            SignInOptions {
                challenge,
                exact_resource: true,
                ..Default::default()
            },
        )
        .await
    }

    async fn prepare_bounded(
        address: &str,
        options: SignInOptions<'_>,
    ) -> Result<Self, BrowserSignInError> {
        tokio::time::timeout(
            PREPARE_TIMEOUT,
            Self::prepare_inner(address, options).with_subscriber(NoSubscriber::default()),
        )
        .await
        .map_err(|_| BrowserSignInError::Timeout)?
    }

    async fn prepare_inner(
        address: &str,
        options: SignInOptions<'_>,
    ) -> Result<Self, BrowserSignInError> {
        let SignInOptions {
            client_metadata_url,
            expected_issuer,
            exact_resource,
            challenge,
            requested_scopes,
        } = options;
        let secure_url = |endpoint: &str| {
            secure_browser_endpoint(address, endpoint).ok_or(BrowserSignInError::InsecurePage)
        };
        let base = secure_url(address)?;
        let loopback = Loopback::bind().map_err(|_| BrowserSignInError::Unavailable)?;
        let redirect = loopback.redirect_uri();
        let mut manager = AuthorizationManager::new(base.clone())
            .await
            .map_err(|_| BrowserSignInError::Unavailable)?;
        let resolution = manager
            .resolve_metadata_from_challenge(challenge)
            .await
            .map_err(|_| BrowserSignInError::Unavailable)?;
        if !resolution.source.is_discovered() {
            return Err(BrowserSignInError::RequiresKey);
        }
        let metadata = resolution.metadata;
        if let Some(issuer) = expected_issuer
            && (metadata.issuer.as_deref() != Some(issuer)
                || !metadata
                    .code_challenge_methods_supported
                    .as_ref()
                    .is_some_and(|methods| methods.iter().any(|method| method == "S256")))
        {
            return Err(BrowserSignInError::UnexpectedReply);
        }
        secure_url(&metadata.authorization_endpoint)?;
        secure_url(&metadata.token_endpoint)?;
        if let Some(issuer) = &metadata.issuer {
            secure_url(issuer)?;
        }
        let supports_cimd = metadata
            .additional_fields
            .get("client_id_metadata_document_supported")
            .and_then(serde_json::Value::as_bool)
            == Some(true);
        let registration = metadata.registration_endpoint.clone();
        let token_endpoint = metadata.token_endpoint.clone();
        let mut revocation_endpoint = metadata
            .additional_fields
            .get("revocation_endpoint")
            .and_then(serde_json::Value::as_str)
            .filter(|endpoint| secure_url(endpoint).is_ok())
            .map(str::to_owned);
        let secret_post = metadata
            .additional_fields
            .get("token_endpoint_auth_methods_supported")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|methods| {
                methods.iter().any(|value| value == "client_secret_post")
                    && !methods.iter().any(|value| value == "client_secret_basic")
            });
        manager.set_metadata(metadata);
        let scopes = if requested_scopes.is_empty() {
            manager.select_initial_scopes(&[]).await
        } else {
            requested_scopes
                .iter()
                .map(|scope| (*scope).to_owned())
                .collect()
        };
        let mut request = AuthorizationRequest::new(redirect)
            .with_scopes(scopes.iter())
            .with_application_type("native");
        let client_secret = if let Some(url) = client_metadata_url.filter(|_| supports_cimd) {
            request = request.with_client_metadata_url(url);
            // The metadata document identifies a client shared across sign-ins.
            revocation_endpoint = None;
            None
        } else {
            let Some(registration) = registration else {
                return Err(BrowserSignInError::RequiresKey);
            };
            secure_url(&registration)?;
            let scopes: Vec<_> = scopes.iter().map(String::as_str).collect();
            let registered = manager
                .register_client("ticketd", redirect, &scopes)
                .await
                .map_err(|_| BrowserSignInError::Unavailable)?;
            request = request.with_preregistered_client(registered.client_id);
            if let Some(secret) = &registered.client_secret {
                request = request.with_client_secret(secret);
            }
            registered.client_secret
        };
        let session = AuthorizationSession::new(manager, request)
            .await
            .map_err(|_| BrowserSignInError::UnexpectedReply)?;
        let authorization_url = secure_url(session.get_authorization_url())?;
        let resource = single_query_parameter(&authorization_url, "resource")
            .ok_or(BrowserSignInError::UnexpectedReply)?;
        if (exact_resource || expected_issuer.is_some()) && resource != base.as_str()
            || single_query_parameter(&authorization_url, "state").is_none()
        {
            return Err(BrowserSignInError::UnexpectedReply);
        }
        let (client_id, _) = session
            .get_credentials()
            .await
            .map_err(|_| BrowserSignInError::UnexpectedReply)?;
        let auth_method = match (client_secret.is_some(), secret_post) {
            (false, _) => BrowserClientAuth::None,
            (true, true) => BrowserClientAuth::ClientSecretPost,
            (true, false) => BrowserClientAuth::ClientSecretBasic,
        };
        Ok(Self {
            loopback,
            authorization_url,
            session,
            grant: BrowserGrant {
                resource,
                token_endpoint,
                revocation_endpoint,
                client_id,
                client_secret,
                auth_method,
                access_token: String::new(),
                refresh_token: None,
                expires_at: None,
            },
        })
    }

    pub fn host(&self) -> &str {
        self.authorization_url.authority()
    }

    pub fn authorization_url(&self) -> &str {
        self.authorization_url.as_str()
    }

    pub async fn finish(self) -> Result<BrowserGrant, BrowserSignInError> {
        let Self {
            loopback,
            authorization_url,
            session,
            mut grant,
        } = self;
        let state = single_query_parameter(&authorization_url, "state")
            .ok_or(BrowserSignInError::UnexpectedReply)?;
        let cancelled = CancelListener(Arc::new(AtomicBool::new(false)));
        let thread_cancelled = cancelled.0.clone();
        let fields = tokio::task::spawn_blocking(move || {
            loopback.wait(
                &state,
                CALLBACK_TIMEOUT,
                &thread_cancelled,
                "Return to ticketd to finish signing in. You can close this tab.",
                "Invalid sign-in callback. Return to ticketd.",
            )
        })
        .await
        .map_err(|_| BrowserSignInError::Unavailable)?
        .map_err(|error| match error {
            LoopbackError::Unavailable => BrowserSignInError::Unavailable,
            LoopbackError::Cancelled => BrowserSignInError::Cancelled,
            LoopbackError::Timeout => BrowserSignInError::Timeout,
        })?;
        if let Some(error) = fields.get("error") {
            return Err(match error.as_str() {
                "access_denied"
                | "consent_required"
                | "interaction_required"
                | "unauthorized_client" => BrowserSignInError::Denied,
                "organization_policy_denied" if grant.resource == crate::Atlassian::RESOURCE => {
                    BrowserSignInError::AdministratorApproval
                }
                _ => BrowserSignInError::UnexpectedReply,
            });
        }
        let code = fields
            .get("code")
            .filter(|value| !value.is_empty())
            .ok_or(BrowserSignInError::UnexpectedReply)?;
        let state = fields
            .get("state")
            .ok_or(BrowserSignInError::UnexpectedReply)?;
        // rmcp includes the code in debug events and can log untrusted responses.
        // Keep the exchange silent even outside ticketd's desktop log layers.
        let token = tokio::time::timeout(
            TOKEN_TIMEOUT,
            session
                .handle_callback_with_issuer(code, state, fields.get("iss").map(String::as_str))
                .with_subscriber(NoSubscriber::default()),
        )
        .await
        .map_err(|_| BrowserSignInError::Timeout)?
        .map_err(|_| BrowserSignInError::UnexpectedReply)?;
        let access = token.access_token().secret();
        if token.token_type() != &BasicTokenType::Bearer
            || access.is_empty()
            || !access.bytes().all(|byte| byte.is_ascii_graphic())
        {
            return Err(BrowserSignInError::UnexpectedReply);
        }
        grant.access_token = access.clone();
        grant.refresh_token = token
            .refresh_token()
            .map(|token| token.secret())
            .filter(|secret| !secret.is_empty())
            .cloned();
        grant.expires_at = token.expires_in().and_then(|expires| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_secs()
                .checked_add(expires.as_secs())
        });
        Ok(grant)
    }
}

struct CancelListener(Arc<AtomicBool>);

impl Drop for CancelListener {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn single_query_parameter(url: &Url, field: &str) -> Option<String> {
    let mut values = url.query_pairs().filter(|(key, _)| key == field);
    let (_, value) = values.next()?;
    values.next().is_none().then(|| value.into_owned())
}

#[cfg(test)]
mod tests;
