//! `design`: an Agent opens a Design, looks at it, answers its comments, saves a version of
//! it and asks about it through the running app, which knows from the live session who asks. This only
//! parses and prints; a look without the app still checks the list of screens.

use std::io::Write;

use clap::Subcommand;
use ticketd_core::app_channel::{self, AppCommand, AppReply, CallerClaims, SessionSecret};
use ticketd_core::terminal_ipc::TerminalIpcError;
use ticketd_core::{DesignAnswer, DesignCommand, DesignLooked, Workspace};
use uuid::Uuid;

use super::Origin;

/// The way that stays when a Design command cannot be used.
const WITHOUT: &str = "`ticketd artifact attempt …` and `ticketd artifact revise` work without it.";

#[derive(Subcommand)]
pub(super) enum Command {
    /// Put a Design into your scratchpad, and read what is asked and whether you may save
    Open {
        /// The Artifact ID or its ticketd://artifact/… link
        #[arg(required_unless_present = "new")]
        design: Option<String>,
        /// Start the New Design the person asked for in this Chat, under a short name
        #[arg(long, value_name = "NAME", conflicts_with = "design")]
        new: Option<String>,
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
    /// Draw screens into your scratchpad and name what is wrong with them
    Look {
        /// The Artifact ID or its ticketd://artifact/… link
        design: String,
        /// A screen or state to draw (repeatable); without it, the ones that changed
        #[arg(long = "screen", value_name = "ID")]
        screens: Vec<String>,
        /// Draw a saved version instead of your unfinished work
        #[arg(long, value_name = "ID")]
        version: Option<String>,
        /// Draw them in the dark theme
        #[arg(long)]
        dark: bool,
    },
    /// Ask the person one question about the Design, after your work is saved
    Ask {
        /// The Artifact ID or its ticketd://artifact/… link
        design: String,
        /// One line: the question
        #[arg(long)]
        question: String,
        /// The screen it is about, by the ID that open lists
        #[arg(long)]
        screen: Option<String>,
        /// The part of that screen, in the part's own words
        #[arg(long, requires = "screen")]
        part: Option<String>,
        /// A ready answer, up to three; the recommended one first
        #[arg(long = "answer")]
        answers: Vec<String>,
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
        Command::Open { design, new } => (
            DesignCommand::Open {
                design: design.unwrap_or_default(),
                new,
            },
            None,
        ),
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
        Command::Look {
            design,
            screens,
            version,
            dark,
        } => (
            DesignCommand::Look {
                design,
                screens,
                version,
                dark,
            },
            None,
        ),
        Command::Ask {
            design,
            question,
            screen,
            part,
            answers,
            request_id,
        } => {
            let request_id = request_id.unwrap_or_else(|| Uuid::new_v4().to_string());
            let retry = format!(
                "Run `ticketd design ask` again with --request-id {request_id} to read the \
                 result."
            );
            let command = DesignCommand::Ask {
                design,
                question,
                screen,
                part,
                answers,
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
    let looked_at = match &command {
        DesignCommand::Look {
            design, version, ..
        } => Some((design.clone(), version.clone())),
        _ => None,
    };
    let result = app_channel::call(
        &workspace,
        CallerClaims {
            chat_id: origin.chat_id.clone(),
            ..CallerClaims::default()
        },
        proof,
        AppCommand::new("design", command.words()?),
    );
    let result = match (result, looked_at) {
        (Err(TerminalIpcError::DesktopNotRunning), Some((design, version))) => {
            let checked =
                DesignAnswer::Look(without_desktop(&workspace, &design, version.as_deref())?);
            writeln!(output, "{}", serde_json::to_string(&checked)?)?;
            return Ok(());
        }
        (result, _) => result,
    }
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

/// What a look can still say when there is no app to draw with: the check of the list.
fn without_desktop(
    workspace: &std::path::Path,
    design: &str,
    version: Option<&str>,
) -> Result<DesignLooked, Box<dyn std::error::Error>> {
    let workspace = Workspace::open(workspace)?;
    let looked = workspace.design_list_alone(design, version)?;
    Ok(DesignLooked::without_pictures(
        looked,
        "ticketd is not open for this Workspace.",
    ))
}
