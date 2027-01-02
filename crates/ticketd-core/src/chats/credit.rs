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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Row, params, types::Null};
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
        .prepare_cached("SELECT state = 'running' FROM chat_tools WHERE id = ?1 AND chat_id = ?2")?
        .query_row(params![tool_id, chat_id], |row| row.get(0))
        .optional()?;
    let Some(running) = running else {
        return Err(invalid(format!(
            "'{tool_id}' is not a Step of this Chat to open a window for"
        )));
    };
    connection
        .prepare_cached(&format!(
            "INSERT OR IGNORE INTO chat_step_windows (tool_id, chat_id, history_start, activities_start, link_obs_start, history_end, activities_end, link_obs_end, writes)
             SELECT ?1, ?2, h, a, l, CASE WHEN ?3 THEN NULL ELSE h END, CASE WHEN ?3 THEN NULL ELSE a END, CASE WHEN ?3 THEN NULL ELSE l END, ?4
             FROM (SELECT json_extract({FEED_HEADS}, '$.history') AS h, json_extract({FEED_HEADS}, '$.activities') AS a, json_extract({FEED_HEADS}, '$.link_obs') AS l)"
        ))?
        .execute(params![tool_id, chat_id, running, serde_json::to_string(writes)?])?;
    Ok(())
}

/// The Step is over: its window closes at the feeds' present heads.
pub(super) fn close_window(connection: &Connection, tool_id: &str) -> Result<(), Error> {
    let changed = connection
        .prepare_cached(&format!(
            "UPDATE chat_step_windows SET
                 history_end = json_extract({FEED_HEADS}, '$.history'),
                 activities_end = json_extract({FEED_HEADS}, '$.activities'),
                 link_obs_end = json_extract({FEED_HEADS}, '$.link_obs')
             WHERE tool_id = ?1 AND history_end IS NULL"
        ))?
        .execute([tool_id])?;
    if changed > 0 {
        super::auto_link::materialize_window(connection, tool_id)?;
    }
    Ok(())
}

