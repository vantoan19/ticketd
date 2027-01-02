use std::path::PathBuf;
use std::sync::OnceLock;

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, functions::FunctionFlags, named_params, params,
};
use serde::{Deserialize, Serialize};

use super::{
    CHAT_AGENT_CHANGES_LIMIT, CHAT_AGENT_EXCERPT_LIMIT, ChatAgentChange, NOW, RewrittenNote,
    invalid,
};
use crate::Error;
use crate::whiteboards::NoteWrite;

const SUBMISSION_KEY: &str = "submission:";
const START_KEY: &str = "turn-start:";
const END_KEY: &str = "turn-end:";
const CONTEXT_SILENT_LINK_KEY: &str = "context-silent-link:";
const NOTE_WRITE_KEY: &str = "note-write:";
pub(super) const FEED_HEADS: &str = "json_object(
    'history', COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'ticket_history'), 0),
    'activities', COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'activities'), 0),
    'workspace_events', COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'workspace_events'), 0),
    'link_obs', COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'chat_link_observations'), 0))";

/// The observed Turn whose receipt is due. Keep this value across storage failures
/// so a retry uses the first end boundary it could read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatTurnReceipt {
    turn_id: String,
    end: Option<EndBoundary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EndBoundary {
    at: String,
    feed_heads: Option<String>,
}

impl ChatTurnReceipt {
    pub fn new(turn_id: String) -> Self {
        Self { turn_id, end: None }
    }

    pub fn turn_id(&self) -> &str {
        &self.turn_id
    }

    pub fn observed_at(&self) -> Option<&str> {
        self.end.as_ref().map(|boundary| boundary.at.as_str())
    }

    pub(super) fn capture_end(&mut self, connection: &Connection) -> Result<(), Error> {
        Self::end_boundary(&mut self.end, connection)?;
        Ok(())
    }

    fn end_boundary<'a>(
        end: &'a mut Option<EndBoundary>,
        connection: &Connection,
    ) -> Result<&'a EndBoundary, Error> {
        // Read under the settlement's write lock so the time and both feed heads
        // describe the same boundary. Keep them even if the transaction rolls back.
        Ok(match end {
            Some(end) => end,
            absent => absent.insert(
                connection
                    .prepare_cached(&format!("SELECT {NOW}, {FEED_HEADS}"))?
                    .query_row([], |row| {
                        Ok(EndBoundary {
                            at: row.get(0)?,
                            feed_heads: Some(row.get(1)?),
                        })
                    })?,
            ),
        })
    }
}

/// Reads Ticket feed heads at a live Turn boundary without waiting for a write
/// checkout. The shared file lock prevents reading across a Workspace replacement.
#[derive(Clone)]
pub struct ChatReceiptReader {
    path: PathBuf,
}

impl ChatReceiptReader {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn capture(&self, turn_id: String) -> ChatTurnReceipt {
        let observed_at = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        let boundary = self.read_boundary().unwrap_or(EndBoundary {
            at: observed_at,
            feed_heads: None,
        });
        ChatTurnReceipt {
            turn_id,
            end: Some(boundary),
        }
    }

    fn read_boundary(&self) -> Result<EndBoundary, Error> {
        static BOUNDARY_SQL: OnceLock<String> = OnceLock::new();
        let sql = BOUNDARY_SQL.get_or_init(|| format!("SELECT {FEED_HEADS}, {NOW}"));
        let lock = std::fs::File::open(crate::workspace_lock::lock_path(&self.path))?;
        fs2::FileExt::try_lock_shared(&lock)?;
        let connection = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(std::time::Duration::ZERO)?;
        // Take the time after both heads from the same read snapshot. Keep the
        // original observation time as the fallback when this read is unavailable.
        Ok(connection.query_row(sql, [], |row| {
            Ok(EndBoundary {
                at: row.get(1)?,
                feed_heads: Some(row.get(0)?),
            })
        })?)
    }
}

