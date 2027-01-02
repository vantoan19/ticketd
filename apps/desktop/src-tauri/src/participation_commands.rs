//! Commands for inviting a saved Agent from a discussion. Only `agent_request_send`
//! starts work; reading, previewing and opening never do.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter as _, State};
use ticketd_core::{
    AgentRequest, AgentWork, ChangeRequest, ChangeTarget, ChatAgents, ChatLink, ContextSection,
    DesignDraft, DesignNew, DesignQuestion, DesignRequests, DesignSentLine, DesignTalkPage,
    DesignTalkQuery, DesignWaiting, DesignWork, Discussion, DiscussionHistory, DiscussionOutcome,
    DiscussionSource, MessageReferences, NewSelection, Ticket,
};

use super::{BridgeFailure, open_workspace};
use crate::chat_commands::ChatBridge;
use crate::chats::{
    AgentSend, ArtifactAsk, ChatFailure, CommentSendGuard, ContinueChatInput, Created,
    DesignAnswerersView, DesignSendInput, FileAsk, LinkRef, StartTicketInput, asked_on,
};

/// Enough recent questions to fill every list; older ones are found in their discussion.
const AGENT_WORK: u32 = 200;

/// The discussion a Chat answers, and the record it leads back to.
#[derive(Debug, Clone, Serialize)]
pub struct ChatSource {
    pub discussion_id: String,
    pub source: DiscussionSource,
    /// Set when the source is on a Ticket, which opens by reference.
    pub ticket_reference: Option<String>,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // One per part of the send being previewed.
fn agent_context_preview(
    discussion_id: Option<String>,
    document_id: Option<String>,
    source: Option<DiscussionSource>,
    selection: Option<NewSelection>,
    file: Option<FileAsk>,
    artifact: Option<ArtifactAsk>,
    agent_id: String,
    question: String,
    excluded: Vec<String>,
    change: Option<ChangeTarget>,
) -> Result<Vec<ContextSection>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            let sections = match (&discussion_id, &file) {
                (Some(id), _) => {
                    workspace.preview_agent_context(id, &agent_id, &question, &excluded)
                }
                (None, Some(file)) => workspace.preview_new_file_discussion_context(
                    &file.attachment_id,
                    file.revision_id.as_deref(),
                    &file.locator,
                    file.expected_locator.as_deref(),
                    &agent_id,
                    &question,
                    &excluded,
                ),
                (None, None) if artifact.is_some() => {
                    let at = artifact.as_ref().ok_or(ticketd_core::Error::FileLocation(
                        "name the Artifact version",
                    ))?;
                    workspace.preview_new_artifact_discussion_context(
                        &at.artifact_id,
                        &at.version_id,
                        &at.member,
                        &at.locator,
                        &agent_id,
                        &question,
                        &excluded,
                    )
                }
                (None, None) => workspace.preview_new_discussion_context(
                    &asked_on(document_id.as_deref(), source.as_ref()),
                    selection.as_ref(),
                    &agent_id,
                    &question,
                    &excluded,
                ),
            }?;
            workspace.complete_context_preview(
                sections,
                discussion_id.as_deref(),
                &agent_id,
                change.as_ref(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn discussion_agent_requests(discussion_id: String) -> Result<Vec<AgentRequest>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.agent_requests(&discussion_id))
        .map_err(BridgeFailure::from)
}

/// What saved Agents were asked from discussions on this computer, newest first.
#[tauri::command]
fn agent_work() -> Result<Vec<AgentWork>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.agent_work(AGENT_WORK))
        .map_err(BridgeFailure::from)
}

/// What each addressed message of a Chat supplied.
#[tauri::command]
fn chat_message_references(chat_id: String) -> Result<Vec<MessageReferences>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.chat_message_references(&chat_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn discussion_history(discussion_id: String) -> Result<DiscussionHistory, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.discussion_history(&discussion_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn chat_source(chat_id: String) -> Result<Option<ChatSource>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            // An adviser's Chat leads back to the lead's source.
            let chat_id = workspace.advice_lead_chat(&chat_id)?.unwrap_or(chat_id);
            let Some(discussion_id) = workspace.chat_discussion(&chat_id)? else {
                return Ok(None);
            };
            let discussion = workspace.discussion(&discussion_id, 1, 0)?.discussion;
            let source = discussion.source;
            let ticket_reference = workspace.discussion_ticket_reference(&source)?;
            Ok(Some(ChatSource {
                discussion_id,
                source,
                ticket_reference,
            }))
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn chat_agents(chat_id: String) -> Result<ChatAgents, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.chat_agents(&chat_id))
        .map_err(BridgeFailure::from)
}

