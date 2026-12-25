//! Which agent of a Chat made a status change or an Activity through the `ticketd` CLI
//! (format 105).
//!
//! The CLI already tags what a Chat's harness writes with the Chat. This adds the agent.
//!
//! * **Exact.** A harness that names each call (Codex's `CODEX_TOOL_CALL_ID`, the item ID of
//!   the command Step) has the CLI record that key with the write. The Step with that native
//!   ID says who ran it.
//! * **Commit order.** Otherwise the host tells the core which shell Steps ran and what
//!   plain `ticketd` calls each names. A **window** is the stretch of the two record feeds
//!   (status history and Activities, both only ever growing) between a shell Step starting
//!   and ending. A write is placed by the windows it falls in: one window, its owner;
//!   several, the one whose named call could be this write, if only one could; otherwise the
//!   Chat, with the sub-agent unknown. A write outside every window stays with the Chat.
//!
//! Nothing is guessed and no command is changed. Evidence and Documents are not credited.
//! Credit is read when asked for, from what is stored, so it needs no turn and does not
//! depend on when the host noticed anything.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "chat_step_windows",
    "bookkeeping for crediting CLI writes to the sub-agent whose shell Step was running",
    Unchanged,
)]);

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::receipt::FEED_HEADS;
use super::{CHAT_AGENT_CHANGES_LIMIT, CHAT_AGENT_EXCERPT_LIMIT, ChatAgentChange, Error, invalid};

/// What a `ticketd` call a shell Step names would write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatPlannedWriteKind {
    /// A status move.
    Status,
    /// An Activity (`activity add` or `activity edit`).
    Activity,
    /// Explicit work that records an Activity.
    Work,
    /// A qualifying non-status Ticket change (`change --title`, `--body`, `--project`, ...).
    TicketChange,
    /// Implementation evidence (`evidence add` or `evidence edit`).
    Evidence,
    /// A qualifying Plan write (`plan create`, `rename`, `purpose`, `spec`, `document`, `add`).
    Plan,
    /// Explicit `ticketd chat link`.
    ChatLink,
    /// Explicit `ticketd chat unlink`.
    ChatUnlink,
    /// Explicit `ticketd chat links`.
    ChatLinks,
    /// A call that may write any qualifying record (`create`, `batch`, `write`).
    Other,
}

/// One write a shell Step's plain `ticketd` call would make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPlannedWrite {
    pub kind: ChatPlannedWriteKind,
    /// The words of the call that could name its ticket. Empty: unknown, so any ticket.
    #[serde(default)]
    pub references: Vec<String>,
}

impl ChatPlannedWrite {
    pub(super) fn names(&self, reference: &str) -> bool {
        self.references.is_empty()
            || self
                .references
                .iter()
                .any(|word| word.eq_ignore_ascii_case(reference))
    }
}

/// The agent a write is credited to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWriteCredit {
    pub chat_id: String,
    /// The sub-agent's native ID. `None`: the Chat's main agent, or a write that cannot be
    /// placed more exactly than the Chat.
    pub sub_agent: Option<String>,
}

/// The credited writes on one ticket.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TicketWriteCredits {
    /// Status moves, by their number in the ticket history feed.
    pub statuses: HashMap<i64, ChatWriteCredit>,
    /// Activities, by ID.
    pub activities: HashMap<String, ChatWriteCredit>,
}

/// An agent with a credited write on a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketWritingAgent {
    pub chat_id: String,
    /// The sub-agent's native ID; `None` is the Chat's main agent.
    pub sub_agent: Option<String>,
    /// The sub-agent's latest run is running; for the main agent, the Chat has an active turn.
    pub running: bool,
}

/// Format 105: the CLI's per-call key beside each write, and the shell Step windows.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    crate::format::add_column_if_missing(connection, "chat_record_writes", "call_id", "TEXT")?;
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_step_windows (tool_id TEXT PRIMARY KEY REFERENCES chat_tools(id), chat_id TEXT NOT NULL REFERENCES chats(id), history_start INTEGER NOT NULL, activities_start INTEGER NOT NULL, history_end INTEGER, activities_end INTEGER, writes TEXT NOT NULL DEFAULT '[]');
         CREATE INDEX IF NOT EXISTS chat_step_windows_chat ON chat_step_windows(chat_id);",
    )?;
    Ok(())
}

