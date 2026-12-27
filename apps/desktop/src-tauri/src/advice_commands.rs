//! Reading the advice behind an answer. Asking is the lead Agent's, through the CLI;
//! here the person can look, and ask again after a timeout.

use ticketd_core::Advice;

use super::{BridgeFailure, open_workspace};

/// What the lead of this Chat asked for.
#[tauri::command]
fn chat_advice(chat_id: String) -> Result<Vec<Advice>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.advice_asked_in(&chat_id))
        .map_err(BridgeFailure::from)
}

/// The desktop sends the new attempt on its next tick.
#[tauri::command]
fn advice_retry(advice_id: String) -> Result<Advice, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.retry_advice(&advice_id))
        .map_err(BridgeFailure::from)
}

command_family![
    chat_advice: blocking,
    advice_retry: blocking,
];