/// The unsaved Home Chat a first message would create.
#[derive(Debug, Clone, Deserialize)]
pub struct HomeAsk {
    pub agent_id: String,
    pub harness_id: String,
    pub folder: Option<String>,
    pub worktree_id: Option<uuid::Uuid>,
}

/// What a message typed in a Chat's composer would be given. One of `chat_id` and
/// `home` names where it goes; `continues` sends it to a new Chat that continues
/// `chat_id` with the recipient.
#[tauri::command]
fn chat_context_preview(
    chat_id: Option<String>,
    home: Option<HomeAsk>,
    recipient: Option<String>,
    continues: Option<bool>,
    text: String,
    links: Vec<LinkRef>,
) -> Result<Vec<ContextSection>, BridgeFailure> {
    let links: Vec<_> = links.into_iter().map(ChatLink::from).collect();
    open_workspace()
        .and_then(|workspace| match (&chat_id, &home) {
            (Some(id), _) if continues == Some(true) => workspace.preview_chat_follow_up(
                id,
                recipient.as_deref().unwrap_or_default(),
                &text,
                &links,
                &[],
            ),
            (Some(id), _) => {
                workspace.preview_chat_input_context(id, recipient.as_deref(), &text, &links, &[])
            }
            (None, Some(home)) => workspace.preview_new_home_context(
                &home.agent_id,
                &home.harness_id,
                home.folder.as_deref().map(Path::new),
                home.worktree_id,
                &links,
                &text,
                &[],
            ),
            (None, None) => Ok(Vec::new()),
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

/// Sends the chosen comments of a Design as one Chat message.
#[tauri::command]
async fn design_send(
    bridge: State<'_, ChatBridge>,
    send: DesignSendInput,
) -> Result<Created, ChatFailure> {
    bridge.chats().send_design_changes(send).await
}

/// Who can answer a request from a Design.
#[tauri::command]
async fn design_answerers(
    bridge: State<'_, ChatBridge>,
    artifact_id: String,
) -> Result<DesignAnswerersView, ChatFailure> {
    bridge.chats().design_answerers(artifact_id).await
}

/// The context lines of a Chat's messages that were sent from a Design.
#[tauri::command]
fn design_sent_lines(chat_id: String) -> Result<Vec<DesignSentLine>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_sent_lines(&chat_id))
        .map_err(BridgeFailure::from)
}

/// The questions Agents asked about a Design.
#[tauri::command]
fn design_questions(artifact_id: String) -> Result<Vec<DesignQuestion>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_questions(&artifact_id))
        .map_err(BridgeFailure::from)
}

/// The design questions that wait for the person, for Today.
#[tauri::command]
fn design_questions_open() -> Result<Vec<DesignQuestion>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.open_design_questions())
        .map_err(BridgeFailure::from)
}

/// The Sends of a Design and where each stands.
#[tauri::command]
fn design_requests(artifact_id: String) -> Result<DesignRequests, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_requests(&artifact_id))
        .map_err(BridgeFailure::from)
}

/// One page of the conversation about a Design.
#[tauri::command]
fn design_conversation(query: DesignTalkQuery) -> Result<DesignTalkPage, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_conversation(&query))
        .map_err(BridgeFailure::from)
}

/// Who works on a Design, what waits after that and how the last request ended.
#[tauri::command]
fn design_work(artifact_id: String) -> Result<DesignWork, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_work(&artifact_id))
        .map_err(BridgeFailure::from)
}

/// Told to every window when what waits on a Design changed.
const WAITING_CHANGED: &str = "design-waiting-changed";

fn waiting_changed(app: &AppHandle, artifact_id: &str) {
    if app.emit(WAITING_CHANGED, artifact_id).is_err() {
        tracing::warn!("could not tell the windows that a waiting comment changed");
    }
}

/// The comments that wait on a Design.
#[tauri::command]
fn design_waiting(artifact_id: String) -> Result<Vec<DesignWaiting>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_waiting(&artifact_id))
        .map_err(BridgeFailure::from)
}

/// The number of each comment on a Design.
#[tauri::command]
fn design_comment_numbers(artifact_id: String) -> Result<HashMap<String, u32>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_comment_numbers(&artifact_id))
        .map_err(BridgeFailure::from)
}

