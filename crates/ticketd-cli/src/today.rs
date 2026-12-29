use chrono::{Local, NaiveDate};
use clap::{Args, Subcommand};
use ticketd_core::today::{TodayAction, TodayBucket, TodayTarget};
use ticketd_core::{Error, Workspace, WriteRequest};

#[derive(Args)]
pub struct Arguments {
    /// A date (YYYY-MM-DD), tomorrow, or later
    #[arg(long, global = true)]
    day: Option<Day>,
    /// Replay a write safely with the same request ID and arguments
    #[arg(long, global = true)]
    request_id: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Clone, Copy)]
enum Day {
    Date(NaiveDate),
    Tomorrow,
    Later,
}

impl std::str::FromStr for Day {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "tomorrow" => Ok(Self::Tomorrow),
            "later" => Ok(Self::Later),
            _ => value
                .parse()
                .ok()
                .filter(|date: &NaiveDate| date.to_string() == value)
                .map(Self::Date)
                .ok_or("use a date in YYYY-MM-DD format, tomorrow, or later"),
        }
    }
}

fn split_day(day: Option<Day>) -> (Option<TodayBucket>, bool) {
    match day {
        None => (None, false),
        Some(Day::Date(day)) => (Some(TodayBucket::Date(day)), false),
        Some(Day::Later) => (Some(TodayBucket::Later), false),
        Some(Day::Tomorrow) => (None, true),
    }
}

#[derive(Subcommand)]
enum Command {
    /// List the tickets shown by Choose tickets, in the same order
    Ready {
        #[arg(long, default_value_t = 0)]
        offset: u32,
        #[arg(long, default_value_t = 100)]
        limit: u32,
    },
    /// Add your words or a ticket reference
    Add {
        words_or_reference: String,
        #[arg(long)]
        note: Option<String>,
    },
    /// Edit or move a to-do by its ID or ticket reference
    Change {
        row: String,
        #[arg(long)]
        words: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long, conflicts_with = "after")]
        before: Option<String>,
        #[arg(long)]
        after: Option<String>,
    },
    /// Tick a to-do independently of ticket status
    Done {
        row: String,
        #[arg(long)]
        undo: bool,
    },
    /// Take a to-do off the list
    Remove { row: String },
}

pub fn run(
    workspace: &mut Workspace,
    args: Arguments,
) -> Result<String, Box<dyn std::error::Error>> {
    let (day, tomorrow) = split_day(args.day);
    let action = match args.command {
        Some(Command::Ready { offset, limit }) => {
            return Ok(serde_json::to_string(
                &workspace.today_ready(offset, limit)?,
            )?);
        }
        Some(Command::Add {
            words_or_reference,
            note,
        }) => {
            let target = match workspace.show_ticket(&words_or_reference) {
                Ok(ticket) => TodayTarget::ticket(ticket.id),
                Err(Error::NotFound(_)) => TodayTarget::Text {
                    words: words_or_reference,
                },
                Err(error) => return Err(error.into()),
            };
            TodayAction::Add {
                target,
                note,
                day,
                tomorrow,
            }
        }
        Some(Command::Change {
            row,
            words,
            note,
            before,
            after,
        }) => TodayAction::Change {
            row,
            words,
            note,
            day,
            tomorrow,
            before,
            after,
        },
        Some(Command::Done { row, undo }) => {
            if tomorrow {
                return Err(Error::InvalidToday("choose a date to record a tick".into()).into());
            }
            TodayAction::Done { row, day, undo }
        }
        Some(Command::Remove { row }) => TodayAction::Remove { row },
        None => {
            let rows = match (day, tomorrow) {
                (Some(day), false) => workspace.today_list(day)?,
                (None, true) => {
                    let day = workspace
                        .today_day(Local::now())?
                        .succ_opt()
                        .ok_or_else(|| Error::InvalidToday("tomorrow is out of range".into()))?;
                    workspace.today_list(TodayBucket::Date(day))?
                }
                (None, false) => {
                    workspace.today_list_through(workspace.today_day(Local::now())?)?
                }
                (Some(_), true) => {
                    return Err(
                        Error::InvalidToday("choose either a date or tomorrow".into()).into(),
                    );
                }
            };
            return Ok(serde_json::to_string(&rows)?);
        }
    };
    let request_id = args
        .request_id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let result = workspace.write_from_cli(Some(&request_id), WriteRequest::Today { action })?;
    crate::bare(result)
}
