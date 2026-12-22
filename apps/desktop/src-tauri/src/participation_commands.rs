//! Commands for inviting a saved Agent from a discussion. Only `agent_request_send`
//! starts work; reading, previewing and opening never do.

use serde::Serialize;
use tauri::State;
use ticketd_core::{AgentRequest, ContextSection, NewSelection};

use super::{BridgeFailure, open_workspace};
use crate::chat_commands::ChatBridge;
use crate::chats::{AgentSend, ChatFailure};

/// The Chat a discussion answers in, and the passage it leads back to.
#[derive(Debug, Clone, Serialize)]
pub struct ChatSource {
    pub discussion_id: String,
    pub document_id: String,
}

#[tauri::command]
fn agent_context_preview(
    discussion_id: Option<String>,
    document_id: String,
    selection: Option<NewSelection>,
    agent_id: String,
    excluded: Vec<String>,
) -> Result<Vec<ContextSection>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| match &discussion_id {
            Some(id) => workspace.preview_agent_context(id, &agent_id, &excluded),
            None => workspace.preview_new_discussion_context(
                &document_id,
                selection.as_ref(),
                &agent_id,
                &excluded,
            ),
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn discussion_agent_requests(discussion_id: String) -> Result<Vec<AgentRequest>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.agent_requests(&discussion_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn discussion_chat(discussion_id: String) -> Result<Option<String>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.discussion_chat(&discussion_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn chat_source(chat_id: String) -> Result<Option<ChatSource>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            let Some(discussion_id) = workspace.chat_discussion(&chat_id)? else {
                return Ok(None);
            };
            let discussion = workspace.discussion(&discussion_id, 1, 0)?.discussion;
            Ok(Some(ChatSource {
                discussion_id,
                document_id: discussion.source.id,
            }))
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
async fn agent_request_send(
    bridge: State<'_, ChatBridge>,
    send: AgentSend,
) -> Result<AgentRequest, ChatFailure> {
    bridge.chats().request_agent(send).await
}

#[tauri::command]
async fn agent_request_stop(
    bridge: State<'_, ChatBridge>,
    request_id: String,
) -> Result<AgentRequest, ChatFailure> {
    bridge.chats().stop_agent_request(&request_id).await
}

/// The person is reading these discussions: an answer shown there is read in its Chat
/// too, so both views carry one unread state.
#[tauri::command]
async fn discussions_seen(
    bridge: State<'_, ChatBridge>,
    discussion_ids: Vec<String>,
) -> Result<(), ChatFailure> {
    bridge.chats().discussions_seen(discussion_ids).await
}

command_family![
    agent_context_preview: blocking,
    discussion_agent_requests: blocking,
    discussion_chat: blocking,
    chat_source: blocking,
    agent_request_send,
    agent_request_stop,
    discussions_seen,
];
