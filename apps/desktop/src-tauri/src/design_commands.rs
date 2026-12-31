//! The `design` part of the app channel. It names the caller from the live session, finds
//! that caller's scratchpad and hands the command to core.

use ticketd_chat_host::{CallerAdmission, caller_scratchpad};
use ticketd_core::app_channel::{AppCommand, AppReply};
use ticketd_core::{DesignCommand, Error};

use crate::app_channel::AppPart;
use crate::terminal::registry::OpenWorkspaceFn;

pub(crate) fn part(open_workspace: OpenWorkspaceFn) -> AppPart {
    AppPart::new("design", move |caller, command| {
        let open_workspace = open_workspace.clone();
        async move {
            match tokio::task::spawn_blocking(move || process(open_workspace, caller, command))
                .await
            {
                Ok(reply) => reply,
                Err(_) => AppReply::error("internal_error", "Could not process the Design."),
            }
        }
    })
}

fn process(
    open_workspace: OpenWorkspaceFn,
    caller: CallerAdmission,
    command: AppCommand,
) -> AppReply {
    let answered = || -> Result<serde_json::Value, Error> {
        let command = DesignCommand::from_words(&command.words)?;
        let mut workspace = open_workspace()?;
        let identity = caller.identity();
        let scratchpad =
            caller_scratchpad(&workspace, &identity.chat_id, identity.run_id.is_some())
                .ok_or_else(|| Error::Artifact("this session has no scratchpad".into()))?;
        let check = || {
            caller
                .check()
                .map_err(|error| Error::Artifact(error.to_string()))
        };
        let answer = workspace.design_command(command, &caller.caller(), &scratchpad, &check)?;
        Ok(serde_json::to_value(answer)?)
    };
    match answered() {
        Ok(output) => AppReply::Success { output },
        Err(error) => AppReply::error(error.kind().code(), error.to_string()),
    }
}

#[cfg(test)]
mod tests;
