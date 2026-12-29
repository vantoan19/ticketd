use std::collections::{BTreeMap, BTreeSet};

use rmcp::{
    RoleClient, ServiceError,
    model::{CallToolRequestParams, CallToolResponse, Tool},
    service::Peer,
};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use ticketd_core::connector_setup::{
    ATLASSIAN_ADDRESS, BrowserGrant, BrowserSignInError, CheckedConnectorSignIn,
    PendingBrowserSignIn, PluginConnectorId, atlassian_tool,
};
use url::Url;
use uuid::Uuid;

use crate::{Account, BrowserSignIn, SignIn, SignInError, ToolKind, setup_mcp};

const ISSUER: &str = "https://mcp.atlassian.com";
pub(crate) const RESOURCES: &str = "getAccessibleAtlassianResources";
const IDENTITY: &str = "atlassianUserInfo";
const MAX_SITES: usize = 100;

#[derive(Default)]
pub struct Atlassian;

impl Atlassian {
    pub const ADDRESS: &str = ATLASSIAN_ADDRESS;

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
        if pending.connector() != PluginConnectorId::Atlassian || grant.resource != Self::ADDRESS {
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
        if !inventory.iter().any(|tool| no_arguments(tool, RESOURCES))
            || !inventory.iter().any(|tool| no_arguments(tool, IDENTITY))
        {
            return Err(SignInError::UnexpectedReply);
        }
        let inventory = inventory
            .into_iter()
            .filter(|tool| {
                tool.name == RESOURCES
                    || crate::reads::atlassian::supports(
                        &tool.name,
                        &Value::Object((*tool.input_schema).clone()),
                    ) && atlassian_tool(&tool.name).is_some_and(|reviewed| {
                        reviewed.kind != ToolKind::Read
                            || tool
                                .annotations
                                .as_ref()
                                .and_then(|hint| hint.read_only_hint)
                                != Some(false)
                    })
            })
            .collect();
        let tools = setup_mcp::checked_shapes(inventory, |name| match name {
            RESOURCES => Some(ToolKind::Read),
            _ => atlassian_tool(name).map(|tool| tool.kind),
        })?;
        if tools.len() < 2 {
            return Err(SignInError::UnexpectedReply);
        }
        // Atlassian requires the site check before calling any other tool.
        let resources = hidden_read(line, RESOURCES, token).await?;
        let sites = sites(&resources).ok_or(SignInError::UnexpectedReply)?;
        if sites.is_empty() {
            return Err(SignInError::Refused);
        }
        let identity = hidden_read(line, IDENTITY, token).await?;
        let identity: Identity =
            serde_json::from_value(mcp_payload(&identity).ok_or(SignInError::UnexpectedReply)?)
                .map_err(|_| SignInError::UnexpectedReply)?;
        let mut names = sites.keys().map(String::as_str);
        let first = names.next().ok_or(SignInError::UnexpectedReply)?;
        let mut workspace = first.trim_start_matches("https://").to_owned();
        for site in names {
            let name = site.trim_start_matches("https://");
            if workspace.len() + name.len() + 2 > 480 {
                use std::fmt::Write;
                let _ = write!(workspace, " and more ({} sites)", sites.len());
                break;
            }
            workspace.push_str(", ");
            workspace.push_str(name);
        }
        Ok(SignIn {
            account: Account {
                id: identity.account_id,
                name: identity.name,
                workspace_id: site_binding(&sites),
                workspace,
            },
            tools,
        })
    })
    .await
}

#[derive(Deserialize)]
struct Identity {
    account_id: String,
    name: String,
}

fn no_arguments(tool: &Tool, name: &str) -> bool {
    tool.name == name
        && tool
            .annotations
            .as_ref()
            .and_then(|hint| hint.read_only_hint)
            != Some(false)
        && tool.input_schema.get("type").and_then(Value::as_str) == Some("object")
        && ["required", "properties"].into_iter().all(|field| {
            tool.input_schema
                .get(field)
                .is_none_or(|value| match field {
                    "required" => value.as_array().is_some_and(Vec::is_empty),
                    _ => value.as_object().is_some_and(serde_json::Map::is_empty),
                })
        })
}

