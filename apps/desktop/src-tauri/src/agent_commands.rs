//! Commands for saved Agents. The rules live in the core; these translate.

use ticketd_core::{Agent, AgentChanges, AgentChats, AgentHome, AgentSaved, AgentTemplate};

use crate::open_workspace;

#[tauri::command]
pub fn agent_list() -> Result<Vec<Agent>, String> {
    open_workspace()
        .and_then(|workspace| workspace.agents())
        .map_err(|error| error.to_string())
}

/// The Agents a Project already uses, which its picker lists first.
#[tauri::command]
pub fn project_agents(project_id: Option<String>) -> Result<Vec<String>, String> {
    open_workspace()
        .and_then(|workspace| workspace.project_agents(project_id.as_deref()))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_create(changes: AgentChanges) -> Result<AgentSaved, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.create_agent(changes))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_update(id: String, changes: AgentChanges) -> Result<AgentSaved, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.update_agent(&id, changes))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_home(id: String) -> Result<AgentHome, String> {
    open_workspace()
        .and_then(|workspace| workspace.agent_home(&id))
        .map_err(|error| error.to_string())
}

/// Which Chats on this computer each saved Agent takes part in.
#[tauri::command]
pub fn agent_chats() -> Result<Vec<AgentChats>, String> {
    open_workspace()
        .and_then(|workspace| workspace.agent_chats())
        .map_err(|error| error.to_string())
}

/// The built-in starting points; reading them saves nothing.
#[tauri::command]
pub fn agent_templates() -> Vec<AgentTemplate> {
    ticketd_core::agent_templates()
}

command_family![
    agent_list: blocking,
    agent_create: blocking,
    agent_update: blocking,
    agent_home: blocking,
    agent_chats: blocking,
    agent_templates: blocking,
    project_agents: blocking,
];
