use std::collections::BTreeSet;

use serde::Serialize;

use super::{Folder, ProgramPreview, ServerEntry};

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

    pub(super) fn between(before: &Folder, after: &Folder, changed_files: usize) -> Self {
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
                ServerChanges::between(name, before, after)
            })
            .collect();
        Self {
            previous: None,
            changed_files,
            servers,
        }
    }
}

impl ServerChanges {
    fn between(
        name: &str,
        before: Option<&ServerEntry>,
        after: Option<&ServerEntry>,
    ) -> Option<Self> {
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
        if changed_tools.is_empty()
            && new_tools.is_empty()
            && removed_tools.is_empty()
            && added_hosts.is_empty()
            && removed_hosts.is_empty()
            && command.is_none()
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
        })
    }
}
