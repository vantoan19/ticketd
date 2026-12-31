use std::io::{Read, Write};
use std::path::PathBuf;

use ticketd_core::app_channel::{
    self, AppCommand, AppReply, CallerClaims, CommandResult, SessionSecret,
};
use ticketd_core::connector_calls::{CallPage, CallState, ConnectorAction};
use ticketd_core::terminal_ipc::{MAX_REQUEST_BYTES, TerminalIpcError};
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub enum Command {
    /// Find reviewed connector tools and their input schemas
    Tools {
        /// Optional words to match against tool names and descriptions
        words: Vec<String>,
    },
    /// Call a reviewed connector tool
    Call {
        /// Connector name from connector tools
        connector: String,
        /// Tool name from connector tools
        tool: String,
        /// A named input, passed as --set=NAME=VALUE
        #[arg(long, require_equals = true, value_name = "NAME=VALUE", value_parser = named_input)]
        set: Vec<String>,
        /// A JSON input object from a file or from standard input (-)
        #[arg(long, value_name = "FILE")]
        input: Option<PathBuf>,
        /// Request a new call even if this turn already made the same one
        #[arg(long)]
        again: bool,
    },
    /// Wait for an existing call or get the next page of its answer
    Result {
        /// ID printed by connector call
        id: Uuid,
        /// Starting character offset, from the previous page's more field
        #[arg(long, default_value_t = 0)]
        from: usize,
    },
}

fn named_input(value: &str) -> Result<String, &'static str> {
    let Some((name, _)) = value.split_once('=') else {
        return Err("expected NAME=VALUE");
    };
    if name.is_empty() {
        return Err("a name is required before =");
    }
    Ok(value.into())
}

#[derive(Debug)]
pub struct PrintedOutcome;

impl std::fmt::Display for PrintedOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the command printed an outcome other than success")
    }
}

impl std::error::Error for PrintedOutcome {}

#[derive(Debug)]
struct InputIoError {
    action: &'static str,
    source: std::io::Error,
}

impl std::fmt::Display for InputIoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Could not {} --input: {}", self.action, self.source)
    }
}

impl std::error::Error for InputIoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

fn read_input(path: PathBuf) -> Result<serde_json::Map<String, serde_json::Value>, InputIoError> {
    let source: Box<dyn Read> = if path.as_os_str() == "-" {
        Box::new(std::io::stdin())
    } else {
        Box::new(std::fs::File::open(path).map_err(|source| InputIoError {
            action: "open",
            source,
        })?)
    };
    // Allow twice the channel budget for a UTF-16 file, plus its byte-order mark.
    // The app channel checks the actual encoded request, including escaping.
    let limit = 2 * MAX_REQUEST_BYTES + 2;
    let mut bytes = Vec::new();
    source
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|source| InputIoError {
            action: "read",
            source,
        })?;
    if bytes.len() > limit {
        invalid_input("The --input file exceeds the 512 KiB read budget. Use a smaller JSON file.");
    }
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let word = if bytes[0] == 0xff {
            u16::from_le_bytes
        } else {
            u16::from_be_bytes
        };
        let (chunks, remainder) = bytes[2..].as_chunks::<2>();
        if !remainder.is_empty() {
            invalid_input("Connector input contains an incomplete UTF-16 character.");
        }
        String::from_utf16(&chunks.iter().copied().map(word).collect::<Vec<_>>())
            .unwrap_or_else(|_| invalid_input("Connector input is invalid UTF-16."))
    } else {
        String::from_utf8(bytes).unwrap_or_else(|_| {
            invalid_input("Connector input must be UTF-8 or UTF-16 with a byte-order mark.")
        })
    };
    Ok(
        serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_else(|error| {
            invalid_input(&format!("Give --input a valid JSON object: {error}"))
        }),
    )
}

