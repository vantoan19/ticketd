mod calls;
#[cfg(test)]
mod setup_tests;

use std::collections::{BTreeMap, BTreeSet};

use rmcp::{
    RoleClient, ServiceError,
    model::{CallToolRequestParams, CallToolResponse},
    service::Peer,
};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use ticketd_core::connector_setup::{
    ATLASSIAN_ADDRESS, ATLASSIAN_RESOURCE, ATLASSIAN_TOOLS, BrowserGrant, BrowserSignInError,
    CheckedConnectorSignIn, PendingBrowserSignIn, PluginConnectorId, atlassian_tool,
};
use url::Url;
use uuid::Uuid;

use crate::{
    Account, BrowserSignIn, SignIn, SignInError, ToolKind,
    reads::remote::comparison_read_available, setup_mcp,
};

const ISSUER: &str = "https://auth.atlassian.com/VCeDsk8ZHncYF1g234fKtc4lNipbBhu3";
// The v2 catalog also advertises other products and Jira administration.
pub(crate) const SCOPES: &[&str] = &[
    "read:me",
    "read:account",
    "offline_access",
    "read:jira:agent-interface",
    "write:jira:agent-interface",
    "search:jira:agent-interface",
    "read:confluence:agent-interface",
    "write:confluence:agent-interface",
    "search:confluence:agent-interface",
];
const RESOURCES: &str = "getAccessibleAtlassianResources";
const IDENTITY: &str = "atlassianUserInfo";
const MAX_SITES: usize = 100;

#[derive(Default)]
pub struct Atlassian;

impl Atlassian {
    pub const ADDRESS: &str = ATLASSIAN_ADDRESS;
    pub(crate) const RESOURCE: &str = ATLASSIAN_RESOURCE;

    pub async fn prepare_browser(&self) -> Result<BrowserSignIn, BrowserSignInError> {
        BrowserSignIn::prepare_with_issuer(Self::RESOURCE, ISSUER, SCOPES)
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
        if pending.connector() != PluginConnectorId::Atlassian || grant.resource != Self::RESOURCE {
            return Err(BrowserSignInError::UnexpectedReply.into());
        }
        let SignIn { account, tools } =
            setup_mcp::check_browser(verify(Self::ADDRESS, &grant.access_token)).await?;
        let missing: Vec<_> = ATLASSIAN_TOOLS
            .iter()
            .map(|reviewed| reviewed.name)
            .filter(|name| !tools.iter().any(|tool| tool.name == *name))
            .collect();
        if !missing.is_empty() {
            tracing::warn!(tools = ?missing, "Atlassian no longer offers these tools as reviewed");
        }
        pending.check_with_account(Self::ADDRESS, grant, account, tools)
    }
}

async fn verify(address: &str, token: &str) -> Result<SignIn, SignInError> {
    let client = setup_mcp::setup_client()?;
    setup_mcp::inspect(&client, address, token, async |line, inventory| {
        if !inventory
            .iter()
            .any(|tool| setup_mcp::no_arguments(tool, RESOURCES))
            || !inventory
                .iter()
                .any(|tool| setup_mcp::no_arguments(tool, IDENTITY))
        {
            return Err(SignInError::UnexpectedReply);
        }
        let inventory = inventory
            .into_iter()
            .filter(|tool| {
                tool.name == RESOURCES
                    || calls::supports(&tool.name, &Value::Object((*tool.input_schema).clone()))
                        && atlassian_tool(&tool.name).is_some_and(|reviewed| {
                            setup_mcp::compatible_read_hint(tool, reviewed.kind)
                        })
            })
            .collect();
        let checked = setup_mcp::checked_shapes(inventory, |name| match name {
            RESOURCES => Some(ToolKind::Read),
            _ => atlassian_tool(name).map(|tool| tool.kind),
        })?;
        let tools: Vec<_> = checked
            .iter()
            .filter(|tool| comparison_read_available(&Atlassian, &tool.name, &checked, |_| true))
            .cloned()
            .collect();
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
        let identity = identity_from_reply(&identity).ok_or(SignInError::UnexpectedReply)?;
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

// Atlassian puts a reply in `data`. Anything beside it, or an error inside it, is
// a failure: a refused edit still arrives as a successful call.
fn reply_data(result: &Value) -> Option<Value> {
    let mut payload = mcp_payload(result)?;
    if payload.get("data").is_some() {
        let fields = payload.as_object_mut()?;
        if fields.len() != 1 {
            return None;
        }
        payload = fields.remove("data")?;
    }
    (!crate::reads::remote::mcp::contradictory_change(&payload)).then_some(payload)
}

fn identity_from_reply(result: &Value) -> Option<Identity> {
    let payload = reply_data(result)?;
    if let Some(id) = payload.get("accountId") {
        if payload.as_object()?.len() != 1 {
            return None;
        }
        return Some(Identity {
            account_id: id.as_str()?.to_owned(),
            name: "Atlassian account".into(),
        });
    }
    serde_json::from_value(payload).ok()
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

fn site_origin(input: &str) -> Option<String> {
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
pub(super) struct Site {
    #[serde(alias = "cloudId")]
    id: Uuid,
    #[serde(default)]
    scopes: BTreeSet<String>,
    #[serde(default)]
    products: Vec<Value>,
}

// Product order and the order of named permissions do not change a grant.
// Retain every other provider field in the binding, including nested access.
fn normalize_products(products: &mut [Value]) -> Option<()> {
    if products.is_empty() {
        return None;
    }
    let mut ids = BTreeSet::new();
    for product in products.iter_mut() {
        product.sort_all_objects();
        let id = product.get("id")?.as_str()?;
        if id.trim().is_empty() || !ids.insert(id.to_owned()) {
            return None;
        }
        match product.get_mut("access")? {
            Value::Null => return None,
            Value::Array(items) if items.iter().all(Value::is_string) => {
                items.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
            }
            _ => {}
        }
    }
    products.sort_by_cached_key(Value::to_string);
    Some(())
}

pub(super) fn sites(result: &Value) -> Option<BTreeMap<String, Site>> {
    let payload = reply_data(result)?;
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
        let mut site: Site = serde_json::from_value(entry.clone()).ok()?;
        if entry.get("products").is_some() {
            normalize_products(&mut site.products)?;
        }
        if site.id.is_nil()
            || !ids.insert(site.id)
            || site.scopes.iter().any(|scope| {
                scope.trim().is_empty() || scope.len() > 128 || scope.chars().any(char::is_control)
            })
            || sites.insert(origin, site).is_some()
        {
            return None;
        }
    }
    Some(sites)
}

pub(super) fn site_binding(sites: &BTreeMap<String, Site>) -> String {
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
        // Bind the complete product grants, including any permissions carried
        // by individual products. Keep legacy bindings when products are absent.
        for product in &site.products {
            digest.update([0xff]);
            digest.update(product.to_string().as_bytes());
        }
        digest.update([0]);
    }
    format!("{:x}", digest.finalize())
}

fn mcp_payload(result: &Value) -> Option<Value> {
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

fn administrator_denied(result: &Value) -> bool {
    result.get("isError") == Some(&Value::Bool(true))
        && payload(result).and_then(|value| {
            value
                .pointer("/error/code")
                .and_then(Value::as_str)
                .map(|code| code == "organization_policy_denied")
        }) == Some(true)
}

fn grant_expired(result: &Value) -> bool {
    result.get("isError") == Some(&Value::Bool(true))
        && payload(result).and_then(|value| {
            value
                .pointer("/error/code")
                .and_then(Value::as_str)
                .map(|code| code == "invalid_token")
        }) == Some(true)
}
