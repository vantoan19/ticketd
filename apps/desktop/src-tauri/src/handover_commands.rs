//! The commands of a handoff: a change of who does the work in a Chat.

use std::sync::Arc;

use tauri::State;
use ticketd_connectors::reads::ReadBroker;
use ticketd_core::HandoverDesktopAccess;

use crate::chat_commands::ChatBridge;
use crate::chats::{
    ChatFailure, HandoverCheck, HandoverChoices, HandoverPreviewView, HandoverSentView,
    HandoverSetAside, HandoverTakenBack, PreviewHandoverInput, SendHandoverInput, SendHeldInput,
};
use crate::command_dispatch::blocking;
use crate::handover_access;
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
async fn preview_chat_handover(
    bridge: State<'_, ChatBridge>,
    terminals: State<'_, Arc<TerminalRegistry>>,
    broker: State<'_, Arc<ReadBroker>>,
    input: PreviewHandoverInput,
) -> Outcome<HandoverPreviewView> {
    let access = desktop_access(
        Arc::clone(&terminals),
        Arc::clone(&broker),
        input.chat_id.clone(),
    )
    .await;
    bridge
        .chats()
        .preview_handover(input, access.terminals, access.services)
        .await
}

#[tauri::command]
async fn send_chat_handover(
    bridge: State<'_, ChatBridge>,
    terminals: State<'_, Arc<TerminalRegistry>>,
    broker: State<'_, Arc<ReadBroker>>,
    input: SendHandoverInput,
) -> Outcome<String> {
    let access = desktop_access(
        Arc::clone(&terminals),
        Arc::clone(&broker),
        input.chat_id.clone(),
    )
    .await;
    bridge.chats().send_handover(input, access).await
}

async fn desktop_access(
    registry: Arc<TerminalRegistry>,
    broker: Arc<ReadBroker>,
    chat_id: String,
) -> HandoverDesktopAccess {
    // A list that can't be read at all says it could not be checked.
    blocking(move || {
        let services = handover_access::services(&broker);
        let open = registry.open_workspace_fn();
        let terminals = handover_access::terminals(&open, &registry, &chat_id);
        HandoverDesktopAccess {
            services,
            terminals,
        }
    })
    .await
    .unwrap_or_default()
}

/// Stops the outgoing Turn instead of waiting for it to end.
#[tauri::command]
async fn take_over_chat_now(bridge: State<'_, ChatBridge>, handover_id: String) -> Outcome<()> {
    bridge.chats().take_over_now(&handover_id).await
}

/// The person's click on a waiting message. Clicking twice sends once.
#[tauri::command]
async fn start_chat_handover(
    bridge: State<'_, ChatBridge>,
    terminals: State<'_, Arc<TerminalRegistry>>,
    broker: State<'_, Arc<ReadBroker>>,
    handover_id: String,
) -> Outcome<()> {
    let chat_id = bridge.chats().handover_chat_id(handover_id.clone()).await?;
    let access = desktop_access(Arc::clone(&terminals), Arc::clone(&broker), chat_id).await;
    bridge.chats().start_handover(&handover_id, access).await
}

/// For Edit: cancels the handoff and returns its message.
#[tauri::command]
async fn take_back_chat_handover(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
) -> Outcome<HandoverTakenBack> {
    bridge.chats().take_back_handover(&handover_id).await
}

#[tauri::command]
async fn chat_handover_sent(
    bridge: State<'_, ChatBridge>,
    handover_id: String,
) -> Outcome<HandoverSentView> {
    bridge.chats().handover_sent(handover_id).await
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

/// Stops one thing the outgoing side has not finished; the handoff goes on.
#[tauri::command]
async fn stop_chat_handover_work(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    work_id: String,
) -> Outcome<HandoverCheck> {
    bridge.chats().stop_handover_work(&chat_id, &work_id).await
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
    preview_chat_handover,
    send_chat_handover,
    take_over_chat_now,
    start_chat_handover,
    take_back_chat_handover,
    chat_handover_sent,
    check_chat_handover,
    cancel_chat_handover,
    set_aside_chat_handover,
    stop_chat_handover_work,
    chat_send_held,
    read_waiting_reply,
];
