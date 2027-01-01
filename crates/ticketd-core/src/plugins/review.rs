use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use std::path::Path;

use ticketd_source_sdk::ItemName;

use super::{Folder, ProgramPreview, ServerEntry, logo, registry::connection_fingerprint};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct PluginIdentity {
    pub display_name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct PluginReview {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub previous: Option<PluginIdentity>,
    pub changed_files: usize,
    /// The plugin's own logo was added, replaced or removed.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub logo_changed: bool,
    pub servers: Vec<ServerChanges>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct ServerChanges {
    pub name: String,
    pub new_tools: Vec<String>,
    pub changed_tools: Vec<String>,
    pub removed_tools: Vec<String>,
    pub added_hosts: Vec<String>,
    pub removed_hosts: Vec<String>,
    pub command: Option<CommandChange>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reconnect: bool,
    /// The server's own logo was added, replaced or removed.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub logo_changed: bool,
    /// What its ticket source calls its items, before and after.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub items: Option<ItemsChange>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct ItemsChange {
    pub before: Option<ItemName>,
    pub after: Option<ItemName>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct CommandChange {
    pub before: Option<ProgramPreview>,
    pub after: Option<ProgramPreview>,
}

impl PluginReview {
    pub(super) fn include_previous(&mut self, before: &Folder) {
        self.previous = Some(PluginIdentity {
            display_name: before.display_name.clone(),
            publisher: before.publisher.clone(),
            version: before.version.clone(),
        });
    }

    pub(super) fn between(
        before: &Folder,
        after: &Folder,
        (before_root, after_root): (&Path, &Path),
        changed_files: usize,
        approved_connections: &BTreeMap<String, [u8; 32]>,
    ) -> Self {
        let servers = before
            .servers
            .iter()
            .chain(&after.servers)
            .map(|server| server.name.as_str())
            .collect::<BTreeSet<_>>();
        let servers = servers
            .into_iter()
            .filter_map(|name| {
                let before = before.servers.iter().find(|server| server.name == name);
                let after = after.servers.iter().find(|server| server.name == name);
                // An image is compared by what it shows, so a renamed file
                // with the same picture is no change.
                let logo_changed = before
                    .and_then(|server| logo::server_images(before_root, server))
                    != after.and_then(|server| logo::server_images(after_root, server));
                ServerChanges::between(
                    name,
                    before,
                    after,
                    logo_changed,
                    approved_connections.get(name),
                )
            })
            .collect();
        Self {
            previous: None,
            changed_files,
            logo_changed: logo::images(before_root, before.logo.as_ref())
                != logo::images(after_root, after.logo.as_ref()),
            servers,
        }
    }
}

impl ServerChanges {
    fn between(
        name: &str,
        before: Option<&ServerEntry>,
        after: Option<&ServerEntry>,
        logo_changed: bool,
        approved_connection: Option<&[u8; 32]>,
    ) -> Option<Self> {
        let reconnect = before.zip(after).is_some_and(|(_, candidate)| {
            approved_connection != Some(&connection_fingerprint(candidate))
        });
        let old_tools = before.iter().flat_map(|server| &server.tools);
        let new_tools = after.iter().flat_map(|server| &server.tools);
        let new_tools_and_changes = new_tools.filter_map(|(name, tool)| {
            let previous = before.and_then(|server| server.tools.get(name));
            (previous != Some(tool)).then(|| (name.clone(), previous.is_some()))
        });
        let (changed_tools, new_tools): (Vec<_>, Vec<_>) =
            new_tools_and_changes.partition(|(_, changed)| *changed);
        let removed_tools = old_tools
            .filter(|(name, _)| after.is_none_or(|server| !server.tools.contains_key(*name)))
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>();
        let old_hosts = before
            .into_iter()
            .flat_map(|server| &server.hosts)
            .collect::<BTreeSet<_>>();
        let new_hosts = after
            .into_iter()
            .flat_map(|server| &server.hosts)
            .collect::<BTreeSet<_>>();
        let added_hosts = new_hosts
            .difference(&old_hosts)
            .map(|host| (*host).clone())
            .collect::<Vec<_>>();
        let removed_hosts = old_hosts
            .difference(&new_hosts)
            .map(|host| (*host).clone())
            .collect::<Vec<_>>();
        let before_program = before.and_then(|server| server.program.clone());
        let after_program = after.and_then(|server| server.program.clone());
        let command = (before_program != after_program).then_some(CommandChange {
            before: before_program,
            after: after_program,
        });
        let items = |server: Option<&ServerEntry>| {
            server
                .and_then(|server| server.tickets.as_ref())
                .and_then(|tickets| tickets.items.clone())
        };
        let items = (items(before) != items(after)).then(|| ItemsChange {
            before: items(before),
            after: items(after),
        });
        if changed_tools.is_empty()
            && new_tools.is_empty()
            && removed_tools.is_empty()
            && added_hosts.is_empty()
            && removed_hosts.is_empty()
            && command.is_none()
            && !reconnect
            && !logo_changed
            && items.is_none()
        {
            return None;
        }
        Some(Self {
            name: name.into(),
            new_tools: new_tools.into_iter().map(|(name, _)| name).collect(),
            changed_tools: changed_tools.into_iter().map(|(name, _)| name).collect(),
            removed_tools,
            added_hosts,
            removed_hosts,
            command,
            reconnect,
            logo_changed,
            items,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use crate::{Workspace, keys::Keys, plugins::bundle, source::ExtensionRegistry};

    #[test]
    fn bundle_and_linked_reviews_flag_incompatible_connections_without_disclosing_secrets() {
        let original = json!({
            "$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
            "mcpServers": {
                "docs": {
                    "type": "streamable-http",
                    "url": "https://docs.example/mcp?key=private-query",
                    "headers": { "Authorization": "private-header" },
                    "extensions": { "dev.ticketd": {
                        "signIn": { "DOCS_KEY": {
                            "title": "API key",
                            "secret": true,
                            "header": "X-Draft: {value}"
                        } },
                        "tools": { "read": { "kind": "read" } }
                    } }
                }
            }
        });
        for bundled in [false, true] {
            let device = tempfile::tempdir().unwrap();
            let workspace =
                Workspace::open_with_keys(&device.path().join("workspace.sqlite3"), Keys::memory())
                    .unwrap();
            let source = device.path().join("source");
            fs::create_dir(&source).unwrap();
            fs::write(
                source.join("plugin.json"),
                json!({
                    "$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
                    "name": "acme.docs"
                })
                .to_string(),
            )
            .unwrap();
            let manifest = source.join("mcp.json");
            fs::write(&manifest, original.to_string()).unwrap();
            let plugins = ExtensionRegistry::new(device.path().join("extensions")).plugins();
            let prepared = if bundled {
                let first = device.path().join("first.ticketd-plugin");
                bundle::pack(&source, &first).unwrap();
                plugins.prepare_import(&first).unwrap().0
            } else {
                plugins.prepare(&source).unwrap()
            };
            plugins.add(prepared, &workspace).unwrap();

            let prefix = "/mcpServers/docs";
            for (path, value, reconnect) in [
                (
                    "/url",
                    json!("https://docs.example/new-mcp?key=private-query"),
                    true,
                ),
                (
                    "/extensions/dev.ticketd/signIn/DOCS_KEY/secret",
                    json!(false),
                    true,
                ),
                (
                    "/extensions/dev.ticketd/signIn/DOCS_KEY/header",
                    json!("X-Updated: {value}"),
                    true,
                ),
                (
                    "/headers/Authorization",
                    json!("private-replacement-header"),
                    true,
                ),
                (
                    "/extensions/dev.ticketd/tools/read/kind",
                    json!("change"),
                    false,
                ),
            ] {
                let mut candidate = original.clone();
                *candidate.pointer_mut(&format!("{prefix}{path}")).unwrap() = value;
                fs::write(&manifest, candidate.to_string()).unwrap();
                let (prepared, review) = if bundled {
                    let replacement = device.path().join("replacement.ticketd-plugin");
                    bundle::pack(&source, &replacement).unwrap();
                    let (prepared, review) = plugins.prepare_import(&replacement).unwrap();
                    fs::remove_file(replacement).unwrap();
                    (prepared, review.unwrap())
                } else {
                    plugins.prepare_update("acme.docs").unwrap()
                };
                assert_eq!(review.servers.len(), 1, "bundled={bundled} {path}");
                let server = &review.servers[0];
                assert_eq!(server.name, "docs");
                assert_eq!(server.reconnect, reconnect, "bundled={bundled} {path}");
                assert!(server.added_hosts.is_empty());
                assert!(server.removed_hosts.is_empty());
                let wire = serde_json::to_value(server).unwrap();
                if reconnect {
                    assert_eq!(wire["reconnect"], true);
                } else {
                    assert!(wire.get("reconnect").is_none());
                    assert_eq!(server.changed_tools, ["read"]);
                }
                let output = json!({ "folder": prepared.folder(), "review": review }).to_string();
                for secret in ["private-", "X-Draft", "X-Updated"] {
                    assert!(!output.contains(secret));
                }
            }
        }
    }
}
