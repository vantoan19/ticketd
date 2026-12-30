use std::{collections::HashSet, future::Future, sync::Arc, time::Duration};

use reqwest::{Client, StatusCode};
use rmcp::{
    ClientHandler, ClientLifecycleMode, ClientServiceExt, RoleClient, Service, ServiceExt,
    model::{ClientConfig, ErrorCode, PaginatedRequestParams, ProtocolVersion, Tool},
    service::{ClientInitializeError, Peer, RunningService},
    transport::{
        Transport,
        common::client_side_sse::NeverRetry,
        streamable_http_client::{
            StreamableHttpClientTransport, StreamableHttpClientTransportConfig, StreamableHttpError,
        },
    },
};
use serde_json::Value;
use ticketd_core::connector_setup::BrowserSignInError;
use tracing::{instrument::WithSubscriber, subscriber::NoSubscriber};

use crate::{SignInError, ToolKind, ToolShape};

pub(crate) const DEADLINE: Duration = Duration::from_secs(30);
pub(crate) const RESPONSE_LIMIT: usize = 16 * 1024 * 1024;
pub(crate) const TOOL_PAGE_LIMIT: usize = 100;
pub(crate) const TOOL_COUNT_LIMIT: usize = 2048;

struct SignInClient;

impl ClientHandler for SignInClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default().with_protocol_version(ProtocolVersion::V_2025_11_25)
    }
}

/// Retry negotiation on a fresh transport only if initialize is unsupported.
pub(crate) async fn serve_hosted<S, T>(
    new_line: impl Fn() -> (S, T),
) -> Result<RunningService<RoleClient, S>, Box<ClientInitializeError>>
where
    S: Service<RoleClient>,
    T: Transport<RoleClient> + 'static,
{
    let (client, transport) = new_line();
    let result = match client.serve(transport).await {
        Err(ClientInitializeError::JsonRpcError(error))
            if error.code == ErrorCode::METHOD_NOT_FOUND =>
        {
            let (client, transport) = new_line();
            client
                .serve_with_lifecycle(
                    transport,
                    ClientLifecycleMode::Discover {
                        preferred_versions: vec![ProtocolVersion::V_2026_07_28],
                    },
                )
                .await
        }
        other => other,
    };
    result.map_err(Box::new)
}

pub(crate) async fn check_browser<T>(
    verify: impl Future<Output = Result<T, SignInError>>,
) -> Result<T, BrowserSignInError> {
    tokio::time::timeout(DEADLINE, verify)
        .await
        .map_err(|_| BrowserSignInError::Timeout)?
        .map_err(|error| match error {
            SignInError::AdministratorApproval => BrowserSignInError::AdministratorApproval,
            SignInError::NoCompatibleTools => BrowserSignInError::NoCompatibleTools,
            SignInError::Refused => BrowserSignInError::Denied,
            SignInError::Timeout => BrowserSignInError::Timeout,
            SignInError::Unavailable | SignInError::RateLimited => BrowserSignInError::Unavailable,
            SignInError::InvalidKey | SignInError::UnexpectedReply => {
                BrowserSignInError::UnexpectedReply
            }
        })
}

pub(crate) fn setup_client() -> Result<Client, SignInError> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| SignInError::Unavailable)
}

pub(crate) async fn inspect<T>(
    client: &Client,
    endpoint: &str,
    key: &str,
    verify: impl AsyncFnOnce(&Peer<RoleClient>, Vec<Tool>) -> Result<T, SignInError>,
) -> Result<T, SignInError> {
    inspect_inner(client, endpoint, Some(key), verify)
        .with_subscriber(NoSubscriber::default())
        .await
        .map_err(InspectError::guidance)
}

pub(crate) async fn inspect_folder(
    client: &Client,
    endpoint: &str,
    key: Option<&str>,
) -> Result<Vec<Tool>, InspectError> {
    tokio::time::timeout(
        DEADLINE,
        inspect_inner(
            client,
            endpoint,
            key,
            async |_: &Peer<RoleClient>, tools| Ok(tools),
        )
        .with_subscriber(NoSubscriber::default()),
    )
    .await
    .map_err(|_| InspectError::Service(SignInError::Timeout))?
}

/// Only an actual HTTP 401 can start reactive browser discovery.
pub(crate) enum InspectError {
    Unauthorized(Option<String>),
    Service(SignInError),
}

