pub mod calls;
#[cfg(test)]
mod setup_tests;

use reqwest::{Client, StatusCode, header};
use serde::Deserialize;
use serde_json::json;
use ticketd_core::connector_setup::{
    BrowserGrant, BrowserSignInError, CheckedConnectorSignIn, CheckedLinearSourceSignIn,
    LINEAR_CHANGES, LINEAR_MCP_ADDRESS as MCP, LINEAR_RETRIEVE, PendingBrowserSignIn,
    PendingLinearSourceSignIn, PluginConnectorId, validate_pasted_api_key,
};

use crate::{Account, BrowserSignIn, Server, SignIn, SignInError, ToolKind, ToolShape, setup_mcp};
use setup_mcp::{DEADLINE, http_error, http_request_error, setup_client};

const GRAPHQL: &str = "https://api.linear.app/graphql";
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
    pub async fn check_source_sign_in(
        &self,
        pending: PendingLinearSourceSignIn,
    ) -> Result<CheckedLinearSourceSignIn, ticketd_core::Error> {
        pending
            .check(self, |server, key| Box::pin(server.sign_in(key)))
            .await
    }

    pub async fn prepare_browser(&self) -> Result<BrowserSignIn, BrowserSignInError> {
        // No Client ID Metadata Document has been published for ticketd.
        BrowserSignIn::prepare(MCP, None).await
    }

    pub async fn check_browser(
        &self,
        pending: PendingBrowserSignIn,
        grant: BrowserGrant,
    ) -> Result<CheckedConnectorSignIn, ticketd_core::Error> {
        if pending.connector() != PluginConnectorId::Linear {
            return Err(BrowserSignInError::UnexpectedReply.into());
        }
        let tools = async {
            let client = setup_client()?;
            discover(&client, MCP, &grant.access_token).await
        };
        let tools = setup_mcp::check_browser(tools).await?;
        pending.check(MCP, grant, tools)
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

async fn discover(
    client: &Client,
    endpoint: &str,
    key: &str,
) -> Result<Vec<ToolShape>, SignInError> {
    setup_mcp::inspect(client, endpoint, key, async |_, tools| {
        let checked = setup_mcp::checked_shapes(tools, |name| {
            // New and unfamiliar Linear tools are treated as changes.
            Some(if calls::is_reviewed_tool(name) {
                ToolKind::Read
            } else {
                LINEAR_CHANGES
                    .iter()
                    .find(|tool| tool.wire == name)
                    .map_or(ToolKind::Change, |tool| tool.kind)
            })
        })?;
        let tools: Vec<_> = checked
            .iter()
            .filter(|shape| {
                if shape.name == LINEAR_RETRIEVE {
                    return calls::offers_issue_reads(&shape.input);
                }
                let mut actions = LINEAR_CHANGES
                    .iter()
                    .filter(|action| action.wire == shape.name)
                    .peekable();
                actions.peek().is_none()
                    || actions.any(|action| action.checked_shape(&checked).is_some())
            })
            .cloned()
            .collect();
        if tools.is_empty() {
            return Err(SignInError::NoCompatibleTools);
        }
        Ok(tools)
    })
    .await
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
