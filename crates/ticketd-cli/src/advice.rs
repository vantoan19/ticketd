use std::io::Write;
use std::time::{Duration, Instant};

use clap::Subcommand;
use ticketd_core::app_channel::{self, AppCommand, AppReply, CallerClaims, SessionSecret};
use ticketd_core::terminal_ipc::TerminalIpcError;
use ticketd_core::{Advice, AdviceState};
use uuid::Uuid;

use super::{Origin, open_workspace};

#[derive(Subcommand)]
pub(super) enum Command {
    /// Ask one question. The desktop sends it to the adviser in a Chat of its own
    Ask {
        /// The adviser's ID or handle
        adviser: String,
        /// Accepted for compatibility. The live session establishes the Chat
        #[arg(long = "chat", value_name = "CHAT")]
        _chat: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        question: String,
        /// Repeat with the same ID to get the same request
        #[arg(long)]
        request_id: Option<String>,
    },
    /// Wait until the advice is answered, timed out, failed or stopped
    Wait {
        id: String,
        /// Stop waiting after this long and print where it stands
        #[arg(long, default_value_t = 660)]
        seconds: u64,
    },
    /// Show one request for advice
    Show { id: String },
    /// Ask again after a timeout or a failure
    Retry { id: String },
}

pub(super) fn run(
    output: &mut impl Write,
    origin: &Origin,
    command: Command,
) -> Result<(), Box<dyn std::error::Error>> {
    if origin.automation_run_id.is_some() {
        return Err("an Automation run cannot ask for advice".into());
    }
    let advice = match command {
        Command::Ask {
            adviser,
            question,
            request_id,
            ..
        } => {
            let id = request_id.unwrap_or_else(|| Uuid::new_v4().to_string());
            return mutate(
                output,
                origin,
                vec!["ask".into(), adviser, question, id.clone()],
                &id,
            );
        }
        Command::Retry { id } => {
            return mutate(output, origin, vec!["retry".into(), id.clone()], &id);
        }
        Command::Show { id } => open_workspace()?.advice(&id)?,
        Command::Wait { id, seconds } => {
            let workspace = open_workspace()?;
            // A wait too long for the clock has no end.
            let until = Instant::now().checked_add(Duration::from_secs(seconds));
            loop {
                let advice = workspace.advice(&id)?;
                if !matches!(advice.state, AdviceState::Waiting | AdviceState::Asking)
                    || until.is_some_and(|until| Instant::now() >= until)
                {
                    break advice;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    };
    writeln!(output, "{}", serde_json::to_string(&advice)?)?;
    output.flush()?;
    note_read(origin, &advice);
    Ok(())
}

/// Saves that the asking Turn has the answer. A failure only means the next Agent of
/// the Chat may be given it too, so it neither fails the command nor says anything.
fn note_read(origin: &Origin, advice: &Advice) {
    if let (Some(chat), Some(_)) = (&origin.chat_id, &advice.answer)
        && let Ok(mut workspace) = open_workspace()
    {
        let _ = workspace.read_advice_as_asker(chat, &advice.id);
    }
}

fn mutate(
    output: &mut impl Write,
    origin: &Origin,
    words: Vec<String>,
    advice_id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let proof = std::env::var(app_channel::SESSION_VARIABLE)
        .ok()
        .and_then(|value| SessionSecret::parse(&value))
        .ok_or("A live ticketd session proof (TICKETD_SESSION) is required. Open ticketd and run this command inside a ticketd Chat.")?;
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
        AppCommand::new("advice", words),
    )
    .map_err(|error| match error {
        TerminalIpcError::DesktopNotRunning => {
            "Open ticketd for this Workspace and try the advice command again.".to_owned()
        }
        other => other.to_string(),
    })?;
    match &result.reply {
        AppReply::Success { output: value } => {
            let advice = serde_json::from_value::<ticketd_core::Advice>(value.clone())?;
            writeln!(output, "{}", serde_json::to_string(&advice)?)?;
        }
        AppReply::Error { message, .. } => return Err(message.clone().into()),
        AppReply::Waiting { .. } => {
            return Err(format!(
                "Waiting for advice {advice_id}. Use ticketd advice show to check its status."
            )
            .into());
        }
    }
    output.flush()?;
    result.acknowledge_printed();
    Ok(())
}