pub fn run(
    command: Command,
    output: &mut impl Write,
    origin: &super::Origin,
) -> Result<(), Box<dyn std::error::Error>> {
    let action = match command {
        Command::Tools { words } => ConnectorAction::Tools {
            words: words.join(" "),
        },
        Command::Call {
            connector,
            tool,
            input,
            set,
            again,
        } => ConnectorAction::Call {
            connector,
            tool,
            input: input.map(read_input).transpose()?.unwrap_or_default(),
            set,
            again,
        },
        Command::Result { id, from } => ConnectorAction::Result { id, from },
    };
    let command = action.command()?;
    let id = match &action {
        ConnectorAction::Result { id, .. } => *id,
        ConnectorAction::Call { .. } | ConnectorAction::Tools { .. } => command.id,
    };
    let announce = matches!(action, ConnectorAction::Call { .. }).then_some("call");
    let result = send(command, origin, announce)?;
    let successful = match &result.reply {
        AppReply::Success { output: value } if matches!(action, ConnectorAction::Tools { .. }) => {
            writeln!(output, "{}", serde_json::to_string(value)?)?;
            true
        }
        AppReply::Success { output: value } => {
            let page: CallPage = serde_json::from_value(value.clone())?;
            writeln!(output, "{}", serde_json::to_string(&page)?)?;
            page.state == CallState::Made
        }
        AppReply::Waiting { .. } if matches!(action, ConnectorAction::Tools { .. }) => {
            return Err("Connector discovery timed out. Run ticketd connector tools again.".into());
        }
        AppReply::Waiting { .. } => {
            writeln!(output, "{}", serde_json::to_string(&CallPage::waiting(id))?)?;
            false
        }
        AppReply::Error { message, .. } => return Err(message.clone().into()),
    };
    output.flush()?;
    result.acknowledge_printed();
    if successful {
        Ok(())
    } else {
        Err(PrintedOutcome.into())
    }
}

/// Sends a command to the desktop of this Workspace with the agent's proof. With
/// `announce`, standard error gets the command's ID under that word before it leaves.
pub fn send(
    mut command: AppCommand,
    origin: &super::Origin,
    announce: Option<&str>,
) -> Result<CommandResult, Box<dyn std::error::Error>> {
    let workspace = match ticketd_core::test_workspace_env() {
        Some(path) => path,
        None => ticketd_core::default_workspace_path()?,
    };

    // A closed app should say how to open it even when invoked from a shell
    // that could not have received a live proof.
    let endpoint = ticketd_core::terminal_ipc::load_endpoint_metadata(
        &ticketd_core::terminal_ipc::endpoint_path_for_workspace(&workspace),
    )
    .map_err(channel_error)?;
    let proof = std::env::var(app_channel::SESSION_VARIABLE)
        .ok()
        .and_then(|secret| SessionSecret::parse(&secret))
        .ok_or(TerminalIpcError::MissingSessionProof)?;
    command.step.clone_from(&origin.call_id);
    if let Some(word) = announce {
        let mut stderr = std::io::stderr().lock();
        writeln!(stderr, "{word} {}", command.id)?;
        stderr.flush()?;
    }
    Ok(app_channel::call_endpoint(
        &endpoint,
        CallerClaims {
            chat_id: origin.chat_id.clone(),
            run_id: origin.automation_run_id.clone(),
            ..CallerClaims::default()
        },
        proof,
        command,
    )
    .map_err(|error| match error {
        TerminalIpcError::RequestTooLarge => invalid_input(&error.to_string()),
        other => channel_error(other),
    })?)
}

fn invalid_input(message: &str) -> ! {
    super::usage_error(clap::error::ErrorKind::InvalidValue, message)
}

fn channel_error(error: TerminalIpcError) -> String {
    match error {
        TerminalIpcError::DesktopNotRunning => "Open ticketd desktop for this Workspace and try again. If your harness blocks local network access, ask to run the same command outside its sandbox.".into(),
        TerminalIpcError::LocalNetworkDenied => "The harness blocked access to ticketd on this computer. Ask to run the same command outside the harness sandbox.".into(),
        other => other.to_string(),
    }
}