/// Keeps what is typed beside a part, so that it waits.
#[tauri::command]
fn design_waiting_keep(app: AppHandle, draft: DesignDraft) -> Result<DesignWaiting, BridgeFailure> {
    let kept = open_workspace()
        .and_then(|mut workspace| workspace.keep_design_comment(&draft))
        .map_err(BridgeFailure::from)?;
    waiting_changed(&app, &kept.artifact_id);
    Ok(kept)
}

/// The bin of a comment that waits. Answers with what was there, for Undo.
#[tauri::command]
fn design_waiting_delete(
    app: AppHandle,
    discussion_id: String,
) -> Result<Option<DesignWaiting>, BridgeFailure> {
    let removed = open_workspace()
        .and_then(|mut workspace| workspace.delete_design_comment(&discussion_id))
        .map_err(BridgeFailure::from)?;
    if let Some(removed) = &removed {
        waiting_changed(&app, &removed.artifact_id);
    }
    Ok(removed)
}

/// "Only a note": shares a waiting comment without asking anyone.
#[tauri::command]
fn design_note_keep(app: AppHandle, discussion_id: String) -> Result<Discussion, BridgeFailure> {
    let note = open_workspace()
        .and_then(|mut workspace| workspace.keep_design_note(&discussion_id))
        .map_err(BridgeFailure::from)?;
    waiting_changed(&app, &note.source.id);
    Ok(note)
}

/// Where the New Design of a Chat stands.
#[tauri::command]
fn design_new(chat_id: String) -> Result<Option<DesignNew>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_new(&chat_id))
        .map_err(BridgeFailure::from)
}

/// New Design in a Chat that exists: the next message is its request.
#[tauri::command]
fn design_new_start(chat_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.start_new_design(&chat_id))
        .map_err(BridgeFailure::from)
}

/// The tab of a New Design was closed. True when nothing had been made of it.
#[tauri::command]
fn design_new_close(chat_id: String) -> Result<bool, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.close_new_design(&chat_id))
        .map_err(BridgeFailure::from)
}

/// Starts the Agent assigned to a ticket in a Chat of its own.
#[tauri::command]
async fn chat_start_on_ticket(
    bridge: State<'_, ChatBridge>,
    input: StartTicketInput,
) -> Result<Created, ChatFailure> {
    bridge.chats().start_on_ticket(input).await
}

/// The assignment of "Assign and start", which starts no Automation.
#[tauri::command]
fn chat_assign_to_start(
    reference: String,
    agent_id: String,
    expected: Option<String>,
) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.assign_agent_to_start(&reference, &agent_id, expected))
        .map_err(BridgeFailure::from)
}

/// Sends a message to an Agent on another Chat app by continuing the Chat in a new one.
#[tauri::command]
async fn chat_continue(
    bridge: State<'_, ChatBridge>,
    input: ContinueChatInput,
    comment_guard: Option<CommentSendGuard>,
) -> Result<Created, ChatFailure> {
    bridge.chats().continue_with(input, comment_guard).await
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

#[tauri::command]
fn discussion_change_requests(discussion_id: String) -> Result<Vec<ChangeRequest>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.change_requests(&discussion_id))
        .map_err(BridgeFailure::from)
}

/// The person's confirmation of what they reviewed. The target is read again first.
#[tauri::command]
fn discussion_record_change(
    request_id: String,
    revision: String,
    partial: bool,
) -> Result<DiscussionOutcome, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.record_change_outcome(&request_id, &revision, partial))
        .map_err(BridgeFailure::from)
}

command_family![
    agent_context_preview: blocking,
    discussion_agent_requests: blocking,
    discussion_history: blocking,
    chat_source: blocking,
    agent_work: blocking,
    chat_message_references: blocking,
    chat_assign_to_start: blocking,
    discussion_change_requests: blocking,
    design_conversation: blocking,
    design_questions: blocking,
    design_questions_open: blocking,
    design_requests: blocking,
    design_send,
    design_answerers,
    design_sent_lines: blocking,
    design_waiting: blocking,
    design_comment_numbers: blocking,
    design_waiting_keep: blocking,
    design_work: blocking,
    design_waiting_delete: blocking,
    design_note_keep: blocking,
    design_new: blocking,
    design_new_start: blocking,
    design_new_close: blocking,
    discussion_record_change: blocking,
    chat_agents: blocking,
    chat_context_preview: blocking,
    agent_request_send,
    chat_continue,
    chat_start_on_ticket,
    agent_request_stop,
    discussions_seen,
];
