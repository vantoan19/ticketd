//! The commands of a handoff: a change of who does the work in a Chat.

use std::sync::Arc;

use tauri::State;
use ticketd_connectors::reads::ReadBroker;

use crate::chat_commands::ChatBridge;
use crate::chats::{
    AttachmentInput, BeginHandoverInput, ChangeHandoverInput, ChatFailure, ContinueHandoverInput,
    HandoverCheck, HandoverChoices, HandoverContinued, HandoverDraftView, HandoverReviewView,
    HandoverSetAside, SendHeldInput,
};
use crate::handover_access::access_parts;
use crate::terminal::TerminalRegistry;

type Outcome<T> = Result<T, ChatFailure>;

#[tauri::command]
async fn chat_handover_choices(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
) -> Outcome<HandoverChoices> {
    bridge.chats().handover_choices(chat_id).await
}

#[tauri::command]
async fn begin_chat_handover(
    bridge: State<'_, ChatBridge>,
    input: BeginHandoverInput,
) -> Outcome<String> {
    bridge.chats().begin_handover(input).await
}

/// Also "Check again": safe to repeat at any time.
#[tauri::command]
async fn check_chat_handover(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
) -> Outcome<HandoverCheck> {
    bridge.chats().check_handover(&chat_id).await
}

#[tauri::command]
async fn set_aside_chat_handover(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
) -> Outcome<HandoverSetAside> {
    bridge.chats().set_aside_handover(&handover_id).await
}

#[tauri::command]
async fn cancel_chat_handover(bridge: State<'_, ChatBridge>, handover_id: String) -> Outcome<()> {
    bridge.chats().cancel_handover(&handover_id).await
}

#[tauri::command]
async fn chat_handover_review(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
) -> Outcome<HandoverReviewView> {
    bridge.chats().handover_review(handover_id).await
}

#[tauri::command]
async fn save_chat_handover_draft(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
    text: String,
) -> Outcome<i64> {
    bridge.chats().save_handover_draft(handover_id, text).await
}

#[tauri::command]
async fn chat_handover_draft(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
) -> Outcome<HandoverDraftView> {
    bridge.chats().handover_draft(handover_id).await
}

#[tauri::command]
async fn add_chat_handover_draft_files(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
    attachments: Vec<AttachmentInput>,
) -> Outcome<HandoverDraftView> {
    bridge
        .chats()
        .add_handover_draft_files(handover_id, attachments)
        .await
}

#[tauri::command]
async fn remove_chat_handover_draft_file(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
    file_id: String,
) -> Outcome<HandoverDraftView> {
    bridge
        .chats()
        .remove_handover_draft_file(handover_id, file_id)
        .await
}

#[tauri::command]
async fn change_chat_handover_destination(
    bridge: State<'_, ChatBridge>,
    input: ChangeHandoverInput,
) -> Outcome<()> {
    bridge.chats().change_handover_destination(input).await
}

/// Stops one thing the outgoing side has not finished; the handoff goes on.
#[tauri::command]
async fn stop_chat_handover_work(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    work_id: String,
) -> Outcome<HandoverCheck> {
    bridge.chats().stop_handover_work(&chat_id, &work_id).await
}

#[tauri::command]
async fn continue_chat_handover(
    bridge: State<'_, ChatBridge>,
    terminals: State<'_, Arc<TerminalRegistry>>,
    broker: State<'_, Arc<ReadBroker>>,
    input: ContinueHandoverInput,
) -> Outcome<HandoverContinued> {
    let (terminals, broker) = (Arc::clone(&terminals), Arc::clone(&broker));
    let id = input.handover_id.clone();
    // A read that fails altogether compares as everything gone.
    let access_now = crate::command_dispatch::blocking(move || {
        access_parts(&terminals.open_workspace_fn(), &terminals, &broker, &id)
    })
    .await
    .unwrap_or_default();
    bridge.chats().continue_handover(input, access_now).await
}

/// The text of a private reply that waits. Reading it makes it the person's to pass on.
#[tauri::command]
async fn read_waiting_reply(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    advice_id: String,
) -> Outcome<String> {
    bridge.chats().read_waiting_reply(chat_id, advice_id).await
}

/// Sends one of the messages a handoff left waiting.
#[tauri::command]
async fn chat_send_held(bridge: State<'_, ChatBridge>, input: SendHeldInput) -> Outcome<()> {
    bridge.chats().send_held(input).await
}

command_family![
    chat_handover_choices,
    begin_chat_handover,
    check_chat_handover,
    cancel_chat_handover,
    set_aside_chat_handover,
    chat_handover_review,
    save_chat_handover_draft,
    chat_handover_draft,
    add_chat_handover_draft_files,
    remove_chat_handover_draft_file,
    change_chat_handover_destination,
    stop_chat_handover_work,
    continue_chat_handover,
    chat_send_held,
    read_waiting_reply,
];
