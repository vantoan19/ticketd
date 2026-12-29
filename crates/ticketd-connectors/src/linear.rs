use std::{sync::Arc, time::Duration};

use reqwest::{Client, StatusCode, header};
use rmcp::{
    ClientHandler, ServiceExt,
    model::{ClientConfig, PaginatedRequestParams, ProtocolVersion, Tool},
    service::ClientInitializeError,
    transport::{
        common::client_side_sse::NeverRetry,
        streamable_http_client::{
            StreamableHttpClientTransport, StreamableHttpClientTransportConfig, StreamableHttpError,
        },
    },
};
use serde::Deserialize;
use serde_json::json;
use ticketd_core::connector_setup::{
    BrowserGrant, BrowserSignInError, CheckedConnectorSignIn, PendingBrowserSignIn,
    validate_pasted_api_key,
};

use crate::{Account, BrowserSignIn, Server, SignIn, SignInError, ToolKind, ToolShape};

const MCP: &str = "https://mcp.linear.app/mcp";
const GRAPHQL: &str = "https://api.linear.app/graphql";
const DEADLINE: Duration = Duration::from_secs(30);
const RESPONSE_LIMIT: usize = 16 * 1024 * 1024;
const TOOL_PAGE_LIMIT: usize = 100;
const TOOL_COUNT_LIMIT: usize = 2048;

/// Linear's connector uses the services' published endpoints. Alternate
/// addresses are available only to the loopback protocol tests.
#[derive(Default)]
pub struct Linear;

impl Server for Linear {
    fn address(&self) -> &'static str {
        MCP
    }

    async fn sign_in(&self, key: &str) -> Result<SignIn, SignInError> {
        check(MCP, GRAPHQL, key).await
    }
}

impl Linear {
    pub async fn prepare_browser(&self) -> Result<BrowserSignIn, BrowserSignInError> {
        // No Client ID Metadata Document has been published for ticketd.
        BrowserSignIn::prepare(MCP, None).await
    }

    pub async fn check_browser(
        &self,
        pending: PendingBrowserSignIn,
        grant: BrowserGrant,
    ) -> Result<CheckedConnectorSignIn, ticketd_core::Error> {
        let client = setup_client().map_err(|_| BrowserSignInError::Unavailable)?;
        // The MCP grant is verified only at its intended resource. In particular
        // the Linear GraphQL API cannot verify the account for an MCP grant.
        let tools = tokio::time::timeout(DEADLINE, discover(&client, MCP, &grant.access_token))
            .await
            .map_err(|_| BrowserSignInError::Timeout)?
            .map_err(|error| match error {
                SignInError::Refused => BrowserSignInError::Denied,
                SignInError::Timeout => BrowserSignInError::Timeout,
                SignInError::Unavailable | SignInError::RateLimited => {
                    BrowserSignInError::Unavailable
                }
                SignInError::InvalidKey | SignInError::UnexpectedReply => {
                    BrowserSignInError::UnexpectedReply
                }
            })?;
        pending.check(MCP, grant, tools)
    }
}

struct SignInClient;

impl ClientHandler for SignInClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default().with_protocol_version(ProtocolVersion::V_2025_11_25)
    }
}

async fn check(mcp: &str, graphql: &str, key: &str) -> Result<SignIn, SignInError> {
    validate_pasted_api_key(key)?;
    let client = setup_client()?;
    tokio::time::timeout(DEADLINE, async {
        let tools = discover(&client, mcp, key).await?;
        let account = account(&client, graphql, key).await?;
        Ok(SignIn { account, tools })
    })
    .await
    .map_err(|_| SignInError::Timeout)?
}

fn setup_client() -> Result<Client, SignInError> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| SignInError::Unavailable)
}

async fn discover(
    client: &Client,
    endpoint: &str,
    key: &str,
) -> Result<Vec<ToolShape>, SignInError> {
    let mut config = StreamableHttpClientTransportConfig::with_uri(endpoint.to_owned())
        .auth_header(key)
        .max_json_response_size(RESPONSE_LIMIT)
        .max_sse_event_size(RESPONSE_LIMIT)
        .max_error_response_size(0)
        .reinit_on_expired_session(false);
    config.retry_config = Arc::new(NeverRetry::default());
    let line = SignInClient
        .serve(StreamableHttpClientTransport::with_client(
            client.clone(),
            config,
        ))
        .await
        .map_err(initialize_error)?;
    let result = list_tools(&line).await;
    // Close the setup line before the verified sign-in can be installed.
    let _ = line.cancel().await;
    let mut tools = Vec::new();
    for tool in result? {
        let name = tool.name.as_ref();
        if name.len() > 128 || name.is_empty() || name.contains(key) {
            return Err(SignInError::UnexpectedReply);
        }
        // Linear's explicit read list takes precedence over server hints.
        // New and unfamiliar tools are treated as changes.
        let kind = match name {
            "search_issues" | "list_issues" | "get_issue" | "list_projects" | "get_project"
            | "list_comments" | "list_teams" | "get_team" => ToolKind::Read,
            _ => ToolKind::Change,
        };
        tools.push(ToolShape {
            name: name.to_owned(),
            kind,
            input: serde_json::Value::Object((*tool.input_schema).clone()),
            output: tool
                .output_schema
                .map(|schema| serde_json::Value::Object((*schema).clone())),
        });
    }
    if tools.is_empty() {
        return Err(SignInError::UnexpectedReply);
    }
    tools.sort_unstable_by(|first, second| first.name.cmp(&second.name));
    if tools.windows(2).any(|pair| pair[0].name == pair[1].name) {
        return Err(SignInError::UnexpectedReply);
    }
    Ok(tools)
}