pub(super) enum Boundary<'a> {
    Submission(&'a str),
    Start(&'a str),
    End(&'a str),
    UnavailableStart(&'a str),
    UnavailableEnd(&'a str),
    ContextSilentLink(&'a str),
}

impl Boundary<'_> {
    fn key(self) -> Vec<u8> {
        let (prefix, id) = match self {
            Self::Submission(id) => (SUBMISSION_KEY, id),
            Self::Start(id) => (START_KEY, id),
            Self::End(id) => (END_KEY, id),
            Self::UnavailableStart(id) => ("turn-start-unavailable:", id),
            Self::UnavailableEnd(id) => ("turn-end-unavailable:", id),
            Self::ContextSilentLink(id) => (CONTEXT_SILENT_LINK_KEY, id),
        };
        format!("{prefix}{id}").into_bytes()
    }
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct FeedHeads {
    history: i64,
    activities: i64,
}

#[derive(Deserialize)]
struct BoundaryHeads {
    #[serde(flatten)]
    feeds: FeedHeads,
    workspace_events: Option<i64>,
}

#[derive(Deserialize)]
struct ContextSilentLinkBoundary {
    silent_link_seq: i64,
}

/// Records the `chats.silent_link_change_seq` snapshot that a context tool record
/// accounted for, using the same BLOB-keyed boundary pattern as Turn receipts so
/// async journal drain ordering cannot mask an earlier CLI link mutation.
pub(super) fn record_context_silent_link_seq(
    connection: &Connection,
    chat_id: &str,
    tool_id: &str,
    silent_link_seq: i64,
) -> Result<(), Error> {
    let key = Boundary::ContextSilentLink(tool_id).key();
    let payload = serde_json::json!({ "silent_link_seq": silent_link_seq }).to_string();
    connection
        .prepare_cached("DELETE FROM chat_record_writes WHERE chat_id = ?1 AND activity_id = ?2")?
        .execute(params![chat_id, key])?;
    connection
        .prepare_cached(
            "INSERT INTO chat_record_writes (chat_id, activity_id, history_number) VALUES (?1, ?2, ?3)",
        )?
        .execute(params![chat_id, key, payload])?;
    Ok(())
}

pub(super) fn context_silent_link_seq(
    connection: &Connection,
    chat_id: &str,
    tool_id: &str,
) -> Result<Option<i64>, Error> {
    let Some(payload) =
        boundary_payload(connection, chat_id, Boundary::ContextSilentLink(tool_id))?
    else {
        return Ok(None);
    };
    let parsed: ContextSilentLinkBoundary = serde_json::from_str(&payload)?;
    Ok(Some(parsed.silent_link_seq))
}

/// Record the last allocated number in each feed in the boundary's
/// write transaction. AUTOINCREMENT keeps these numbers valid after deletions.
/// Format 85's attribution table also holds the boundary rows. A BLOB key and
/// JSON payload match neither a TEXT Activity ID nor an INTEGER history number
/// in an older reader. Chat retention already removes every row for the Chat.
pub(super) fn record_boundary(
    connection: &Connection,
    chat_id: &str,
    boundary: Boundary<'_>,
) -> Result<(), Error> {
    save_boundary(connection, chat_id, boundary, None)
}

/// Use the retained boundary when ending the Turn or first observing it at its end.
pub(super) fn record_turn_boundary<'a>(
    connection: &Connection,
    chat_id: &str,
    boundary: Boundary<'_>,
    pending: Option<&'a mut ChatTurnReceipt>,
) -> Result<Option<&'a str>, Error> {
    let matching = |receipt: &&mut ChatTurnReceipt| matches!(boundary, Boundary::Start(id) | Boundary::End(id) if id == receipt.turn_id);
    if let Some(receipt) = pending.filter(matching) {
        let end = ChatTurnReceipt::end_boundary(&mut receipt.end, connection)?;
        if let Some(heads) = &end.feed_heads {
            save_boundary(connection, chat_id, boundary, Some(heads))?;
        } else {
            // Keep unavailable evidence separate so older readers can still read
            // the same Workspace format using their legacy timestamp fallback.
            let unavailable = match boundary {
                Boundary::Start(id) => Boundary::UnavailableStart(id),
                Boundary::End(id) => Boundary::UnavailableEnd(id),
                other => other,
            };
            save_boundary(
                connection,
                chat_id,
                unavailable,
                Some(r#"{"history":0,"activities":0}"#),
            )?;
        }
        return Ok(Some(&end.at));
    }
    record_boundary(connection, chat_id, boundary)?;
    Ok(None)
}

fn save_boundary(
    connection: &Connection,
    chat_id: &str,
    boundary: Boundary<'_>,
    feed_heads: Option<&str>,
) -> Result<(), Error> {
    connection
        .prepare_cached(&format!(
            "INSERT INTO chat_record_writes (chat_id, activity_id, history_number)
                  VALUES (?1, ?2, COALESCE(?3, {FEED_HEADS}))"
        ))?
        .execute(params![chat_id, boundary.key(), feed_heads])?;
    Ok(())
}

fn boundary_payload(
    connection: &Connection,
    chat_id: &str,
    boundary: Boundary<'_>,
) -> Result<Option<String>, Error> {
    let payload = connection
        .prepare_cached(
            "SELECT history_number FROM chat_record_writes WHERE activity_id = ?1 AND chat_id = ?2",
        )?
        .query_row(params![boundary.key(), chat_id], |row| row.get(0))
        .optional()?;
    Ok(payload)
}

pub(super) fn incomplete(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
) -> Result<bool, Error> {
    Ok(
        boundary_payload(connection, chat_id, Boundary::UnavailableStart(turn_id))?.is_some()
            || boundary_payload(connection, chat_id, Boundary::UnavailableEnd(turn_id))?.is_some(),
    )
}

fn decode_boundary(payload: Option<&str>) -> Result<Option<BoundaryHeads>, Error> {
    payload
        .map(serde_json::from_str)
        .transpose()
        .map_err(Into::into)
}

/// Sync keeps the original RFC 3339 spelling of an Activity's time. Compare
/// UTC seconds and the original fractional digits without rounding the window.
fn timestamp_key(value: String) -> String {
    let Ok(instant) = DateTime::parse_from_rfc3339(&value) else {
        return value;
    };
    let mut key = instant.to_utc().format("%Y-%m-%dT%H:%M:%S").to_string();
    if key.starts_with('+') {
        // An offset can carry UTC into year 10000. Sort it after four-digit years.
        key.replace_range(..1, "~");
    }
    if let Some(fraction) = value.get(19..).and_then(|suffix| suffix.strip_prefix('.')) {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        let fraction = fraction[..digits].trim_end_matches('0');
        if !fraction.is_empty() {
            key.push('.');
            key.push_str(fraction);
        }
    }
    key
}

pub(crate) fn register_receipt_timestamp(connection: &Connection) -> Result<(), Error> {
    connection.create_scalar_function(
        "ticketd_receipt_timestamp",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |context| Ok(context.get::<Option<String>>(0)?.map(timestamp_key)),
    )?;
    Ok(())
}

/// Tag writes in the CLI's own transaction. A BLOB in the unused slot identifies
/// writes from current CLIs. When a legacy Turn lacks a recorded end boundary,
/// its receipt keeps old tags at an exact time tie and skips these newer tags.
/// An older reader still joins each write by its usual ID or number.
///
/// `call_id` is the key the harness gave this one command (`CODEX_TOOL_CALL_ID`), kept
/// with the write so the agent that ran the command can be told exactly.
pub(super) fn prepare_writer(
    connection: &Connection,
    chat_id: &str,
    call_id: Option<&str>,
) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS acting_chat (id TEXT NOT NULL, call_id TEXT);
         DELETE FROM acting_chat;
         CREATE TEMP TRIGGER IF NOT EXISTS acting_chat_status AFTER INSERT ON main.ticket_history WHEN NEW.kind = 'status' BEGIN
             INSERT INTO chat_record_writes (chat_id, history_number, activity_id, call_id)
             SELECT id, NEW.number, X'', call_id FROM acting_chat;
         END;
         CREATE TEMP TRIGGER IF NOT EXISTS acting_chat_update AFTER INSERT ON main.activities BEGIN
             INSERT INTO chat_record_writes (chat_id, activity_id, history_number, call_id)
             SELECT id, NEW.id, X'', call_id FROM acting_chat;
         END;",
    )?;
    connection.execute(
        "INSERT INTO acting_chat (id, call_id) VALUES (?1, ?2)",
        params![chat_id, call_id],
    )?;
    Ok(())
}

/// Keep what the Chat's agent wrote on a board. Boards have no feed to read it
/// back from, so it is kept as the boundaries are: a BLOB key and a JSON payload,
/// in the order it happened.
pub(crate) fn record_note_write(
    connection: &Connection,
    chat_id: &str,
    write: &NoteWrite,
) -> Result<(), Error> {
    connection
        .prepare_cached(
            "INSERT INTO chat_record_writes (chat_id, activity_id, history_number) VALUES (?1, ?2, ?3)",
        )?
        .execute(params![
            chat_id,
            format!("{NOTE_WRITE_KEY}{}", uuid::Uuid::new_v4()).into_bytes(),
            serde_json::to_string(write)?,
        ])?;
    Ok(())
}

/// What the Chat's agent did to notes during one Turn: after the Turn was asked
/// for (or else after the one before it ended) and before it ended.
fn note_changes(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
) -> Result<Vec<ChatAgentChange>, Error> {
    let mut statement = connection.prepare_cached(
        "WITH turn(upper) AS (
             SELECT COALESCE(min(rowid), 9223372036854775807) FROM chat_record_writes
             WHERE chat_id = ?1
               AND activity_id IN (CAST('turn-end:' || ?2 AS BLOB),
                                   CAST('turn-end-unavailable:' || ?2 AS BLOB))
         ), since(lower) AS (
             SELECT COALESCE(
                 (SELECT min(w.rowid) FROM chat_messages m
                  CROSS JOIN chat_submission_attempts a ON a.message_id = m.id
                  CROSS JOIN chat_record_writes w
                    ON w.activity_id = CAST(?3 || a.id AS BLOB) AND w.chat_id = a.chat_id
                  WHERE m.chat_id = ?1 AND a.chat_id = ?1 AND a.turn_id = ?2 AND a.intent <> 'steer'),
                 (SELECT max(rowid) FROM chat_record_writes, turn
                  WHERE chat_id = ?1 AND rowid < upper
                    AND activity_id >= CAST('turn-end' AS BLOB)
                    AND activity_id < CAST('turn-ene' AS BLOB)),
                 0)
         )
         SELECT history_number FROM chat_record_writes, turn, since
         WHERE chat_id = ?1 AND rowid > lower AND rowid <= upper
           AND activity_id >= CAST('note-write:' AS BLOB)
           AND activity_id < CAST('note-write;' AS BLOB)
         ORDER BY rowid",
    )?;
    let writes = statement
        .query_map(params![chat_id, turn_id, SUBMISSION_KEY], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(net_notes(
        writes
            .iter()
            .map(|write| serde_json::from_str(write))
            .collect::<Result<_, _>>()?,
    ))
}

/// One line per board for what was added, and one for what was rewritten. A note
/// added and then rewritten is only added; one rewritten twice goes back to how it
/// was before the first, or to what a person wrote since.
fn net_notes(writes: Vec<NoteWrite>) -> Vec<ChatAgentChange> {
    let mut added: Vec<(String, String, bool)> = Vec::new();
    let mut rewritten: Vec<(String, RewrittenNote)> = Vec::new();
    for write in writes {
        match write {
            NoteWrite::Added {
                board_id,
                id,
                beside,
            } => added.push((board_id, id, beside)),
            NoteWrite::Rewrote {
                board_id,
                id,
                before,
                after,
                mark,
            } => {
                if added.iter().any(|(_, new, _)| *new == id) {
                    continue;
                }
                match rewritten.iter_mut().find(|(_, note)| note.id == id) {
                    // The person wrote it in between: their text is what Restore owes them.
                    Some((_, note)) if note.after != before => {
                        *note = RewrittenNote {
                            id,
                            before,
                            after,
                            mark,
                        };
                    }
                    Some((_, note)) => note.after = after,
                    None => rewritten.push((
                        board_id,
                        RewrittenNote {
                            id,
                            before,
                            after,
                            mark,
                        },
                    )),
                }
            }
        }
    }
    let mut changes: Vec<ChatAgentChange> = Vec::new();
    for (board, id, is_beside) in added {
        let line = changes.iter_mut().find_map(|change| match change {
            ChatAgentChange::NotesAdded {
                board_id,
                note_ids,
                beside,
            } if *board_id == board && *beside == is_beside => Some(note_ids),
            _ => None,
        });
        match line {
            Some(ids) => ids.push(id),
            None => changes.push(ChatAgentChange::NotesAdded {
                board_id: board,
                note_ids: vec![id],
                beside: is_beside,
            }),
        }
    }
    for (board, note) in rewritten {
        if note.before == note.after {
            continue;
        }
        let line = changes.iter_mut().find_map(|change| match change {
            ChatAgentChange::NotesRewritten { board_id, notes } if *board_id == board => {
                Some(notes)
            }
            _ => None,
        });
        match line {
            Some(notes) => notes.push(note),
            None => changes.push(ChatAgentChange::NotesRewritten {
                board_id: board,
                notes: vec![note],
            }),
        }
    }
    changes
}

/// The invoking Chat and tool key on this connection, when prepared by the CLI.
pub(crate) fn writer(connection: &Connection) -> Result<Option<(String, Option<String>)>, Error> {
    let prepared: bool = connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'acting_chat')",
        )?
        .query_row([], |row| row.get(0))?;
    if !prepared {
        return Ok(None);
    }
    Ok(connection
        .prepare_cached("SELECT id, call_id FROM acting_chat")?
        .query_row([], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?)
}

pub(super) fn read_changes(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    require_ended: bool,
) -> Result<Vec<ChatAgentChange>, Error> {
    let (harness, observed_start, ended_at): (String, String, Option<String>) = connection
        .prepare_cached(
            "SELECT harness, started_at, ended_at FROM chat_turns WHERE id = ?1 AND chat_id = ?2",
        )?
        .query_row(params![turn_id, chat_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .optional()?
        .ok_or_else(|| invalid(format!("turn '{turn_id}' was not recorded for this Chat")))?;
    if require_ended && ended_at.is_none() {
        return Ok(Vec::new());
    }

    let mut attributed_start = observed_start.clone();
    let start_payload = boundary_payload(connection, chat_id, Boundary::Start(turn_id))?;
    let end_payload = boundary_payload(connection, chat_id, Boundary::End(turn_id))?;
    let observed = decode_boundary(start_payload.as_deref())?;
    let observed_heads = observed.as_ref().map(|heads| heads.feeds);
    let observed_events = observed.and_then(|heads| heads.workspace_events);
    let mut start = observed_heads;
    let end = decode_boundary(end_payload.as_deref())?.map(|heads| heads.feeds);
    let missing_start = start_payload.is_none()
        && boundary_payload(connection, chat_id, Boundary::UnavailableStart(turn_id))?.is_some();
    let missing_end = end_payload.is_none()
        && boundary_payload(connection, chat_id, Boundary::UnavailableEnd(turn_id))?.is_some();
    let mut earliest_exact_submission: Option<(FeedHeads, String)> = None;
    let mut first_unavailable_start = observed_start.clone();
    let mut submissions = connection.prepare_cached(
        "SELECT a.recorded_at, w.history_number, a.intent
         FROM chat_messages m
         CROSS JOIN chat_submission_attempts a ON a.message_id = m.id
         LEFT JOIN chat_record_writes w ON w.activity_id = CAST(?3 || a.id AS BLOB) AND w.chat_id = a.chat_id
         WHERE m.chat_id = ?1 AND a.chat_id = ?1 AND a.turn_id = ?2
           AND a.delivery NOT IN ('not_delivered', 'rejected')",
    )?;
    let mut rows = submissions.query(params![chat_id, turn_id, SUBMISSION_KEY])?;
    while let Some(row) = rows.next()? {
        let at: String = row.get(0)?;
        let payload: Option<String> = row.get(1)?;
        let intent: String = row.get(2)?;
        // Only the submission that began the Turn can anchor its start cutoff; steers
        // arrive mid-turn after earlier work may already have committed.
        let starts_turn = intent != "steer";
        match decode_boundary(payload.as_deref())? {
            Some(BoundaryHeads { feeds: heads, .. }) if starts_turn => {
                // Both feeds only advance, so the smaller pair precedes the other.
                start = start.map(|other| other.min(heads));
                if missing_start {
                    let submission = (heads, at.clone());
                    earliest_exact_submission = Some(match earliest_exact_submission {
                        Some(first) => first.min(submission),
                        None => submission,
                    });
                }
            }
            Some(_) => {}
            None if starts_turn && at <= observed_start => {
                start = None;
                first_unavailable_start = first_unavailable_start.min(at.clone());
            }
            None => {}
        }
        attributed_start = attributed_start.min(at);
    }
    // Choose among exact submissions by feed order, even if the clock moved
    // backward. Across boundaries without exact evidence we still need time.
    if let Some((heads, at)) = earliest_exact_submission
        && at < first_unavailable_start
    {
        start = Some(heads);
    }

    let ordered_start = start.is_some();
    let ordered_observed_start = observed_heads.is_some();
    let observed_heads = observed_heads.unwrap_or_default();
    let ordered_end = end.is_some();
    let start = start.unwrap_or_default();
    let end = end.unwrap_or(FeedHeads {
        history: i64::MAX,
        activities: i64::MAX,
    });
    // Seek into the two feeds by primary key before looking up the tickets. A
    // boundary belongs to what preceded it, so only the upper bound is inclusive.
    // Legacy windows fall back to timestamps where a boundary was not recorded.
    // Untagged writes cannot use an earlier submission. A locally authored
    // Activity can use the observed start and end heads if its clock moved
    // backward: its latest creation event shares the timestamp set by the INSERT. For
    // every untagged change, compare competing Turn boundaries by feed position
    // where possible. When this Turn's time disagrees with feed order, an
    // uncertain competing boundary cannot establish that the change is ours.
    let mut statement = connection.prepare_cached(
        "WITH feed_changes AS (
             SELECT 'status' AS kind, t.reference, t.title, h.from_value, h.to_value,
                    ticketd_receipt_timestamp(h.timestamp) AS at, 0 AS source, h.number AS seq, h.editing_agent AS agent, w.chat_id AS writer,
                    w.activity_id IS X'' AS ordered_writer, h.number > :observed_history_start AS after_observed_start,
                    NULL AS activity_id, NULL AS reported_at, h.ticket_id AS ticket_id,
                    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.from_status_id) AS from_ref,
                    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.to_status_id) AS to_ref
             FROM ticket_history h CROSS JOIN tickets t ON t.id = h.ticket_id
             LEFT JOIN chat_record_writes w ON w.history_number = h.number
             WHERE h.kind = 'status'
               AND (h.from_value <> h.to_value OR h.from_status_id IS NOT h.to_status_id)
               AND h.number > :history_start AND h.number <= :history_end
             UNION ALL
             SELECT 'update', t.reference, t.title, '', a.brief, ticketd_receipt_timestamp(a.reported_at), 1, a.number, a.editing_agent, w.chat_id,
                    w.history_number IS X'', a.number > :observed_activities_start, a.id, a.reported_at, a.ticket_id,
                    NULL, NULL
             FROM activities a CROSS JOIN tickets t ON t.id = a.ticket_id
             LEFT JOIN chat_record_writes w ON w.activity_id = a.id
             WHERE a.number > :activities_start AND a.number <= :activities_end
         ), changes AS (
             SELECT *,
                    CASE source WHEN 0 THEN '$.history' ELSE '$.activities' END AS feed_path,
                    (at > :observed_start OR (at = :observed_start AND NOT :missing_start)) AS in_start_time,
                    (:ended_at IS NULL OR at < :ended_at OR (at = :ended_at AND NOT :missing_end)) AS in_end_time
             FROM feed_changes
         )
         SELECT kind, reference, title, from_value, to_value, from_ref, to_ref FROM changes
         WHERE (writer = :chat_id AND (:ordered_start OR at > :attributed_start
             OR (at = :attributed_start AND NOT :missing_start))
             AND (:ordered_end OR :ended_at IS NULL OR at < :ended_at OR (at = :ended_at AND NOT ordered_writer AND NOT :missing_end)))
            OR (writer IS NULL AND agent = :harness
             AND (NOT :ordered_observed_start OR after_observed_start)
             AND ((in_start_time AND in_end_time)
                OR (:ordered_observed_start AND (:ordered_end OR in_end_time)
                    AND activity_id IS NOT NULL AND EXISTS (
                    SELECT 1 FROM workspace_events e
                    WHERE e.id = (
                        SELECT created.id FROM workspace_events created
                        WHERE created.id > :observed_event_start AND created.type = 'activity.created'
                          AND created.ticket_id = changes.ticket_id
                          AND json_extract(created.current, '$.id') = changes.activity_id
                        ORDER BY created.id DESC LIMIT 1
                    ) AND e.at = changes.reported_at AND e.actor IN ('person', 'automation', 'status_setup')
                )))
             AND NOT EXISTS (
                 SELECT 1 FROM chat_turns o
                 LEFT JOIN chat_record_writes opening
                   ON opening.chat_id = o.chat_id AND opening.activity_id = CAST(:start_key || o.id AS BLOB)
                 LEFT JOIN chat_record_writes closing
                   ON closing.chat_id = o.chat_id AND closing.activity_id = CAST(:end_key || o.id AS BLOB)
                 WHERE o.harness = :harness AND o.chat_id <> :chat_id
                   AND COALESCE(changes.seq > json_extract(opening.history_number, changes.feed_path),
                                NOT (changes.in_start_time AND changes.in_end_time)
                                    OR ticketd_receipt_timestamp(o.started_at) <= changes.at)
                   AND COALESCE(changes.seq <= json_extract(closing.history_number, changes.feed_path),
                                NOT (changes.in_start_time AND changes.in_end_time) OR o.ended_at IS NULL
                                    OR ticketd_receipt_timestamp(o.ended_at) >= changes.at)
             ))
         ORDER BY at, source, seq LIMIT :limit",
    )?;
    let changes = statement
        .query_map(
            named_params! {
                ":chat_id": chat_id,
                ":harness": harness,
                ":attributed_start": timestamp_key(attributed_start),
                ":observed_start": timestamp_key(observed_start),
                ":ended_at": ended_at.map(timestamp_key),
                ":ordered_start": ordered_start,
                ":ordered_observed_start": ordered_observed_start,
                ":start_key": START_KEY,
                ":end_key": END_KEY,
                ":observed_event_start": observed_events,
                ":observed_history_start": observed_heads.history,
                ":observed_activities_start": observed_heads.activities,
                ":ordered_end": ordered_end,
                ":missing_start": missing_start,
                ":missing_end": missing_end,
                ":history_start": start.history,
                ":history_end": end.history,
                ":activities_start": start.activities,
                ":activities_end": end.activities,
                ":limit": CHAT_AGENT_CHANGES_LIMIT as i64,
            },
            |row| {
                let (kind, reference): (String, String) = (row.get(0)?, row.get(1)?);
                Ok(if kind == "status" {
                    ChatAgentChange::Status {
                        reference,
                        title: row.get(2)?,
                        from: row.get(3)?,
                        to: row.get(4)?,
                        from_project_status: row.get(5)?,
                        to_project_status: row.get(6)?,
                    }
                } else {
                    let brief: String = row.get(4)?;
                    ChatAgentChange::Update {
                        reference,
                        excerpt: brief.chars().take(CHAT_AGENT_EXCERPT_LIMIT).collect(),
                    }
                })
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let mut changes = changes;
    // Rewritten notes offer the only way back, so the limit never cuts them.
    let notes = note_changes(connection, chat_id, turn_id)?;
    changes.truncate(CHAT_AGENT_CHANGES_LIMIT.saturating_sub(notes.len()));
    changes.extend(notes);
    Ok(changes)
}

impl crate::WorkspaceGuard {
    pub fn chat_receipt_reader(&self) -> ChatReceiptReader {
        ChatReceiptReader::new(self.workspace_path().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ChatItem, ChatObservation, ChatObservationBatch, ChatSubmissionIntent, ChatTurnState,
        NewChat, Workspace,
    };

    #[test]
    fn a_receipt_with_an_unavailable_start_preserves_known_writes_and_excludes_ties() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&path).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let ticket = workspace.create_ticket("Referenced").unwrap();
        let untagged = workspace
            .add_activity(&ticket.reference, "Untagged tie", Some("codex"))
            .unwrap();
        workspace.act_for_chat(&chat.id).unwrap();
        let tagged = workspace
            .add_activity(&ticket.reference, "Tagged tie", None)
            .unwrap();
        drop(workspace);

        let receipt_reader = ChatReceiptReader::new(path.canonicalize().unwrap());
        let replacement = crate::session::lock_exclusive(&path, std::time::Duration::ZERO).unwrap();
        let start = receipt_reader.capture("turn".into());
        assert!(start.end.as_ref().unwrap().feed_heads.is_none());
        drop(replacement);

        let mut workspace = Workspace::open(&path).unwrap();
        workspace.act_for_chat(&chat.id).unwrap();
        let known = workspace
            .add_activity(&ticket.reference, "Known write", None)
            .unwrap();
        let start_at = start.observed_at().unwrap();
        let start_time = chrono::DateTime::parse_from_rfc3339(start_at)
            .unwrap()
            .to_utc();
        let known_at = (start_time + chrono::TimeDelta::milliseconds(1))
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        // Pin the two preceding writes to the same millisecond as the observation.
        workspace
            .connection
            .execute(
                "UPDATE activities SET reported_at = ?1 WHERE id IN (?2, ?3)",
                params![start_at, tagged.id, untagged.id],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE activities SET reported_at = ?1 WHERE id = ?2",
                params![known_at, known.id],
            )
            .unwrap();

        let mut batch = ChatObservationBatch::new(
            chat.id.clone(),
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::TurnEnded {
                    turn_id: "turn".into(),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                },
                ChatObservation::CaptureAgentChanges {
                    turn_id: "turn".into(),
                },
            ],
        );
        let mut end = receipt_reader.capture("turn".into());
        let boundary = end.end.as_mut().unwrap();
        assert!(boundary.feed_heads.is_some());
        // Keep the end strictly after the tie without relying on the clock moving.
        boundary.at = (start_time + chrono::TimeDelta::milliseconds(2))
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        let later = workspace
            .add_activity(&ticket.reference, "Written after the cutoff", None)
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE activities SET reported_at = ?1 WHERE id = ?2",
                params![known_at, later.id],
            )
            .unwrap();
        batch.turn_start = Some(start);
        batch.turn_end = Some(end);
        workspace.apply_chat_observation_batch(&batch).unwrap();
        let snapshot = workspace.chat_snapshot(&chat.id, 20).unwrap();
        assert!(snapshot.items.iter().any(|item| matches!(
            item, ChatItem::Notice(notice) if notice.text.contains("attribution for this Turn is incomplete")
        )));
        assert_eq!(
            workspace.chat_turn_agent_changes(&chat.id, "turn").unwrap(),
            [ChatAgentChange::Update {
                reference: ticket.reference,
                excerpt: "Known write".into()
            },]
        );
    }

    #[test]
    fn an_exact_submission_anchors_an_unavailable_start_only_when_earlier() {
        const SUBMITTED_AT: &str = "2026-01-01T00:00:00.001Z";
        for (observed_at, steer_at, expected) in [
            ("2026-01-01T00:00:00.002Z", None, &["After submission"][..]),
            (
                "2026-01-01T00:00:00.000Z",
                None,
                &["Before submission", "After submission"][..],
            ),
            ("2026-01-01T00:00:00.001Z", None, &[][..]),
            (
                "2026-01-01T00:00:00.002Z",
                Some("2026-01-01T00:00:00.000Z"),
                &["After submission"][..],
            ),
            (
                "2026-01-01T00:00:00.001Z",
                Some("2026-01-01T00:00:00.000Z"),
                &["Before submission", "After submission"][..],
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
            let chat = workspace
                .create_chat(
                    None,
                    NewChat {
                        title: None,
                        harness: "codex".into(),
                        execution_folder: dir.path().display().to_string(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                )
                .unwrap();
            let ticket = workspace.create_ticket("Referenced").unwrap();
            workspace.act_for_chat(&chat.id).unwrap();
            let before = workspace
                .add_activity(&ticket.reference, "Before submission", None)
                .unwrap();
            let input = workspace.save_chat_input(None, &chat.id, "Go").unwrap();
            workspace
                .record_chat_submission(
                    &chat.id,
                    &input.id,
                    "attempt",
                    ChatSubmissionIntent::NewTurn,
                )
                .unwrap();
            let after = workspace
                .add_activity(&ticket.reference, "After submission", None)
                .unwrap();
            workspace
                .connection
                .execute(
                    "UPDATE activities SET reported_at = ?1 WHERE id IN (?2, ?3)",
                    params![SUBMITTED_AT, before.id, after.id],
                )
                .unwrap();
            workspace
                .connection
                .execute(
                    "UPDATE chat_submission_attempts SET recorded_at = ?1 WHERE id = 'attempt'",
                    [SUBMITTED_AT],
                )
                .unwrap();
            let mut observations = vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "attempt".into(),
                    turn_id: "turn".into(),
                },
            ];
            if let Some(steer_at) = steer_at {
                let steer = workspace
                    .save_chat_input(None, &chat.id, "Follow-up")
                    .unwrap();
                workspace
                    .record_chat_submission(
                        &chat.id,
                        &steer.id,
                        "steer",
                        ChatSubmissionIntent::Steer,
                    )
                    .unwrap();
                workspace
                    .connection
                    .execute(
                        "UPDATE chat_submission_attempts SET recorded_at = ?1 WHERE id = 'steer'",
                        [steer_at],
                    )
                    .unwrap();
                observations.push(ChatObservation::SubmissionProcessing {
                    attempt_id: "steer".into(),
                    turn_id: "turn".into(),
                });
            }
            let mut batch = ChatObservationBatch::new(chat.id.clone(), observations);
            batch.turn_start = Some(ChatTurnReceipt {
                turn_id: "turn".into(),
                end: Some(EndBoundary {
                    at: observed_at.to_owned(),
                    feed_heads: None,
                }),
            });
            workspace.apply_chat_observation_batch(&batch).unwrap();

            let changes = workspace.chat_turn_agent_changes(&chat.id, "turn").unwrap();
            let expected: Vec<_> = expected
                .iter()
                .map(|excerpt| ChatAgentChange::Update {
                    reference: ticket.reference.clone(),
                    excerpt: (*excerpt).into(),
                })
                .collect();
            assert_eq!(
                changes, expected,
                "Turn observed at {observed_at}, steer recorded at {steer_at:?}"
            );
        }
    }

    #[test]
    fn a_steer_with_an_earlier_clock_does_not_anchor_a_missing_turn_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let ticket = workspace.create_ticket("Referenced").unwrap();
        let input = workspace.save_chat_input(None, &chat.id, "Go").unwrap();
        workspace
            .record_chat_submission(
                &chat.id,
                &input.id,
                "attempt",
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE chat_submission_attempts SET recorded_at = '2026-01-01T00:00:01.000Z' WHERE id = 'attempt'",
                [],
            )
            .unwrap();
        // Simulate an unavailable submission head while keeping the submission attempt.
        workspace
            .connection
            .execute(
                "DELETE FROM chat_record_writes WHERE chat_id = ?1 AND activity_id = CAST(?2 AS BLOB)",
                params![chat.id, "submission:attempt"],
            )
            .unwrap();

        workspace.act_for_chat(&chat.id).unwrap();
        let between = workspace
            .add_activity(&ticket.reference, "Before the steer", None)
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE activities SET reported_at = '2026-01-01T00:00:01.500Z' WHERE id = ?1",
                [&between.id],
            )
            .unwrap();

        let steer = workspace
            .save_chat_input(None, &chat.id, "Follow-up")
            .unwrap();
        workspace
            .record_chat_submission(&chat.id, &steer.id, "steer", ChatSubmissionIntent::Steer)
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE chat_submission_attempts SET recorded_at = '2026-01-01T00:00:00.000Z' WHERE id = 'steer'",
                [],
            )
            .unwrap();

        let mut batch = ChatObservationBatch::new(
            chat.id.clone(),
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "attempt".into(),
                    turn_id: "turn".into(),
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "steer".into(),
                    turn_id: "turn".into(),
                },
            ],
        );
        batch.turn_start = Some(ChatTurnReceipt {
            turn_id: "turn".into(),
            end: Some(EndBoundary {
                at: "2026-01-01T00:00:02.000Z".into(),
                feed_heads: None,
            }),
        });
        workspace.apply_chat_observation_batch(&batch).unwrap();

        assert_eq!(
            workspace.chat_turn_agent_changes(&chat.id, "turn").unwrap(),
            [ChatAgentChange::Update {
                reference: ticket.reference,
                excerpt: "Before the steer".into(),
            }]
        );
    }

    fn capture_boundary(workspace: &Workspace, turn: &str, at: &str) -> ChatTurnReceipt {
        let mut receipt = ChatTurnReceipt::new(turn.into());
        receipt.capture_end(&workspace.connection).unwrap();
        receipt.end.as_mut().unwrap().at = at.into();
        receipt
    }

    fn set_activity_creation_time(workspace: &Workspace, id: &str, time: &str) {
        workspace
            .connection
            .execute(
                "UPDATE activities SET reported_at = ?1 WHERE id = ?2",
                params![time, id],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE workspace_events SET at = ?1
                 WHERE type = 'activity.created' AND json_extract(current, '$.id') = ?2",
                params![time, id],
            )
            .unwrap();
    }

    #[test]
    fn untagged_activities_use_the_observed_start_heads_when_the_clock_moves_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let ticket = workspace.create_ticket("Referenced").unwrap();
        let input = workspace.save_chat_input(None, &chat.id, "Go").unwrap();
        workspace
            .record_chat_submission(
                &chat.id,
                &input.id,
                "attempt",
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        let before = workspace
            .add_activity(
                &ticket.reference,
                "Before the observed start",
                Some("codex"),
            )
            .unwrap();
        let start = capture_boundary(&workspace, "turn", "2026-01-01T00:00:01.000Z");
        let overlap = capture_boundary(&workspace, "overlap", "2026-01-01T00:00:01.500Z");

        let after = workspace
            .add_activity(&ticket.reference, "After the observed start", Some("codex"))
            .unwrap();
        let replaced = workspace
            .add_activity(
                &ticket.reference,
                "Locally created and then deleted",
                Some("codex"),
            )
            .unwrap();
        // Wall-clock order disagrees with feed order on both sides of the start.
        const BACKDATED: &str = "2026-01-01T00:00:00.000Z";
        set_activity_creation_time(&workspace, &before.id, "2026-01-01T00:00:02.000Z");
        set_activity_creation_time(&workspace, &after.id, BACKDATED);
        set_activity_creation_time(&workspace, &replaced.id, BACKDATED);

        workspace
            .delete_activity(&ticket.reference, &replaced.id)
            .unwrap();
        use crate::{SyncKind, SyncPart, SyncPartKind, SyncValue};
        let mut incoming = workspace
            .export_sync_record(SyncKind::Ticket, &ticket.id)
            .unwrap();
        let remote_id = uuid::Uuid::new_v4().to_string();
        for id in [remote_id.clone(), replaced.id.clone()] {
            incoming.parts.push(SyncPart {
                id,
                kind: SyncPartKind::Activity,
                fields: [
                    ("body", "Earlier Activity from another device"),
                    ("reported_at", BACKDATED),
                    ("updated_at", BACKDATED),
                    ("agent", "codex"),
                ]
                .map(|(key, value)| (key.to_owned(), SyncValue::Text(value.into())))
                .into(),
            });
        }
        workspace
            .applying_incoming(Some("Another device"), |workspace| {
                workspace.apply_sync_record(&incoming)
            })
            .unwrap();
        // Even a same-millisecond receipt cannot make a synced Activity local.
        workspace
            .connection
            .execute(
                "UPDATE workspace_events SET at = ?1
                 WHERE type = 'activity.created' AND json_extract(current, '$.id') IN (?2, ?3)",
                params![BACKDATED, remote_id, replaced.id],
            )
            .unwrap();

        let mut batch = ChatObservationBatch::new(
            chat.id.clone(),
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "attempt".into(),
                    turn_id: "turn".into(),
                },
            ],
        );
        batch.turn_start = Some(start);
        workspace.apply_chat_observation_batch(&batch).unwrap();
        assert_eq!(
            workspace.chat_turn_agent_changes(&chat.id, "turn").unwrap(),
            [ChatAgentChange::Update {
                reference: ticket.reference.clone(),
                excerpt: "After the observed start".into(),
            }]
        );

        let other = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let mut batch = ChatObservationBatch::new(
            other.id.clone(),
            vec![ChatObservation::TurnStarted {
                turn_id: "overlap".into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        );
        batch.turn_start = Some(overlap);
        workspace.apply_chat_observation_batch(&batch).unwrap();
        // This Activity came after both starts. Its time alone appears to place
        // it in the first Turn, before the second had started.
        let mixed_clock = workspace
            .add_activity(&ticket.reference, "After both starts", Some("codex"))
            .unwrap();
        set_activity_creation_time(&workspace, &mixed_clock.id, "2026-01-01T00:00:01.250Z");
        for (chat_id, turn_id) in [(&chat.id, "turn"), (&other.id, "overlap")] {
            assert!(
                workspace
                    .chat_turn_agent_changes(chat_id, turn_id)
                    .unwrap()
                    .is_empty()
            );
        }
    }

    #[test]
    fn an_exact_end_keeps_local_activities_observed_before_the_clock_moved_back() {
        const START: &str = "2026-01-01T00:00:01.000Z";
        const END: &str = "2026-01-01T00:00:02.000Z";
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let ticket = workspace.create_ticket("Referenced").unwrap();

        for (exact_end, expected) in [
            (true, "Observed before the end"),
            (false, "Inside the timestamp window"),
        ] {
            let chat = workspace
                .create_chat(
                    None,
                    NewChat {
                        title: None,
                        harness: "codex".into(),
                        execution_folder: dir.path().display().to_string(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                )
                .unwrap();
            let turn_id = format!("turn-{exact_end}");
            let start = capture_boundary(&workspace, &turn_id, START);
            let before_end = workspace
                .add_activity(&ticket.reference, "Observed before the end", Some("codex"))
                .unwrap();
            set_activity_creation_time(&workspace, &before_end.id, "2026-01-01T00:00:03.000Z");

            let mut end = capture_boundary(&workspace, &turn_id, END);
            if !exact_end {
                end.end.as_mut().unwrap().feed_heads = None;
            }
            let after_end = workspace
                .add_activity(
                    &ticket.reference,
                    "Inside the timestamp window",
                    Some("codex"),
                )
                .unwrap();
            set_activity_creation_time(&workspace, &after_end.id, "2026-01-01T00:00:01.500Z");

            let mut batch = ChatObservationBatch::new(
                chat.id.clone(),
                vec![
                    ChatObservation::TurnStarted {
                        turn_id: turn_id.clone(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::TurnEnded {
                        turn_id: turn_id.clone(),
                        state: ChatTurnState::Completed,
                        detail: None,
                        problem: None,
                        problem_resets_at: None,
                        ending: None,
                    },
                ],
            );
            batch.turn_start = Some(start);
            batch.turn_end = Some(end);
            workspace.apply_chat_observation_batch(&batch).unwrap();
            assert_eq!(
                workspace
                    .chat_turn_agent_changes(&chat.id, &turn_id)
                    .unwrap(),
                [ChatAgentChange::Update {
                    reference: ticket.reference.clone(),
                    excerpt: expected.into(),
                }],
                "exact end: {exact_end}"
            );
        }
    }

    #[test]
    fn receipt_windows_compare_synced_activity_instants_at_full_precision() {
        const START: &str = "2026-01-01T03:00:00.000Z";
        const END: &str = "2026-01-01T04:00:00.000Z";
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: dir.path().display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let ticket = workspace.create_ticket("Referenced").unwrap();
        // These are the original strings that can already exist in a Workspace
        // after sync, alongside locally authored and older unzoned Activity times.
        for (brief, at) in [
            ("Offset inside", "2026-01-01T00:30:00-03:00"),
            ("Offset earlier", "2026-01-01T05:15:00+02:00"),
            ("Just after start", "2026-01-01T03:00:00.000001Z"),
            ("Exact start", "2026-01-01T03:00:00Z"),
            ("Exact end", "2026-01-01T04:00:00.0000000Z"),
            ("Offset outside", "2026-01-01T03:30:00-02:00"),
            ("Legacy time", "2026-01-01T03:20:00"),
            ("Last", "2026-01-01T03:59:59.9999999992Z"),
            ("Before last", "2026-01-01T03:59:59.9999999991Z"),
        ] {
            let activity = workspace
                .add_activity(&ticket.reference, brief, Some("codex"))
                .unwrap();
            workspace
                .connection
                .execute(
                    "UPDATE activities SET reported_at = ?1 WHERE id = ?2",
                    params![at, activity.id],
                )
                .unwrap();
        }
        let mut batch = ChatObservationBatch::new(
            chat.id.clone(),
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::TurnEnded {
                    turn_id: "turn".into(),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                },
            ],
        );
        let unavailable = |at: &str| ChatTurnReceipt {
            turn_id: "turn".into(),
            end: Some(EndBoundary {
                at: at.into(),
                feed_heads: None,
            }),
        };
        batch.turn_start = Some(unavailable(START));
        batch.turn_end = Some(unavailable(END));
        workspace.apply_chat_observation_batch(&batch).unwrap();
        let expected = [
            "Just after start",
            "Offset earlier",
            "Legacy time",
            "Offset inside",
            "Before last",
            "Last",
        ]
        .map(|excerpt| ChatAgentChange::Update {
            reference: ticket.reference.clone(),
            excerpt: excerpt.into(),
        });
        assert_eq!(
            workspace.chat_turn_agent_changes(&chat.id, "turn").unwrap(),
            expected
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_retained_session_reads_the_receipt_heads_from_its_checked_out_workspace() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first.sqlite3");
        let second = dir.path().join("second.sqlite3");
        let alias = dir.path().join("workspace.sqlite3");
        Workspace::open(&first).unwrap();
        let mut workspace = Workspace::open(&second).unwrap();
        let ticket = workspace.create_ticket("Second workspace").unwrap();
        workspace
            .add_activity(&ticket.reference, "Only in the second Workspace", None)
            .unwrap();
        drop(workspace);

        symlink(&first, &alias).unwrap();
        let session = crate::WorkspaceSession::for_file(&alias).unwrap();
        let first = session.workspace().unwrap();
        std::fs::remove_file(&alias).unwrap();
        symlink(&second, &alias).unwrap();
        let second = session.workspace().unwrap();
        let activities = |reader: ChatReceiptReader| {
            let end = reader.capture("turn".into()).end.unwrap();
            decode_boundary(end.feed_heads.as_deref())
                .unwrap()
                .unwrap()
                .feeds
                .activities
        };
        assert_eq!(activities(first.chat_receipt_reader()), 0);
        assert_eq!(activities(second.chat_receipt_reader()), 1);
    }
}