/// The harness is gone: no Step of the Chat is running any more.
pub(super) fn close_windows(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    connection
        .prepare_cached(&format!(
            "UPDATE chat_step_windows SET
                 history_end = json_extract({FEED_HEADS}, '$.history'),
                 activities_end = json_extract({FEED_HEADS}, '$.activities'),
                 link_obs_end = json_extract({FEED_HEADS}, '$.link_obs')
             WHERE chat_id = ?1 AND history_end IS NULL"
        ))?
        .execute([chat_id])?;
    super::auto_link::materialize_chat(connection, chat_id, true)?;
    Ok(())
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
    fn bounds(&self, feed: Feed) -> (i64, Option<i64>) {
        match feed {
            Feed::Status => self.history,
            Feed::Activity => self.activities,
        }
    }

    fn holds(&self, feed: Feed, number: i64) -> bool {
        let (start, end) = self.bounds(feed);
        number > start && end.map_or(self.open, |end| number <= end)
    }

    fn holds_any(&self, feed: Feed, sorted_numbers: &[i64]) -> bool {
        // If the first requested write after the start is too late, all later ones are too.
        let start = self.bounds(feed).0;
        let next = sorted_numbers.partition_point(|&number| number <= start);
        sorted_numbers
            .get(next)
            .is_some_and(|&number| self.holds(feed, number))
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

/// The evidence needed for the requested writes, shared across tickets in one read.
type Placings = HashMap<String, Placing>;

struct Placing {
    windows: Vec<Window>,
    /// Requested call keys whose oldest matching Step belongs to a sub-agent.
    steps: HashMap<String, (String, i64)>,
}

impl Placing {
    fn load<'a>(
        connection: &Connection,
        writes: impl IntoIterator<Item = &'a Write>,
    ) -> Result<Placings, Error> {
        #[derive(Default)]
        struct Needed<'a> {
            keys: HashSet<&'a str>,
            statuses: Vec<i64>,
            activities: Vec<i64>,
        }

        let mut chats = HashMap::<&str, Needed>::new();
        for write in writes {
            let needed = chats.entry(&write.chat_id).or_default();
            if let Some(key) = write.call_id.as_deref() {
                needed.keys.insert(key);
            } else {
                match write.feed {
                    Feed::Status => needed.statuses.push(write.number),
                    Feed::Activity => needed.activities.push(write.number),
                }
            }
        }

        let mut placings = Placings::new();
        for (chat_id, needed) in chats {
            let windows = Self::windows(connection, chat_id, needed.statuses, needed.activities)?;
            let steps = Self::steps(connection, chat_id, needed.keys)?;
            placings.insert(chat_id.to_owned(), Self { windows, steps });
        }
        Ok(placings)
    }

    fn windows(
        connection: &Connection,
        chat_id: &str,
        mut statuses: Vec<i64>,
        mut activities: Vec<i64>,
    ) -> rusqlite::Result<Vec<Window>> {
        let mut windows = Vec::new();
        if statuses.is_empty() && activities.is_empty() {
            return Ok(windows);
        }
        statuses.sort_unstable();
        activities.sort_unstable();
        // SQLite drives this join from the covering Step index. Check for a window
        // first so a Chat with none doesn't walk every Step just to find that out.
        let mut statement = connection.prepare_cached(include_str!("credit_windows.sql"))?;
        let mut rows = statement.query([chat_id])?;
        while let Some(row) = rows.next()? {
            let mut window = Window {
                owner: row.get(0)?,
                position: row.get(7)?,
                history: (row.get(1)?, row.get(2)?),
                activities: (row.get(3)?, row.get(4)?),
                open: row.get(5)?,
                writes: Vec::new(),
            };
            let writes: String = row.get(6)?;
            if window.holds_any(Feed::Status, &statuses)
                || window.holds_any(Feed::Activity, &activities)
            {
                // A window the reader cannot read names nothing.
                window.writes = serde_json::from_str(&writes).unwrap_or_default();
                windows.push(window);
            }
        }
        Ok(windows)
    }

    fn steps(
        connection: &Connection,
        chat_id: &str,
        mut pending: HashSet<&str>,
    ) -> rusqlite::Result<HashMap<String, (String, i64)>> {
        let mut steps = HashMap::new();
        // Hashing every suffix of a deeply nested ID would repeatedly hash the same bytes.
        let lengths: BTreeSet<_> = pending.iter().map(|key| key.len()).collect();
        let Some(&longest) = lengths.last() else {
            return Ok(steps);
        };
        let mut statement = connection.prepare_cached(
            "SELECT id, sub_agent_id, position FROM chat_tools WHERE chat_id = ?1 ORDER BY position",
        )?;
        let mut rows = statement.query([chat_id])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let owner: Option<String> = row.get(1)?;
            let position = row.get(2)?;
            // A Step can match its whole ID and any colon-delimited suffix. Consume
            // each key on its first match, even when the main agent owns that Step.
            let suffixes = id
                .rmatch_indices(':')
                .map(|(colon, _)| &id[colon + 1..])
                .take_while(|key| key.len() <= longest);
            for key in std::iter::once(id.as_str()).chain(suffixes) {
                if !lengths.contains(&key.len()) || !pending.remove(key) {
                    continue;
                }
                if let Some(owner) = &owner {
                    steps.insert(key.to_owned(), (owner.clone(), position));
                }
                if pending.is_empty() {
                    return Ok(steps);
                }
            }
        }
        Ok(steps)
    }

    fn by_window(&self, write: &Write, reference: &str) -> Option<(String, i64)> {
        let mut inside = self
            .windows
            .iter()
            .filter(|window| window.holds(write.feed, write.number));
        let first = inside.next()?;
        let only = if let Some(second) = inside.next() {
            let mut named = [first, second]
                .into_iter()
                .chain(inside)
                .filter(|window| window.could_write(write.feed, reference));
            let only = named.next()?;
            if named.next().is_some() {
                return None;
            }
            only
        } else {
            first
        };
        only.owner.clone().map(|owner| (owner, only.position))
    }

    /// The sub-agent a write is credited to and the position of the Step that made it.
    fn place(&self, write: &Write, reference: &str) -> Option<(String, i64)> {
        match &write.call_id {
            // The harness named the call: its Step, or nobody. A window never stands in.
            Some(key) => self.steps.get(key).cloned(),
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
/// moves in `scope` (Activity IDs, history numbers) when given.
pub(super) fn ticket_credits_scoped(
    connection: &Connection,
    ticket_id: &str,
    reference: &str,
    scope: Option<(&[String], &[i64])>,
) -> Result<TicketWriteCredits, Error> {
    let writes = ticket_writes(connection, ticket_id, scope, true)?;
    let placings = Placing::load(connection, &writes)?;
    Ok(place_writes(writes, reference, &placings))
}

// Drive both feeds from the requested IDs. Credits are keyed by feed entry and writers
// sorted after attribution, so SQLite needn't sort all requested writes together.
const TICKET_WRITES: &str = "WITH at_work AS MATERIALIZED (
         SELECT id FROM chats
         WHERE EXISTS (SELECT 1 FROM chat_turns WHERE chat_id = chats.id AND state = 'active')
            OR EXISTS (SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = chats.id AND state = 'running'))
     SELECT 0, h.number, NULL, w.chat_id, w.call_id, requested.key
     FROM json_each(?1) requested
     CROSS JOIN ticket_history h ON h.ticket_id = requested.value
     JOIN chat_record_writes w ON w.history_number = h.number
     WHERE h.kind = 'status'
       AND (NOT ?5 OR w.chat_id IN (SELECT id FROM at_work))
       AND (?3 IS NULL OR h.number IN (SELECT value FROM json_each(?3)))
     UNION ALL
     SELECT 1, a.number, a.id, w.chat_id, w.call_id, requested.key
     FROM json_each(?1) requested
     CROSS JOIN activities a ON a.ticket_id = requested.value
     JOIN chat_record_writes w ON w.activity_id = a.id
     WHERE (?4 OR w.explicit_work = 0)
       AND (NOT ?5 OR w.chat_id IN (SELECT id FROM at_work))
       AND (?2 IS NULL OR a.id IN (SELECT value FROM json_each(?2)))";

fn write_from_row(row: &Row<'_>) -> rusqlite::Result<Write> {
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
}

fn ticket_writes(
    connection: &Connection,
    ticket_id: &str,
    scope: Option<(&[String], &[i64])>,
    include_work: bool,
) -> Result<Vec<Write>, Error> {
    let (activities, statuses) = match scope {
        Some((activities, statuses)) => (
            Some(serde_json::to_string(activities)?),
            Some(serde_json::to_string(statuses)?),
        ),
        None => (None, None),
    };
    let ids = serde_json::to_string(&[ticket_id])?;
    let mut statement = connection.prepare_cached(TICKET_WRITES)?;
    let writes = statement
        .query_map(
            params![ids, activities, statuses, include_work, false],
            write_from_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(writes)
}

fn place_writes(writes: Vec<Write>, reference: &str, placings: &Placings) -> TicketWriteCredits {
    let mut credits = TicketWriteCredits::default();
    for write in writes {
        let sub_agent = placings[&write.chat_id].credit(&write, reference);
        let credit = ChatWriteCredit {
            chat_id: write.chat_id,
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
    credits
}

/// The agents with a credited write on a ticket, and whether each is running now.
pub(super) fn writing_agents(
    connection: &Connection,
    ticket_id: &str,
    reference: &str,
) -> Result<Vec<TicketWritingAgent>, Error> {
    let writes = ticket_writes(connection, ticket_id, None, false)?;
    let placings = Placing::load(connection, &writes)?;
    agents_for_credits(connection, place_writes(writes, reference, &placings))
}

// Bound the temporary JSON arrays SQLite holds for large refreshes.
const TICKETS_PER_WRITE_QUERY: usize = 256;

/// Collect all requested keys first, so a Chat's Steps are scanned at most once.
pub(super) fn writing_agents_at_work(
    connection: &Connection,
    tickets: &BTreeMap<String, String>,
) -> Result<HashMap<String, Vec<TicketWritingAgent>>, Error> {
    if tickets.is_empty() {
        return Ok(HashMap::new());
    }
    let any_active: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_turns WHERE state = 'active')
                 OR EXISTS(SELECT 1 FROM chat_sub_agent_runs WHERE state = 'running' AND terminal_only = 0)",
        )?
        .query_row([], |row| row.get(0))?;
    if !any_active {
        return Ok(tickets.keys().map(|id| (id.clone(), Vec::new())).collect());
    }
    // Keep a group even for tickets with no writes. Within a batch, json_each keys
    // index these groups in the same order as the map's ticket IDs.
    let mut requested: Vec<_> = (0..tickets.len()).map(|_| Vec::new()).collect();
    let mut statement = connection.prepare_cached(TICKET_WRITES)?;
    let mut keys = tickets.keys();
    for batch in requested.chunks_mut(TICKETS_PER_WRITE_QUERY) {
        let ids = serde_json::to_string(&keys.by_ref().take(batch.len()).collect::<Vec<_>>())?;
        let mut rows = statement.query(params![ids, Null, Null, false, true])?;
        while let Some(row) = rows.next()? {
            let index = row.get::<_, usize>(5)?;
            batch[index].push(write_from_row(row)?);
        }
    }
    drop(statement);
    let placings = Placing::load(connection, requested.iter().flatten())?;
    let mut running_cache: HashMap<(String, Option<String>), bool> = HashMap::new();
    tickets
        .iter()
        .zip(requested)
        .map(|((id, reference), writes)| {
            let credits = place_writes(writes, reference, &placings);
            Ok((
                id.clone(),
                agents_for_credits_cached(connection, credits, &mut running_cache)?,
            ))
        })
        .collect()
}

fn agents_for_credits(
    connection: &Connection,
    credits: TicketWriteCredits,
) -> Result<Vec<TicketWritingAgent>, Error> {
    let mut running_cache = HashMap::new();
    agents_for_credits_cached(connection, credits, &mut running_cache)
}

fn agents_for_credits_cached(
    connection: &Connection,
    credits: TicketWriteCredits,
    running_cache: &mut HashMap<(String, Option<String>), bool>,
) -> Result<Vec<TicketWritingAgent>, Error> {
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
            let key = (credit.chat_id.clone(), credit.sub_agent.clone());
            let running = match running_cache.get(&key) {
                Some(cached) => *cached,
                None => {
                    let value = match &credit.sub_agent {
                        Some(native_id) => connection
                            .prepare_cached(
                                "SELECT r.state = 'running' FROM chat_sub_agent_runs r
                                 JOIN chat_sub_agents s ON s.id = r.sub_agent_id
                                 WHERE s.chat_id = ?1 AND s.native_id = ?2 AND r.terminal_only = 0
                                 ORDER BY r.run DESC LIMIT 1",
                            )?
                            .query_row(params![credit.chat_id, native_id], |row| row.get(0))
                            .optional()?
                            .unwrap_or(false),
                        None => connection
                            .prepare_cached(
                                "SELECT EXISTS(
                                     SELECT 1 FROM chat_turns WHERE chat_id = ?1 AND state = 'active'
                                 )",
                            )?
                            .query_row([&credit.chat_id], |row| row.get(0))?,
                    };
                    running_cache.insert(key, value);
                    value
                }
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
    struct RunWindow {
        history: (i64, Option<i64>),
        activities: (i64, Option<i64>),
        open: bool,
    }

    impl RunWindow {
        fn holds(&self, feed: Feed, number: i64) -> bool {
            let (start, end) = match feed {
                Feed::Status => self.history,
                Feed::Activity => self.activities,
            };
            number > start && end.map_or(self.open, |end| number <= end)
        }
    }

    let mut step_ids = Vec::new();
    let mut run_windows = Vec::new();
    {
        let mut statement = connection.prepare_cached(
            "SELECT t.id, w.history_start, w.history_end, w.activities_start, w.activities_end,
                    t.state = 'running'
             FROM chat_tools t
             LEFT JOIN chat_step_windows w ON w.tool_id = t.id
             WHERE t.chat_id = ?1 AND t.sub_agent_id = ?2
               AND t.position >= ?3 AND (?4 IS NULL OR t.position < ?4)",
        )?;
        let mut rows = statement.query(params![chat_id, native_id, from, until])?;
        while let Some(row) = rows.next()? {
            step_ids.push(row.get::<_, String>(0)?);
            if let (Some(history_start), Some(activities_start)) =
                (row.get::<_, Option<i64>>(1)?, row.get::<_, Option<i64>>(3)?)
            {
                run_windows.push(RunWindow {
                    history: (history_start, row.get(2)?),
                    activities: (activities_start, row.get(4)?),
                    open: row.get(5)?,
                });
            }
        }
    }
    if step_ids.is_empty() {
        return Ok(Vec::new());
    }
    if run_windows.is_empty() {
        let has_keyed_writes: bool = connection
            .prepare_cached(
                "SELECT EXISTS(
                     SELECT 1 FROM chat_record_writes
                     WHERE history_number >= -9223372036854775807
                       AND history_number < ''
                       AND typeof(history_number) = 'integer'
                       AND chat_id = ?1
                       AND call_id IS NOT NULL
                 ) OR EXISTS(
                     SELECT 1 FROM chat_record_writes
                     WHERE activity_id >= ''
                       AND activity_id < X''
                       AND typeof(activity_id) = 'text'
                       AND chat_id = ?1
                       AND call_id IS NOT NULL
                 )",
            )?
            .query_row([chat_id], |row| row.get(0))?;
        if !has_keyed_writes {
            return Ok(Vec::new());
        }
    }
    let mut candidate_call_ids = HashSet::with_capacity(step_ids.len());
    for id in &step_ids {
        candidate_call_ids.insert(id.as_str());
        for (colon, _) in id.rmatch_indices(':') {
            candidate_call_ids.insert(&id[colon + 1..]);
        }
    }
    let mut statement = connection.prepare_cached(
        "SELECT * FROM (
             SELECT
                 0 AS feed,
                 h.number AS number,
                 NULL AS activity_id,
                 w.call_id,
                 t.reference,
                 t.title,
                 h.from_value,
                 h.to_value,
                 h.timestamp AS at,
                 (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.from_status_id) AS from_ref,
                 (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.to_status_id) AS to_ref
             FROM chat_record_writes w
             JOIN ticket_history h
               ON h.number = w.history_number
              AND h.kind = 'status'
              AND (h.from_value <> h.to_value OR h.from_status_id IS NOT h.to_status_id)
             JOIN tickets t ON t.id = h.ticket_id
             WHERE w.history_number >= -9223372036854775807
               AND w.history_number < ''
               AND typeof(w.history_number) = 'integer'
               AND w.chat_id = ?1
             UNION ALL
             SELECT
                 1 AS feed,
                 a.number AS number,
                 a.id AS activity_id,
                 w.call_id,
                 t.reference,
                 t.title,
                 '',
                 a.brief,
                 a.reported_at AS at,
                 NULL AS from_ref,
                 NULL AS to_ref
             FROM chat_record_writes w
             JOIN activities a ON a.id = w.activity_id
             JOIN tickets t ON t.id = a.ticket_id
             WHERE w.activity_id >= ''
               AND w.activity_id < X''
               AND typeof(w.activity_id) = 'text'
               AND w.chat_id = ?1
         )
         ORDER BY at, feed, number",
    )?;
    let mut candidate_rows = Vec::new();
    let mut rows = statement.query([chat_id])?;
    while let Some(row) = rows.next()? {
        let feed = if row.get::<_, i64>(0)? == 0 {
            Feed::Status
        } else {
            Feed::Activity
        };
        let number: i64 = row.get(1)?;
        let call_id: Option<String> = row.get(3)?;
        let is_candidate = match call_id.as_deref() {
            Some(key) => candidate_call_ids.contains(key),
            None => run_windows.iter().any(|window| window.holds(feed, number)),
        };
        if !is_candidate {
            continue;
        }
        candidate_rows.push((
            Write {
                feed,
                number,
                activity_id: row.get(2)?,
                chat_id: chat_id.to_owned(),
                call_id,
            },
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, Option<crate::ProjectStatusRef>>(9)?,
            row.get::<_, Option<crate::ProjectStatusRef>>(10)?,
        ));
    }
    drop(rows);
    drop(statement);
    if candidate_rows.is_empty() {
        return Ok(Vec::new());
    }
    let placings = Placing::load(connection, candidate_rows.iter().map(|(write, ..)| write))?;
    let Some(placing) = placings.get(chat_id) else {
        return Ok(Vec::new());
    };
    let mut changes = Vec::new();
    for (write, reference, title, from_value, to_value, from_ref, to_ref) in candidate_rows {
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
                from_project_status: from_ref,
                to_project_status: to_ref,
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
    use std::cell::{Cell, RefCell};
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
    fn keyed_writer_reads_stop_after_the_oldest_match_even_when_later_steps_have_windows() {
        let mut fixture = TestWorkspace::new();
        let ticket = fixture.host.create_ticket("Keyed write").unwrap();
        let chat = fixture.create_chat("Active");
        fixture
            .host
            .record_chat_observations(
                &chat,
                vec![ChatObservation::SubAgentStarted {
                    native_id: "writer".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: None,
                    background: true,
                    payload: r#"{"description":"Check the write"}"#.into(),
                }],
            )
            .unwrap();
        fixture.record_tool_and_write(
            &chat,
            "run:thread:call",
            ChatOwner::SubAgent {
                native_id: "writer".into(),
            },
            Some("thread:call"),
            &ticket.reference,
            None,
        );
        let tickets = BTreeMap::from([(ticket.id.clone(), ticket.reference)]);
        thread_local! {
            static ROWS: Cell<usize> = const { Cell::new(0) };
        }
        let read = |host: &Workspace| {
            host.connection.trace_v2(
                TraceEventCodes::SQLITE_TRACE_ROW,
                Some(|_| ROWS.set(ROWS.get() + 1)),
            );
            let agents = host.writing_agents_at_work(&tickets).unwrap();
            host.connection.trace_v2(TraceEventCodes::empty(), None);
            assert_eq!(
                agents[&ticket.id],
                [TicketWritingAgent {
                    chat_id: chat.clone(),
                    sub_agent: Some("writer".into()),
                    running: true,
                }]
            );
            ROWS.take()
        };
        let before = read(&fixture.host);
        // A later exact ID cannot supersede the earlier suffix match. The window
        // belongs to a write on another ticket, outside this read.
        let other = fixture.host.create_ticket("Unrelated").unwrap();
        fixture.record_tool_and_write(
            &chat,
            "thread:call",
            ChatOwner::Main,
            None,
            &other.reference,
            None,
        );
        assert_eq!(read(&fixture.host), before);
    }

    #[test]
    fn writing_agents_at_work_matches_per_ticket_reads_and_loads_each_active_chat_once() {
        let mut fixture = TestWorkspace::new();

        let tickets: Vec<(String, String)> = (1..=5)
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
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::SubAgentStarted {
                        native_id: "sa-done".into(),
                        parent: None,
                        tool_id: None,
                        turn_id: Some("turn-active".into()),
                        native_run_id: None,
                        background: true,
                        payload: r#"{"description":"Completed sub-agent"}"#.into(),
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

        // 2. A running sub-agent with no active main turn wrote on the first four tickets.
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
                    payload: r#"{"description":"Running sub-agent"}"#.into(),
                }],
            )
            .unwrap();
        for (idx, (_, reference)) in tickets.iter().take(4).enumerate() {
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

        // 3. Only this idle Chat wrote on the fifth ticket.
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
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::SubAgentStarted {
                        native_id: "sa-idle".into(),
                        parent: None,
                        tool_id: None,
                        turn_id: Some("turn-idle".into()),
                        native_run_id: None,
                        background: true,
                        payload: r#"{"description":"Finished sub-agent"}"#.into(),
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

        let mut ticket_map: BTreeMap<String, String> = tickets.iter().cloned().collect();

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

        // Missing IDs sort before the real ones. Split the five tickets across two batches
        // so the same active Chat writes on both sides of the boundary.
        for i in 0..super::TICKETS_PER_WRITE_QUERY - 2 {
            ticket_map.insert(format!("!missing-{i}"), String::new());
        }

        thread_local! {
            static WRITE_LOADS: Cell<usize> = const { Cell::new(0) };
            static STEP_LOADS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        }
        fn record_load(event: TraceEvent<'_>) {
            let TraceEvent::Stmt(stmt, _) = event else {
                return;
            };
            let sql = stmt.sql();
            if sql.contains("chat_record_writes") {
                WRITE_LOADS.set(WRITE_LOADS.get() + 1);
            }
            if sql.contains("FROM chat_tools WHERE chat_id")
                && let Some(expanded) = stmt.expanded_sql()
            {
                STEP_LOADS.with(|loads| loads.borrow_mut().push(expanded));
            }
        }

        STEP_LOADS.with(|loads| loads.borrow_mut().clear());
        fixture
            .host
            .connection
            .trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(record_load));
        let batched = fixture.host.writing_agents_at_work(&ticket_map);
        fixture
            .host
            .connection
            .trace_v2(TraceEventCodes::empty(), None);
        let batched = batched.unwrap();

        assert_eq!(WRITE_LOADS.take(), 2, "read credited writes once per batch");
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
        assert_eq!(batched.len(), ticket_map.len());
        for id in ticket_map.keys() {
            let Some(writers) = baseline.get(id) else {
                assert!(batched[id].is_empty());
                continue;
            };
            let expected_active_chats: Vec<TicketWritingAgent> = writers
                .iter()
                .filter(|agent| agent.chat_id != idle_chat)
                .cloned()
                .collect();
            assert_eq!(
                batched[id], expected_active_chats,
                "batched writers for {id} must match active-chat baseline"
            );
            let expected_running: Vec<&TicketWritingAgent> =
                writers.iter().filter(|agent| agent.running).collect();
            let actual_running: Vec<&TicketWritingAgent> =
                batched[id].iter().filter(|agent| agent.running).collect();
            assert_eq!(
                actual_running, expected_running,
                "running writers for {id} must match ticket_writing_agents"
            );
        }
    }
}
