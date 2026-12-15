use crate::{BridgeFailure, chat_commands, chats};
use ticketd_core::{Ticket, WriteRequest, WriteResult};

#[derive(serde::Serialize)]
pub(super) struct SendBackResponse {
    #[serde(flatten)]
    pub(super) ticket: Ticket,
    pub(super) review_delivery: chats::ReviewDelivery,
}

#[tauri::command]
async fn send_back(
    bridge: tauri::State<'_, chat_commands::ChatBridge>,
    reference: String,
    brief: String,
    request_id: String,
    expected_status_history_number: i64,
) -> Result<SendBackResponse, BridgeFailure> {
    send_back_to_chat(
        &bridge.chats(),
        &reference,
        brief,
        &request_id,
        expected_status_history_number,
    )
    .await
}

pub(super) async fn send_back_to_chat(
    chats: &chats::Chats,
    reference: &str,
    brief: String,
    request_id: &str,
    expected_status_history_number: i64,
) -> Result<SendBackResponse, BridgeFailure> {
    let ticket = save_send_back(
        chats,
        reference,
        brief,
        request_id,
        expected_status_history_number,
    )?;
    let review_delivery = chats.schedule_review_handoff(reference, request_id).await;
    Ok(SendBackResponse {
        ticket,
        review_delivery,
    })
}

fn save_send_back(
    chats: &chats::Chats,
    reference: &str,
    brief: String,
    request_id: &str,
    expected_status_history_number: i64,
) -> Result<Ticket, BridgeFailure> {
    let mut workspace = chats.review_workspace()?;
    match workspace.write(
        Some(request_id),
        WriteRequest::SendBack {
            reference: reference.to_owned(),
            brief,
            expected_status_history_number,
        },
    )? {
        WriteResult::SendBack(sent) => Ok(sent.ticket),
        _ => Err("Unexpected Send back result".into()),
    }
}

#[tauri::command]
async fn retry_review_handoff(
    bridge: tauri::State<'_, chat_commands::ChatBridge>,
    reference: String,
    send_request_id: String,
) -> Result<chats::ReviewDelivery, BridgeFailure> {
    Ok(bridge
        .chats()
        .schedule_review_handoff(&reference, &send_request_id)
        .await)
}

#[tauri::command(async)]
fn review_handoff_status(
    bridge: tauri::State<'_, chat_commands::ChatBridge>,
    reference: String,
    send_request_id: String,
) -> Result<chats::ReviewDelivery, BridgeFailure> {
    bridge
        .chats()
        .review_handoff_status(&reference, &send_request_id)
        .map_err(|error| BridgeFailure::coded(error.code, error.message))
}

#[derive(serde::Serialize)]
pub(super) struct UndoSendBackResponse {
    #[serde(flatten)]
    pub(super) ticket: Ticket,
    pub(super) notified_chat_id: Option<String>,
    pub(super) delivery_unconfirmed: bool,
}

#[tauri::command]
async fn undo_send_back(
    bridge: tauri::State<'_, chat_commands::ChatBridge>,
    reference: String,
    send_request_id: String,
    request_id: String,
) -> Result<UndoSendBackResponse, BridgeFailure> {
    undo_send_back_in_chat(&bridge.chats(), &reference, &send_request_id, &request_id).await
}

pub(super) async fn undo_send_back_in_chat(
    chats: &chats::Chats,
    reference: &str,
    send_request_id: &str,
    request_id: &str,
) -> Result<UndoSendBackResponse, BridgeFailure> {
    let ticket = {
        let mut workspace = chats.review_workspace()?;
        match workspace.write(
            Some(request_id),
            WriteRequest::UndoSendBack {
                reference: reference.to_owned(),
                send_request_id: send_request_id.to_owned(),
            },
        )? {
            WriteResult::Ticket(ticket) => ticket,
            _ => return Err("Unexpected Undo result".into()),
        }
    };
    let (notified_chat_id, delivery_unconfirmed) = match chats
        .review_handoff_after_undo(reference, send_request_id)
        .await
    {
        Ok(chat_id) => (chat_id, false),
        Err(_) => (None, true),
    };
    Ok(UndoSendBackResponse {
        ticket,
        notified_chat_id,
        delivery_unconfirmed,
    })
}

command_family![
    send_back,
    undo_send_back,
    retry_review_handoff,
    review_handoff_status,
];
