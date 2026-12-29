use rmcp::{
    RoleClient, ServiceError,
    model::{CallToolRequestParams, CallToolResult},
    service::Peer,
};
use serde::Deserialize;
use ticketd_core::connector_setup::{
    BrowserGrant, BrowserSignInError, CheckedConnectorSignIn, PendingBrowserSignIn,
    PluginConnectorId, notion_tool,
};

use crate::{Account, BrowserSignIn, SignIn, SignInError, ToolKind, setup_mcp};

const ISSUER: &str = "https://mcp.notion.com";
const ACCOUNT_TOOL: &str = "notion-get-self";

#[derive(Default)]
pub struct Notion;

impl Notion {
    pub const ADDRESS: &str = "https://mcp.notion.com/mcp";
    pub const ASYNC_TASK_TOOL: &str = "notion-get-async-task";

    pub async fn prepare_browser(&self) -> Result<BrowserSignIn, BrowserSignInError> {
        BrowserSignIn::prepare_with_issuer(Self::ADDRESS, None, Some(ISSUER))
            .await
            .map_err(|error| match error {
                BrowserSignInError::RequiresKey => BrowserSignInError::Unavailable,
                other => other,
            })
    }

    pub async fn check_browser(
        &self,
        pending: PendingBrowserSignIn,
        grant: BrowserGrant,
    ) -> Result<CheckedConnectorSignIn, ticketd_core::Error> {
        if pending.connector() != PluginConnectorId::Notion || grant.resource != Self::ADDRESS {
            return Err(BrowserSignInError::UnexpectedReply.into());
        }
        let SignIn { account, tools } =
            setup_mcp::check_browser(verify(Self::ADDRESS, &grant.access_token)).await?;
        pending.check_with_account(Self::ADDRESS, grant, account, tools)
    }
}

pub(crate) async fn verify(address: &str, token: &str) -> Result<SignIn, SignInError> {
    let client = setup_mcp::setup_client()?;
    setup_mcp::inspect(&client, address, token, async |line, inventory| {
        let account_available = inventory.iter().any(|tool| {
            tool.name == ACCOUNT_TOOL
                && tool
                    .input_schema
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    == Some("object")
                && tool
                    .input_schema
                    .get("required")
                    .is_none_or(|required| required.as_array().is_some_and(Vec::is_empty))
        });
        if !account_available {
            return Err(SignInError::UnexpectedReply);
        }
        // A status lookup is available only to ticketd, after a change starts.
        // Keep its verified schema for the broker without adding it to policy.
        let tools = setup_mcp::checked_shapes(inventory, |name| match name {
            Notion::ASYNC_TASK_TOOL => Some(ToolKind::Read),
            _ => notion_tool(name).map(|tool| tool.kind),
        })?;
        if !tools.iter().any(|tool| notion_tool(&tool.name).is_some()) {
            return Err(SignInError::UnexpectedReply);
        }
        let account = account(line, token).await?;
        Ok(SignIn { account, tools })
    })
    .await
}

async fn account(line: &Peer<RoleClient>, token: &str) -> Result<Account, SignInError> {
    let params = CallToolRequestParams::new(ACCOUNT_TOOL).with_arguments(Default::default());
    let reply = line.call_tool(params).await.map_err(|error| match error {
        ServiceError::TransportSend(error) => setup_mcp::transport_error(&error),
        _ => SignInError::UnexpectedReply,
    })?;
    project_account(&reply, token)
}

#[derive(Deserialize)]
struct Identity {
    user: IdentityPart,
    workspace: IdentityPart,
}

#[derive(Deserialize)]
struct IdentityPart {
    id: String,
    name: String,
}

fn project_account(reply: &CallToolResult, token: &str) -> Result<Account, SignInError> {
    if reply.is_error == Some(true) {
        return Err(SignInError::UnexpectedReply);
    }
    // Notion returns the identity as JSON in a text content block. Email,
    // when present, is never copied into the connection.
    let [block] = reply.content.as_slice() else {
        return Err(SignInError::UnexpectedReply);
    };
    let text = &block.as_text().ok_or(SignInError::UnexpectedReply)?.text;
    if text.len() > 64 * 1024 || text.contains(token) {
        return Err(SignInError::UnexpectedReply);
    }
    let Identity { user, workspace } =
        serde_json::from_str(text).map_err(|_| SignInError::UnexpectedReply)?;
    Ok(Account {
        id: user.id,
        name: display_name(user.name, "Notion account"),
        workspace_id: workspace.id,
        workspace: display_name(workspace.name, "Notion workspace"),
    })
}

fn display_name(name: String, fallback: &str) -> String {
    if name.trim().is_empty() {
        fallback.into()
    } else {
        name
    }
}
