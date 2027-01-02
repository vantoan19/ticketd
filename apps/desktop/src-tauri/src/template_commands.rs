//! Templates in the app. A template is passed as the text of its file and read
//! by core, so the app and `ticketd template` give the same result from it.

use std::collections::BTreeMap;
use std::sync::Arc;

use tauri::State;
use ticketd_core::{
    AgentsAllowed, AgentsQuestion, Template, TemplateApply, TemplateChoice, TemplateNeedKind,
    TemplatePreview, TemplateUndone, TemplateWriter, built_in_templates,
};

use crate::{
    BridgeFailure, chat_commands::ChatBridge, github_commands::GithubReadinessChecks,
    open_workspace, plugin_connector_commands::list_plugin_connectors, plugin_folder_commands,
    source_commands::SourceRegistry,
};

fn read(file: &str) -> Result<Template, BridgeFailure> {
    Template::read(file.as_bytes()).map_err(|error| BridgeFailure::from(error.to_string()))
}

/// Every connection on this computer by name, and whether it is connected.
fn connections(
    sources: State<'_, SourceRegistry>,
    github: State<'_, GithubReadinessChecks>,
    operations: State<'_, plugin_folder_commands::PluginFolderOperations>,
) -> Result<BTreeMap<String, bool>, BridgeFailure> {
    list_plugin_connectors(sources, github, operations)?
        .iter()
        .map(|entry| {
            let view = serde_json::to_value(entry)
                .map_err(|error| BridgeFailure::from(error.to_string()))?;
            let name = view["name"].as_str().unwrap_or_default().to_lowercase();
            let connected = matches!(view["status"].as_str(), Some("connected" | "session_only"));
            Ok((name, connected))
        })
        .collect()
}

/// What of this computer answers whether a template's Agents can work.
#[derive(Clone)]
struct Here<'a> {
    bridge: State<'a, ChatBridge>,
    sources: State<'a, SourceRegistry>,
    github: State<'a, GithubReadinessChecks>,
    operations: State<'a, plugin_folder_commands::PluginFolderOperations>,
}

impl Here<'_> {
    /// Leaves only what isn't ready. A service nobody here has is not connected.
    fn keep_missing(self, preview: &mut TemplatePreview) -> Result<(), BridgeFailure> {
        let services = preview
            .needs
            .iter()
            .any(|need| need.kind == TemplateNeedKind::Service);
        let connected = if services {
            connections(self.sources, self.github, self.operations)?
        } else {
            BTreeMap::new()
        };
        let chats = Arc::clone(&self.bridge.chats());
        preview.keep_missing(&|app| chats.agent_app_ready(app), &|name| {
            Some(connected.get(&name.to_lowercase()) == Some(&true))
        });
        Ok(())
    }
}

#[tauri::command]
fn template_library() -> Vec<String> {
    built_in_templates()
        .iter()
        .map(|file| (*file).to_owned())
        .collect()
}

#[tauri::command]
fn preview_template(
    file: String,
    choice: TemplateChoice,
    bridge: State<'_, ChatBridge>,
    sources: State<'_, SourceRegistry>,
    github: State<'_, GithubReadinessChecks>,
    operations: State<'_, plugin_folder_commands::PluginFolderOperations>,
) -> Result<TemplatePreview, BridgeFailure> {
    let template = read(&file)?;
    let mut preview = open_workspace()
        .and_then(|w| w.preview_template(&template, &choice))
        .map_err(BridgeFailure::from)?;
    Here {
        bridge,
        sources,
        github,
        operations,
    }
    .keep_missing(&mut preview)?;
    Ok(preview)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Four of them are Tauri's state.
fn use_template(
    request_id: String,
    file: String,
    choice: TemplateChoice,
    basis: String,
    bridge: State<'_, ChatBridge>,
    sources: State<'_, SourceRegistry>,
    github: State<'_, GithubReadinessChecks>,
    operations: State<'_, plugin_folder_commands::PluginFolderOperations>,
) -> Result<TemplateApply, BridgeFailure> {
    let template = read(&file)?;
    let mut result = open_workspace()
        .and_then(|mut w| w.use_template(&request_id, &template, &choice, &basis))
        .map_err(BridgeFailure::from)?;
    let preview = match &mut result {
        TemplateApply::Applied(used) => &mut used.preview,
        TemplateApply::Review(preview) => preview,
    };
    let here = Here {
        bridge,
        sources,
        github,
        operations,
    };
    // The template is added. Not knowing what is connected must not read as a failure.
    if here.keep_missing(preview).is_err() {
        preview.needs.clear();
    }
    Ok(result)
}

#[tauri::command]
fn undo_template(request_id: String, used: String) -> Result<TemplateUndone, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_template(&request_id, &used))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn agents_questions() -> Result<Vec<AgentsQuestion>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.agents_questions())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn let_agents_start(
    request_id: String,
    workflows: Vec<String>,
) -> Result<AgentsAllowed, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.let_agents_start(&request_id, &workflows, TemplateWriter::default()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_let_agents_start(request_id: String, allowed: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_let_agents_start(&request_id, &allowed, TemplateWriter::default()))
        .map_err(BridgeFailure::from)
}

command_family![
    template_library,
    preview_template: blocking,
    use_template: blocking,
    undo_template: blocking,
    agents_questions: blocking,
    let_agents_start: blocking,
    undo_let_agents_start: blocking,
];