async fn list_tools(
    line: &rmcp::service::Peer<rmcp::RoleClient>,
) -> Result<Vec<Tool>, SignInError> {
    let mut tools = Vec::new();
    let mut cursor = None;
    for _ in 0..TOOL_PAGE_LIMIT {
        let params =
            cursor.map(|cursor| PaginatedRequestParams::default().with_cursor(Some(cursor)));
        let page = line.list_tools(params).await.map_err(|error| match error {
            rmcp::ServiceError::TransportSend(error) => transport_error(&error),
            _ => SignInError::UnexpectedReply,
        })?;
        if page.tools.len() > TOOL_COUNT_LIMIT - tools.len() {
            return Err(SignInError::UnexpectedReply);
        }
        tools.extend(page.tools);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(tools);
        }
    }
    Err(SignInError::UnexpectedReply)
}

fn initialize_error(error: ClientInitializeError) -> SignInError {
    match error {
        ClientInitializeError::TransportError { error, .. } => transport_error(&error),
        _ => SignInError::UnexpectedReply,
    }
}

fn transport_error(error: &rmcp::transport::DynamicTransportError) -> SignInError {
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

fn http_error(status: StatusCode) -> SignInError {
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => SignInError::Refused,
        StatusCode::TOO_MANY_REQUESTS => SignInError::RateLimited,
        status if status.is_server_error() => SignInError::Unavailable,
        _ => SignInError::UnexpectedReply,
    }
}

fn http_request_error(error: &reqwest::Error) -> SignInError {
    if error.is_timeout() {
        SignInError::Timeout
    } else {
        SignInError::Unavailable
    }
}

#[derive(Deserialize)]
struct AccountReply {
    data: Option<ViewerAndWorkspace>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

#[derive(Deserialize)]
struct GraphqlError {
    #[serde(default)]
    extensions: serde_json::Value,
}

impl GraphqlError {
    fn guidance(&self) -> Option<SignInError> {
        ["code", "type"]
            .into_iter()
            .filter_map(|name| self.extensions[name].as_str())
            .map(|code| code.to_ascii_uppercase().replace(['_', '-', ' '], ""))
            .find_map(|code| match code.as_str() {
                "AUTHENTICATIONERROR"
                | "UNAUTHENTICATED"
                | "INVALIDAPIKEY"
                | "FORBIDDEN"
                | "FORBIDDENERROR"
                | "PERMISSIONDENIED" => Some(SignInError::Refused),
                "RATELIMITED" => Some(SignInError::RateLimited),
                "INTERNALSERVERERROR" | "SERVICEUNAVAILABLE" => Some(SignInError::Unavailable),
                _ => None,
            })
    }
}

#[derive(Deserialize)]
struct ViewerAndWorkspace {
    viewer: Viewer,
    organization: Organization,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Viewer {
    id: String,
    display_name: String,
}

#[derive(Deserialize)]
struct Organization {
    id: String,
    name: String,
}

async fn account(client: &Client, endpoint: &str, key: &str) -> Result<Account, SignInError> {
    let mut authorization =
        header::HeaderValue::from_str(key).map_err(|_| SignInError::InvalidKey)?;
    authorization.set_sensitive(true);
    let mut reply = client
        .post(endpoint)
        .header(header::AUTHORIZATION, authorization)
        .json(&json!({
            "query": "query { viewer { id displayName } organization { id name } }"
        }))
        .send()
        .await
        .map_err(|error| http_request_error(&error))?;
    let status = reply.status();
    if !status.is_success() && status != StatusCode::BAD_REQUEST {
        return Err(http_error(status));
    }

    const ACCOUNT_LIMIT: usize = 64 * 1024;
    let mut bytes = Vec::new();
    while let Some(chunk) = reply
        .chunk()
        .await
        .map_err(|error| http_request_error(&error))?
    {
        if chunk.len() > ACCOUNT_LIMIT - bytes.len() {
            return Err(SignInError::UnexpectedReply);
        }
        bytes.extend_from_slice(&chunk);
    }
    let reply: AccountReply =
        serde_json::from_slice(&bytes).map_err(|_| SignInError::UnexpectedReply)?;
    if !reply.errors.is_empty() {
        return Err(reply
            .errors
            .iter()
            .find_map(GraphqlError::guidance)
            .unwrap_or(SignInError::UnexpectedReply));
    }
    let data = reply
        .data
        .filter(|_| status.is_success())
        .ok_or(SignInError::UnexpectedReply)?;
    for value in [
        &data.viewer.id,
        &data.viewer.display_name,
        &data.organization.id,
        &data.organization.name,
    ] {
        if value.is_empty()
            || value.len() > 512
            || value.chars().any(char::is_control)
            || value.contains(key)
        {
            return Err(SignInError::UnexpectedReply);
        }
    }
    Ok(Account {
        id: data.viewer.id,
        name: data.viewer.display_name,
        workspace_id: data.organization.id,
        workspace: data.organization.name,
    })
}

#[cfg(test)]
mod tests;
