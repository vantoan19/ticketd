//! Reading the advice behind an answer. Asking is the lead Agent's, through the CLI;
//! here the person can look, and ask again after a timeout.

use ticketd_chat_host::CallerAdmission;
use ticketd_core::app_channel::{AppCommand, AppReply};
use ticketd_core::{Advice, Error, NewAdvice};

use crate::app_channel::AppPart;
use crate::terminal::registry::OpenWorkspaceFn;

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

pub(crate) fn part(open_workspace: OpenWorkspaceFn) -> AppPart {
    AppPart::new("advice", move |caller, command| {
        let open_workspace = open_workspace.clone();
        async move {
            match tokio::task::spawn_blocking(move || process(open_workspace, caller, command))
                .await
            {
                Ok(reply) => reply,
                Err(_) => AppReply::error("internal_error", "Could not process advice."),
            }
        }
    })
}

fn process(
    open_workspace: OpenWorkspaceFn,
    caller: CallerAdmission,
    command: AppCommand,
) -> AppReply {
    let identity = caller.identity();
    if identity.run_id.is_some() {
        return AppReply::error("advice", "An Automation run cannot ask for advice.");
    }
    let mut workspace = match open_workspace() {
        Ok(workspace) => workspace,
        Err(error) => return AppReply::error(error.kind().code(), error.to_string()),
    };
    let check = || {
        caller
            .check()
            .map_err(|error| Error::Advice(error.to_string()))
    };
    let advice = match command.words.as_slice() {
        [action, adviser, question, request_id] if action == "ask" => workspace
            .request_advice_checked(
                NewAdvice {
                    request_id: request_id.clone(),
                    lead_chat_id: identity.chat_id.clone(),
                    adviser: adviser.clone(),
                    question: question.clone(),
                },
                check,
            ),
        [action, id] if action == "retry" => {
            workspace.retry_advice_in_chat(id, &identity.chat_id, check)
        }
        _ => return AppReply::error("invalid_request", "Expected advice ask or retry."),
    };
    match advice.and_then(|advice| serde_json::to_value(advice).map_err(Error::from)) {
        Ok(output) => AppReply::Success { output },
        Err(error) => AppReply::error(error.kind().code(), error.to_string()),
    }
}

#[cfg(test)]
mod tests;
