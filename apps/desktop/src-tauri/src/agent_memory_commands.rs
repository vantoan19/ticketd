//! Commands for what saved Agents remember. The rules live in the core; these translate.

use ticketd_core::{AgentMemory, MemoryScope, NewAgentMemory, Workspace};

use crate::open_workspace;

fn read<T>(action: impl FnOnce(&Workspace) -> Result<T, ticketd_core::Error>) -> Result<T, String> {
    open_workspace()
        .and_then(|workspace| action(&workspace))
        .map_err(|error| error.to_string())
}

fn write<T>(
    action: impl FnOnce(&mut Workspace) -> Result<T, ticketd_core::Error>,
) -> Result<T, String> {
    open_workspace()
        .and_then(|mut workspace| action(&mut workspace))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn agent_memory_list(agent_id: String) -> Result<Vec<AgentMemory>, String> {
    read(|workspace| workspace.agent_memories(&agent_id))
}

#[tauri::command]
pub fn agent_memory_save(agent_id: String, memory: NewAgentMemory) -> Result<AgentMemory, String> {
    write(|workspace| workspace.save_agent_memory(&agent_id, memory))
}

#[tauri::command]
pub fn agent_memory_edit(
    id: String,
    text: String,
    scope: MemoryScope,
) -> Result<AgentMemory, String> {
    write(|workspace| workspace.edit_agent_memory(&id, &text, scope))
}

/// Returns what it was, so that Undo can save it again.
#[tauri::command]
pub fn agent_memory_forget(id: String) -> Result<AgentMemory, String> {
    write(|workspace| workspace.forget_agent_memory(&id))
}

#[tauri::command]
pub fn agent_memory_accept(id: String) -> Result<AgentMemory, String> {
    write(|workspace| workspace.accept_agent_memory_suggestion(&id))
}

#[tauri::command]
pub fn agent_memory_decline(id: String) -> Result<(), String> {
    write(|workspace| workspace.decline_agent_memory_suggestion(&id))
}

/// Whether an app keeps one Agent's saved memory to it, which decides if it is used.
#[tauri::command]
pub fn agent_memory_isolated(harness: String) -> bool {
    ticketd_core::memory_recall_isolated(&harness)
}

command_family![
    agent_memory_list: blocking,
    agent_memory_save: blocking,
    agent_memory_edit: blocking,
    agent_memory_forget: blocking,
    agent_memory_accept: blocking,
    agent_memory_decline: blocking,
    agent_memory_isolated: blocking,
];