/// A shell Step was seen: its window opens at the feeds' present heads, or is empty when
/// the Step is already over. Seen again, it keeps the window it has.
pub(super) fn open_window(
    connection: &Connection,
    chat_id: &str,
    tool_id: &str,
    writes: &[ChatPlannedWrite],
) -> Result<(), Error> {
    let running: Option<bool> = connection
        .query_row(
            "SELECT state = 'running' FROM chat_tools WHERE id = ?1 AND chat_id = ?2",
            params![tool_id, chat_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(running) = running else {
        return Err(invalid(format!(
            "'{tool_id}' is not a Step of this Chat to open a window for"
        )));
    };
    connection.execute(
        &format!(
            "INSERT OR IGNORE INTO chat_step_windows (tool_id, chat_id, history_start, activities_start, link_obs_start, history_end, activities_end, link_obs_end, writes)
             SELECT ?1, ?2, h, a, l, CASE WHEN ?3 THEN NULL ELSE h END, CASE WHEN ?3 THEN NULL ELSE a END, CASE WHEN ?3 THEN NULL ELSE l END, ?4
             FROM (SELECT json_extract({FEED_HEADS}, '$.history') AS h, json_extract({FEED_HEADS}, '$.activities') AS a, json_extract({FEED_HEADS}, '$.link_obs') AS l)"
        ),
        params![tool_id, chat_id, running, serde_json::to_string(writes)?],
    )?;
    Ok(())
}

/// The Step is over: its window closes at the feeds' present heads.
pub(super) fn close_window(connection: &Connection, tool_id: &str) -> Result<(), Error> {
    let changed = connection.execute(
        &format!(
            "UPDATE chat_step_windows SET
                 history_end = json_extract({FEED_HEADS}, '$.history'),
                 activities_end = json_extract({FEED_HEADS}, '$.activities'),
                 link_obs_end = json_extract({FEED_HEADS}, '$.link_obs')
             WHERE tool_id = ?1 AND history_end IS NULL"
        ),
        [tool_id],
    )?;
    if changed > 0 {
        super::auto_link::materialize_window(connection, tool_id)?;
    }
    Ok(())
}

/// The harness is gone: no Step of the Chat is running any more.
pub(super) fn close_windows(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    connection.execute(
        &format!(
            "UPDATE chat_step_windows SET
                 history_end = json_extract({FEED_HEADS}, '$.history'),
                 activities_end = json_extract({FEED_HEADS}, '$.activities'),
                 link_obs_end = json_extract({FEED_HEADS}, '$.link_obs')
             WHERE chat_id = ?1 AND history_end IS NULL"
        ),
        [chat_id],
    )?;
    super::auto_link::materialize_chat(connection, chat_id, true)?;
    Ok(())
}

pub(super) fn key_matches(id: &str, key: &str) -> bool {
    id == key
        || id
            .strip_suffix(key)
            .is_some_and(|before| before.ends_with(':'))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Feed {
    Status,
    Activity,
}

struct Write {
    feed: Feed,
    number: i64,
    activity_id: Option<String>,
    chat_id: String,
    call_id: Option<String>,
}

struct Window {
    owner: Option<String>,
    /// The position of the Step in the Chat's history.
    position: i64,
    history: (i64, Option<i64>),
    activities: (i64, Option<i64>),
    open: bool,
    writes: Vec<ChatPlannedWrite>,
}

impl Window {
    fn holds(&self, feed: Feed, number: i64) -> bool {
        let (start, end) = match feed {
            Feed::Status => self.history,
            Feed::Activity => self.activities,
        };
        number > start && end.map_or(self.open, |end| number <= end)
    }

    /// A plain `ticketd` call this Step names could have made the write.
    fn could_write(&self, feed: Feed, reference: &str) -> bool {
        self.names(reference, |kind| match kind {
            ChatPlannedWriteKind::Other => true,
            ChatPlannedWriteKind::Status => feed == Feed::Status,
            ChatPlannedWriteKind::Activity => feed == Feed::Activity,
            ChatPlannedWriteKind::Work
            | ChatPlannedWriteKind::TicketChange
            | ChatPlannedWriteKind::Evidence
            | ChatPlannedWriteKind::Plan
            | ChatPlannedWriteKind::ChatLink
            | ChatPlannedWriteKind::ChatUnlink
            | ChatPlannedWriteKind::ChatLinks => false,
        })
    }

    fn names(&self, reference: &str, matches: impl Fn(ChatPlannedWriteKind) -> bool) -> bool {
        self.writes
            .iter()
            .any(|plan| matches(plan.kind) && plan.names(reference))
    }
}

/// What is known about each Chat, loaded once for all of its writes on any ticket.
pub(super) type Placings = HashMap<String, Placing>;

/// What is known about one Chat.
pub(super) struct Placing {
    windows: Vec<Window>,
    /// Native IDs of the Chat's Steps with their owner and position, oldest first, to find
    /// the Step a call key names.
    steps: Vec<(String, Option<String>, i64)>,
}

impl Placing {
    fn load(connection: &Connection, chat_id: &str) -> Result<Self, Error> {
        let mut statement = connection.prepare(
            "SELECT t.sub_agent_id, w.history_start, w.history_end, w.activities_start, w.activities_end, t.state = 'running', w.writes, t.position
             FROM chat_step_windows w JOIN chat_tools t ON t.chat_id = w.chat_id AND t.id = w.tool_id
             WHERE w.chat_id = ?1",
        )?;
        let windows = statement
            .query_map([chat_id], |row| {
                let writes: String = row.get(6)?;
                Ok(Window {
                    owner: row.get(0)?,
                    position: row.get(7)?,
                    history: (row.get(1)?, row.get(2)?),
                    activities: (row.get(3)?, row.get(4)?),
                    open: row.get(5)?,
                    // A window the reader cannot read names nothing.
                    writes: serde_json::from_str(&writes).unwrap_or_default(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut statement = connection.prepare(
            "SELECT id, sub_agent_id, position FROM chat_tools WHERE chat_id = ?1 ORDER BY position",
        )?;
        let steps = statement
            .query_map([chat_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { windows, steps })
    }

    /// The owner of the Step the harness's own key names, with its position:
    /// `Some((None, _))` is the main agent.
    fn by_key(&self, key: &str) -> Option<(Option<String>, i64)> {
        self.steps
            .iter()
            .find(|(id, _, _)| key_matches(id, key))
            .map(|(_, owner, position)| (owner.clone(), *position))
    }

    fn by_window(&self, write: &Write, reference: &str) -> Option<(String, i64)> {
        let inside: Vec<&Window> = self
            .windows
            .iter()
            .filter(|window| window.holds(write.feed, write.number))
            .collect();
        let only = match inside.as_slice() {
            [] => None,
            [only] => Some(*only),
            several => {
                let mut named = several
                    .iter()
                    .filter(|window| window.could_write(write.feed, reference));
                match (named.next(), named.next()) {
                    (Some(only), None) => Some(*only),
                    _ => None,
                }
            }
        }?;
        only.owner.clone().map(|owner| (owner, only.position))
    }

    /// The sub-agent a write is credited to and the position of the Step that made it.
    fn place(&self, write: &Write, reference: &str) -> Option<(String, i64)> {
        match &write.call_id {
            // The harness named the call: its Step, or nobody. A window never stands in.
            Some(key) => {
                let (owner, position) = self.by_key(key)?;
                Some((owner?, position))
            }
            None => self.by_window(write, reference),
        }
    }

    fn credit(&self, write: &Write, reference: &str) -> Option<String> {
        self.place(write, reference).map(|(owner, _)| owner)
    }
}

/// The current worker responsible for the CLI command, when its receipt identifies one.
pub(super) enum WorkCaller {
    Main {
        turn_id: Option<String>,
        tool_id: Option<String>,
    },
    SubAgent {
        native_id: String,
        position: i64,
        tool_id: String,
    },
    Unknown,
}

type CallingStep = (String, Option<String>, i64, Option<String>, bool);

fn calling_step(
    connection: &Connection,
    chat: &str,
    call: &str,
) -> Result<Option<CallingStep>, Error> {
    Ok(connection
        .query_row(
            "SELECT id, sub_agent_id, position, turn_id, state = 'running' FROM chat_tools
             WHERE chat_id = ?1 AND (id = ?2 OR substr(id, -length(?2) - 1) = ':' || ?2)
             ORDER BY position DESC LIMIT 1",
            params![chat, call],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?)
}

pub(super) fn work_call_observed(
    connection: &Connection,
    chat: &str,
    call: &str,
) -> Result<bool, Error> {
    Ok(calling_step(connection, chat, call)?.is_some())
}

pub(super) fn work_caller(
    connection: &Connection,
    chat: &str,
    call: Option<&str>,
    reference: &str,
) -> Result<WorkCaller, Error> {
    if let Some(call) = call {
        return match calling_step(connection, chat, call)? {
            Some((id, None, _, turn_id, true)) => Ok(WorkCaller::Main {
                turn_id,
                tool_id: Some(id),
            }),
            Some((tool_id, Some(native_id), position, _, true)) => Ok(WorkCaller::SubAgent {
                native_id,
                position,
                tool_id,
            }),
            Some((_, _, _, _, false)) => Err(invalid("the calling command has already ended")),
            None => Ok(WorkCaller::Unknown),
        };
    }
    // Harnesses without a per-call key place the write in the currently open
    // shell Steps. In an overlap, only a unique matching Step can stand in.
    struct OpenWindow {
        tool_id: String,
        owner: Option<String>,
        position: i64,
        turn_id: Option<String>,
        writes: Vec<ChatPlannedWrite>,
    }
    let mut statement = connection.prepare_cached(
        "SELECT t.id, t.sub_agent_id, t.position, t.turn_id, w.writes
         FROM chat_step_windows w JOIN chat_tools t ON t.id = w.tool_id
         WHERE w.chat_id = ?1 AND t.state = 'running' AND w.activities_end IS NULL",
    )?;
    let open = statement
        .query_map([chat], |row| {
            let writes: String = row.get(4)?;
            Ok(OpenWindow {
                tool_id: row.get(0)?,
                owner: row.get(1)?,
                position: row.get(2)?,
                turn_id: row.get(3)?,
                writes: serde_json::from_str(&writes).unwrap_or_default(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let chosen = match open.as_slice() {
        [only] => Some(only),
        [] => {
            let child_active: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = ?1 AND state = 'running')",
                [chat], |row| row.get(0),
            )?;
            return Ok(if child_active {
                WorkCaller::Unknown
            } else {
                WorkCaller::Main {
                    turn_id: None,
                    tool_id: None,
                }
            });
        }
        several => {
            let mut named = several.iter().filter(|window| {
                window.writes.iter().any(|plan| {
                    matches!(
                        plan.kind,
                        ChatPlannedWriteKind::Work | ChatPlannedWriteKind::Other
                    ) && plan.names(reference)
                })
            });
            let found = named.next();
            if named.next().is_none() { found } else { None }
        }
    };
    let Some(window) = chosen else {
        return Ok(WorkCaller::Unknown);
    };
    Ok(if let Some(native_id) = &window.owner {
        WorkCaller::SubAgent {
            native_id: native_id.clone(),
            position: window.position,
            tool_id: window.tool_id.clone(),
        }
    } else {
        WorkCaller::Main {
            turn_id: window.turn_id.clone(),
            tool_id: Some(window.tool_id.clone()),
        }
    })
}

/// The credit of every tagged status move and Activity on a ticket.
pub(super) fn ticket_credits(
    connection: &Connection,
    ticket_id: &str,
    reference: &str,
) -> Result<TicketWriteCredits, Error> {
    ticket_credits_scoped(connection, ticket_id, reference, None)
}

/// The credit of the tagged writes on a ticket, only those of the Activities and status
/// moves in `scope` (Activity IDs, history numbers) when given. A write is placed by its
/// Chat's windows alone, so the others change nothing about the ones kept.
pub(super) fn ticket_credits_scoped(
    connection: &Connection,
    ticket_id: &str,
    reference: &str,
    scope: Option<(&[String], &[i64])>,
) -> Result<TicketWriteCredits, Error> {
    read_ticket_credits(
        connection,
        ticket_id,
        reference,
        scope,
        true,
        false,
        &mut Placings::new(),
    )
}

fn read_ticket_credits(
    connection: &Connection,
    ticket_id: &str,
    reference: &str,
    scope: Option<(&[String], &[i64])>,
    include_work: bool,
    at_work: bool,
    placings: &mut Placings,
) -> Result<TicketWriteCredits, Error> {
    let (activities, statuses) = match scope {
        Some((activities, statuses)) => (
            Some(serde_json::to_string(activities)?),
            Some(serde_json::to_string(statuses)?),
        ),
        None => (None, None),
    };
    // Placing a write loads every Step of its Chat, so `at_work` leaves out the Chats at rest
    // before that.
    let mut statement = connection.prepare(
        "WITH at_work AS (
             SELECT id FROM chats
             WHERE EXISTS (SELECT 1 FROM chat_turns WHERE chat_id = chats.id AND state = 'active')
                OR EXISTS (SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = chats.id AND state = 'running'))
         SELECT 0, h.number, NULL, w.chat_id, w.call_id
         FROM ticket_history h JOIN chat_record_writes w ON w.history_number = h.number
         WHERE h.ticket_id = ?1 AND h.kind = 'status'
           AND (NOT ?5 OR w.chat_id IN (SELECT id FROM at_work))
           AND (?3 IS NULL OR h.number IN (SELECT value FROM json_each(?3)))
         UNION ALL
         SELECT 1, a.number, a.id, w.chat_id, w.call_id
         FROM activities a JOIN chat_record_writes w ON w.activity_id = a.id
         WHERE a.ticket_id = ?1 AND (?4 OR w.explicit_work = 0)
           AND (NOT ?5 OR w.chat_id IN (SELECT id FROM at_work))
           AND (?2 IS NULL OR a.id IN (SELECT value FROM json_each(?2)))
         ORDER BY 1, 2",
    )?;
    let writes = statement
        .query_map(
            params![ticket_id, activities, statuses, include_work, at_work],
            |row| {
                Ok(Write {
                    feed: if row.get::<_, i64>(0)? == 0 {
                        Feed::Status
                    } else {
                        Feed::Activity
                    },
                    number: row.get(1)?,
                    activity_id: row.get(2)?,
                    chat_id: row.get(3)?,
                    call_id: row.get(4)?,
                })
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let mut credits = TicketWriteCredits::default();
    for write in writes {
        if !placings.contains_key(&write.chat_id) {
            placings.insert(
                write.chat_id.clone(),
                Placing::load(connection, &write.chat_id)?,
            );
        }
        let sub_agent = placings[&write.chat_id].credit(&write, reference);
        let credit = ChatWriteCredit {
            chat_id: write.chat_id.clone(),
            sub_agent,
        };
        match (write.feed, write.activity_id) {
            (Feed::Status, _) => {
                credits.statuses.insert(write.number, credit);
            }
            (Feed::Activity, Some(id)) => {
                credits.activities.insert(id, credit);
            }
            (Feed::Activity, None) => {}
        }
    }
    Ok(credits)
}

/// The agents with a credited write on a ticket, and whether each is running now.
/// Reads of several tickets share `placings`: a Chat's Steps are loaded once.
pub(super) fn writing_agents(
    connection: &Connection,
    ticket_id: &str,
    reference: &str,
    at_work: bool,
    placings: &mut Placings,
) -> Result<Vec<TicketWritingAgent>, Error> {
    let credits = read_ticket_credits(
        connection, ticket_id, reference, None, false, at_work, placings,
    )?;
    let mut every: Vec<&ChatWriteCredit> = credits
        .statuses
        .values()
        .chain(credits.activities.values())
        .collect();
    every.sort_by(|a, b| (&a.chat_id, &a.sub_agent).cmp(&(&b.chat_id, &b.sub_agent)));
    every.dedup();
    let agents = every;
    agents
        .into_iter()
        .map(|credit| {
            let running = match &credit.sub_agent {
                Some(native_id) => connection
                    .query_row(
                        "SELECT r.state = 'running' FROM chat_sub_agent_runs r
                         JOIN chat_sub_agents s ON s.id = r.sub_agent_id
                         WHERE s.chat_id = ?1 AND s.native_id = ?2 AND r.terminal_only = 0
                         ORDER BY r.run DESC LIMIT 1",
                        params![credit.chat_id, native_id],
                        |row| row.get(0),
                    )
                    .optional()?
                    .unwrap_or(false),
                None => connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat_turns WHERE chat_id = ?1 AND state = 'active')",
                    [&credit.chat_id],
                    |row| row.get(0),
                )?,
            };
            Ok(TicketWritingAgent {
                chat_id: credit.chat_id.clone(),
                sub_agent: credit.sub_agent.clone(),
                running,
            })
        })
        .collect()
}

/// What a sub-agent's run changed in tickets: the writes credited to it whose Step lies in
/// the run (from `from` to before `until`, positions in the Chat's history), as the Chat's
/// own turn lists its changes. Oldest first.
pub(super) fn sub_agent_changes(
    connection: &Connection,
    chat_id: &str,
    native_id: &str,
    from: i64,
    until: Option<i64>,
) -> Result<Vec<ChatAgentChange>, Error> {
    let mut statement = connection.prepare(
        "SELECT 0, h.number, NULL, w.call_id, t.reference, t.title, h.from_value, h.to_value, h.timestamp
         FROM ticket_history h JOIN tickets t ON t.id = h.ticket_id
         JOIN chat_record_writes w ON w.history_number = h.number
         WHERE w.chat_id = ?1 AND h.kind = 'status'
         UNION ALL
         SELECT 1, a.number, a.id, w.call_id, t.reference, t.title, '', a.brief, a.reported_at
         FROM activities a JOIN tickets t ON t.id = a.ticket_id
         JOIN chat_record_writes w ON w.activity_id = a.id
         WHERE w.chat_id = ?1
         ORDER BY 9, 1, 2",
    )?;
    let rows = statement
        .query_map([chat_id], |row| {
            let status = row.get::<_, i64>(0)? == 0;
            Ok((
                Write {
                    feed: if status { Feed::Status } else { Feed::Activity },
                    number: row.get(1)?,
                    activity_id: row.get(2)?,
                    chat_id: chat_id.to_owned(),
                    call_id: row.get(3)?,
                },
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let placing = Placing::load(connection, chat_id)?;
    let mut changes = Vec::new();
    for (write, reference, title, from_value, to_value) in rows {
        let Some((owner, position)) = placing.place(&write, &reference) else {
            continue;
        };
        if owner != native_id || position < from || until.is_some_and(|until| position >= until) {
            continue;
        }
        changes.push(match write.feed {
            Feed::Status => ChatAgentChange::Status {
                reference,
                title,
                from: from_value,
                to: to_value,
            },
            Feed::Activity => ChatAgentChange::Update {
                reference,
                excerpt: to_value.chars().take(CHAT_AGENT_EXCERPT_LIMIT).collect(),
            },
        });
        if changes.len() >= CHAT_AGENT_CHANGES_LIMIT {
            break;
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use rusqlite::trace::{TraceEvent, TraceEventCodes};

    use crate::{
        ChatObservation, ChatOwner, ChatSubAgentState, ChatToolState, ChatTurnState, NewChat,
        Status, TicketPatch, TicketWritingAgent, Workspace,
    };

    struct TestWorkspace {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
        host: Workspace,
    }

    impl TestWorkspace {
        #[allow(clippy::unwrap_used)]
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("workspace.sqlite3");
            let host = Workspace::open(&path).unwrap();
            Self {
                _dir: dir,
                path,
                host,
            }
        }

        #[allow(clippy::unwrap_used)]
        fn create_chat(&mut self, title: &str) -> String {
            self.host
                .create_chat(
                    None,
                    NewChat {
                        title: Some(title.into()),
                        harness: "claude-code".into(),
                        execution_folder: "/work/app".into(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                )
                .unwrap()
                .id
        }

        #[allow(clippy::unwrap_used)]
        fn record_tool_and_write(
            &mut self,
            chat_id: &str,
            tool_id: &str,
            owner: ChatOwner,
            keyed_call: Option<&str>,
            reference: &str,
            status: Option<Status>,
        ) {
            self.host
                .record_chat_observations(
                    chat_id,
                    vec![
                        ChatObservation::Tool {
                            tool_id: tool_id.into(),
                            turn_id: None,
                            owner: owner.clone(),
                            name: "Bash".into(),
                            input: String::new(),
                            state: ChatToolState::Running,
                            output: None,
                        },
                        ChatObservation::ShellStep {
                            tool_id: tool_id.into(),
                            writes: Vec::new(),
                        },
                    ],
                )
                .unwrap();
            let mut cli = Workspace::open(&self.path).unwrap();
            cli.act_for_chat_call(chat_id, keyed_call).unwrap();
            if let Some(next_status) = status {
                cli.change_ticket(
                    reference,
                    TicketPatch {
                        status: Some(next_status),
                        ..Default::default()
                    },
                )
                .unwrap();
            } else {
                cli.add_activity(reference, &format!("Write from {tool_id}"), None)
                    .unwrap();
            }
            drop(cli);
            self.host
                .record_chat_observations(
                    chat_id,
                    vec![ChatObservation::Tool {
                        tool_id: tool_id.into(),
                        turn_id: None,
                        owner,
                        name: "Bash".into(),
                        input: String::new(),
                        state: ChatToolState::Completed,
                        output: None,
                    }],
                )
                .unwrap();
        }
    }

    #[test]
    fn writing_agents_at_work_matches_per_ticket_reads_and_loads_each_active_chat_once() {
        let mut fixture = TestWorkspace::new();

        let tickets: Vec<(String, String)> = (1..=4)
            .map(|i| {
                let ticket = fixture.host.create_ticket(&format!("Ticket {i}")).unwrap();
                (ticket.id, ticket.reference)
            })
            .collect();

        // 1. Active main-turn Chat: main agent writes on t1..t3, finished sub-agent writes on t1.
        let active_main = fixture.create_chat("Active main");
        fixture
            .host
            .record_chat_observations(
                &active_main,
                vec![
                    ChatObservation::TurnStarted {
                        turn_id: "turn-active".into(),
                        native_turn_id: None,
                        origin: None,
                    },
                    ChatObservation::SubAgentStarted {
                        native_id: "sa-done".into(),
                        parent: None,
                        tool_id: None,
                        turn_id: Some("turn-active".into()),
                        native_run_id: None,
                        background: true,
                        payload: r#"{"description":"Done helper"}"#.into(),
                    },
                ],
            )
            .unwrap();
        fixture.record_tool_and_write(
            &active_main,
            "am-sub-1",
            ChatOwner::SubAgent {
                native_id: "sa-done".into(),
            },
            None,
            &tickets[0].1,
            None,
        );
        fixture
            .host
            .record_chat_observations(
                &active_main,
                vec![ChatObservation::SubAgentEnded {
                    native_id: "sa-done".into(),
                    native_run_id: None,
                    state: ChatSubAgentState::Completed,
                    stopped_by: None,
                    stop_reason: None,
                    detail: None,
                }],
            )
            .unwrap();
        for (idx, (_, reference)) in tickets.iter().take(3).enumerate() {
            let tool = format!("am-main-{idx}");
            fixture.record_tool_and_write(
                &active_main,
                &tool,
                ChatOwner::Main,
                (idx == 1).then_some(tool.as_str()),
                reference,
                (idx == 2).then_some(Status::InProgress),
            );
        }

        // 2. Active sub-agent Chat (no active main turn, running sub-agent writes on all 4 tickets).
        let active_sub = fixture.create_chat("Active sub");
        fixture
            .host
            .record_chat_observations(
                &active_sub,
                vec![ChatObservation::SubAgentStarted {
                    native_id: "sa-run".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: None,
                    background: true,
                    payload: r#"{"description":"Running worker"}"#.into(),
                }],
            )
            .unwrap();
        for (idx, (_, reference)) in tickets.iter().enumerate() {
            let tool = format!("as-sub-{idx}");
            fixture.record_tool_and_write(
                &active_sub,
                &tool,
                ChatOwner::SubAgent {
                    native_id: "sa-run".into(),
                },
                (idx == 2).then_some(tool.as_str()),
                reference,
                None,
            );
        }

        // 3. Idle Chat (ended turn + ended sub-agent) that wrote on all 4 tickets.
        let idle_chat = fixture.create_chat("Idle chat");
        fixture
            .host
            .record_chat_observations(
                &idle_chat,
                vec![
                    ChatObservation::TurnStarted {
                        turn_id: "turn-idle".into(),
                        native_turn_id: None,
                        origin: None,
                    },
                    ChatObservation::SubAgentStarted {
                        native_id: "sa-idle".into(),
                        parent: None,
                        tool_id: None,
                        turn_id: Some("turn-idle".into()),
                        native_run_id: None,
                        background: true,
                        payload: r#"{"description":"Finished helper"}"#.into(),
                    },
                ],
            )
            .unwrap();
        for (idx, (_, reference)) in tickets.iter().enumerate() {
            let tool = format!("idle-tool-{idx}");
            fixture.record_tool_and_write(
                &idle_chat,
                &tool,
                if idx % 2 == 0 {
                    ChatOwner::Main
                } else {
                    ChatOwner::SubAgent {
                        native_id: "sa-idle".into(),
                    }
                },
                None,
                reference,
                None,
            );
        }
        fixture
            .host
            .record_chat_observations(
                &idle_chat,
                vec![
                    ChatObservation::SubAgentEnded {
                        native_id: "sa-idle".into(),
                        native_run_id: None,
                        state: ChatSubAgentState::Completed,
                        stopped_by: None,
                        stop_reason: None,
                        detail: None,
                    },
                    ChatObservation::TurnEnded {
                        turn_id: "turn-idle".into(),
                        state: ChatTurnState::Completed,
                        detail: None,
                        problem: None,
                        problem_resets_at: None,
                        ending: None,
                    },
                ],
            )
            .unwrap();

        let ticket_map: BTreeMap<String, String> = tickets.iter().cloned().collect();

        // Capture per-ticket baseline before tracing the batched call.
        let baseline: BTreeMap<String, Vec<TicketWritingAgent>> = ticket_map
            .iter()
            .map(|(id, reference)| {
                (
                    id.clone(),
                    fixture.host.ticket_writing_agents(reference).unwrap(),
                )
            })
            .collect();

        thread_local! {
            static STEP_LOADS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        }
        fn record_step_load(event: TraceEvent<'_>) {
            if let TraceEvent::Stmt(stmt, _) = event
                && stmt.sql().contains("FROM chat_tools WHERE chat_id")
                && let Some(expanded) = stmt.expanded_sql()
            {
                STEP_LOADS.with(|loads| loads.borrow_mut().push(expanded));
            }
        }

        STEP_LOADS.with(|loads| loads.borrow_mut().clear());
        fixture
            .host
            .connection
            .trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(record_step_load));
        let batched = fixture.host.writing_agents_at_work(&ticket_map);
        fixture
            .host
            .connection
            .trace_v2(TraceEventCodes::empty(), None);
        let batched = batched.unwrap();

        let loads = STEP_LOADS.with(|loads| loads.borrow().clone());
        let loads_for = |chat_id: &str| loads.iter().filter(|sql| sql.contains(chat_id)).count();
        assert_eq!(
            loads_for(&active_main),
            1,
            "active_main steps must be loaded once across all tickets, got {loads:?}"
        );
        assert_eq!(
            loads_for(&active_sub),
            1,
            "active_sub steps must be loaded once across all tickets, got {loads:?}"
        );
        assert_eq!(
            loads_for(&idle_chat),
            0,
            "idle_chat steps must not be loaded at all, got {loads:?}"
        );

        // Equivalence: every active-chat writer (and every running writer) matches
        // `ticket_writing_agents`, and idle chats are excluded.
        assert_eq!(batched.len(), tickets.len());
        for (id, _) in &tickets {
            let expected_active_chats: Vec<TicketWritingAgent> = baseline[id]
                .iter()
                .filter(|agent| agent.chat_id != idle_chat)
                .cloned()
                .collect();
            assert_eq!(
                batched[id], expected_active_chats,
                "batched writers for {id} must match active-chat baseline"
            );
            let expected_running: Vec<&TicketWritingAgent> =
                baseline[id].iter().filter(|agent| agent.running).collect();
            let actual_running: Vec<&TicketWritingAgent> =
                batched[id].iter().filter(|agent| agent.running).collect();
            assert_eq!(
                actual_running, expected_running,
                "running writers for {id} must match ticket_writing_agents"
            );
        }
    }
}