impl InspectError {
    pub(crate) fn guidance(self) -> SignInError {
        match self {
            Self::Unauthorized(_) => SignInError::Refused,
            Self::Service(error) => error,
        }
    }

    fn transport(error: &rmcp::transport::DynamicTransportError) -> Self {
        match error
            .error
            .downcast_ref::<StreamableHttpError<reqwest::Error>>()
        {
            Some(StreamableHttpError::AuthRequired(challenge)) => {
                Self::Unauthorized(Some(challenge.www_authenticate_header.clone()))
            }
            Some(StreamableHttpError::HttpStatus(status)) if status.status == 401 => {
                Self::Unauthorized(None)
            }
            // The reqwest adapter formats this prefix itself. Error bodies are disabled.
            Some(StreamableHttpError::UnexpectedServerResponse(status))
                if status.starts_with("HTTP 401 ") =>
            {
                Self::Unauthorized(None)
            }
            Some(StreamableHttpError::Client(error))
                if error.status() == Some(StatusCode::UNAUTHORIZED) =>
            {
                Self::Unauthorized(None)
            }
            _ => Self::Service(transport_error(error)),
        }
    }
}

impl From<SignInError> for InspectError {
    fn from(error: SignInError) -> Self {
        Self::Service(error)
    }
}

async fn inspect_inner<T>(
    client: &Client,
    endpoint: &str,
    key: Option<&str>,
    verify: impl AsyncFnOnce(&Peer<RoleClient>, Vec<Tool>) -> Result<T, SignInError>,
) -> Result<T, InspectError> {
    let mut config = StreamableHttpClientTransportConfig::with_uri(endpoint.to_owned())
        .max_json_response_size(RESPONSE_LIMIT)
        .max_sse_event_size(RESPONSE_LIMIT)
        .max_error_response_size(0)
        .reinit_on_expired_session(false);
    if let Some(key) = key {
        config = config.auth_header(key);
    }
    config.retry_config = Arc::new(NeverRetry::default());
    let line = serve_hosted(|| {
        (
            SignInClient,
            StreamableHttpClientTransport::with_client(client.clone(), config.clone()),
        )
    })
    .await
    .map_err(|error| initialize_error(*error))?;
    let result = async {
        let tools = list_tools(&line, key).await?;
        verify(&line, tools).await.map_err(InspectError::Service)
    }
    .await;
    // Close the setup line before a verified sign-in can be installed.
    let _ = line.cancel().await;
    result
}

/// A live declaration that a tool can write overrides a reviewed read classification.
pub(crate) fn compatible_read_hint(tool: &Tool, kind: ToolKind) -> bool {
    kind != ToolKind::Read
        || tool
            .annotations
            .as_ref()
            .and_then(|hint| hint.read_only_hint)
            != Some(false)
}

pub(crate) fn checked_shapes(
    inventory: Vec<Tool>,
    classify: impl Fn(&str) -> Option<ToolKind>,
) -> Result<Vec<ToolShape>, SignInError> {
    let mut tools = Vec::new();
    let mut incompatible_read = false;
    for tool in inventory {
        let Some(kind) = classify(&tool.name) else {
            continue;
        };
        if !compatible_read_hint(&tool, kind) {
            incompatible_read = true;
            continue;
        }
        tools.push(ToolShape {
            name: tool.name.into_owned(),
            kind,
            input: serde_json::Value::Object((*tool.input_schema).clone()),
            output: tool
                .output_schema
                .map(|schema| serde_json::Value::Object((*schema).clone())),
        });
    }
    if tools.is_empty() {
        return Err(if incompatible_read {
            SignInError::NoCompatibleTools
        } else {
            SignInError::UnexpectedReply
        });
    }
    tools.sort_unstable_by(|first, second| first.name.cmp(&second.name));
    Ok(tools)
}

