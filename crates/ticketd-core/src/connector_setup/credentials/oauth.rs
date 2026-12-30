use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use url::{Host, Url, form_urlencoded};

use crate::connector_setup::{BrowserClientAuth, BrowserGrant};

const REFRESH_TIMEOUT: Duration = Duration::from_secs(15);
const REVOKE_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) enum RefreshError {
    InvalidGrant,
    InvalidClient,
    Temporary,
    OutcomeUnknown,
}

#[derive(Deserialize)]
pub(super) struct Rotation {
    pub(super) access_token: String,
    pub(super) refresh_token: Option<String>,
    pub(super) expires_in: Option<u64>,
    token_type: String,
}

#[derive(Deserialize)]
struct Refusal {
    error: String,
}

pub(super) fn refresh(address: &str, grant: &BrowserGrant) -> Result<Rotation, RefreshError> {
    let refresh_token = grant
        .refresh_token
        .as_deref()
        .ok_or(RefreshError::Temporary)?;
    let (status, body) = post(
        address,
        &grant.token_endpoint,
        grant,
        vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("resource", &grant.resource),
        ],
        REFRESH_TIMEOUT,
    )?;
    if matches!(status, 400 | 401) {
        return Err(
            match body
                .as_deref()
                .and_then(|body| serde_json::from_slice::<Refusal>(body).ok())
                .as_ref()
                .map(|reply| reply.error.as_str())
            {
                Some("invalid_grant") => RefreshError::InvalidGrant,
                Some("invalid_client" | "unauthorized_client") => RefreshError::InvalidClient,
                _ => RefreshError::Temporary,
            },
        );
    }
    if status != 200 {
        // A rejection or a service-unavailable response permits retry. A
        // gateway failure, redirect, or unexpected success cannot rule out rotation.
        return Err(match status {
            400..=407 | 409..=499 | 503 => RefreshError::Temporary,
            _ => RefreshError::OutcomeUnknown,
        });
    }
    let rotation: Rotation = body
        .as_deref()
        .and_then(|body| serde_json::from_slice(body).ok())
        .ok_or(RefreshError::OutcomeUnknown)?;
    if !rotation.token_type.eq_ignore_ascii_case("bearer")
        || rotation.access_token.is_empty()
        || rotation.refresh_token.as_deref().is_some_and(str::is_empty)
        || !rotation
            .access_token
            .bytes()
            .all(|byte| byte.is_ascii_graphic())
    {
        return Err(RefreshError::OutcomeUnknown);
    }
    Ok(rotation)
}

/// Captured under the entry lock during local disconnect. Browser sign-in
/// saves a revocation endpoint only for a client it dynamically registered.
pub struct BrowserRevocation {
    address: String,
    grant: BrowserGrant,
}

impl BrowserRevocation {
    pub(in crate::connector_setup) fn new(address: String, grant: BrowserGrant) -> Option<Self> {
        let endpoint = grant.revocation_endpoint.as_deref()?;
        secure_browser_endpoint(&address, endpoint)?;
        Some(Self { address, grant })
    }

    /// Best-effort and bounded. Call after unlinking, off the Workspace
    /// thread. The service's response cannot change the local outcome.
    pub fn revoke(self) {
        let Some(endpoint) = self.grant.revocation_endpoint.as_deref() else {
            return;
        };
        let (token, hint) = match self.grant.refresh_token.as_deref() {
            Some(refresh) => (refresh, "refresh_token"),
            None => (self.grant.access_token.as_str(), "access_token"),
        };
        let _ = post(
            &self.address,
            endpoint,
            &self.grant,
            vec![("token", token), ("token_type_hint", hint)],
            REVOKE_TIMEOUT,
        );
    }
}

fn post<'a>(
    address: &str,
    endpoint: &str,
    grant: &'a BrowserGrant,
    mut fields: Vec<(&'a str, &'a str)>,
    timeout: Duration,
) -> Result<(u16, Option<Vec<u8>>), RefreshError> {
    let endpoint = secure_browser_endpoint(address, endpoint).ok_or(RefreshError::Temporary)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(None)
        .timeout_global(Some(timeout))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let mut request = agent.post(endpoint.as_str());
    match grant.auth_method {
        BrowserClientAuth::None => fields.push(("client_id", &grant.client_id)),
        BrowserClientAuth::ClientSecretBasic => {
            let secret = grant
                .client_secret
                .as_deref()
                .ok_or(RefreshError::Temporary)?;
            let id =
                form_urlencoded::byte_serialize(grant.client_id.as_bytes()).collect::<String>();
            let secret = form_urlencoded::byte_serialize(secret.as_bytes()).collect::<String>();
            let authorization = format!("Basic {}", STANDARD.encode(format!("{id}:{secret}")));
            let mut header = ureq::http::HeaderValue::from_str(&authorization)
                .map_err(|_| RefreshError::Temporary)?;
            header.set_sensitive(true);
            request = request.header(ureq::http::header::AUTHORIZATION, header);
        }
        BrowserClientAuth::ClientSecretPost => {
            fields.push(("client_id", &grant.client_id));
            fields.push((
                "client_secret",
                grant
                    .client_secret
                    .as_deref()
                    .ok_or(RefreshError::Temporary)?,
            ));
        }
    }
    // Provider replies are untrusted and may repeat credentials.
    tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), || {
        let mut response = request.send_form(fields).map_err(|error| match error {
            ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => RefreshError::Temporary,
            ureq::Error::Io(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                RefreshError::Temporary
            }
            // A connection lost after submission can hide a successful exchange.
            _ => RefreshError::OutcomeUnknown,
        })?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_vec()
            .ok();
        Ok((status, body))
    })
}

/// Validates a discovered OAuth endpoint before a browser flow or renewal uses it.
pub fn secure_browser_endpoint(address: &str, endpoint: &str) -> Option<Url> {
    fn loopback(url: &Url) -> bool {
        match url.host() {
            Some(Host::Domain("localhost")) => true,
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        }
    }
    let url = Url::parse(endpoint).ok()?;
    let local = loopback(&url);
    let allow_local = Url::parse(address).is_ok_and(|address| loopback(&address));
    (url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && (url.scheme() == "https" && (!local || allow_local)
            || url.scheme() == "http" && local && allow_local))
        .then_some(url)
}
