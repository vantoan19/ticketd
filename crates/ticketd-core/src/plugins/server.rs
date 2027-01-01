use super::folder::{ProgramPreview, ServerEntry, Tickets, Tool, Transport, extensions};
use std::{collections::BTreeMap, fmt};
use ticketd_source_sdk::ItemName;

use serde_json::{Map, Value};
use ureq::http::header::{HeaderMap, HeaderName, HeaderValue};

#[derive(Clone)]
pub enum ServerDescriptor {
    Remote(RemoteDescriptor),
    Program(ProgramDescriptor),
}

impl fmt::Debug for ServerDescriptor {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Remote(_) => "Remote",
            Self::Program(_) => "Program",
        })
    }
}

#[derive(Clone)]
pub struct RemoteDescriptor {
    endpoint: url::Url,
    headers: HeaderMap,
}

impl RemoteDescriptor {
    pub fn endpoint(&self) -> &url::Url {
        &self.endpoint
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    fn visible_address(&self) -> String {
        let mut endpoint = self.endpoint.clone();
        endpoint.set_query(None);
        endpoint.into()
    }
}

#[derive(Clone)]
pub struct ProgramDescriptor {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: BTreeMap<String, String>,
}

impl ProgramDescriptor {
    /// Launchers that can download their target package at startup.
    pub fn downloads_code(&self) -> bool {
        let file = self
            .command
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let command = file
            .strip_suffix(".cmd")
            .or_else(|| file.strip_suffix(".exe"))
            .or_else(|| file.strip_suffix(".bat"))
            .unwrap_or(&file);
        match command {
            "npx" | "uvx" | "bunx" => true,
            "npm" | "pnpm" | "yarn" => {
                // A leading option can take its value in the following word.
                // Warn if exec/dlx can be the subcommand. Once a script name
                // or unrelated command is certain, its arguments don't count.
                let mut possible_value = false;
                for arg in &self.args {
                    match arg.as_str() {
                        "exec" | "dlx" => return true,
                        "x" if command == "npm" => return true,
                        "--" => possible_value = false,
                        option if option.starts_with('-') => {
                            possible_value = !option.contains('=');
                        }
                        "run" | "run-script" => return false,
                        _ if possible_value => possible_value = false,
                        _ => return false,
                    }
                }
                false
            }
            _ => false,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct SignInField {
    pub key: String,
    pub title: String,
    pub help: Option<String>,
    pub secret: bool,
    #[serde(skip)]
    header: Option<String>,
}

impl SignInField {
    pub fn header(&self) -> Option<&str> {
        self.header.as_deref()
    }
}

impl fmt::Debug for SignInField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SignInField")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl ServerEntry {
    pub fn remote(&self) -> Option<&RemoteDescriptor> {
        match self.descriptor.as_ref()? {
            ServerDescriptor::Remote(remote) => Some(remote),
            ServerDescriptor::Program(_) => None,
        }
    }

    /// Browser discovery can send the resource URL to the authorization server.
    /// An explicit header, sign-in field, or private query belongs only to MCP.
    pub fn browser_resource(&self) -> Option<&str> {
        let remote = self.remote()?;
        (self.sign_in_fields.is_empty()
            && remote.headers().is_empty()
            && remote.endpoint().query().is_none())
        .then(|| remote.endpoint().as_str())
    }

    pub fn program(&self) -> Option<&ProgramDescriptor> {
        match self.descriptor.as_ref()? {
            ServerDescriptor::Program(program) => Some(program),
            ServerDescriptor::Remote(_) => None,
        }
    }
}

fn only(value: &Value, field: &str, keys: &[&str]) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{field} must be an object"))?;
    if let Some(key) = object.keys().find(|key| !keys.contains(&key.as_str())) {
        return Err(format!(
            "Unknown field {key:?} in {field}. Check the spelling or update ticketd"
        ));
    }
    Ok(())
}

fn strings<'a>(
    value: Option<&'a Value>,
    field: &str,
) -> Result<Option<&'a Map<String, Value>>, String> {
    let Some(value) = value else { return Ok(None) };
    value
        .as_object()
        .filter(|map| {
            map.iter().all(|(key, v)| {
                !key.is_empty()
                    && !key.chars().any(char::is_control)
                    && v.as_str().is_some_and(|s| !s.contains('\0'))
            })
        })
        .map(Some)
        .ok_or_else(|| format!("{field} needs an object of string values"))
}

