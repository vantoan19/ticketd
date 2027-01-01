use std::sync::Arc;

use crate::{BridgeFailure, chat_commands, chats, command_dispatch::blocking};
use ticketd_core::{Ticket, WriteRequest, WriteResult};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(serde::Serialize)]
pub(super) struct SendBackResponse {
    #[serde(flatten)]
    pub(super) ticket: Ticket,
    pub(super) review_delivery: chats::ReviewDelivery,
}

#[tauri::command]
fn send_back_destination(reference: String) -> Result<String, BridgeFailure> {
    crate::open_workspace()
        .and_then(|workspace| workspace.send_back_destination(&reference))
        .map_err(BridgeFailure::from)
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
    chats: &Arc<chats::Chats>,
    reference: &str,
    brief: String,
    request_id: &str,
    expected_status_history_number: i64,
) -> Result<SendBackResponse, BridgeFailure> {
    let writer = Arc::clone(chats);
    let ticket_reference = reference.to_owned();
    let id = request_id.to_owned();
    let ticket = blocking(move || {
        save_send_back(
            &writer,
            &ticket_reference,
            brief,
            &id,
            expected_status_history_number,
        )
    })
    .await??;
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

#[tauri::command]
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

#[cfg_attr(test, derive(ts_rs::TS))]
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
    chats: &Arc<chats::Chats>,
    reference: &str,
    send_request_id: &str,
    request_id: &str,
) -> Result<UndoSendBackResponse, BridgeFailure> {
    let writer = Arc::clone(chats);
    let ticket_reference = reference.to_owned();
    let send_id = send_request_id.to_owned();
    let id = request_id.to_owned();
    let ticket = blocking(move || {
        let mut workspace = writer.review_workspace()?;
        match workspace.write(
            Some(&id),
            WriteRequest::UndoSendBack {
                reference: ticket_reference,
                send_request_id: send_id,
            },
        )? {
            WriteResult::Ticket(ticket) => Ok(ticket),
            _ => Err(BridgeFailure::from("Unexpected Undo result")),
        }
    })
    .await??;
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

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(serde::Serialize)]
pub(super) struct DecideStepResponse {
    ticket: Ticket,
    decision_id: String,
    activity: Option<ticketd_core::Activity>,
    delivery: Option<chats::ReviewDelivery>,
}

#[tauri::command]
#[allow(
    clippy::too_many_arguments,
    reason = "Tauri bridge arguments are individually named"
)]
async fn decide_step(
    bridge: tauri::State<'_, chat_commands::ChatBridge>,
    reference: String,
    visit: String,
    outcome: Option<String>,
    words: Option<String>,
    basis: String,
    request_id: String,
    duplicate: Option<ticketd_core::WorkflowDuplicateDecision>,
) -> Result<DecideStepResponse, BridgeFailure> {
    let chats = bridge.chats();
    let writer = Arc::clone(&chats);
    let ticket_reference = reference.clone();
    let id = request_id.clone();
    let decided = blocking(move || {
        let mut workspace = writer.review_workspace()?;
        match workspace.write(
            Some(&id),
            WriteRequest::DecideStep {
                reference: ticket_reference,
                decision: ticketd_core::TakeWorkflowOutcome {
                    visit: Some(visit),
                    outcome,
                    words,
                    basis: Some(basis),
                },
                duplicate,
            },
        )? {
            WriteResult::WorkflowDecision(decision) => Ok(decision),
            _ => Err(BridgeFailure::plain("Unexpected decision result")),
        }
    })
    .await??;
    let delivery = if decided.hands_off_review() {
        Some(chats.schedule_review_handoff(&reference, &request_id).await)
    } else {
        None
    };
    Ok(DecideStepResponse {
        ticket: decided.ticket,
        decision_id: request_id,
        activity: decided.activity,
        delivery,
    })
}

#[tauri::command]
async fn undo_decide_step(
    bridge: tauri::State<'_, chat_commands::ChatBridge>,
    reference: String,
    decided: String,
    request_id: String,
) -> Result<Ticket, BridgeFailure> {
    let chats = bridge.chats();
    let writer = Arc::clone(&chats);
    let ticket_reference = reference.clone();
    let decision_id = decided.clone();
    let ticket = blocking(move || {
        let mut workspace = writer.review_workspace()?;
        match workspace.write(
            Some(&request_id),
            WriteRequest::UndoDecideStep {
                reference: ticket_reference,
                decided: decision_id,
            },
        )? {
            WriteResult::Ticket(ticket) => Ok(ticket),
            _ => Err(BridgeFailure::plain("Unexpected decision Undo result")),
        }
    })
    .await??;
    if let Err(error) = chats.review_handoff_after_undo(&reference, &decided).await {
        tracing::warn!(
            error_kind = error.code,
            "could not finish withdrawing review feedback"
        );
    }
    Ok(ticket)
}

command_family![
    send_back_destination: blocking,
    send_back,
    undo_send_back,
    decide_step,
    undo_decide_step,
    retry_review_handoff,
    review_handoff_status: blocking,
];
