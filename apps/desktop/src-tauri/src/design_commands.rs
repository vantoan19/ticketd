//! The `design` part of the app channel. It names the caller from the live session, finds
//! that caller's scratchpad and hands the command to core. A look is also drawn here.

use std::sync::Arc;

use ticketd_chat_host::{CallerAdmission, caller_scratchpad};
use ticketd_core::app_channel::{AppCommand, AppReply};
use ticketd_core::{DesignAnswer, DesignCommand, DesignPartFound, Error};

use crate::app_channel::AppPart;
use crate::design_look::Looker;
use crate::terminal::registry::OpenWorkspaceFn;

pub(crate) fn part(open_workspace: OpenWorkspaceFn, looker: Looker) -> AppPart {
    let looker = Arc::new(looker);
    AppPart::new("design", move |caller, command| {
        let open_workspace = open_workspace.clone();
        let looker = Arc::clone(&looker);
        async move {
            let parsed = DesignCommand::from_words(&command.words);
            // The page of a part is drawn first: that takes the window, not the Workspace.
            let found = match &parsed {
                Ok(DesignCommand::Ask {
                    design,
                    screen: Some(screen),
                    part: Some(part),
                    ..
                }) => {
                    looker
                        .find_part(
                            open_workspace.clone(),
                            design.clone(),
                            screen.clone(),
                            part,
                        )
                        .await
                }
                _ => None,
            };
            if let Ok(look @ DesignCommand::Look { .. }) = parsed {
                let looked = looker.look(open_workspace, caller, look).await;
                return reply(
                    looked.and_then(|looked| Ok(serde_json::to_value(DesignAnswer::Look(looked))?)),
                );
            }
            match tokio::task::spawn_blocking(move || {
                process(open_workspace, caller, command, found)
            })
                .await
            {
                Ok(reply) => reply,
                Err(_) => AppReply::error("internal_error", "Could not process the Design."),
            }
        }
    })
}

fn reply(answer: Result<serde_json::Value, Error>) -> AppReply {
    match answer {
        Ok(output) => AppReply::Success { output },
        Err(error) => AppReply::error(error.kind().code(), error.to_string()),
    }
}

fn process(
    open_workspace: OpenWorkspaceFn,
    caller: CallerAdmission,
    command: AppCommand,
    found: Option<DesignPartFound>,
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
        let answer = match command {
            command @ DesignCommand::Ask { .. } => DesignAnswer::Ask(workspace.design_ask(
                command,
                found,
                &caller.caller(),
                &scratchpad,
                &check,
            )?),
            command => {
                workspace.design_command(command, &caller.caller(), &scratchpad, &check)?
            }
        };
        Ok(serde_json::to_value(answer)?)
    };
    reply(answered())
}

#[cfg(test)]
mod tests;
