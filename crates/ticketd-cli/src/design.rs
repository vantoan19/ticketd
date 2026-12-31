//! `design`: an Agent opens a Design, saves a version of it and answers its comments
//! through the running app,
//! which knows from the live session who asks. This only parses and prints.

use std::io::Write;

use clap::Subcommand;
use ticketd_core::app_channel::{self, AppCommand, AppReply, CallerClaims, SessionSecret};
use ticketd_core::terminal_ipc::TerminalIpcError;
use ticketd_core::{DesignAnswer, DesignCommand};
use uuid::Uuid;

use super::Origin;

/// The way that stays when a Design command cannot be used.
const WITHOUT: &str = "`ticketd artifact attempt …` and `ticketd artifact revise` work without it.";

#[derive(Subcommand)]
pub(super) enum Command {
    /// Put a Design into your scratchpad, and read what is asked and whether you may save
    Open {
        /// The Artifact ID or its ticketd://artifact/… link
        design: String,
    },
    /// Make one version of what is in the folder that open named
    Save {
        /// The Artifact ID or its ticketd://artifact/… link
        design: String,
        /// One line about the version, shown in its history
        #[arg(long)]
        note: Option<String>,
        /// Repeat with the same ID to get the recorded result
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Answer one comment of the request this turn answers
    Reply {
        /// The Artifact ID or its ticketd://artifact/… link
        design: String,
        /// The comment's ID, as open lists it
        #[arg(long)]
        comment: String,
        /// One short answer in the person's words; - reads it from standard input
        #[arg(long)]
        text: String,
        /// Repeat with the same ID to get the recorded result
        #[arg(long)]
        request_id: Option<String>,
    },
}

pub(super) fn run(
    output: &mut impl Write,
    origin: &Origin,
    command: Command,
) -> Result<(), Box<dyn std::error::Error>> {
    let (command, retry) = match command {
        Command::Open { design } => (DesignCommand::Open { design }, None),
        Command::Save {
            design,
            note,
            request_id,
        } => {
            let request_id = request_id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let retry = format!(
                "Run `ticketd design save` again with --request-id {request_id} to read the result."
            );
            let command = DesignCommand::Save {
                design,
                note,
                request_id,
            };
            (command, Some(retry))
        }
        Command::Reply {
            design,
            comment,
            text,
            request_id,
        } => {
            let text = if text == "-" {
                std::io::read_to_string(std::io::stdin())?
            } else {
                text
            };
            let request_id = request_id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let retry = format!(
                "Run `ticketd design reply` again with --request-id {request_id} to read the \
                 result."
            );
            let command = DesignCommand::Reply {
                design,
                comment,
                text,
                request_id,
            };
            (command, Some(retry))
        }
    };
    let proof = std::env::var(app_channel::SESSION_VARIABLE)
        .ok()
        .and_then(|value| SessionSecret::parse(&value))
        .ok_or_else(|| {
            format!(
                "`ticketd design` works inside a ticketd Chat, which gives it a live session. \
                 {WITHOUT}"
            )
        })?;
    let workspace = match ticketd_core::test_workspace_env() {
        Some(path) => path,
        None => ticketd_core::default_workspace_path()?,
    };
    let result = app_channel::call(
        &workspace,
        CallerClaims {
            chat_id: origin.chat_id.clone(),
            ..CallerClaims::default()
        },
        proof,
        AppCommand::new("design", command.words()?),
    )
    .map_err(|error| match error {
        TerminalIpcError::DesktopNotRunning => format!(
            "ticketd cannot be reached. Open ticketd for this Workspace and try again. {WITHOUT}"
        ),
        other => match &retry {
            Some(retry) => format!("{other}. {retry}"),
            None => other.to_string(),
        },
    })?;
    match &result.reply {
        AppReply::Success { output: value } => {
            let answer = serde_json::from_value::<DesignAnswer>(value.clone())?;
            writeln!(output, "{}", serde_json::to_string(&answer)?)?;
        }
        AppReply::Error { message, .. } => return Err(message.clone().into()),
        AppReply::Waiting { .. } => {
            return Err(format!(
                "ticketd is still working on it. {}",
                retry.unwrap_or_else(|| "Run the command again.".to_owned())
            )
            .into());
        }
    }
    output.flush()?;
    result.acknowledge_printed();
    Ok(())
}