fn program(root: &std::path::Path, server: &Value) -> Result<ProgramDescriptor, String> {
    only(
        server,
        "stdio",
        &["type", "command", "args", "env", "cwd", "extensions"],
    )?;
    if !server["command"]
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && super::paths::command(root, s))
    {
        return Err("Provide a bare command or an existing ./program inside the folder".into());
    }
    if server
        .get("cwd")
        .is_some_and(|dir| !dir.as_str().is_some_and(|s| super::paths::cwd(root, s)))
    {
        return Err("Set cwd to ./ or a directory under PLUGIN_ROOT or PLUGIN_DATA".into());
    }
    if let Some(args) = server.get("args")
        && !args.as_array().is_some_and(|args| {
            args.iter()
                .all(|a| a.as_str().is_some_and(|s| !s.contains('\0')))
        })
    {
        return Err("args must be a list of strings".into());
    }
    if let Some(env) = strings(server.get("env"), "env")?
        && let Some(key) = env.keys().find(|name| {
            name.eq_ignore_ascii_case("PLUGIN_ROOT")
                || name.eq_ignore_ascii_case("PLUGIN_DATA")
                || name.contains('=')
                || name.to_ascii_uppercase().starts_with("TICKETD_")
        })
    {
        return Err(format!("Remove the reserved or invalid env name {key:?}"));
    }
    Ok(ProgramDescriptor {
        command: server["command"].as_str().unwrap_or_default().into(),
        args: server["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect(),
        cwd: server["cwd"].as_str().map(str::to_owned),
        env: server["env"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_owned())))
            .collect(),
    })
}

fn valid_header(name: &str, value: &str) -> bool {
    HeaderName::from_bytes(name.as_bytes()).is_ok() && HeaderValue::from_str(value).is_ok()
}

fn endpoint(server: &Value) -> Result<RemoteDescriptor, String> {
    only(
        server,
        "streamable-http",
        &["type", "url", "headers", "extensions"],
    )?;
    let raw = server["url"].as_str().unwrap_or_default();
    let url = url::Url::parse(raw)
        .ok()
        .filter(|url| {
            url.scheme() == "https"
                && raw
                    .get(..8)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
                && !raw.chars().any(char::is_whitespace)
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
        })
        .ok_or("Provide an https:// URL without credentials, whitespace or fragments")?;
    let mut headers = HeaderMap::new();
    for (name, value) in strings(server.get("headers"), "headers")?
        .into_iter()
        .flatten()
    {
        let name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| "Use valid HTTP field names in headers")?;
        let mut value = HeaderValue::from_str(value.as_str().unwrap_or_default())
            .map_err(|_| "Use valid HTTP field values in headers")?;
        value.set_sensitive(true);
        headers.append(name, value);
    }
    Ok(RemoteDescriptor {
        endpoint: url,
        headers,
    })
}

