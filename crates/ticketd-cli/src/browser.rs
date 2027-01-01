use std::io::{Read, Write};

use ticketd_core::app_channel::AppReply;
use ticketd_core::browser_use::{
    BrowserAction, KeepOn, LONGEST_WAIT_SECONDS, Reference, ScrollTo, Step, WAIT_SECONDS,
};
use ticketd_core::terminal_ipc::MAX_REQUEST_BYTES;
use uuid::Uuid;

use crate::connector::{self, PrintedOutcome};

#[derive(clap::Subcommand)]
pub enum Command {
    /// Say what Browser Use can do here, without starting anything
    Status,
    /// Open a page of an allowed site in your own temporary browser
    Open {
        address: String,
        /// What you check there; the person reads it above the page
        #[arg(long = "for", value_name = "WHAT")]
        purpose: String,
        /// The one record a save may change; without it you only read
        #[arg(long, value_name = "ID")]
        record: Option<String>,
        #[command(flatten)]
        flags: Flags,
    },
    /// Look at the page again, or at one part of it
    Snapshot {
        #[arg(value_name = "REF")]
        part: Option<Reference>,
        /// Only the lines that hold these words
        #[arg(long, value_name = "WORDS")]
        find: Option<String>,
        #[command(flatten)]
        request: Request,
    },
    /// Wait for a text; only reads
    Wait {
        #[arg(long, value_name = "TEXT")]
        expect: Option<String>,
        #[arg(
            long,
            default_value_t = WAIT_SECONDS,
            value_parser = clap::value_parser!(u8).range(1..=i64::from(LONGEST_WAIT_SECONDS)),
        )]
        seconds: u8,
        #[command(flatten)]
        request: Request,
    },
    /// Click a control from the latest look
    Click {
        /// Written like e3, as the latest look names it
        #[arg(value_name = "REF")]
        on: Reference,
        #[command(flatten)]
        acting: Acting,
    },
    /// Replace the text of a field
    Fill {
        #[arg(value_name = "REF")]
        on: Reference,
        /// The new text, or - to read it from standard input
        #[arg(allow_hyphen_values = true)]
        text: String,
        #[command(flatten)]
        acting: Acting,
    },
    /// Choose an option of a list
    Select {
        #[arg(value_name = "REF")]
        on: Reference,
        #[arg(allow_hyphen_values = true)]
        option: String,
        #[command(flatten)]
        acting: Acting,
    },
    /// Press a key, such as Enter
    Press {
        key: String,
        #[command(flatten)]
        acting: Acting,
    },
    /// Move by one screen, or bring a control into view
    Scroll {
        #[arg(value_name = "up|down|REF", value_parser = scroll_to)]
        to: ScrollTo,
        #[command(flatten)]
        flags: Flags,
    },
    /// Take a picture of the page, or of one control
    Screenshot {
        #[arg(value_name = "REF")]
        part: Option<Reference>,
        /// 2 shows small details
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=2))]
        scale: u8,
        #[command(flatten)]
        request: Request,
    },
    /// Ask the person to keep pictures you took as Files
    Keep {
        /// The numbers of the picture files, such as 1 3
        #[arg(required = true, value_name = "NUMBER")]
        pictures: Vec<u32>,
        #[command(flatten)]
        on: On,
        /// What the File is called; several get their number after it
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        request: Request,
    },
    /// Read the answer to an earlier request
    Result {
        /// The ID printed as "request ID"
        id: Uuid,
    },
    /// Close your browser and delete its files
    Close {
        #[command(flatten)]
        request: Request,
    },
}

#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub struct On {
    /// The Ticket the Files belong to, such as T-12
    #[arg(long, value_name = "REF")]
    ticket: Option<String>,
    /// The Plan they belong to
    #[arg(long, value_name = "ID")]
    plan: Option<String>,
}

#[derive(clap::Args)]
pub struct Request {
    /// Your own ID for this request, so that repeating it does not do it twice
    #[arg(long, value_name = "UUID")]
    id: Option<Uuid>,
}

#[derive(clap::Args)]
pub struct Flags {
    /// Answer yes when the page asks "are you sure?" or "leave this page?".
    /// Otherwise ticketd answers no
    #[arg(long)]
    confirm: bool,
    #[command(flatten)]
    request: Request,
}

#[derive(clap::Args)]
pub struct Acting {
    /// A text that shows the step worked
    #[arg(long, value_name = "TEXT")]
    expect: Option<String>,
    #[command(flatten)]
    flags: Flags,
}

fn scroll_to(value: &str) -> Result<ScrollTo, String> {
    match value {
        "up" => Ok(ScrollTo::Up),
        "down" => Ok(ScrollTo::Down),
        control => control
            .parse()
            .map(ScrollTo::Control)
            .map_err(|error| format!("give up, down or a control; {error}")),
    }
}

