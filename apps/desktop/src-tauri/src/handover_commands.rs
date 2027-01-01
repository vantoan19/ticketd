//! The commands of a handoff: a change of who does the work in a Chat.

use tauri::State;

use crate::chat_commands::ChatBridge;
use crate::chats::{
    BeginHandoverInput, ChatFailure, ContinueHandoverInput, HandoverCheck, HandoverChoices,
    HandoverContinued, HandoverReviewView, HandoverSetAside, SendHeldInput,
};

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
) -> Outcome<()> {
    bridge.chats().save_handover_draft(handover_id, text).await
}

#[tauri::command]
async fn continue_chat_handover(
    bridge: State<'_, ChatBridge>,
    input: ContinueHandoverInput,
) -> Outcome<HandoverContinued> {
    bridge.chats().continue_handover(input).await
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
    continue_chat_handover,
    chat_send_held,
];