async fn hidden_read(
    line: &Peer<RoleClient>,
    tool: &'static str,
    token: &str,
) -> Result<Value, SignInError> {
    let call = CallToolRequestParams::new(tool).with_arguments(Default::default());
    let response = line
        .call_tool_once(call)
        .await
        .map_err(|error| match error {
            ServiceError::TransportSend(error) => setup_mcp::transport_error(&error),
            _ => SignInError::UnexpectedReply,
        })?;
    let CallToolResponse::Complete(response) = response else {
        return Err(SignInError::UnexpectedReply);
    };
    let encoded = serde_json::to_string(&response).map_err(|_| SignInError::UnexpectedReply)?;
    if encoded.len() > 256 * 1024 || encoded.contains(token) {
        return Err(SignInError::UnexpectedReply);
    }
    let value = serde_json::to_value(response).map_err(|_| SignInError::UnexpectedReply)?;
    if administrator_denied(&value) {
        return Err(SignInError::AdministratorApproval);
    }
    Ok(value)
}

pub(crate) fn site_origin(input: &str) -> Option<String> {
    let url = Url::parse(input).ok()?;
    let host = url.host_str()?.strip_suffix(".atlassian.net")?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || host.is_empty()
        || host.contains('.')
    {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

#[derive(Deserialize, serde::Serialize)]
pub(crate) struct Site {
    id: Uuid,
    #[serde(default)]
    scopes: BTreeSet<String>,
}

pub(crate) fn sites(result: &Value) -> Option<BTreeMap<String, Site>> {
    let payload = mcp_payload(result)?;
    let entries = payload
        .as_array()
        .or_else(|| payload.get("resources")?.as_array())?;
    if entries.len() > MAX_SITES {
        return None;
    }
    let mut ids = BTreeSet::new();
    let mut sites = BTreeMap::new();
    for entry in entries {
        let origin = site_origin(entry.get("url")?.as_str()?)?;
        let site: Site = serde_json::from_value(entry.clone()).ok()?;
        if site.id.is_nil()
            || !ids.insert(site.id)
            || site
                .scopes
                .iter()
                .any(|scope| scope.len() > 128 || scope.chars().any(char::is_control))
            || sites.insert(origin, site).is_some()
        {
            return None;
        }
    }
    Some(sites)
}

pub(crate) fn site_binding(sites: &BTreeMap<String, Site>) -> String {
    // This canonical device-local binding includes the site's identity, origin
    // and selected scopes. A renewal cannot silently widen the connection.
    let mut digest = Sha256::new();
    for (origin, site) in sites {
        digest.update(origin.as_bytes());
        digest.update([0]);
        digest.update(site.id.as_bytes());
        for scope in &site.scopes {
            digest.update(scope.as_bytes());
            digest.update([0]);
        }
        digest.update([0]);
    }
    format!("{:x}", digest.finalize())
}

pub(crate) fn mcp_payload(result: &Value) -> Option<Value> {
    if result.get("isError") == Some(&Value::Bool(true)) {
        return None;
    }
    payload(result)
}

fn payload(result: &Value) -> Option<Value> {
    let structured = result.get("structuredContent");
    match result.get("content")?.as_array()?.as_slice() {
        [] => structured.cloned(),
        [block] if block.get("type")?.as_str()? == "text" => {
            let text: Value = serde_json::from_str(block.get("text")?.as_str()?).ok()?;
            structured
                .is_none_or(|value| value == &text)
                .then_some(text)
        }
        _ => None,
    }
}

pub(crate) fn administrator_denied(result: &Value) -> bool {
    result.get("isError") == Some(&Value::Bool(true))
        && payload(result).and_then(|value| {
            value
                .pointer("/error/code")
                .and_then(Value::as_str)
                .map(|code| code == "organization_policy_denied")
        }) == Some(true)
}

pub(crate) fn grant_expired(result: &Value) -> bool {
    result.get("isError") == Some(&Value::Bool(true))
        && payload(result).and_then(|value| {
            value
                .pointer("/error/code")
                .and_then(Value::as_str)
                .map(|code| code == "invalid_token")
        }) == Some(true)
}