/// One line end at the end belongs to the pipe or heredoc, not to the text.
fn standard_input() -> Result<String, String> {
    let mut text = String::new();
    // The app channel refuses the encoded request if it is too large.
    std::io::stdin()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|error| format!("Could not read the text from standard input: {error}"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let text = text.strip_suffix('\n').unwrap_or(text);
    Ok(text.strip_suffix('\r').unwrap_or(text).to_owned())
}

fn act(step: Step, acting: Acting) -> (BrowserAction, Option<Request>) {
    let action = BrowserAction::Act {
        step,
        expect: acting.expect,
        confirm: acting.flags.confirm,
    };
    (action, Some(acting.flags.request))
}

pub fn run(
    command: Command,
    output: &mut impl Write,
    origin: &super::Origin,
) -> Result<(), Box<dyn std::error::Error>> {
    // A request that reaches the page has an ID that is printed before it leaves.
    let (action, request) = match command {
        Command::Status => (BrowserAction::Status, None),
        Command::Result { id } => (BrowserAction::Result { id }, None),
        Command::Keep {
            pictures,
            on,
            name,
            request,
        } => {
            // The group lets exactly one through.
            let on = match (on.ticket, on.plan) {
                (Some(ticket), _) => KeepOn::Ticket(ticket),
                (None, plan) => KeepOn::Plan(plan.unwrap_or_default()),
            };
            (BrowserAction::Keep { pictures, on, name }, Some(request))
        }
        Command::Open {
            address,
            purpose,
            record,
            flags,
        } => (
            BrowserAction::Open {
                address,
                purpose,
                record,
                confirm: flags.confirm,
            },
            Some(flags.request),
        ),
        Command::Snapshot {
            part,
            find,
            request,
        } => (BrowserAction::Snapshot { part, find }, Some(request)),
        Command::Wait {
            expect,
            seconds,
            request,
        } => (BrowserAction::Wait { expect, seconds }, Some(request)),
        Command::Click { on, acting } => act(Step::Click { on }, acting),
        Command::Fill { on, text, acting } => {
            let text = if text == "-" { standard_input()? } else { text };
            act(Step::Fill { on, text }, acting)
        }
        Command::Select { on, option, acting } => act(Step::Select { on, option }, acting),
        Command::Press { key, acting } => act(Step::Press { key }, acting),
        Command::Scroll { to, flags } => (
            BrowserAction::Act {
                step: Step::Scroll { to },
                expect: None,
                confirm: flags.confirm,
            },
            Some(flags.request),
        ),
        Command::Screenshot {
            part,
            scale,
            request,
        } => (BrowserAction::Screenshot { part, scale }, Some(request)),
        Command::Close { request } => (BrowserAction::Close, Some(request)),
    };
    let mut command = action.command()?;
    let announce = request.is_some().then_some("request");
    if let Some(id) = request.and_then(|request| request.id) {
        command.id = id;
    }
    let id = match action {
        BrowserAction::Result { id } => id,
        _ => command.id,
    };
    let result = connector::send(command, origin, announce)?;
    let answered = match &result.reply {
        AppReply::Success { output: answer } => {
            let text = answer
                .as_str()
                .ok_or("ticketd desktop sent an answer this command cannot read.")?;
            writeln!(output, "{}", text.trim_end_matches('\n'))?;
            true
        }
        AppReply::Waiting { .. } => {
            writeln!(
                output,
                "No answer yet. Read it with `ticketd browser result {id}`; nothing has to be sent again."
            )?;
            false
        }
        AppReply::Error { code, .. } if code == "unknown_part" => {
            return Err("The running ticketd desktop is older than this command and has no browser for agents. Update ticketd, restart it and try again.".into());
        }
        AppReply::Error { message, .. } => return Err(message.clone().into()),
    };
    output.flush()?;
    result.acknowledge_printed();
    if answered {
        Ok(())
    } else {
        Err(PrintedOutcome.into())
    }
}

#[cfg(test)]
mod tests {
    /// Only the app fetches the browser: the command has no way to, without that crate, also not
    /// through another crate of ours.
    #[test]
    fn the_command_cannot_download_a_browser() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut ours = vec!["ticketd-cli".to_owned()];
        let mut next = 0;
        while let Some(name) = ours.get(next) {
            let manifest = std::fs::read_to_string(crates.join(name).join("Cargo.toml")).unwrap();
            next += 1;
            // What is built into the command: not what only its tests use.
            let mut built_in = false;
            for line in manifest.lines() {
                if line.starts_with('[') {
                    built_in =
                        line.ends_with("dependencies]") && !line.ends_with("dev-dependencies]");
                } else if built_in && line.starts_with("ticketd-") {
                    let dependency = line.split(['.', ' ', '=']).next().unwrap_or(line);
                    if !ours.iter().any(|known| known == dependency) {
                        ours.push(dependency.to_owned());
                    }
                }
            }
        }
        // The walk goes past the command's own list.
        assert!(
            ours.iter().any(|name| name == "ticketd-remote-storage"),
            "{ours:?}"
        );
        assert!(
            !ours.iter().any(|name| name == "ticketd-browser-use"),
            "{ours:?}"
        );
    }
}
