use std::{fs, path::Path};

use crate::source::ExtensionRegistry;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "desktop-bindings", ts(rename = "PluginFolder"))]
pub struct Folder {
    pub name: String,
    pub display_name: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub servers: Vec<ServerEntry>,
    pub warnings: Vec<String>,
    /// Where the plugin's logo is. Read it with `ApprovedPlugin::logos`.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<super::LogoFiles>,
}

impl Folder {
    pub fn service_name<'a>(&'a self, server: &'a ServerEntry) -> &'a str {
        if self.servers.len() == 1 {
            &self.display_name
        } else {
            &server.name
        }
    }

    /// A description covers the whole plugin, so it only stands for a service
    /// that comes alone.
    pub fn service_description(&self) -> String {
        self.description
            .as_ref()
            .filter(|_| self.servers.len() == 1)
            .cloned()
            .unwrap_or_else(|| format!("From {}", self.display_name))
    }

    /// All changes to this service share the same uncertainty checks, including
    /// issue creation through its ticket source.
    pub fn change_place(&self, server: &ServerEntry) -> String {
        server
            .hosts
            .first()
            .cloned()
            .unwrap_or_else(|| self.service_name(server).to_owned())
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerEntry {
    pub name: String,
    #[serde(rename = "type")]
    pub transport: Transport,
    pub hosts: Vec<String>,
    pub sign_in: Vec<String>,
    pub sign_in_fields: Vec<super::SignInField>,
    pub tools: std::collections::BTreeMap<String, Tool>,
    pub tickets: Option<Tickets>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<super::LogoFiles>,
    pub address: Option<String>,
    pub program: Option<ProgramPreview>,
    #[serde(skip)]
    pub(super) descriptor: Option<super::ServerDescriptor>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramPreview {
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub downloads_code: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Transport {
    Stdio,
    StreamableHttp,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tickets {
    pub id: String,
    pub place: String,
    /// What the source calls its items. Tickets keep saying "issue".
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<ticketd_source_sdk::ItemName>,
}

#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error("Cannot use this plugin bundle. {0}")]
    Bundle(String),
    #[error("plugin.json: {0}")]
    Refused(String),
    #[error("plugin.json: A plugin or ticket source already uses {0:?}. Choose another name.")]
    NameTaken(String),
    /// The folder is valid and is the one this plugin, named here for people, was added from.
    #[error(
        "{0} already uses this folder, and nothing changed. Open it in Plugins to review changes to its files."
    )]
    AlreadyAdded(String),
    #[error("No usable server in mcp.json. {0}")]
    NothingToUse(String),
    #[error("Could not access the plugin folder approval. {0}")]
    Storage(#[from] std::io::Error),
}

fn document<T: serde::de::DeserializeOwned>(root: &Path, file: &str) -> Result<T, String> {
    let bytes = super::paths::document(root, file).map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

pub(super) fn manifest_name(folder: &Path) -> Option<String> {
    let plugin = document::<Value>(folder, "plugin.json").ok()?;
    Some(plugin.get("name")?.as_str()?.to_owned())
}

pub fn read(path: &Path, registry: &ExtensionRegistry) -> Result<Folder, FolderError> {
    if super::bundle::is_bundle(path) && path.is_file() {
        return inspect_bundle(path);
    }
    inspect(path, |id| registry.registration_exists(id))
}

pub(super) fn inspect_bundle(path: &Path) -> Result<Folder, FolderError> {
    let extracted = unpack_bundle(path)?;
    // Match the approved copy in private scratch space, without writing a
    // second copy of the whole bundle or touching the local registry.
    let root = extracted.path().canonicalize()?;
    let mut warnings = Vec::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        if super::paths::skip_install_entry(&root, Path::new(&entry.file_name()), &mut warnings) {
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
    }
    let mut report = super::bundle::inspect_folder(extracted.path())?;
    warnings.sort();
    report.warnings.extend(warnings);
    Ok(report)
}

pub(super) fn unpack_bundle(path: &Path) -> Result<tempfile::TempDir, FolderError> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("ticketd-plugin-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let extracted = builder.tempdir()?;
    super::bundle::unpack(path, extracted.path())?;
    Ok(extracted)
}

pub(super) fn inspect(
    folder: &Path,
    registration_exists: impl FnOnce(&str) -> std::io::Result<bool>,
) -> Result<Folder, FolderError> {
    inspect_with_name_check(folder, |name, id| {
        check_reserved_name(name, id)?;
        if registration_exists(id).map_err(|error| {
            FolderError::Refused(format!(
                "Cannot check name {name:?} in the registry. {error}"
            ))
        })? {
            return Err(FolderError::NameTaken(name.into()));
        }
        Ok(())
    })
}

pub(super) fn inspect_approved(folder: &Path) -> Result<Folder, FolderError> {
    inspect_with_name_check(folder, |_, _| Ok(()))
}

fn inspect_with_name_check(
    folder: &Path,
    check_name: impl FnOnce(&str, &str) -> Result<(), FolderError>,
) -> Result<Folder, FolderError> {
    use FolderError::*;
    let root = fs::canonicalize(folder)
        .map_err(|e| Refused(format!("cannot open folder {folder:?}. {e}")))?;
    let folder = root.as_path();
    let plugin = document(folder, "plugin.json").map_err(Refused)?;
    let mut warnings = Vec::new();
    manifest(&plugin, &mut warnings).map_err(Refused)?;

    let name = plugin["name"]
        .as_str()
        .ok_or_else(|| Refused("provide a name".into()))?;
    let id = name.replace('.', "-");
    check_name(name, &id)?;
    warnings.extend(
        super::paths::omissions(folder)
            .map_err(|e| Refused(format!("cannot inspect folder {folder:?}. {e}")))?,
    );
    let mut report = Folder {
        name: name.into(),
        display_name: plugin["displayName"]
            .as_str()
            .filter(|s| !builtin(&s.trim().to_ascii_lowercase()))
            .unwrap_or(name)
            .into(),
        description: plugin["description"]
            .as_str()
            .map(str::trim)
            .filter(|description| !description.is_empty())
            .map(str::to_owned),
        publisher: plugin["author"]["name"].as_str().map(str::to_owned),
        version: plugin["version"].as_str().map(str::to_owned),
        servers: Vec::new(),
        warnings,
        logo: None,
    };
    if let Some(own) = plugin["extensions"].get("dev.ticketd") {
        for key in own.as_object().into_iter().flat_map(|own| own.keys()) {
            if !matches!(key.as_str(), "logo" | "logoDark") {
                report.warnings.push(format!(
                    "plugin.json ignores the unknown field {key:?} in dev.ticketd."
                ));
            }
        }
        report.logo = super::logo::declared(folder, own, &mut report.warnings);
    }
    let servers = mcp(folder)
        .map_err(|reason| NothingToUse(format!("{reason}. {}", report.warnings.join(" "))))?;

    let mut has_tickets = false;
    for (name, server) in servers {
        match super::server::entry(folder, &name, &server, &id, &mut report.warnings) {
            Ok(mut server) => {
                if server.tickets.is_some() {
                    let reason = match server.transport {
                        Transport::StreamableHttp => Some("only a stdio program can bring tickets"),
                        Transport::Stdio if !crate::source::valid_id(&id) || id.contains("--") => {
                            Some(
                                "start the plugin name with a letter and use single separators for a ticket source ID",
                            )
                        }
                        Transport::Stdio if has_tickets => {
                            Some("only the first ticket source is used")
                        }
                        Transport::Stdio => None,
                    };
                    if let Some(reason) = reason {
                        report
                            .warnings
                            .push(format!("Skipped tickets for {name:?}. {reason}."));
                        server.tickets = None;
                    } else {
                        has_tickets = true;
                    }
                }
                report.servers.push(server);
            }
            Err(reason) => report
                .warnings
                .push(format!("Skipped server {name:?}. {reason}.")),
        }
    }
    if report.servers.is_empty() {
        return Err(NothingToUse(format!(
            "Add a usable entry to mcpServers. {}",
            report.warnings.join(" ")
        )));
    }
    Ok(report)
}

const PLUGIN_SCHEMA: &str = "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json";

pub(super) fn extensions(value: &Value) -> bool {
    value.as_object().is_some_and(|namespaces| {
        namespaces.iter().all(|(namespace, data)| {
            namespace.contains('.')
                && namespace.split('.').all(|part| !part.is_empty())
                && data.is_object()
        })
    })
}

fn manifest(plugin: &Value, warnings: &mut Vec<String>) -> Result<(), String> {
    if plugin["$schema"] != PLUGIN_SCHEMA {
        return Err(format!("set $schema to {PLUGIN_SCHEMA}"));
    }
    let name = plugin["name"].as_str().unwrap_or_default();
    if !(1..=64).contains(&name.len())
        || name.starts_with(['.', '-'])
        || name.ends_with(['.', '-'])
        || name.contains("--")
        || name.contains("..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
    {
        return Err("use a name of 1–64 lowercase letters or digits with single dots or hyphens between them".into());
    }
    for (key, value) in plugin.as_object().ok_or("expected an object")? {
        let expected = match key.as_str() {
            "$schema" | "name" => continue,
            "version" | "displayName" | "description" | "homepage" | "repository" | "license"
            | "privacyPolicyUrl" | "termsOfServiceUrl" => {
                if value.is_string() {
                    continue;
                }
                "a string"
            }
            "keywords" => {
                if value
                    .as_array()
                    .is_some_and(|values| values.iter().all(Value::is_string))
                {
                    continue;
                }
                "a list of strings"
            }
            "author" => {
                if value.as_object().is_some_and(|author| {
                    author.iter().all(|(key, value)| {
                        matches!(key.as_str(), "name" | "email" | "url") && value.is_string()
                    })
                }) {
                    continue;
                }
                "an object with only name, email or url strings"
            }
            "extensions" => {
                if extensions(value) {
                    continue;
                }
                "objects keyed by reverse-domain namespace"
            }
            _ => {
                warnings.push(format!("plugin.json ignores the unknown field {key:?}."));
                continue;
            }
        };
        return Err(format!("{key} must be {expected}"));
    }
    Ok(())
}

const MCP_SCHEMA: &str = "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Mcp {
    #[serde(rename = "$schema")]
    schema: Value,
    #[serde(rename = "mcpServers", deserialize_with = "ordered_servers")]
    servers: Vec<(String, Value)>,
}

// The first usable ticket source wins. serde_json::Value can sort its keys.
fn ordered_servers<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<(String, Value)>, D::Error> {
    struct Servers;
    impl<'de> serde::de::Visitor<'de> for Servers {
        type Value = Vec<(String, Value)>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an mcpServers object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut entries = Vec::new();
            while let Some(entry) = map.next_entry()? {
                entries.push(entry);
            }
            Ok(entries)
        }
    }
    // A duplicate mcpServers can hide a malformed first value from the shape check.
    deserializer
        .deserialize_map(Servers)
        .map_err(|_| serde::de::Error::custom("mcpServers must be an object"))
}

fn mcp(folder: &Path) -> Result<Vec<(String, Value)>, String> {
    let bytes = super::paths::document(folder, "mcp.json").map_err(|e| e.to_string())?;
    // Serde accepts positional arrays for structs and can quote credentials in type errors.
    let shape: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if !shape.is_object() {
        return Err("mcp.json must be an object".into());
    }
    if !shape["mcpServers"].is_object() {
        return Err("mcpServers must be an object".into());
    }
    let config: Mcp = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if config.schema != MCP_SCHEMA {
        return Err(format!("set $schema to {MCP_SCHEMA}"));
    }
    let mut seen = std::collections::HashSet::new();
    for (name, _) in &config.servers {
        if !seen.insert(name) {
            return Err(format!("duplicate server {name:?}"));
        }
    }
    Ok(config.servers)
}

pub(super) fn reserved_id(id: &str) -> bool {
    crate::source::RESERVED_IDS.contains(&id) || builtin(id)
}

pub(super) fn check_reserved_name(name: &str, id: &str) -> Result<(), FolderError> {
    if reserved_id(id) {
        return Err(FolderError::Refused(format!(
            "The name {name:?} is reserved. Choose another plugin name."
        )));
    }
    Ok(())
}

pub(super) fn builtin(name: &str) -> bool {
    crate::connector_setup::PluginConnectorId::from_name(name).is_some()
        || matches!(
            name,
            "ticketd" | "jira" | "confluence" | "jira and confluence" | "jira-and-confluence"
        )
}
