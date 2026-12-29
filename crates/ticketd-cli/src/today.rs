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
    /// Offer a to-do with a reason during a planning turn
    Suggest {
        words_or_reference: String,
        #[arg(long)]
        why: String,
        #[arg(long)]
        to: Option<String>,
    },
    /// Ask for information needed to plan
    Ask {
        question: String,
        #[arg(long)]
        answer: Vec<String>,
    },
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

impl Arguments {
    pub fn is_planning_output(&self) -> bool {
        matches!(
            self.command,
            Some(Command::Suggest { .. } | Command::Ask { .. })
        )
    }
}

pub fn planning_claim(
    workspace: &Workspace,
    chat: &str,
    run: Option<&str>,
) -> Result<Option<String>, Error> {
    if !workspace.is_today_planning_chat(chat)? {
        return Ok(None);
    }
    let active = workspace.working_planning_turn(chat)?;
    if let Some(active) = active
        && (run == Some(active.as_str())
            || (run.is_none() && workspace.chat(chat)?.harness == "antigravity"))
    {
        return Ok(Some(active));
    }
    Err(Error::InvalidToday(
        "this planning turn is no longer active".into(),
    ))
}

pub fn run(
    workspace: &mut Workspace,
    args: Arguments,
    chat: Option<&str>,
    claim: Option<&str>,
) -> Result<String, Box<dyn std::error::Error>> {
    let (day, tomorrow) = split_day(args.day);
    let action = match args.command {
        Some(Command::Suggest {
            words_or_reference,
            why,
            to,
        }) => {
            let (chat, claim) = chat.zip(claim).ok_or_else(|| {
                Error::InvalidToday("ask for suggestions from Today first".into())
            })?;
            workspace.record_day_suggestion(
                chat,
                claim,
                &words_or_reference,
                &why,
                to.as_deref(),
            )?;
            return Ok("Suggestion recorded.".to_owned());
        }
        Some(Command::Ask { question, answer }) => {
            let (chat, claim) = chat.zip(claim).ok_or_else(|| {
                Error::InvalidToday("open a planning turn from Today first".into())
            })?;
            let question = std::iter::once(question)
                .chain(answer)
                .collect::<Vec<_>>()
                .join("\n");
            workspace.record_planning_question(chat, claim, &question)?;
            return Ok("Question recorded.".to_owned());
        }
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