pub(super) fn entry(
    root: &std::path::Path,
    name: &str,
    server: &Value,
    id: &str,
    warnings: &mut Vec<String>,
) -> Result<ServerEntry, String> {
    if name.trim().is_empty() || name.trim() != name || name.chars().any(char::is_control) {
        return Err("Use a nonempty server name without control characters".into());
    }
    let (transport, hosts, address, descriptor) = match server["type"].as_str().unwrap_or_default()
    {
        "stdio" => (
            Transport::Stdio,
            Vec::new(),
            None,
            ServerDescriptor::Program(program(root, server)?),
        ),
        "streamable-http" => {
            let remote = endpoint(server)?;
            let host = remote
                .endpoint
                .host_str()
                .ok_or("Provide a URL with a host")?;
            (
                Transport::StreamableHttp,
                vec![host.to_owned()],
                Some(remote.visible_address()),
                ServerDescriptor::Remote(remote),
            )
        }
        "sse" => return Err("Replace legacy sse with streamable-http".into()),
        _ => return Err("Set type to stdio or streamable-http".into()),
    };
    if server.get("extensions").is_some_and(|ext| !extensions(ext)) {
        return Err("extensions must contain objects keyed by reverse-domain namespace".into());
    }
    let mut entry = ServerEntry {
        name: name.into(),
        transport,
        hosts,
        sign_in: Vec::new(),
        sign_in_fields: Vec::new(),
        address,
        program: match &descriptor {
            ServerDescriptor::Program(program) => Some(ProgramPreview {
                command: program.command.clone(),
                args: program.args.clone(),
                cwd: program.cwd.clone(),
                downloads_code: program.downloads_code(),
            }),
            ServerDescriptor::Remote(_) => None,
        },
        descriptor: Some(descriptor),
        tools: Default::default(),
        tickets: None,
        logo: None,
    };
    // Left out of the plugin's warnings if the server is refused.
    let mut notes = Vec::new();
    if let Some(own) = server["extensions"].get("dev.ticketd") {
        only(
            own,
            "dev.ticketd",
            &["signIn", "hosts", "tools", "tickets", "logo", "logoDark"],
        )?;
        if let Some(hosts) = own.get("hosts") {
            for host in hosts.as_array().ok_or("hosts must be a list")? {
                let host = host.as_str().ok_or("hosts must contain strings")?;
                if host.is_empty()
                    || host.chars().any(char::is_whitespace)
                    || url::Host::parse(host).is_err()
                {
                    return Err(
                        "hosts must contain host names or IP addresses without a scheme or path"
                            .into(),
                    );
                }
                if !entry.hosts.iter().any(|h| h == host) {
                    entry.hosts.push(host.into());
                }
            }
        }
        if let Some(fields) = own.get("signIn") {
            for (key, field) in fields.as_object().ok_or("signIn must be an object")? {
                only(
                    field,
                    &format!("signIn.{key}"),
                    &["title", "help", "secret", "header"],
                )?;
                sign_in(key, field, transport)?;
                entry.sign_in.push(key.clone());
                entry.sign_in_fields.push(SignInField {
                    key: key.clone(),
                    title: field["title"].as_str().unwrap_or_default().to_owned(),
                    help: field["help"].as_str().map(str::to_owned),
                    secret: field["secret"].as_bool().unwrap_or(false),
                    header: field["header"].as_str().map(str::to_owned),
                });
            }
        }
        if let Some(tools) = own.get("tools") {
            for (key, tool) in tools.as_object().ok_or("tools must be an object")? {
                only(tool, &format!("tools.{key}"), &["kind", "now"])?;
                if !label(key)
                    || tool.get("kind").is_some_and(|value| {
                        !matches!(value.as_str(), Some("read" | "send" | "change" | "delete"))
                    })
                {
                    return Err(format!(
                        "Give tools.{key:?} a name and a kind of read, send, change or delete"
                    ));
                }
                if tool
                    .get("now")
                    .is_some_and(|v| !v.as_str().is_some_and(label))
                {
                    return Err(format!("Use a tool name for tools.{key:?}.now"));
                }
                entry.tools.insert(
                    key.clone(),
                    Tool {
                        kind: tool["kind"].as_str().map(str::to_owned),
                        now: tool["now"].as_str().map(str::to_owned),
                    },
                );
            }
        }
        if let Some(tickets) = own.get("tickets") {
            only(tickets, "tickets", &["place", "items"])?;
            let place = tickets["place"]
                .as_str()
                .filter(|s| label(s))
                .ok_or("Provide a tickets.place word")?;
            let items = tickets.get("items").and_then(|items| {
                item_name(items)
                    .map_err(|reason| {
                        notes.push(format!("Skipped item name for {name:?}. {reason}."));
                    })
                    .ok()
            });
            entry.tickets = Some(Tickets {
                id: id.into(),
                place: place.into(),
                items,
            });
        }
        entry.logo = super::logo::declared(root, own, &mut notes);
    }
    warnings.append(&mut notes);
    Ok(entry)
}

const ITEM_NAME_LENGTH: usize = 40;

/// Both words, as plain text, so "{many} come in as tickets" reads well.
fn item_name(items: &Value) -> Result<ItemName, String> {
    only(items, "items", &["one", "many"])?;
    let word = |key: &str| -> Result<String, String> {
        let text = items[key]
            .as_str()
            .ok_or_else(|| "Give both items.one and items.many as text".to_owned())?
            .trim();
        if text.is_empty() || text.chars().any(char::is_control) {
            return Err(format!("Use plain text for items.{key}"));
        }
        if text.chars().count() > ITEM_NAME_LENGTH {
            return Err(format!(
                "Use at most {ITEM_NAME_LENGTH} characters for items.{key}"
            ));
        }
        if super::folder::builtin(&text.to_lowercase()) {
            return Err(format!(
                "Use a name for items.{key} that no built-in service has"
            ));
        }
        Ok(text.to_owned())
    };
    Ok(ItemName {
        one: word("one")?,
        many: word("many")?,
    })
}

fn label(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(char::is_control)
}

fn sign_in(key: &str, field: &Value, transport: Transport) -> Result<(), String> {
    if !key.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        || !key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        || key.starts_with("TICKETD_")
        || super::program_launch::inherited_env(key)
        || matches!(key, "PLUGIN_ROOT" | "PLUGIN_DATA")
    {
        return Err(format!(
            "Reserved or invalid signIn name {key:?}. Use a name such as ACME_KEY"
        ));
    }
    if !field["title"].as_str().is_some_and(label)
        || field.get("help").is_some_and(|v| !v.is_string())
        || field.get("secret").is_some_and(|v| !v.is_boolean())
    {
        return Err(format!(
            "signIn.{key} needs a title, optional help text and a boolean secret flag"
        ));
    }
    let Some(header) = field.get("header") else {
        return Ok(());
    };
    let valid = match transport {
        Transport::Stdio => false,
        Transport::StreamableHttp => header.as_str().is_some_and(|text| {
            text.split_once(':').is_some_and(|(name, value)| {
                value.contains("{value}") && valid_header(name, &value.replace("{value}", "sample"))
            })
        }),
    };
    if !valid {
        return Err(format!(
            "Use signIn.{key}.header only with streamable-http, e.g. Authorization: Bearer {{value}}"
        ));
    }
    Ok(())
}