async fn list_tools(line: &Peer<RoleClient>, key: Option<&str>) -> Result<Vec<Tool>, InspectError> {
    let mut tools = Vec::new();
    let mut cursor = None;
    let mut names = HashSet::new();
    let mut bytes_left = RESPONSE_LIMIT;
    for _ in 0..TOOL_PAGE_LIMIT {
        let params =
            cursor.map(|cursor| PaginatedRequestParams::default().with_cursor(Some(cursor)));
        let page = line.list_tools(params).await.map_err(|error| match error {
            rmcp::ServiceError::TransportSend(error) => InspectError::transport(&error),
            _ => InspectError::Service(SignInError::UnexpectedReply),
        })?;
        if page.tools.len() > TOOL_COUNT_LIMIT - tools.len() {
            return Err(SignInError::UnexpectedReply.into());
        }
        for tool in &page.tools {
            let name = tool.name.as_ref();
            let encoded = serde_json::to_string(tool).map_err(|_| SignInError::UnexpectedReply)?;
            if name.len() > 128
                || name.is_empty()
                || !names.insert(name.to_owned())
                || key.is_some_and(|key| encoded.contains(key))
                || encoded.len() > bytes_left
            {
                return Err(SignInError::UnexpectedReply.into());
            }
            bytes_left -= encoded.len();
        }
        tools.extend(page.tools);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(tools);
        }
    }
    Err(SignInError::UnexpectedReply.into())
}

fn initialize_error(error: ClientInitializeError) -> InspectError {
    match error {
        ClientInitializeError::TransportError { error, .. } => InspectError::transport(&error),
        _ => SignInError::UnexpectedReply.into(),
    }
}

pub(crate) fn transport_error(error: &rmcp::transport::DynamicTransportError) -> SignInError {
    match error
        .error
        .downcast_ref::<StreamableHttpError<reqwest::Error>>()
    {
        Some(StreamableHttpError::AuthRequired(_) | StreamableHttpError::InsufficientScope(_)) => {
            SignInError::Refused
        }
        Some(StreamableHttpError::HttpStatus(status)) => StatusCode::from_u16(status.status)
            .map(http_error)
            .unwrap_or(SignInError::UnexpectedReply),
        Some(StreamableHttpError::UnexpectedServerResponse(message))
            if message.starts_with("HTTP 401") || message.starts_with("HTTP 403") =>
        {
            SignInError::Refused
        }
        Some(StreamableHttpError::Client(error)) => http_request_error(error),
        _ => SignInError::UnexpectedReply,
    }
}

pub(crate) fn http_error(status: StatusCode) -> SignInError {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => SignInError::Refused,
        StatusCode::TOO_MANY_REQUESTS => SignInError::RateLimited,
        status if status.is_server_error() => SignInError::Unavailable,
        _ => SignInError::UnexpectedReply,
    }
}

pub(crate) fn http_request_error(error: &reqwest::Error) -> SignInError {
    if error.is_timeout() {
        SignInError::Timeout
    } else {
        SignInError::Unavailable
    }
}

pub(crate) fn no_arguments(tool: &Tool, name: &str) -> bool {
    tool.name == name
        && tool
            .annotations
            .as_ref()
            .and_then(|hint| hint.read_only_hint)
            != Some(false)
        && tool.input_schema.get("type").and_then(Value::as_str) == Some("object")
        && jsonschema::validator_for(&Value::Object((*tool.input_schema).clone()))
            .is_ok_and(|schema| schema.is_valid(&Value::Object(serde_json::Map::new())))
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    use super::*;

    #[tokio::test]
    async fn only_an_http_401_carries_the_browser_discovery_challenge() {
        for (status, unauthorized, challenge) in [
            ("401 Unauthorized", true, true),
            ("401 Unauthorized", true, false),
            ("403 Forbidden", false, true),
            ("200 OK", false, false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}/mcp", listener.local_addr().unwrap());
            let challenge_line = "Bearer resource_metadata=\"https://synthetic.example/metadata\"";
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    assert!(stream.read_line(&mut line).await.unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut bytes = vec![0; length];
                stream.read_exact(&mut bytes).await.unwrap();
                let request: Value = serde_json::from_slice(&bytes).unwrap();
                let headers = if challenge {
                    format!("WWW-Authenticate: {challenge_line}\r\n")
                } else {
                    String::new()
                };
                let body = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": request["id"],
                    "error": {"code":-32000,"message":"HTTP 401 Unauthorized"},
                })
                .to_string();
                stream.get_mut().write_all(format!(
                    "HTTP/1.1 {status}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                ).as_bytes()).await.unwrap();
            });
            let error = inspect_folder(&setup_client().unwrap(), &endpoint, None)
                .await
                .unwrap_err();
            if unauthorized {
                assert!(
                    matches!(error, InspectError::Unauthorized(value) if value.as_deref() == challenge.then_some(challenge_line))
                );
            } else {
                assert!(matches!(error, InspectError::Service(_)));
            }
            server.await.unwrap();
        }
    }
}
