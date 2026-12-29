use super::folder::{ServerEntry, Tickets, Tool, Transport, extensions};
use serde_json::{Map, Value};
use ureq::http::header::{HeaderName, HeaderValue};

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

fn program(root: &std::path::Path, server: &Value) -> Result<(), String> {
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
        })
    {
        return Err(format!("Remove the reserved or invalid env name {key:?}"));
    }
    Ok(())
}

fn valid_header(name: &str, value: &str) -> bool {
    HeaderName::from_bytes(name.as_bytes()).is_ok() && HeaderValue::from_str(value).is_ok()
}

fn endpoint(server: &Value) -> Result<String, String> {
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
    if let Some(headers) = strings(server.get("headers"), "headers")?
        && headers
            .iter()
            .any(|(name, value)| !value.as_str().is_some_and(|v| valid_header(name, v)))
    {
        return Err("Use valid HTTP field names and values in headers".into());
    }
    url.host_str()
        .map(str::to_owned)
        .ok_or_else(|| "Provide a URL with a host".into())
}

pub(super) fn entry(
    root: &std::path::Path,
    name: &str,
    server: &Value,
    id: &str,
) -> Result<ServerEntry, String> {
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err("Use a nonempty server name without control characters".into());
    }
    let (transport, hosts) = match server["type"].as_str().unwrap_or_default() {
        "stdio" => {
            program(root, server)?;
            (Transport::Stdio, Vec::new())
        }
        "streamable-http" => (Transport::StreamableHttp, vec![endpoint(server)?]),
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
        tools: Default::default(),
        tickets: None,
    };
    if let Some(own) = server["extensions"].get("dev.ticketd") {
        only(own, "dev.ticketd", &["signIn", "hosts", "tools", "tickets"])?;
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
            only(tickets, "tickets", &["place"])?;
            let place = tickets["place"]
                .as_str()
                .filter(|s| label(s))
                .ok_or("Provide a tickets.place word")?;
            entry.tickets = Some(Tickets {
                id: id.into(),
                place: place.into(),
            });
        }
    }
    Ok(entry)
}

fn label(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(char::is_control)
}

fn sign_in(key: &str, field: &Value, transport: Transport) -> Result<(), String> {
    if !key.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        || !key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        || ["XDG_", "TICKETD_"]
            .iter()
            .any(|prefix| key.starts_with(prefix))
        || crate::source::inherited_env(key)
        || matches!(
            key,
            "PLUGIN_ROOT"
                | "PLUGIN_DATA"
                | "APPDATA"
                | "LOCALAPPDATA"
                | "PROGRAMDATA"
                | "PROGRAMFILES"
                | "SYSTEMDRIVE"
                | "COMSPEC"
                | "PATHEXT"
                | "HOMEDRIVE"
                | "HOMEPATH"
                | "USERNAME"
                | "TZ"
                | "NODE_EXTRA_CA_CERTS"
                | "SSL_CERT_FILE"
                | "SSL_CERT_DIR"
                | "REQUESTS_CA_BUNDLE"
        )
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
