//! Durable Chat records: identity, links, input, submission attempts, observed turns,
//! tools and interactions, plus the ordered change log that Chat views follow.
//!
//! The core only records what the desktop host tells it was observed. Saving input,
//! recording a possible submission, and recording acknowledgment, processing and a
//! terminal outcome are separate writes, so a saved message is never mistaken for a
//! delivered or completed one. Nothing here dispatches work.

use crate::format::{
    ChangeToken::Unchanged, Storage, Table, add_column_if_missing, named::Migration,
};

const CHATS_EXPORTED_COLUMNS: &str = "id, title, harness, execution_folder, folder_managed, archived, trashed, queue_paused, muted, effective_settings, created_at, automation_run_id, restart_notice, background_restart_notice, workflow_guide, title_is_custom";
const CHATS_WITH_BRANCH_EXPORTED_COLUMNS: &str = "id, title, harness, execution_folder, folder_managed, archived, trashed, queue_paused, muted, effective_settings, created_at, automation_run_id, restart_notice, background_restart_notice, workflow_guide, title_is_custom, continued_from_chat_id, continued_from_message_id";
const CHAT_TURNS_WITH_BRANCH_EXPORTED_COLUMNS: &str = "id, chat_id, position, native_turn_id, state, detail, problem, problem_resets_at, ending, started_at, ended_at, origin_by, origin_sub_agent, branch_point_id";

macro_rules! chats_omissions {
    ($($extra:expr),* $(,)?) => {
        &[
            (
                "changes_trimmed_through",
                "bookkeeping of the Chat change feed",
            ),
            (
                "silent_link_change_seq",
                "bookkeeping of silent Chat link changes for live session context",
            ),
            (
                "codex_account",
                "the Codex profile ID and label belong to this device",
            ),
            $($extra,)*
            ("marked_unread", "what this device's person has read"),
            ("pinned", "this device's Chat list preference"),
            ("read_through", "what this device's person has read"),
            (
                "read_through_position",
                "what this device's person has read",
            ),
            ("seen_through", "what this device's person has read"),
        ]
    };
}

const CHATS_BASELINE_TABLE: Table = Table::exported_with_omissions(
    "chats",
    CHATS_EXPORTED_COLUMNS,
    chats_omissions!(),
    Unchanged,
)
.legacy_export_order(54);

const CHATS_WITH_CONTINUE_TABLE: Table = Table::exported_with_omissions(
    "chats",
    CHATS_EXPORTED_COLUMNS,
    chats_omissions!((
        "continue_at",
        "this device's scheduled continuation after a usage limit reset",
    )),
    Unchanged,
)
.legacy_export_order(54);

const CHATS_WITH_BRANCH_TABLE: Table = Table::exported_with_omissions(
    "chats",
    CHATS_WITH_BRANCH_EXPORTED_COLUMNS,
    chats_omissions!((
        "continue_at",
        "this device's scheduled continuation after a usage limit reset",
    )),
    Unchanged,
)
.legacy_export_order(54);

const CHATS_WITH_ATTENTION_TABLE: Table = Table::exported_with_omissions(
    "chats",
    CHATS_WITH_BRANCH_EXPORTED_COLUMNS,
    chats_omissions!(
        (
            "continue_at",
            "this device's scheduled continuation after a usage limit reset"
        ),
        (
            "attention_dismissed_through",
            "which turn this device's person has acted on"
        ),
    ),
    Unchanged,
)
.legacy_export_order(54);

/// With the number that tells an older copy of a Chat from a current one.
pub(crate) const CHATS_WITH_BINDING_TABLE: Table = Table::exported_with_omissions(
    "chats",
    CHATS_WITH_BRANCH_EXPORTED_COLUMNS,
    chats_omissions!(
        (
            "continue_at",
            "this device's scheduled continuation after a usage limit reset"
        ),
        (
            "attention_dismissed_through",
            "which turn this device's person has acted on"
        ),
        (
            "binding",
            "how often this device changed the Chat's program"
        ),
    ),
    Unchanged,
)
.legacy_export_order(54);

const CHAT_TURNS_WITH_BRANCH_TABLE: Table = Table::exported(
    "chat_turns",
    CHAT_TURNS_WITH_BRANCH_EXPORTED_COLUMNS,
    Unchanged,
)
.legacy_export_order(60);

const CHAT_TURNS_WITH_HARNESS_TABLE: Table = Table::exported(
    "chat_turns",
    "id, chat_id, position, native_turn_id, state, detail, problem, problem_resets_at, ending, started_at, ended_at, origin_by, origin_sub_agent, branch_point_id, harness, native_session_id, model",
    Unchanged,
)
.legacy_export_order(60);

const CHAT_SESSIONS_WITH_HARNESS_TABLE: Table = Table::exported_with_omissions(
    "chat_sessions",
    "id, chat_id, position, native_session_id, origin, started_at, harness",
    &[(
        "codex_account",
        "the Codex profile ID and label belong to this device",
    )],
    Unchanged,
)
.legacy_export_order(59);
pub(crate) const STORAGE: Storage = Storage {
    baseline: &[
    Table::omitted(
        "chat_changes",
        "a change feed the interface polls, not content",
        Unchanged,
    ),
    Table::exported(
        "chat_interactions",
        "id, chat_id, position, turn_id, sub_agent_id, kind, tool_id, native_request_id, prompt, reason, state, response, asked_at, resolved_at",
        Unchanged,
    ).legacy_export_order(64),
    Table::omitted(
        "chat_link_observations",
        "device-local write-link observation log materialized into Chat and sub-agent links",
        Unchanged,
    ),
    Table::exported(
        "chat_link_suppressions",
        "chat_id, kind, target_id",
        Unchanged,
    ).legacy_export_order(57),
    Table::exported("chat_links", "chat_id, kind, target_id", Unchanged).legacy_export_order(55),
    Table::exported(
        "chat_messages",
        "id, chat_id, position, role, text, complete, turn_id, sub_agent_id, created_at, editing, requires_link_context, note, queue_position, native_sub_agent_run_id",
        Unchanged,
    ).legacy_export_order(61),
    Table::exported(
        "chat_notices",
        "id, chat_id, position, text, from_harness, created_at, sub_agents_stopped",
        Unchanged,
    ).legacy_export_order(65),
    Table::omitted(
        "chat_record_writes",
        "bookkeeping for crediting CLI writes to Chat Turns and sub-agents",
        Unchanged,
    ),
    Table::exported(
        "chat_sessions",
        "id, chat_id, position, native_session_id, origin, started_at",
        Unchanged,
    ).legacy_export_order(59),
    Table::exported(
        "chat_sub_agent_link_suppressions",
        "chat_id, sub_agent_id, ticket_id",
        Unchanged,
    ).legacy_export_order(58),
    Table::exported(
        "chat_sub_agent_links",
        "chat_id, sub_agent_id, ticket_id",
        Unchanged,
    ).legacy_export_order(56),
    Table::exported(
        "chat_submission_attempts",
        "id, chat_id, message_id, intent, delivery, turn_id, detail, decision, recorded_at",
        Unchanged,
    ).legacy_export_order(62),
    Table::exported(
        "chat_tools",
        "id, chat_id, position, turn_id, sub_agent_id, name, input, state, output, output_truncated, started_at",
        Unchanged,
    ).legacy_export_order(63),
    Table::exported(
        "chat_turns",
        "id, chat_id, position, native_turn_id, state, detail, problem, problem_resets_at, ending, started_at, ended_at, origin_by, origin_sub_agent",
        Unchanged,
    ).legacy_export_order(60),
    CHATS_BASELINE_TABLE,
    ],
    migrations: &[
        Migration {
            id: "chats.cover-chat-tools-chat-index",
            requires: &[],
            apply: |transaction| {
                transaction.execute_batch(
                    "DROP INDEX IF EXISTS chat_tools_chat;
                     CREATE INDEX chat_tools_chat
                         ON chat_tools(chat_id, position, id, sub_agent_id, state);",
                )?;
                Ok(())
            },
            tables: &[],
        },
        Migration {
            id: "chats.continue-after-usage-limit",
            requires: &[],
            apply: |transaction| add_column_if_missing(transaction, "chats", "continue_at", "TEXT"),
            tables: &[CHATS_WITH_CONTINUE_TABLE],
        },
        Migration {
            id: "chats.branch-from-earlier-message",
            requires: &["chats.continue-after-usage-limit"],
            apply: |transaction| {
                add_column_if_missing(transaction, "chat_turns", "branch_point_id", "TEXT")?;
                add_column_if_missing(transaction, "chats", "continued_from_chat_id", "TEXT")?;
                add_column_if_missing(transaction, "chats", "continued_from_message_id", "TEXT")
            },
            tables: &[CHATS_WITH_BRANCH_TABLE, CHAT_TURNS_WITH_BRANCH_TABLE],
        },
        Migration {
            id: "chats.dismiss-turn-attention",
            requires: &["chats.branch-from-earlier-message"],
            apply: |transaction| {
                add_column_if_missing(transaction, "chats", "attention_dismissed_through", "INTEGER NOT NULL DEFAULT 0")
            },
            tables: &[CHATS_WITH_ATTENTION_TABLE],
        },
        Migration {
            id: "chats.turn-harness",
            requires: &["chats.branch-from-earlier-message"],
            // No Chat has changed Harness yet, so filling from the Chat is exact. The
            // session of an old Turn is unknown and stays empty.
            apply: |transaction| {
                add_column_if_missing(transaction, "chat_sessions", "harness", "TEXT NOT NULL DEFAULT ''")?;
                add_column_if_missing(transaction, "chat_turns", "harness", "TEXT NOT NULL DEFAULT ''")?;
                add_column_if_missing(transaction, "chat_turns", "native_session_id", "TEXT")?;
                add_column_if_missing(transaction, "chat_turns", "model", "TEXT")?;
                add_column_if_missing(transaction, "chat_sessions", "codex_account", "TEXT")?;
                transaction.execute_batch(
                    "UPDATE chat_sessions SET (harness, codex_account) = (SELECT harness, codex_account FROM chats WHERE id = chat_id) WHERE harness = '';
                     UPDATE chat_turns SET harness = (SELECT harness FROM chats WHERE id = chat_id) WHERE harness = '';",
                )?;
                Ok(())
            },
            tables: &[CHAT_SESSIONS_WITH_HARNESS_TABLE, CHAT_TURNS_WITH_HARNESS_TABLE],
        },
    ],
};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::write_scope::{self, request_outcome, save_outcome};
use crate::{Error, Workspace};

pub(crate) mod attachments;
pub use attachments::{
    ChatAttachment, ChatAttachmentContent, ChatAttachmentPreview, SelectedChatFile,
};
pub(crate) mod artifacts;
pub(crate) mod auto_link;
pub(crate) use credit::migrate as migrate_credit;
pub(crate) mod credit;
pub use credit::{
    ChatPlannedWrite, ChatPlannedWriteKind, ChatWriteCredit, TicketWriteCredits, TicketWritingAgent,
};
pub(crate) mod addressing;
pub(crate) mod files;
pub mod line_comments;
pub(crate) use files::{local_preview_limit, preview_local_bytes};
mod turn_harness;
pub use turn_harness::TurnHarnesses;
mod receipt;
pub mod turn_changes;
pub mod turn_screenshots;
pub use files::{
    ChatArchive, ChatDiffHunk, ChatDiffLine, ChatDiffLineKind, ChatFileDiff, ChatFileDiffKind,
    ChatFilePatch, ChatFilePreviewReceipt, ChatFileRefreshError, ChatGitComparison,
    ChatLocalFilePreview, ChatPatch, ChatRecording, CheckedChatFile, ClickedChatFileConsent,
    GitChanges, GitComparisonScope, PickedLocalFilePreview, RefreshableChatFilePreview,
    ZipPreviewEntry, chat_file_comment_revision, checked_chat_file, preview_clicked_chat_file,
    preview_clicked_chat_file_with_refresh, preview_heic, preview_local_chat_file_with_refresh,
    preview_picked_file, read_zip_entry, read_zip_listing, recorded_diffs,
};
pub(crate) use receipt::{record_note_write, register_receipt_timestamp, writer};

/// The harness and actual folder of the Chat writing through this connection.
/// The Chat this connection writes for, when the CLI prepared one.
pub(crate) fn writer_chat(connection: &Connection) -> Result<Option<String>, Error> {
    Ok(receipt::writer(connection)?.map(|(chat_id, _)| chat_id))
}

pub(crate) fn origin_chat(
    connection: &Connection,
) -> Result<Option<(String, String, bool)>, Error> {
    let Some((chat_id, _)) = receipt::writer(connection)? else {
        return Ok(None);
    };
    Ok(connection
        .query_row(
            // The program writing is the one running the Turn.
            "SELECT COALESCE((SELECT harness FROM chat_turns WHERE chat_id = chats.id AND state = 'active'), harness),
                execution_folder, folder_managed FROM chats WHERE id = ?1",
            [chat_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?)
}

pub(crate) mod ticket_work;
pub use ticket_work::{
    TicketWorkAction, TicketWorkAttempt, TicketWorkReceipt, TicketWorkState, TicketWorkWorker,
};
pub(crate) mod review_handoff;
pub use review_handoff::{ReviewHandoff, ReviewHandoffUnavailable};
pub(crate) mod background_tasks;
pub use background_tasks::{
    BACKGROUND_TASK_OUTPUT_LIMIT, BACKGROUND_TASK_TEXT_LIMIT, BackgroundTaskKind,
    BackgroundTaskState, BackgroundTaskStopper, ChatBackgroundTask, ChatBackgroundTaskRuns,
};
pub(crate) mod handover;
use handover::{Evidence, HandoverDivider, PENDING_OPENING};
pub(crate) mod journal;
mod observation_batch;
pub(crate) mod sub_agents;
pub use observation_batch::{AppliedChatObservations, ChatObservationBatch, ChatRuntimeLoss};
pub use receipt::{ChatReceiptReader, ChatTurnReceipt};
pub use sub_agents::{
    ChatSubAgent, ChatSubAgentRun, ChatSubAgentState, ChatSubAgentStopper, sub_agent_title,
};
pub(crate) mod workflow_guide;
pub use workflow_guide::{
    ChatGuidePreview, ChatInstructionProject, ChatProjectMatch, ChatWorkflowGuide,
    ChatWorkflowGuideStatus, ChatWorkflowGuideView,
};
#[cfg(test)]
mod tests;

/// Stored tool output keeps its last this-many bytes; `ChatTool::output_truncated` marks
/// that the start was dropped. The end is kept because it is where a command reports its
/// outcome.
/// Provisional: to be measured against real sessions.
pub const CHAT_TOOL_OUTPUT_LIMIT: usize = 1024 * 1024;

/// Change entries kept per Chat. A follower whose cursor is older must read a new snapshot.
/// Provisional: to be measured against real sessions.
pub const CHAT_CHANGE_TAIL: usize = 2_000;

/// Characters kept of one stored notice.
pub const CHAT_NOTICE_LIMIT: usize = 2_000;

/// Characters kept of the settings a harness reported as in effect.
pub const CHAT_EFFECTIVE_SETTINGS_LIMIT: usize = 16_000;

/// The latest reset time kept with a failed turn, in seconds since the Unix epoch
/// (the end of year 9999). A value outside `0..=` this is not a time and is dropped.
pub const CHAT_RESET_TIME_MAX: i64 = 253_402_300_799;

/// The environment variable the Chat host sets on a harness process to the Chat's ID.
/// Commands the harness runs inherit it, so the `ticketd` CLI can credit its writes to
/// that Chat (`Workspace::act_for_chat`). It carries only the ID, never a credential.
pub const CHAT_ID_VARIABLE: &str = "TICKETD_CHAT_ID";

/// Holds the path of a Chat's scratchpad for the commands its Agent runs (ADR 0079).
pub const SCRATCHPAD_VARIABLE: &str = "TICKETD_SCRATCHPAD";

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";
const CHANGE_HEAD: &str =
    "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'chat_changes'), 0)";

/// Chat tables are deliberately left without workspace change-token triggers: they
/// change many times a second while a turn streams, and views follow `chat_changes`.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS chats (id TEXT PRIMARY KEY, title TEXT, harness TEXT NOT NULL, execution_folder TEXT NOT NULL, folder_managed INTEGER NOT NULL DEFAULT 0, archived INTEGER NOT NULL DEFAULT 0, trashed INTEGER NOT NULL DEFAULT 0, queue_paused INTEGER NOT NULL DEFAULT 0, effective_settings TEXT, changes_trimmed_through INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT ({NOW}));
         CREATE TABLE IF NOT EXISTS chat_links (chat_id TEXT NOT NULL REFERENCES chats(id), kind TEXT NOT NULL, target_id TEXT NOT NULL, PRIMARY KEY(chat_id, kind, target_id));
         CREATE TABLE IF NOT EXISTS chat_sessions (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, native_session_id TEXT NOT NULL, origin TEXT NOT NULL, started_at TEXT NOT NULL DEFAULT ({NOW}));
         CREATE TABLE IF NOT EXISTS chat_turns (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, native_turn_id TEXT, state TEXT NOT NULL, detail TEXT, problem TEXT, problem_resets_at INTEGER, started_at TEXT NOT NULL DEFAULT ({NOW}), ended_at TEXT);
         CREATE UNIQUE INDEX IF NOT EXISTS chat_turns_active ON chat_turns(chat_id) WHERE state = 'active';
         CREATE TABLE IF NOT EXISTS chat_messages (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, role TEXT NOT NULL, text TEXT NOT NULL, complete INTEGER NOT NULL, turn_id TEXT REFERENCES chat_turns(id), created_at TEXT NOT NULL DEFAULT ({NOW}));
         CREATE TABLE IF NOT EXISTS chat_submission_attempts (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), message_id TEXT NOT NULL REFERENCES chat_messages(id), intent TEXT NOT NULL, delivery TEXT NOT NULL, turn_id TEXT REFERENCES chat_turns(id), detail TEXT, decision TEXT, recorded_at TEXT NOT NULL DEFAULT ({NOW}));
         CREATE INDEX IF NOT EXISTS chat_submission_attempts_message ON chat_submission_attempts(message_id);
         CREATE TABLE IF NOT EXISTS chat_tools (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, turn_id TEXT NOT NULL REFERENCES chat_turns(id), name TEXT NOT NULL, input TEXT NOT NULL, state TEXT NOT NULL, output TEXT, output_truncated INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS chat_interactions (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, turn_id TEXT NOT NULL REFERENCES chat_turns(id), kind TEXT NOT NULL, native_request_id TEXT, prompt TEXT NOT NULL, reason TEXT, state TEXT NOT NULL, response TEXT);
         CREATE TABLE IF NOT EXISTS chat_notices (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, text TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT ({NOW}));
         CREATE TABLE IF NOT EXISTS chat_changes (sequence INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL REFERENCES chats(id), kind TEXT NOT NULL, subject_id TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS chat_changes_chat ON chat_changes(chat_id, sequence);
         CREATE INDEX IF NOT EXISTS chat_sessions_chat ON chat_sessions(chat_id, position);
         CREATE INDEX IF NOT EXISTS chat_turns_chat ON chat_turns(chat_id, position);
         CREATE INDEX IF NOT EXISTS chat_messages_chat ON chat_messages(chat_id, position);
         CREATE INDEX IF NOT EXISTS chat_tools_chat ON chat_tools(chat_id, position);
         CREATE INDEX IF NOT EXISTS chat_interactions_chat ON chat_interactions(chat_id, position);
         CREATE INDEX IF NOT EXISTS chat_notices_chat ON chat_notices(chat_id, position);
         CREATE TABLE IF NOT EXISTS chat_record_writes (chat_id TEXT NOT NULL, activity_id TEXT, history_number INTEGER);
         CREATE INDEX IF NOT EXISTS chat_record_writes_activity ON chat_record_writes(activity_id);
         CREATE INDEX IF NOT EXISTS chat_record_writes_history ON chat_record_writes(history_number);"
    ))?;
    Ok(())
}

/// Format 67: what the person has seen of each Chat, and whether it is muted. Chats
/// that already exist count as seen through their last turn, so upgrading marks
/// nothing unread and announces nothing.
/// Like every migration step it may run again over a schema that already has it.
pub(crate) fn migrate_attention(connection: &Connection) -> Result<(), Error> {
    let has: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chats') WHERE name = 'seen_through')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        connection.execute_batch(
            "ALTER TABLE chats ADD COLUMN seen_through INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE chats ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;
             UPDATE chats SET seen_through = COALESCE((SELECT MAX(position) FROM chat_turns WHERE chat_id = chats.id), 0);",
        )?;
    }
    Ok(())
}

/// Format 68: when each tool call started, so a running step can say how long it has
/// run. Calls recorded before this have no start time and show no clock.
/// Like every migration step it may run again over a schema that already has it.
pub(crate) fn migrate_tool_start(connection: &Connection) -> Result<(), Error> {
    let has: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_tools') WHERE name = 'started_at')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        connection.execute_batch("ALTER TABLE chat_tools ADD COLUMN started_at TEXT;")?;
    }
    Ok(())
}

/// Schema 72: a request keeps when it was asked and resolved, so a turn's time can
/// leave out the time it waited on the person; a notice keeps whether the harness
/// said it, so harness warnings fold with their turn while ticketd's own stay.
pub(crate) fn migrate_request_times(connection: &Connection) -> Result<(), Error> {
    let has = |table: &str, column: &str| -> Result<bool, Error> {
        Ok(connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            params![table, column],
            |row| row.get(0),
        )?)
    };
    if !has("chat_interactions", "asked_at")? {
        connection.execute_batch(
            "ALTER TABLE chat_interactions ADD COLUMN asked_at TEXT;
             ALTER TABLE chat_interactions ADD COLUMN resolved_at TEXT;",
        )?;
    }
    if !has("chat_notices", "from_harness")? {
        connection.execute_batch(
            "ALTER TABLE chat_notices ADD COLUMN from_harness INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Schema 71: Mark as unread is kept apart from an outcome the person has not seen,
/// so a Chat they marked shows the blue dot on the words it had and never reads as
/// a new Failed or Done that would notify.
pub(crate) fn migrate_marked_unread(connection: &Connection) -> Result<(), Error> {
    let has: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chats') WHERE name = 'marked_unread')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        connection.execute_batch(
            "ALTER TABLE chats ADD COLUMN marked_unread INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Schema 70: how far the person has read each Chat's transcript, so its New marker
/// is placed the same way after ticketd restarts. Existing Chats start with nothing
/// read through and place it from their unseen turn, as before.
pub(crate) fn migrate_read_through(connection: &Connection) -> Result<(), Error> {
    let has: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chats') WHERE name = 'read_through')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        connection.execute_batch(
            "ALTER TABLE chats ADD COLUMN read_through TEXT;
             ALTER TABLE chats ADD COLUMN read_through_position INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

/// Schema 69: an approval remembers the tool call it was asked for, so its decision
/// is told on that step and not on whichever step came next.
pub(crate) fn migrate_interaction_tool(connection: &Connection) -> Result<(), Error> {
    let has: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_interactions') WHERE name = 'tool_id')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        connection.execute_batch("ALTER TABLE chat_interactions ADD COLUMN tool_id TEXT;")?;
    }
    Ok(())
}

/// Schema 83: how each turn ended, as the host names it, so nothing has to read it back
/// out of the wording kept in `detail`. Turns recorded before this have none and the
/// host reads their state, detail and problem as it always did.
/// Like every migration step it may run again over a schema that already has it.
pub(crate) fn migrate_turn_ending(connection: &Connection) -> Result<(), Error> {
    let has: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_turns') WHERE name = 'ending')",
        [],
        |row| row.get(0),
    )?;
    if !has {
        connection.execute_batch("ALTER TABLE chat_turns ADD COLUMN ending TEXT;")?;
    }
    Ok(())
}

/// Format 105: every Step and approval records its owner (`sub_agent_id`, see
/// [`ChatOwner`]; `NULL`, the main agent, for everything recorded before) and may have no
/// turn. SQLite cannot drop `NOT NULL` from a column, so both tables are rebuilt with
/// `turn_id` nullable, keeping every row, position and column.
/// Like every migration step it may run again over a schema that already has it.
pub(crate) fn migrate_owner_and_optional_turn(connection: &Connection) -> Result<(), Error> {
    let done: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('chat_tools') WHERE name = 'sub_agent_id')",
        [],
        |row| row.get(0),
    )?;
    if done {
        return Ok(());
    }
    connection.execute_batch(
        "CREATE TABLE chat_tools_new (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, turn_id TEXT REFERENCES chat_turns(id), name TEXT NOT NULL, input TEXT NOT NULL, state TEXT NOT NULL, output TEXT, output_truncated INTEGER NOT NULL DEFAULT 0, started_at TEXT, sub_agent_id TEXT);
         INSERT INTO chat_tools_new (id, chat_id, position, turn_id, name, input, state, output, output_truncated, started_at)
             SELECT id, chat_id, position, turn_id, name, input, state, output, output_truncated, started_at FROM chat_tools;
         DROP TABLE chat_tools;
         ALTER TABLE chat_tools_new RENAME TO chat_tools;
         CREATE INDEX chat_tools_chat ON chat_tools(chat_id, position);
         CREATE TABLE chat_interactions_new (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL REFERENCES chats(id), position INTEGER NOT NULL UNIQUE, turn_id TEXT REFERENCES chat_turns(id), kind TEXT NOT NULL, native_request_id TEXT, prompt TEXT NOT NULL, reason TEXT, state TEXT NOT NULL, response TEXT, tool_id TEXT, asked_at TEXT, resolved_at TEXT, sub_agent_id TEXT);
         INSERT INTO chat_interactions_new (id, chat_id, position, turn_id, kind, native_request_id, prompt, reason, state, response, tool_id, asked_at, resolved_at)
             SELECT id, chat_id, position, turn_id, kind, native_request_id, prompt, reason, state, response, tool_id, asked_at, resolved_at FROM chat_interactions;
         DROP TABLE chat_interactions;
         ALTER TABLE chat_interactions_new RENAME TO chat_interactions;
         CREATE INDEX chat_interactions_chat ON chat_interactions(chat_id, position);",
    )?;
    Ok(())
}

/// Format 126: device-local storage for sub-agent Ticket links, Chat and sub-agent unlink
/// suppressions, monotonic write-link observations, observation bounds on Step windows, and
/// Chat silent link change sequence tracking.
/// Like every migration step it may run again over a schema that already has it.
pub(crate) fn migrate_autonomous_linking(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_sub_agent_links (
             chat_id TEXT NOT NULL REFERENCES chats(id),
             sub_agent_id TEXT NOT NULL,
             ticket_id TEXT NOT NULL REFERENCES tickets(id),
             PRIMARY KEY (chat_id, sub_agent_id, ticket_id)
         );
         CREATE INDEX IF NOT EXISTS chat_sub_agent_links_ticket
             ON chat_sub_agent_links(ticket_id, chat_id, sub_agent_id);
         CREATE TABLE IF NOT EXISTS chat_link_suppressions (
             chat_id TEXT NOT NULL REFERENCES chats(id),
             kind TEXT NOT NULL,
             target_id TEXT NOT NULL,
             PRIMARY KEY (chat_id, kind, target_id)
         );
         CREATE TABLE IF NOT EXISTS chat_sub_agent_link_suppressions (
             chat_id TEXT NOT NULL REFERENCES chats(id),
             sub_agent_id TEXT NOT NULL,
             ticket_id TEXT NOT NULL,
             PRIMARY KEY (chat_id, sub_agent_id, ticket_id)
         );
         CREATE TABLE IF NOT EXISTS chat_link_observations (
             seq INTEGER PRIMARY KEY AUTOINCREMENT,
             chat_id TEXT NOT NULL REFERENCES chats(id),
             call_id TEXT,
             action TEXT NOT NULL,
             kind TEXT NOT NULL,
             target_id TEXT NOT NULL,
             target_reference TEXT,
             in_plan_batch INTEGER NOT NULL DEFAULT 0,
             plan_id TEXT,
             source TEXT NOT NULL,
             resolved INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS chat_link_observations_pending
             ON chat_link_observations(chat_id, resolved, seq);",
    )?;
    crate::format::add_column_if_missing(
        connection,
        "chats",
        "silent_link_change_seq",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    crate::format::add_column_if_missing(
        connection,
        "chat_step_windows",
        "link_obs_start",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    crate::format::add_column_if_missing(
        connection,
        "chat_step_windows",
        "link_obs_end",
        "INTEGER",
    )?;
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatLinkKind {
    Project,
    Ticket,
    Document,
    Plan,
}

/// A reference from a Chat to a record by its stable ID. The record does not own the Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLink {
    pub kind: ChatLinkKind,
    pub id: String,
}

/// What a linked record is called now. Read on request and never stored with the Chat,
/// so a reference built from it cannot go stale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLinkedRecord {
    pub kind: ChatLinkKind,
    pub id: String,
    /// The Ticket reference (`T-KQ43`); only tickets have one.
    pub reference: Option<String>,
    /// A ticket title, Document heading, project name, or Plan name, cut to 200 characters.
    pub title: String,
    pub trashed: bool,
}

/// A Ticket as a Chat list row needs it, with its current status and bounded title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatListTicket {
    pub id: String,
    pub reference: String,
    pub title: String,
    pub status: crate::Status,
    pub project_status: Option<crate::ProjectStatusRef>,
}

/// Which agent scope an explicit `ticketd chat link`, `unlink`, or `links` call targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatLinkScope {
    Chat,
    SubAgent,
}

/// A target supplied to `Workspace::cli_chat_link` or `Workspace::cli_chat_unlink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatLinkTarget {
    Ticket(String),
    Plan(String),
    Document(String),
    Project(String),
}

impl ChatLinkTarget {
    /// The link kind this target selects.
    pub fn kind(&self) -> ChatLinkKind {
        match self {
            Self::Ticket(_) => ChatLinkKind::Ticket,
            Self::Plan(_) => ChatLinkKind::Plan,
            Self::Document(_) => ChatLinkKind::Document,
            Self::Project(_) => ChatLinkKind::Project,
        }
    }

    fn raw(&self) -> &str {
        match self {
            Self::Ticket(value)
            | Self::Plan(value)
            | Self::Document(value)
            | Self::Project(value) => value,
        }
    }
}

/// Structured result of `Workspace::cli_chat_link` and `Workspace::cli_chat_unlink`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliChatLinkResult {
    pub scope: ChatLinkScope,
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_agent_id: Option<String>,
    pub kind: ChatLinkKind,
    pub id: String,
    pub reference: Option<String>,
    pub changed: bool,
}

/// Structured result of `Workspace::cli_chat_links`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliChatLinksResult {
    pub scope: ChatLinkScope,
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_agent_id: Option<String>,
    pub links: Vec<ChatLinkedRecord>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A Ticket linked to one sub-agent of a Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubAgentLinkedTicket {
    pub id: String,
    pub reference: String,
    pub title: String,
    pub status: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub trashed: bool,
}

/// A non-trashed Chat sub-agent linked to a Ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketLinkedSubAgent {
    pub chat_id: String,
    pub sub_agent_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewChat {
    pub title: Option<String>,
    /// The harness the Chat starts on, as the host names it. Each Turn keeps its own, so the
    /// Chat can move to another one and its history still says who did what.
    pub harness: String,
    pub execution_folder: String,
    /// Whether ticketd created the execution folder for this Chat.
    pub folder_managed: bool,
    #[serde(default)]
    pub links: Vec<ChatLink>,
}

/// Parameters for creating a Chat branched from an earlier message.
pub struct NewBranchChat<'a> {
    pub chat: NewChat,
    pub source_chat_id: &'a str,
    pub source_message_id: &'a str,
    pub forked_native_session_id: Option<&'a str>,
    pub codex_account: Option<&'a CodexAccount>,
    pub effective_settings: Option<&'a str>,
    pub worktree_id: Option<Uuid>,
}

/// Device-local account identity with the label used when the Chat was created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexAccount {
    pub id: Uuid,
    pub name: String,
    /// Profile-specific proof for verifying a fresh sign-in after a backup restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<String>,
}

/// Option IDs the person requested for the first session, including explicit defaults.
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct ChatStartPicks<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub permission: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_account: Option<&'a CodexAccount>,
}

/// The settings a person picked for a Chat that no session has run with yet.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UnusedStartPicks {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
}

pub enum ChatCreationReplay {
    Exact(Chat),
    /// A saved request from before the requested settings were recorded.
    Legacy(Chat),
}

fn no_dismissed_turn(position: &i64) -> bool {
    *position == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub title: Option<String>,
    /// An explicit title is displayed verbatim, without the first-message title rules.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub title_is_custom: bool,
    pub harness: String,
    pub execution_folder: String,
    pub folder_managed: bool,
    pub archived: bool,
    pub trashed: bool,
    /// Set by Stop: the host must not dispatch queued input until it is cleared.
    pub queue_paused: bool,
    /// The settings the harness last reported as in effect, as the host recorded them.
    pub effective_settings: Option<String>,
    /// The latest recorded harness-session identity. Its presence does not mean the
    /// harness can still resume it.
    pub native_session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_account: Option<CodexAccount>,
    pub links: Vec<ChatLink>,
    /// The turn last recorded as active. The host owns whether a process is behind it.
    pub active_turn: Option<ChatTurn>,
    /// The position of the last ended turn the person has seen: a turn that ended at a
    /// later position is unseen.
    pub seen_through: i64,
    /// The latest turn whose attention the person explicitly dismissed.
    #[serde(default, skip_serializing_if = "no_dismissed_turn")]
    pub attention_dismissed_through: i64,
    /// The last record of the transcript that was in view in a focused window: the
    /// New marker goes after it. `None` until the person has read any.
    pub read_through: Option<String>,
    /// The person marked the Chat unread. It reads as unread until it is next seen,
    /// without making its last outcome unseen.
    pub marked_unread: bool,
    /// The person turned this Chat's notifications off.
    pub muted: bool,
    /// Kept at the top of the active Chats list on this device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The native IDs of the sub-agents that lost contact and that the next message has not
    /// told the harness about yet: ticketd holds a note for it. Empty when there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restart_notice: Vec<String>,
    /// RFC 3339 UTC time when the person asked ticketd to continue this Chat after a
    /// usage limit resets. Device-local and cleared on cancel, send, Stop, Trash, claim,
    /// or backup restore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continue_at: Option<String>,
    /// When this Chat branched from an earlier message in another Chat, that Chat's ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_from_chat_id: Option<String>,
    /// The edited message ID in `continued_from_chat_id` that this Chat branched from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_from_message_id: Option<String>,
    pub created_at: String,
}

impl Chat {
    /// Whether `turn` ended and the person has not seen it since.
    pub fn unseen(&self, turn: &ChatTurn) -> bool {
        turn.state != ChatTurnState::Active && turn.position > self.seen_through
    }
}

/// A Chat as the Chat list and overview read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatSummary {
    pub chat: Chat,
    /// The other Chats outside the trash that work in the same folder ("Chats in this
    /// folder"), Active ones first, each most recently changed first.
    pub folder_chats: Vec<FolderChat>,
}

/// Another Chat working in a Chat's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FolderChat {
    pub id: String,
    pub title: Option<String>,
    pub archived: bool,
    pub trashed: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatListFilter {
    Active,
    Archived,
    Trashed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSessionOrigin {
    New,
    NativeResume,
    /// An explicit resume of the same Chat in a fresh harness session.
    FreshSession,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSession {
    pub id: String,
    pub position: i64,
    pub native_session_id: String,
    pub origin: ChatSessionOrigin,
    pub started_at: String,
    /// The Harness whose session this is.
    #[serde(default)]
    pub harness: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSubmissionIntent {
    NewTurn,
    Steer,
}

/// How the host selected an input for submission.
pub enum ChatDispatch<'a> {
    Direct(ChatSubmissionIntent),
    Queued(ChatSubmissionIntent),
    Resend,
    Automation(&'a str),
}

/// The host must settle the attempt as unsent if its restart note could not be kept.
pub struct ChatDispatchReceipt {
    pub message: ChatMessage,
    pub note: Result<(), Error>,
    pub connector_outcomes: Vec<(String, String)>,
}

/// What is known about whether the harness received a submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDelivery {
    /// Recorded before transport: the harness may or may not have received it.
    Possible,
    /// Known not to have reached the harness; the input is queued again.
    NotDelivered,
    /// The harness refused it; the input is queued again.
    Rejected,
    Acknowledged,
    /// Contact was lost after a possible submission. Never resubmitted automatically.
    Uncertain,
}

/// What the person decided about a submission whose delivery stayed uncertain. The
/// attempt keeps `Uncertain`: a decision is not an observation of what the harness got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatDeliveryDecision {
    /// Sent again as a new submission, recorded as a later attempt.
    Resent,
    /// Set aside; it is never sent again.
    Discarded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSubmissionAttempt {
    pub id: String,
    pub intent: ChatSubmissionIntent,
    pub delivery: ChatDelivery,
    /// The turn observed processing this submission, when the harness correlated one.
    pub turn_id: Option<String>,
    pub detail: Option<String>,
    pub decision: Option<ChatDeliveryDecision>,
    pub recorded_at: String,
}

impl ChatSubmissionAttempt {
    /// The harness acknowledged the submission or correlated a turn with it.
    pub fn received(&self) -> bool {
        self.delivery == ChatDelivery::Acknowledged || self.turn_id.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub position: i64,
    pub role: ChatRole,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<ChatAttachment>,
    /// False for assistant text still streaming or cut short by a crash.
    pub complete: bool,
    pub turn_id: Option<String>,
    /// The lane this message belongs to, whether the agent replied or the person wrote.
    #[serde(default)]
    pub owner: ChatOwner,
    /// The harness run that received a direct message, independent of the Main Chat turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_sub_agent_run_id: Option<String>,
    /// Main Chat input with no submission that may have reached the harness.
    pub queued: bool,
    /// Waits for the person to send it: a handover left it unsent. Never with `queued`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    /// Kept for draft recovery and excluded from dispatch while the edit is held.
    #[serde(default)]
    pub editing: bool,
    /// User input needs linked-record context before dispatch.
    #[serde(default)]
    pub requires_link_context: bool,
    /// What ticketd added to this message for the harness, besides the person's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<ChatMessageNote>,
    pub attempts: Vec<ChatSubmissionAttempt>,
    pub created_at: String,
    /// The Chat changed hands with this message, so the history says so before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover: Option<Box<HandoverDivider>>,
}

/// Evidence for a message sent to a sub-agent, which never enters the Main Chat queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatSubAgentInputOutcome {
    Accepted {
        native_run_id: String,
    },
    /// The harness reported this input's run only after it ended.
    AcceptedEnded {
        native_run_id: String,
        state: ChatSubAgentState,
        stopped_by: Option<ChatSubAgentStopper>,
        detail: Option<String>,
    },
    NotSent,
    Uncertain,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What ticketd told the harness along with a message, kept as it was said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessageNote {
    pub kind: ChatMessageNoteKind,
    /// The native IDs of the sub-agents it is about.
    pub sub_agents: Vec<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    /// The native IDs of the background tasks it is about. A note that tells both says
    /// `LostSubAgents` and names both lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub background_tasks: Vec<String>,
    /// Exactly the text that was added.
    pub text: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatMessageNoteKind {
    /// Sub-agents lost contact when ticketd quit.
    LostSubAgents,
    /// Background tasks lost contact when ticketd quit (and no sub-agent did).
    LostBackgroundTasks,
    /// This Chat branched from an earlier message, so working-folder files may have changed.
    BranchedFilesChanged,
}

/// Where a Chat branched from a message runs: the Harness and account of the work it
/// continues, which need not be the ones the source Chat uses now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatBranchHome {
    pub harness: String,
    pub codex_account: Option<CodexAccount>,
}

/// How an earlier turn-starting user message can branch into a new Chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatBranchTarget {
    /// First turn-starting message of an unbranched session: start fresh with the same setup.
    NewSession { on: ChatBranchHome },
    /// Fork the preceding turn's native session inclusively through that turn's cut point.
    Fork {
        session: String,
        up_to: String,
        on: ChatBranchHome,
    },
}

/// A saved request can outlive its queued message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatInputReceipt {
    pub id: String,
    pub message: Option<ChatMessage>,
}

/// The held messages a queued edit replaces and its complete set of links.
#[derive(Debug, Clone)]
pub struct ChatQueueEdit {
    pub replaces: Vec<String>,
    pub links: Vec<ChatLink>,
}

/// Links to add when saving input, or a queued edit that also consumes held messages.
#[derive(Debug)]
pub enum ChatInputChange {
    Link(Vec<ChatLink>),
    Edit(ChatQueueEdit),
}

impl ChatInputReceipt {
    pub fn into_message(self) -> Result<ChatMessage, Error> {
        self.message
            .ok_or_else(|| invalid("saved input is missing"))
    }
}

/// Where user input stands, read from all of its attempts and the person's decisions
/// together. Everything that asks "is it queued" or "does it await a decision" asks
/// this, so a decision is never lost when a later observation arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatInputStanding {
    /// Nothing may have reached the harness and nothing is undecided: it is in the queue.
    Queued,
    /// A submission was handed over and nothing is known about it yet.
    Sending,
    /// The harness acknowledged a submission or correlated a turn with one.
    Delivered,
    /// A submission may or may not have arrived, and either the person has not decided
    /// or the resend they asked for was not accepted. Never sent without their request.
    AwaitsDecision,
    /// The person set it aside. It is never queued or sent again, whatever is observed
    /// about its attempts afterwards.
    SetAside,
}

impl ChatMessage {
    /// Where this input stands, given whether the host holds it to send as soon as its
    /// session opens (`held`): input the person sent that waits only for that is being
    /// sent, not in their queue. Holding it changes no other standing, so a decision
    /// or a delivery is never hidden, and storage still keeps it queued until a
    /// submission is recorded.
    pub fn standing_while(&self, held: bool) -> ChatInputStanding {
        match self.standing() {
            ChatInputStanding::Queued if held => ChatInputStanding::Sending,
            standing => standing,
        }
    }

    /// Where this input stands in storage. Meaningful for user input only.
    pub fn standing(&self) -> ChatInputStanding {
        let attempts = &self.attempts;
        if attempts.iter().any(ChatSubmissionAttempt::received) {
            return ChatInputStanding::Delivered;
        }
        let discarded = Some(ChatDeliveryDecision::Discarded);
        if attempts.iter().any(|attempt| attempt.decision == discarded) {
            return ChatInputStanding::SetAside;
        }
        // Nothing is queued while any submission is still in flight.
        if attempts
            .iter()
            .any(|attempt| attempt.delivery == ChatDelivery::Possible)
        {
            return ChatInputStanding::Sending;
        }
        match attempts.last().map(|attempt| attempt.delivery) {
            None => ChatInputStanding::Queued,
            Some(ChatDelivery::Possible) => ChatInputStanding::Sending,
            Some(ChatDelivery::Acknowledged) => ChatInputStanding::Delivered,
            Some(ChatDelivery::Uncertain) => ChatInputStanding::AwaitsDecision,
            // A resend that was not accepted settles nothing about the attempt before it.
            Some(ChatDelivery::NotDelivered | ChatDelivery::Rejected) => {
                if self.open_question().is_some() {
                    ChatInputStanding::AwaitsDecision
                } else {
                    ChatInputStanding::Queued
                }
            }
        }
    }

    /// The latest attempt whose delivery is still unknown.
    pub fn open_question(&self) -> Option<&ChatSubmissionAttempt> {
        self.attempts
            .iter()
            .rev()
            .find(|attempt| attempt.delivery == ChatDelivery::Uncertain && !attempt.received())
    }

    /// A submission may or may not have arrived and what happens next is the person's
    /// decision: they have not made one, or the resend they asked for was not accepted.
    pub fn awaits_decision(&self) -> bool {
        self.role == ChatRole::User && self.standing() == ChatInputStanding::AwaitsDecision
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatTurnState {
    Active,
    Completed,
    Failed,
    Interrupted,
    /// Contact was lost while the turn was active; its outcome was not observed.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub id: String,
    pub position: i64,
    /// The Harness that ran it.
    #[serde(default)]
    pub harness: String,
    /// The name of the model that answered it, as the host reported it when the Turn
    /// ended. A Turn that has none is never given one from saved settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub native_turn_id: Option<String>,
    pub state: ChatTurnState,
    pub detail: Option<String>,
    /// The kind of failure, as the host names it, when the turn ended with one.
    pub problem: Option<String>,
    /// When the provider said the limit behind the failure resets, in seconds since
    /// the Unix epoch. `None` when it did not say.
    pub problem_resets_at: Option<i64>,
    /// How the turn ended, as the host names it (format 83). The core keeps the key
    /// and decides nothing from it; `None` on a turn recorded before it existed or
    /// still active.
    #[serde(default)]
    pub ending: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    /// Who started the turn when the person did not (format 105): the harness resuming
    /// the main agent by itself, or ticketd waking it. `None`: the person's message did.
    #[serde(default)]
    pub origin: Option<ChatTurnOrigin>,
    /// Inclusive native branch cut point for this turn when the harness supplies one
    /// beyond `native_turn_id` (for Claude Code, the turn's last non-sidechain chain UUID).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_point_id: Option<String>,
}

/// Who started a turn the person did not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTurnOrigin {
    pub by: ChatTurnStarter,
    /// The native ID of the sub-agent whose finish it follows, when that is known.
    pub sub_agent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatTurnStarter {
    /// The harness resumed the main agent by itself.
    Harness,
    /// ticketd sent the message that woke it after a sub-agent finished.
    Ticketd,
    /// ticketd continued the Chat after a usage limit reset, as the person asked.
    TicketdContinue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatToolState {
    Running,
    Completed,
    Failed,
    /// The person declined it when the harness asked, so it never ran.
    Declined,
    Unknown,
}

/// Which agent a Step or an approval belongs to (format 105).
///
/// Every Step and approval has exactly one owner: the Chat's main agent, or one
/// sub-agent the Chat's harness started. A sub-agent is identified inside its Chat by the
/// harness's native ID (Claude's task ID, Codex's child thread ID, Antigravity's child
/// conversation ID). The core keeps that ID as given and decides nothing from it; the
/// sub-agent record keyed by (Chat, native ID) is a later addition.
///
/// Stored as one nullable column, `sub_agent_id`, on `chat_tools` and `chat_interactions`:
/// `NULL` is the main agent, so all data from before format 105 is the main agent's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatOwner {
    #[default]
    Main,
    SubAgent {
        /// The harness's native ID of the sub-agent, unique within the Chat.
        native_id: String,
    },
}

impl ChatOwner {
    /// The value of the `sub_agent_id` column: `None` for the main agent.
    fn column(&self) -> Option<&str> {
        match self {
            ChatOwner::Main => None,
            ChatOwner::SubAgent { native_id } => Some(native_id),
        }
    }

    fn from_column(native_id: Option<String>) -> Self {
        native_id.map_or(ChatOwner::Main, |native_id| ChatOwner::SubAgent {
            native_id,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatTool {
    pub id: String,
    pub position: i64,
    /// The turn the Step ran in. `None` when no turn owns it: a sub-agent's Step outside
    /// the main agent's turns (format 105).
    #[serde(default)]
    pub turn_id: Option<String>,
    /// The agent that ran the Step.
    #[serde(default)]
    pub owner: ChatOwner,
    pub name: String,
    pub input: String,
    pub state: ChatToolState,
    pub output: Option<String>,
    pub output_truncated: bool,
    /// When the host first recorded the call. `None` for calls recorded before
    /// ticketd kept it.
    pub started_at: Option<String>,
}

/// The latest persisted context tool record for a Chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatContextRecord {
    pub input: String,
    pub position: i64,
    /// The `chats.silent_link_change_seq` snapshot captured when this context was read.
    /// `None` for legacy records written before the boundary was recorded.
    pub silent_link_seq: Option<i64>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatInteractionKind {
    Approval,
    ConnectorApproval,
    Question,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatInteractionState {
    Pending,
    Answered,
    Expired,
}

/// History of an approval request or question. It is never authority to answer one;
/// only the host's live request registry can do that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatInteraction {
    pub id: String,
    pub position: i64,
    /// The turn the request arrived in; `None` when no turn owns it (format 105).
    #[serde(default)]
    pub turn_id: Option<String>,
    /// The agent that asked.
    #[serde(default)]
    pub owner: ChatOwner,
    pub kind: ChatInteractionKind,
    pub native_request_id: Option<String>,
    /// For an approval, what would run or change; for a question, its text.
    pub prompt: String,
    /// Why the harness asks for an approval, apart from `prompt`. Cut to
    /// `CHAT_NOTICE_LIMIT` characters.
    pub reason: Option<String>,
    pub state: ChatInteractionState,
    pub response: Option<String>,
    /// For an approval, the tool call it was asked for, when the harness said.
    pub tool_id: Option<String>,
    /// When it was asked and when it was answered or expired. `None` for requests
    /// recorded before ticketd kept them.
    #[serde(default)]
    pub asked_at: Option<String>,
    #[serde(default)]
    pub resolved_at: Option<String>,
}

/// Changes listed for one turn at most; a turn that made more shows the first ones.
pub const CHAT_AGENT_CHANGES_LIMIT: usize = 50;

/// The name of the tool record that keeps a Turn's `ChatAgentChange` values as JSON.
pub const AGENT_CHANGES_RECORD_NAME: &str = "ticketd changes";

/// Characters of an Activity shown as its excerpt.
const CHAT_AGENT_EXCERPT_LIMIT: usize = 140;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A change the Chat's agent made in ticketd, through the CLI under its agent name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatAgentChange {
    /// A ticket moved from one status to another.
    Status {
        reference: String,
        title: String,
        from: String,
        to: String,
        /// The Project's own words for them; absent for a built-in status.
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_project_status: Option<crate::ProjectStatusRef>,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_project_status: Option<crate::ProjectStatusRef>,
    },
    /// An Activity posted on a ticket.
    Update { reference: String, excerpt: String },
    /// Notes added to one board; `beside`: next to notes the person had changed.
    NotesAdded {
        board_id: String,
        note_ids: Vec<String>,
        beside: bool,
    },
    /// Notes of one board rewritten in place, each with the text it had.
    NotesRewritten {
        board_id: String,
        notes: Vec<RewrittenNote>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A note's text before and after the agent's rewrite, for Restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewrittenNote {
    pub id: String,
    pub before: String,
    pub after: String,
    /// Who the earlier text was by.
    pub mark: crate::NoteMark,
}

/// Something the host observed that belongs to no other record: a harness warning, a
/// retry, traffic it could not interpret. Text is cut to `CHAT_NOTICE_LIMIT` characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatNotice {
    pub id: String,
    pub position: i64,
    pub text: String,
    pub created_at: String,
    /// Said by the harness (a warning, a retry), not by ticketd.
    #[serde(default)]
    pub from_harness: bool,
    /// For the note that the person stopped sub-agents while no turn ran: how many.
    #[serde(default)]
    pub sub_agents_stopped: Option<i64>,
}

/// One entry of a Chat's history, ordered by `position`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ChatItem {
    Session(ChatSession),
    Message(ChatMessage),
    Turn(ChatTurn),
    Tool(ChatTool),
    Interaction(ChatInteraction),
    Notice(ChatNotice),
    /// One run of a sub-agent, where it began in the Chat's history.
    SubAgentRun(ChatSubAgentRun),
}

impl ChatItem {
    pub fn id(&self) -> &str {
        match self {
            Self::Session(item) => &item.id,
            Self::Message(item) => &item.id,
            Self::Turn(item) => &item.id,
            Self::Tool(item) => &item.id,
            Self::Interaction(item) => &item.id,
            Self::Notice(item) => &item.id,
            Self::SubAgentRun(item) => &item.id,
        }
    }

    pub fn position(&self) -> i64 {
        match self {
            Self::Session(item) => item.position,
            Self::Message(item) => item.position,
            Self::Turn(item) => item.position,
            Self::Tool(item) => item.position,
            Self::Interaction(item) => item.position,
            Self::Notice(item) => item.position,
            Self::SubAgentRun(item) => item.position,
        }
    }
}

/// Something the host observed from the harness. Record only what was actually seen:
/// acknowledgment, correlated processing and a terminal outcome are separate facts.
/// IDs are chosen by the host; repeating an observation leaves the record as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "observation", rename_all = "snake_case")]
pub enum ChatObservation {
    SubmissionNotDelivered {
        attempt_id: String,
        detail: Option<String>,
    },
    SubmissionRejected {
        attempt_id: String,
        detail: Option<String>,
    },
    SubmissionAcknowledged {
        attempt_id: String,
    },
    /// Delivery cannot be determined. The input is kept and never resubmitted.
    SubmissionUncertain {
        attempt_id: String,
        detail: Option<String>,
    },
    /// The harness correlated a turn with this submission.
    SubmissionProcessing {
        attempt_id: String,
        turn_id: String,
    },
    TurnStarted {
        turn_id: String,
        native_turn_id: Option<String>,
        /// Who started it when the person did not.
        #[serde(default)]
        origin: Option<ChatTurnOrigin>,
        /// The Harness that runs it. Saved entries of an older version have none, and
        /// then the Chat's is right.
        #[serde(default)]
        harness: Option<String>,
        /// The native session it runs in, when the runtime knows it already.
        #[serde(default)]
        native_session_id: Option<String>,
    },
    /// `state` is the terminal outcome; `Active` is refused.
    TurnEnded {
        turn_id: String,
        state: ChatTurnState,
        detail: Option<String>,
        /// The kind of failure, as the host names it.
        problem: Option<String>,
        /// When the provider said the limit behind the failure resets, in seconds
        /// since the Unix epoch. Kept only within `0..=CHAT_RESET_TIME_MAX`.
        #[serde(default)]
        problem_resets_at: Option<i64>,
        /// How the turn ended, as the host names it; kept as given.
        #[serde(default)]
        ending: Option<String>,
    },
    /// The name of the model that answered the Turn, told right before it ends.
    TurnModel {
        turn_id: String,
        model: String,
    },
    /// Updates the turn's latest inclusive branch point (e.g. Claude Code chain UUID).
    TurnBranchPoint {
        turn_id: String,
        branch_point_id: String,
    },
    /// Keep the record changes credited to an ended Turn with its transcript.
    CaptureAgentChanges {
        turn_id: String,
    },
    SessionIdentified {
        native_session_id: String,
        origin: ChatSessionOrigin,
        /// The Harness whose session it is; `None` is the Chat's.
        #[serde(default)]
        harness: Option<String>,
        /// The Turns of the runtime that reported it: those with no session yet ran in it.
        #[serde(default)]
        turns: Vec<String>,
    },
    EffectiveSettings {
        settings: String,
    },
    /// A full assistant message or a legacy checkpoint: replaces what was stored.
    AssistantText {
        message_id: String,
        /// The turn it was said in, when one was active. Must be this Chat's.
        #[serde(default)]
        turn_id: Option<String>,
        /// The agent that said it. An existing message keeps the owner it was recorded with.
        #[serde(default)]
        owner: ChatOwner,
        text: String,
        complete: bool,
    },
    /// A streamed checkpoint appends text at the accepted UTF-8 byte position.
    AssistantTextAppend {
        message_id: String,
        /// The Turn it was said in. Must be this Chat's.
        turn_id: String,
        offset: usize,
        text: String,
    },
    Tool {
        tool_id: String,
        /// The turn the Step belongs to, when one does. Must be this Chat's.
        #[serde(default)]
        turn_id: Option<String>,
        /// The agent that ran it. An existing record keeps the owner it was recorded with.
        #[serde(default)]
        owner: ChatOwner,
        name: String,
        input: String,
        state: ChatToolState,
        output: Option<String>,
    },
    /// The Step `tool_id` (recorded before this, or in the same batch) runs a shell command.
    /// Writes the Chat's agents commit while it runs may be its owner's (see
    /// `ChatWriteCredit`); `writes` is what the plain `ticketd` calls it names would write.
    ShellStep {
        tool_id: String,
        #[serde(default)]
        writes: Vec<ChatPlannedWrite>,
    },
    /// Records the `chats.silent_link_change_seq` captured when the context tool `tool_id`
    /// was read, so native resume compares against causal link state rather than async drain position.
    LinkContextRecorded {
        tool_id: String,
        silent_link_seq: i64,
    },
    InteractionRequested {
        interaction_id: String,
        /// The turn it arrived in, when one does. Must be this Chat's.
        #[serde(default)]
        turn_id: Option<String>,
        /// The agent that asked.
        #[serde(default)]
        owner: ChatOwner,
        kind: ChatInteractionKind,
        native_request_id: Option<String>,
        prompt: String,
        /// Cut to `CHAT_NOTICE_LIMIT` characters when stored.
        reason: Option<String>,
        /// For an approval, the tool call it is about, when the harness said.
        tool_id: Option<String>,
    },
    /// A sub-agent started or was resumed: a run begins. The first sighting makes its
    /// record; a resume (a new `native_run_id`) adds a run to it.
    SubAgentStarted {
        /// The harness's ID for the sub-agent, unique within the Chat.
        native_id: String,
        /// The native ID of the sub-agent that started it; `None` for the main agent.
        #[serde(default)]
        parent: Option<String>,
        /// The Step (a tool record of this Chat) that started it.
        #[serde(default)]
        tool_id: Option<String>,
        /// The turn the run began in, when one was active. Must be this Chat's.
        #[serde(default)]
        turn_id: Option<String>,
        #[serde(default)]
        native_run_id: Option<String>,
        #[serde(default)]
        background: bool,
        /// A JSON object of what the harness said (`description`, `subagent_type`,
        /// `prompt`, `model`), merged over what is kept.
        payload: String,
    },
    /// More is known of a sub-agent: its words, or that it runs in the background.
    /// Ignored for a sub-agent never seen, and for a run an earlier one than the latest.
    SubAgentUpdated {
        native_id: String,
        #[serde(default)]
        native_run_id: Option<String>,
        #[serde(default)]
        background: Option<bool>,
        #[serde(default)]
        payload: Option<String>,
    },
    /// A run ended. `state` is anything but `Running`. Ignored when the run already ended
    /// or an earlier run than the latest is meant.
    SubAgentEnded {
        native_id: String,
        #[serde(default)]
        native_run_id: Option<String>,
        state: ChatSubAgentState,
        #[serde(default)]
        stopped_by: Option<ChatSubAgentStopper>,
        #[serde(default)]
        stop_reason: Option<String>,
        /// What the harness said went wrong, for a run that failed.
        #[serde(default)]
        detail: Option<String>,
    },
    /// Settles delivery in the same order as the Harness's other observations.
    SubAgentInputSettled {
        native_id: String,
        attempt_id: String,
        outcome: ChatSubAgentInputOutcome,
        /// Present only when a caller needs the committed answer to this settlement.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reply_id: Option<String>,
    },
    /// A background task started, or a task ID came back with a newer `run_id` (which
    /// replaces the old run). The same run again changes nothing but what was unknown; a
    /// run the task already left behind is ignored.
    BackgroundTaskStarted {
        /// The harness's ID for the task, unique within the Chat.
        native_id: String,
        #[serde(default)]
        run_id: Option<String>,
        kind: BackgroundTaskKind,
        /// The native ID of the owning sub-agent; `None` for the Main Chat.
        #[serde(default)]
        owner: Option<String>,
        /// The Step that started it.
        #[serde(default)]
        tool_id: Option<String>,
        /// The turn it began in, when one was active. Must be this Chat's.
        #[serde(default)]
        turn_id: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        output_file: Option<String>,
    },
    /// More is known of a task; only the fields given apply. Ignored for a task never
    /// seen and for a run the task left behind.
    BackgroundTaskUpdated {
        native_id: String,
        #[serde(default)]
        run_id: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default)]
        tool_id: Option<String>,
        #[serde(default)]
        output_file: Option<String>,
    },
    /// Output text, appended in order. Only the last `BACKGROUND_TASK_OUTPUT_LIMIT` bytes
    /// are kept; the count of everything appended is kept too.
    BackgroundTaskOutput {
        native_id: String,
        #[serde(default)]
        run_id: Option<String>,
        text: String,
        /// Bytes of this run's output that came before `text` and were dropped before
        /// they were written; they still count toward the run's total.
        #[serde(default)]
        dropped_bytes: u64,
    },
    /// A task ended; `state` is anything but `Running`. The first end settles it: a later
    /// one (or one of an older run) is ignored, as is one for a task never seen.
    BackgroundTaskEnded {
        native_id: String,
        #[serde(default)]
        run_id: Option<String>,
        state: BackgroundTaskState,
        /// Kept for `Stopped` only.
        #[serde(default)]
        stopped_by: Option<BackgroundTaskStopper>,
        #[serde(default)]
        stop_reason: Option<String>,
        #[serde(default)]
        summary: Option<String>,
        /// What the harness said went wrong, for a task that failed.
        #[serde(default)]
        detail: Option<String>,
        /// The exit code the harness reported.
        #[serde(default)]
        exit_code: Option<i32>,
        #[serde(default)]
        output_file: Option<String>,
    },
    /// `state` is `Answered` or `Expired`.
    InteractionResolved {
        interaction_id: String,
        state: ChatInteractionState,
        response: Option<String>,
    },
    Notice {
        notice_id: String,
        text: String,
        /// Said by the harness rather than by ticketd.
        #[serde(default)]
        from_harness: bool,
    },
    /// The person stopped `count` sub-agents while no turn ran. A note of its own so the
    /// Chat says so where the turn's stop would have been.
    SubAgentsStopped {
        notice_id: String,
        count: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatHistoryPage {
    /// Oldest first.
    pub items: Vec<ChatItem>,
    /// Whether older history exists before the first item.
    pub earlier: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatSnapshot {
    pub chat: Chat,
    /// The change sequence this snapshot includes; follow with `chat_changes` after it.
    pub sequence: i64,
    /// The latest history, oldest first.
    pub items: Vec<ChatItem>,
    pub earlier: bool,
    /// Every sub-agent of the Chat, oldest first, whatever part of the history `items`
    /// holds: a row in the history names one whose record is older than the page.
    #[serde(default)]
    pub sub_agents: Vec<ChatSubAgent>,
    /// Every background task of the Chat, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub background_tasks: Vec<ChatBackgroundTask>,
    /// The Harness of every Turn, also of those older than `items`.
    #[serde(default)]
    pub turn_harnesses: TurnHarnesses,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
// A change carries one record and lives only while a view applies it; boxing the Chat
// would cost every reader a deref for no measurable saving.
#[allow(clippy::large_enum_variant)]
pub enum ChatRecord {
    Chat(Chat),
    Item(ChatItem),
    /// A sub-agent and its runs. It is not an entry of the Chat's history (each run is);
    /// a follower is told when the record changed.
    SubAgent(ChatSubAgent),
    /// A background task; like a sub-agent record it is not a history entry.
    BackgroundTask(ChatBackgroundTask),
}

/// The current state of a record that changed, at the sequence of its latest change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatChange {
    pub sequence: i64,
    pub record: ChatRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatCatchUp {
    Changes {
        /// Ordered by sequence; a record that changed several times appears once.
        changes: Vec<ChatChange>,
        /// The cursor for the next read.
        sequence: i64,
        more: bool,
    },
    /// The cursor cannot be served; read a new snapshot.
    Resync,
}

fn name<T: Serialize>(value: T) -> Result<String, Error> {
    Ok(match serde_json::to_value(value)? {
        Value::String(name) => name,
        other => other.to_string(),
    })
}

pub(crate) fn named<T: DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    serde_json::from_value(Value::String(row.get(index)?)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Chat(message.into())
}

/// Appends a change entry and returns its sequence, which also orders new history items.
pub(crate) fn log(
    connection: &Connection,
    chat_id: &str,
    kind: &str,
    subject: &str,
) -> Result<i64, Error> {
    connection
        .prepare_cached("INSERT INTO chat_changes (chat_id, kind, subject_id) VALUES (?1, ?2, ?3)")?
        .execute(params![chat_id, kind, subject])?;
    Ok(connection.last_insert_rowid())
}

pub(crate) fn trim(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    let (min_seq, max_seq): (Option<i64>, Option<i64>) = connection
        .prepare_cached(
            "SELECT (SELECT sequence FROM chat_changes WHERE chat_id = ?1 ORDER BY sequence ASC LIMIT 1),
                    (SELECT sequence FROM chat_changes WHERE chat_id = ?1 ORDER BY sequence DESC LIMIT 1)",
        )?
        .query_row([chat_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let (Some(min_seq), Some(max_seq)) = (min_seq, max_seq) else {
        return Ok(());
    };
    if max_seq.saturating_sub(min_seq) < CHAT_CHANGE_TAIL as i64 {
        return Ok(());
    }
    let cut: Option<i64> = connection
        .prepare_cached(
            "SELECT sequence FROM chat_changes WHERE chat_id = ?1 ORDER BY sequence DESC LIMIT 1 OFFSET ?2",
        )?
        .query_row(params![chat_id, CHAT_CHANGE_TAIL as i64], |row| row.get(0))
        .optional()?;
    if let Some(cut) = cut {
        connection
            .prepare_cached("DELETE FROM chat_changes WHERE chat_id = ?1 AND sequence <= ?2")?
            .execute(params![chat_id, cut])?;
        advance_change_floor(connection, chat_id, cut)?;
    }
    Ok(())
}

fn advance_change_floor(connection: &Connection, chat_id: &str, cut: i64) -> Result<(), Error> {
    connection
        .prepare_cached(
            "UPDATE chats SET changes_trimmed_through = MAX(changes_trimmed_through, ?2) WHERE id = ?1",
        )?
        .execute(params![chat_id, cut])?;
    Ok(())
}

pub(crate) fn record_silent_link_change_seq(
    connection: &Connection,
    chat_id: &str,
    seq: i64,
) -> Result<(), Error> {
    connection
        .prepare_cached(
            "UPDATE chats SET silent_link_change_seq = MAX(silent_link_change_seq, ?2) WHERE id = ?1",
        )?
        .execute(params![chat_id, seq])?;
    Ok(())
}

fn head(connection: &Connection) -> Result<i64, Error> {
    Ok(connection
        .prepare_cached(CHANGE_HEAD)?
        .query_row([], |row| row.get(0))?)
}

fn turn_from_row(row: &Row<'_>) -> rusqlite::Result<ChatTurn> {
    Ok(ChatTurn {
        model: row.get(14)?,
        id: row.get(0)?,
        position: row.get(1)?,
        native_turn_id: row.get(2)?,
        state: named(row, 3)?,
        detail: row.get(4)?,
        started_at: row.get(5)?,
        ended_at: row.get(6)?,
        problem: row.get(7)?,
        problem_resets_at: row.get(8)?,
        ending: row.get(9)?,
        origin: row
            .get::<_, Option<String>>(10)?
            .map(|by| {
                Ok::<_, rusqlite::Error>(ChatTurnOrigin {
                    by: serde_json::from_value(serde_json::Value::String(by)).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            10,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?,
                    sub_agent: row.get(11)?,
                })
            })
            .transpose()?,
        branch_point_id: row.get(12)?,
        harness: row.get(13)?,
    })
}

/// A Turn's own columns, for `FROM chat_turns`, in the order [`turn_from_row`] reads them.
const TURN_COLUMNS: &str = "id, position, native_turn_id, state, detail, started_at, ended_at, problem, problem_resets_at, ending, origin_by, origin_sub_agent, branch_point_id, harness, model";

/// The active Turn of each of these Chats, a JSON list of IDs, by Chat.
fn active_turns(
    connection: &Connection,
    chat_ids: &str,
) -> Result<HashMap<String, ChatTurn>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {TURN_COLUMNS}, chat_id FROM chat_turns
          WHERE chat_id IN (SELECT value FROM json_each(?1)) AND state = 'active'"
    ))?;
    let turns = statement.query_map([chat_ids], |row| {
        Ok((row.get("chat_id")?, turn_from_row(row)?))
    })?;
    Ok(turns.collect::<Result<_, _>>()?)
}

/// A Chat's own columns, for `FROM chats`, in the order [`chat_from_row`] reads them.
const CHAT_COLUMNS: &str = "id, title, harness, execution_folder, folder_managed, archived, trashed, queue_paused, created_at, effective_settings,
    (SELECT s.native_session_id FROM chat_sessions s
        LEFT JOIN chat_session_participants p ON p.session_id = s.id
        WHERE s.chat_id = chats.id AND s.harness = chats.harness
          AND json_extract(s.codex_account, '$.id') IS json_extract(chats.codex_account, '$.id')
          AND p.participant IS (SELECT participant FROM chat_participants WHERE chat_id = chats.id)
          AND s.position > COALESCE((SELECT h.sessions_through FROM chat_handovers h
              WHERE h.chat_id = chats.id AND h.settled_at IS NULL), 0)
        ORDER BY s.position DESC LIMIT 1),
    seen_through, muted, read_through, marked_unread, restart_notice, title_is_custom, pinned, codex_account, continue_at,
    continued_from_chat_id, continued_from_message_id, attention_dismissed_through";

/// A Chat from [`CHAT_COLUMNS`], without its links and active turn.
fn chat_from_row(row: &Row<'_>) -> rusqlite::Result<Chat> {
    Ok(Chat {
        id: row.get(0)?,
        title: row.get(1)?,
        harness: row.get(2)?,
        execution_folder: row.get(3)?,
        folder_managed: row.get(4)?,
        archived: row.get(5)?,
        trashed: row.get(6)?,
        queue_paused: row.get(7)?,
        created_at: row.get(8)?,
        effective_settings: row.get(9)?,
        native_session_id: row.get(10)?,
        seen_through: row.get(11)?,
        muted: row.get(12)?,
        read_through: row.get(13)?,
        marked_unread: row.get(14)?,
        restart_notice: row
            .get::<_, Option<String>>(15)?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default(),
        title_is_custom: row.get(16)?,
        pinned: row.get(17)?,
        codex_account: row
            .get::<_, Option<String>>(18)?
            .map(|value| {
                serde_json::from_str(&value).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        18,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })
            })
            .transpose()?,
        continue_at: row.get(19)?,
        continued_from_chat_id: row.get(20)?,
        continued_from_message_id: row.get(21)?,
        attention_dismissed_through: row.get(22)?,
        links: Vec::new(),
        active_turn: None,
    })
}

/// Which Chats a list shows, as SQL over `chats`. A Chat owned by an Automation run is
/// reached from its run, not from a list. One of a Workflow step shows in the list.
fn list_scope(filter: ChatListFilter) -> &'static str {
    match filter {
        ChatListFilter::Active => {
            "trashed = 0 AND archived = 0 AND (automation_run_id IS NULL
               OR automation_run_id IN (SELECT run_id FROM workflow_step_runs
                   UNION ALL SELECT run_id FROM plan_report_runs))"
        }
        ChatListFilter::Archived => {
            "trashed = 0 AND archived = 1 AND (automation_run_id IS NULL
               OR automation_run_id IN (SELECT run_id FROM workflow_step_runs
                   UNION ALL SELECT run_id FROM plan_report_runs))"
        }
        ChatListFilter::Trashed => {
            "trashed = 1 AND (automation_run_id IS NULL
               OR automation_run_id IN (SELECT run_id FROM workflow_step_runs
                   UNION ALL SELECT run_id FROM plan_report_runs))"
        }
    }
}

/// Most recently changed first.
const LIST_ORDER: &str =
    "(SELECT MAX(sequence) FROM chat_changes WHERE chat_id = chats.id) DESC, id";

const FOLDER_PEER_COLUMNS: &str = "id, title, archived, trashed";
const FOLDER_PEER_SCOPE: &str = "trashed = 0 AND automation_run_id IS NULL";

fn folder_peer_from_row(row: &Row<'_>) -> rusqlite::Result<FolderChat> {
    Ok(FolderChat {
        id: row.get(0)?,
        title: row.get(1)?,
        archived: row.get(2)?,
        trashed: row.get(3)?,
    })
}

fn chat_list_order(filter: ChatListFilter) -> String {
    match filter {
        ChatListFilter::Active => format!("pinned DESC, {LIST_ORDER}"),
        ChatListFilter::Archived | ChatListFilter::Trashed => LIST_ORDER.to_owned(),
    }
}

macro_rules! unsent_chat_input {
    () => {
        "m.role = 'user' AND m.sub_agent_id IS NULL
    AND NOT EXISTS (
        SELECT 1 FROM chat_submission_attempts a WHERE a.message_id = m.id
        AND (a.delivery IN ('possible', 'acknowledged', 'uncertain')
             OR a.turn_id IS NOT NULL OR a.decision = 'discarded')
    )"
    };
}

/// Saved input that is not yet part of the conversation: nothing says it may have
/// reached a Harness. It may be queued or held.
pub(crate) const UNSENT_CHAT_INPUT: &str = unsent_chat_input!();

/// Saved input that waits to be sent by itself, including an original being edited.
/// Held input is not: only the person sends it.
pub(crate) const QUEUED_CHAT_INPUT: &str = concat!(
    unsent_chat_input!(),
    " AND NOT EXISTS (SELECT 1 FROM chat_held_messages held WHERE held.message_id = m.id)"
);

fn queue_positions(connection: &Connection, chat_id: &str) -> Result<Vec<(String, i64)>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT id, COALESCE(queue_position, position) AS queue_order
         FROM chat_messages m WHERE chat_id = ?1 AND {QUEUED_CHAT_INPUT}
           AND NOT {PENDING_OPENING}
         ORDER BY queue_order, position"
    ))?;
    let rows = statement.query_map([chat_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(super) fn ensure_chat_exists(connection: &Connection, id: &str) -> Result<(), Error> {
    let exists: bool = connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM chats WHERE id = ?1)")?
        .query_row([id], |row| row.get(0))?;
    if !exists {
        return Err(Error::ChatNotFound(id.to_owned()));
    }
    Ok(())
}

fn hydrate_chat_list(connection: &Connection, chats: &mut [Chat]) -> Result<(), Error> {
    if chats.is_empty() {
        return Ok(());
    }
    let ids = serde_json::to_string(&chats.iter().map(|chat| &chat.id).collect::<Vec<_>>())?;
    let mut links: HashMap<String, Vec<ChatLink>> = HashMap::new();
    let mut statement = connection.prepare_cached(
        "SELECT chat_id, kind, target_id FROM chat_links WHERE chat_id IN (SELECT value FROM json_each(?1)) ORDER BY rowid",
    )?;
    for link in statement.query_map([&ids], |row| {
        Ok((
            row.get::<_, String>(0)?,
            ChatLink {
                kind: named(row, 1)?,
                id: row.get(2)?,
            },
        ))
    })? {
        let (chat_id, link) = link?;
        links.entry(chat_id).or_default().push(link);
    }
    let mut turns = active_turns(connection, &ids)?;
    for chat in chats.iter_mut() {
        chat.links = links.remove(&chat.id).unwrap_or_default();
        chat.active_turn = turns.remove(&chat.id);
    }
    auto_link::resolve_summaries_links_in_memory(connection, chats)?;
    Ok(())
}

fn read_chat(connection: &Connection, id: &str) -> Result<Chat, Error> {
    let mut chat = connection
        .prepare_cached(&format!("SELECT {CHAT_COLUMNS} FROM chats WHERE id = ?1"))?
        .query_row([id], chat_from_row)
        .optional()?
        .ok_or_else(|| Error::ChatNotFound(id.to_owned()))?;
    let mut statement = connection.prepare_cached(
        "SELECT kind, target_id FROM chat_links WHERE chat_id = ?1 ORDER BY rowid",
    )?;
    chat.links = statement
        .query_map([id], |row| {
            Ok(ChatLink {
                kind: named(row, 0)?,
                id: row.get(1)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    auto_link::resolve_chat_links_in_memory(connection, id, &mut chat.links)?;
    chat.active_turn = connection
        .prepare_cached(&format!(
            "SELECT {TURN_COLUMNS} FROM chat_turns WHERE chat_id = ?1 AND state = 'active'"
        ))?
        .query_row([id], turn_from_row)
        .optional()?;
    Ok(chat)
}

fn read_chat_linked_records(
    connection: &Connection,
    links: &[ChatLink],
) -> Result<Vec<ChatLinkedRecord>, Error> {
    if links.is_empty() {
        return Ok(Vec::new());
    }
    let mut by_kind: HashMap<ChatLinkKind, Vec<&str>> = HashMap::new();
    for link in links {
        by_kind.entry(link.kind).or_default().push(link.id.as_str());
    }
    let mut loaded: HashMap<(ChatLinkKind, String), (Option<String>, String, bool)> =
        HashMap::new();
    for (kind, targets) in by_kind {
        let sql = format!(
            "SELECT id, reference, title, trashed FROM ({} WHERE id IN (SELECT value FROM json_each(?1)))",
            match kind {
                ChatLinkKind::Project => {
                    "SELECT id, NULL AS reference, substr(name, 1, 200) AS title, 0 AS trashed FROM projects"
                        .to_owned()
                }
                ChatLinkKind::Ticket => {
                    "SELECT id, reference, substr(title, 1, 200) AS title, trashed FROM tickets"
                        .to_owned()
                }
                ChatLinkKind::Document => format!(
                    "SELECT d.id, NULL AS reference, {} AS title, d.trashed FROM documents d",
                    crate::documents::HEADING
                ),
                ChatLinkKind::Plan => {
                    "SELECT id, NULL AS reference, substr(name, 1, 200) AS title, 0 AS trashed FROM plans"
                        .to_owned()
                }
            }
        );
        let json = serde_json::to_string(&targets)?;
        let mut statement = connection.prepare_cached(&sql)?;
        for row in statement.query_map([&json], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get(1)?, row.get(2)?, row.get(3)?),
            ))
        })? {
            let (target_id, fields) = row?;
            loaded.insert((kind, target_id), fields);
        }
    }
    let mut records = Vec::with_capacity(links.len());
    for link in links {
        // Linked records are trashed, never deleted; a missing one has nothing to show.
        if let Some((reference, title, trashed)) = loaded.remove(&(link.kind, link.id.clone())) {
            records.push(ChatLinkedRecord {
                kind: link.kind,
                id: link.id.clone(),
                reference,
                title,
                trashed,
            });
        }
    }
    Ok(records)
}

fn waiting_message(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<Option<ChatMessage>, Error> {
    let message = if owned(connection, "chat_messages", chat_id, message_id)? {
        read_message(connection, message_id)?
    } else {
        None
    };
    Ok(message.filter(|message| message.queued || message.held))
}

/// Whether the message is queued or held in its Chat.
pub(crate) fn input_is_waiting(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<bool, Error> {
    Ok(waiting_message(connection, chat_id, message_id)?.is_some())
}

/// Remove a queued or held message in the caller's write.
pub(crate) fn withdraw_waiting_input(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<bool, Error> {
    let Some(message) = waiting_message(connection, chat_id, message_id)? else {
        return Ok(false);
    };
    crate::design_messages::taken_back(connection, message_id)?;
    delete_user_input(connection, message_id)?;
    let position = log(connection, chat_id, "chat", chat_id)?;
    if message.editing {
        advance_change_floor(connection, chat_id, position)?;
    }
    trim(connection, chat_id)?;
    Ok(true)
}

/// The text and files of a saved message, as they are.
pub(crate) fn saved_message(
    connection: &Connection,
    message_id: &str,
) -> Result<Option<(String, Vec<ChatAttachmentContent>)>, Error> {
    let text: Option<String> = connection
        .prepare_cached("SELECT text FROM chat_messages WHERE id = ?1")?
        .query_row([message_id], |row| row.get(0))
        .optional()?;
    text.map(|text| Ok((text, attachments::contents(connection, message_id)?)))
        .transpose()
}

fn read_message(connection: &Connection, id: &str) -> Result<Option<ChatMessage>, Error> {
    let message = connection
        .prepare_cached(
            "SELECT id, position, role, text, complete, turn_id, created_at, editing, requires_link_context, sub_agent_id, note, native_sub_agent_run_id FROM chat_messages WHERE id = ?1",
        )?
        .query_row([id], message_from_row)
        .optional()?;
    let Some(mut message) = message else {
        return Ok(None);
    };
    if message.role == ChatRole::User {
        message.attachments = attachments::list(connection, id)?;
        message.handover = handover::dividers(connection, &[id])?.remove(id);
    }
    let mut statement = connection.prepare_cached(
        "SELECT id, intent, delivery, turn_id, detail, recorded_at, decision FROM chat_submission_attempts WHERE message_id = ?1 ORDER BY rowid",
    )?;
    message.attempts = statement
        .query_map([id], |row| attempt_from_row(row, 0))?
        .collect::<Result<_, _>>()?;
    let waiting = message.role == ChatRole::User
        && message.owner == ChatOwner::Main
        && message.standing() == ChatInputStanding::Queued
        && handover::pending_openings(connection, &[id])?.is_empty();
    message.held = waiting && !handover::held_ids(connection, &[id])?.is_empty();
    message.queued = waiting && !message.held;
    Ok(Some(message))
}

fn tool_from_row(row: &Row<'_>) -> rusqlite::Result<ChatTool> {
    Ok(ChatTool {
        id: row.get(0)?,
        position: row.get(1)?,
        turn_id: row.get(2)?,
        name: row.get(3)?,
        input: row.get(4)?,
        state: named(row, 5)?,
        output: row.get(6)?,
        output_truncated: row.get(7)?,
        started_at: row.get(8)?,
        owner: ChatOwner::from_column(row.get(9)?),
    })
}

fn read_item(connection: &Connection, kind: &str, id: &str) -> Result<Option<ChatItem>, Error> {
    Ok(match kind {
        // A held message is not history, so it cannot be picked as something said.
        "message" => read_message(connection, id)?
            .filter(|message| !message.held)
            .map(ChatItem::Message),
        "turn" => connection
            .query_row(
                &format!("SELECT {TURN_COLUMNS} FROM chat_turns WHERE id = ?1"),
                [id],
                turn_from_row,
            )
            .optional()?
            .map(ChatItem::Turn),
        "session" => connection
            .query_row(
                "SELECT id, position, native_session_id, origin, started_at, harness FROM chat_sessions WHERE id = ?1",
                [id],
                |row| {
                    Ok(ChatSession {
                        id: row.get(0)?,
                        position: row.get(1)?,
                        native_session_id: row.get(2)?,
                        origin: named(row, 3)?,
                        started_at: row.get(4)?,
                        harness: row.get(5)?,
                    })
                },
            )
            .optional()?
            .map(ChatItem::Session),
        "tool" => connection
            .query_row(
                "SELECT id, position, turn_id, name, input, state, output, output_truncated, started_at, sub_agent_id FROM chat_tools WHERE id = ?1",
                [id],
                tool_from_row,
            )
            .optional()?
            .map(ChatItem::Tool),
        "interaction" => connection
            .query_row(
                "SELECT id, position, turn_id, kind, native_request_id, prompt, state, response, reason, tool_id, asked_at, resolved_at, sub_agent_id FROM chat_interactions WHERE id = ?1",
                [id],
                |row| {
                    Ok(ChatInteraction {
                        id: row.get(0)?,
                        position: row.get(1)?,
                        turn_id: row.get(2)?,
                        kind: named(row, 3)?,
                        native_request_id: row.get(4)?,
                        prompt: row.get(5)?,
                        state: named(row, 6)?,
                        response: row.get(7)?,
                        reason: row.get(8)?,
                        tool_id: row.get(9)?,
                        asked_at: row.get(10)?,
                        resolved_at: row.get(11)?,
                        owner: ChatOwner::from_column(row.get(12)?),
                    })
                },
            )
            .optional()?
            .map(ChatItem::Interaction),
        "notice" => connection
            .query_row(
                "SELECT id, position, text, created_at, from_harness, sub_agents_stopped FROM chat_notices WHERE id = ?1",
                [id],
                |row| {
                    Ok(ChatNotice {
                        id: row.get(0)?,
                        position: row.get(1)?,
                        text: row.get(2)?,
                        created_at: row.get(3)?,
                        from_harness: row.get(4)?,
                        sub_agents_stopped: row.get(5)?,
                    })
                },
            )
            .optional()?
            .map(ChatItem::Notice),
        "sub_agent_run" => sub_agents::read_run(connection, id)?.map(ChatItem::SubAgentRun),
        _ => None,
    })
}

fn message_from_row(row: &Row<'_>) -> rusqlite::Result<ChatMessage> {
    Ok(ChatMessage {
        id: row.get(0)?,
        position: row.get(1)?,
        role: named(row, 2)?,
        text: row.get(3)?,
        attachments: Vec::new(),
        complete: row.get(4)?,
        turn_id: row.get(5)?,
        created_at: row.get(6)?,
        queued: false,
        held: false,
        editing: row.get(7)?,
        requires_link_context: row.get(8)?,
        owner: ChatOwner::from_column(row.get(9)?),
        native_sub_agent_run_id: row.get(11)?,
        note: row
            .get::<_, Option<String>>(10)?
            .and_then(|text| serde_json::from_str(&text).ok()),
        attempts: Vec::new(),
        handover: None,
    })
}

fn attempt_from_row(row: &Row<'_>, offset: usize) -> rusqlite::Result<ChatSubmissionAttempt> {
    Ok(ChatSubmissionAttempt {
        id: row.get(offset)?,
        intent: named(row, offset + 1)?,
        delivery: named(row, offset + 2)?,
        turn_id: row.get(offset + 3)?,
        detail: row.get(offset + 4)?,
        recorded_at: row.get(offset + 5)?,
        decision: row
            .get::<_, Option<String>>(offset + 6)?
            .map(|_| named(row, offset + 6))
            .transpose()?,
    })
}

fn read_items(
    connection: &Connection,
    subjects: &[(&str, &str)],
) -> Result<HashMap<(String, String), ChatItem>, Error> {
    let mut by_kind: HashMap<&str, Vec<&str>> = HashMap::new();
    for &(kind, id) in subjects {
        by_kind.entry(kind).or_default().push(id);
    }
    let mut found = HashMap::with_capacity(subjects.len());
    if let Some(ids) = by_kind.remove("message") {
        let json = serde_json::to_string(&ids)?;
        let mut statement = connection.prepare_cached(
            "SELECT id, position, role, text, complete, turn_id, created_at, editing,
                    requires_link_context, sub_agent_id, note, native_sub_agent_run_id
             FROM chat_messages WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut messages: HashMap<String, ChatMessage> = statement
            .query_map([&json], message_from_row)?
            .map(|row| row.map(|msg| (msg.id.clone(), msg)))
            .collect::<Result<_, _>>()?;
        let hidden = [
            handover::pending_openings(connection, &ids)?,
            handover::held_ids(connection, &ids)?,
        ];
        for id in hidden.iter().flatten() {
            messages.remove(id);
        }
        if !messages.is_empty() {
            let user_ids: Vec<&str> = messages
                .values()
                .filter(|msg| msg.role == ChatRole::User)
                .map(|msg| msg.id.as_str())
                .collect();
            if !user_ids.is_empty() {
                let user_json = serde_json::to_string(&user_ids)?;
                let dividers = handover::dividers(connection, &user_ids)?;
                let mut att_stmt = connection.prepare_cached(
                    "SELECT message_id, id, name, media_type FROM chat_attachments
                     WHERE message_id IN (SELECT value FROM json_each(?1))
                     ORDER BY message_id, position",
                )?;
                for row in att_stmt.query_map([&user_json], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        ChatAttachment {
                            id: row.get(1)?,
                            name: row.get(2)?,
                            media_type: row.get(3)?,
                        },
                    ))
                })? {
                    let (msg_id, attachment) = row?;
                    if let Some(msg) = messages.get_mut(&msg_id) {
                        msg.attachments.push(attachment);
                    }
                }
                for (msg_id, divider) in dividers {
                    if let Some(msg) = messages.get_mut(&msg_id) {
                        msg.handover = Some(divider);
                    }
                }
            }
            let mut att_stmt = connection.prepare_cached(
                "SELECT message_id, id, intent, delivery, turn_id, detail, recorded_at, decision
                 FROM chat_submission_attempts
                 WHERE message_id IN (SELECT value FROM json_each(?1))
                 ORDER BY message_id, rowid",
            )?;
            for row in att_stmt.query_map([&json], |row| {
                Ok((row.get::<_, String>(0)?, attempt_from_row(row, 1)?))
            })? {
                let (msg_id, attempt) = row?;
                if let Some(msg) = messages.get_mut(&msg_id) {
                    msg.attempts.push(attempt);
                }
            }
            for (id, mut msg) in messages {
                msg.queued = msg.role == ChatRole::User
                    && msg.owner == ChatOwner::Main
                    && msg.standing() == ChatInputStanding::Queued;
                found.insert(("message".to_owned(), id), ChatItem::Message(msg));
            }
        }
    }
    if let Some(ids) = by_kind.remove("turn") {
        let json = serde_json::to_string(&ids)?;
        let mut statement = connection.prepare_cached(&format!(
            "SELECT {TURN_COLUMNS} FROM chat_turns WHERE id IN (SELECT value FROM json_each(?1))"
        ))?;
        for row in statement.query_map([&json], turn_from_row)? {
            let turn = row?;
            found.insert(("turn".to_owned(), turn.id.clone()), ChatItem::Turn(turn));
        }
    }
    if let Some(ids) = by_kind.remove("session") {
        let json = serde_json::to_string(&ids)?;
        let mut statement = connection.prepare_cached(
            "SELECT id, position, native_session_id, origin, started_at, harness FROM chat_sessions
             WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        for row in statement.query_map([&json], |row| {
            Ok(ChatSession {
                id: row.get(0)?,
                position: row.get(1)?,
                native_session_id: row.get(2)?,
                origin: named(row, 3)?,
                started_at: row.get(4)?,
                harness: row.get(5)?,
            })
        })? {
            let session = row?;
            found.insert(
                ("session".to_owned(), session.id.clone()),
                ChatItem::Session(session),
            );
        }
    }
    if let Some(ids) = by_kind.remove("tool") {
        let json = serde_json::to_string(&ids)?;
        let mut statement = connection.prepare_cached(
            "SELECT id, position, turn_id, name, input, state, output, output_truncated,
                    started_at, sub_agent_id
             FROM chat_tools WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        for row in statement.query_map([&json], tool_from_row)? {
            let tool = row?;
            found.insert(("tool".to_owned(), tool.id.clone()), ChatItem::Tool(tool));
        }
    }
    if let Some(ids) = by_kind.remove("interaction") {
        let json = serde_json::to_string(&ids)?;
        let mut statement = connection.prepare_cached(
            "SELECT id, position, turn_id, kind, native_request_id, prompt, state, response,
                    reason, tool_id, asked_at, resolved_at, sub_agent_id
             FROM chat_interactions WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        for row in statement.query_map([&json], |row| {
            Ok(ChatInteraction {
                id: row.get(0)?,
                position: row.get(1)?,
                turn_id: row.get(2)?,
                kind: named(row, 3)?,
                native_request_id: row.get(4)?,
                prompt: row.get(5)?,
                state: named(row, 6)?,
                response: row.get(7)?,
                reason: row.get(8)?,
                tool_id: row.get(9)?,
                asked_at: row.get(10)?,
                resolved_at: row.get(11)?,
                owner: ChatOwner::from_column(row.get(12)?),
            })
        })? {
            let interaction = row?;
            found.insert(
                ("interaction".to_owned(), interaction.id.clone()),
                ChatItem::Interaction(interaction),
            );
        }
    }
    if let Some(ids) = by_kind.remove("notice") {
        let json = serde_json::to_string(&ids)?;
        let mut statement = connection.prepare_cached(
            "SELECT id, position, text, created_at, from_harness, sub_agents_stopped
             FROM chat_notices WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        for row in statement.query_map([&json], |row| {
            Ok(ChatNotice {
                id: row.get(0)?,
                position: row.get(1)?,
                text: row.get(2)?,
                created_at: row.get(3)?,
                from_harness: row.get(4)?,
                sub_agents_stopped: row.get(5)?,
            })
        })? {
            let notice = row?;
            found.insert(
                ("notice".to_owned(), notice.id.clone()),
                ChatItem::Notice(notice),
            );
        }
    }
    if let Some(ids) = by_kind.remove("sub_agent_run") {
        for run in sub_agents::read_runs_by_ids(connection, &ids)? {
            found.insert(
                ("sub_agent_run".to_owned(), run.id.clone()),
                ChatItem::SubAgentRun(run),
            );
        }
    }
    Ok(found)
}

fn read_history(
    connection: &Connection,
    chat_id: &str,
    first: i64,
    before: i64,
    limit: Option<usize>,
) -> Result<ChatHistoryPage, Error> {
    // Each table is limited on its own: SQLite does not push this outer ORDER BY and LIMIT
    // into the UNION ALL, so the latest page would read and sort every item of the Chat.
    let mut statement = connection.prepare_cached(
        "SELECT kind, id FROM (
             SELECT * FROM (SELECT position, 'session' AS kind, id FROM chat_sessions
                 WHERE chat_id = ?1 AND position >= ?2 AND position < ?3
                 ORDER BY position DESC LIMIT ?4)
             UNION ALL SELECT * FROM (SELECT position, 'message', id FROM chat_messages
                 WHERE chat_id = ?1 AND position >= ?2 AND position < ?3
                 ORDER BY position DESC LIMIT ?4)
             UNION ALL SELECT * FROM (SELECT position, 'turn', id FROM chat_turns
                 WHERE chat_id = ?1 AND position >= ?2 AND position < ?3
                 ORDER BY position DESC LIMIT ?4)
             UNION ALL SELECT * FROM (SELECT position, 'tool', id FROM chat_tools
                 WHERE chat_id = ?1 AND position >= ?2 AND position < ?3
                 ORDER BY position DESC LIMIT ?4)
             UNION ALL SELECT * FROM (SELECT position, 'interaction', id FROM chat_interactions
                 WHERE chat_id = ?1 AND position >= ?2 AND position < ?3
                 ORDER BY position DESC LIMIT ?4)
             UNION ALL SELECT * FROM (SELECT position, 'notice', id FROM chat_notices
                 WHERE chat_id = ?1 AND position >= ?2 AND position < ?3
                 ORDER BY position DESC LIMIT ?4)
             UNION ALL SELECT * FROM (SELECT position, 'sub_agent_run', id FROM chat_sub_agent_runs
                 WHERE chat_id = ?1 AND position >= ?2 AND position < ?3
                 ORDER BY position DESC LIMIT ?4))
         ORDER BY position DESC LIMIT ?4",
    )?;
    let sql_limit = limit.map_or(-1, |limit| {
        i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX)
    });
    let mut subjects = statement
        .query_map(params![chat_id, first, before, sql_limit], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let earlier = limit.is_some_and(|limit| subjects.len() > limit);
    if let Some(limit) = limit {
        subjects.truncate(limit);
    }
    let refs: Vec<(&str, &str)> = subjects
        .iter()
        .rev()
        .map(|(kind, id)| (kind.as_str(), id.as_str()))
        .collect();
    let mut loaded = read_items(connection, &refs)?;
    let mut items = Vec::with_capacity(subjects.len());
    for (kind, id) in subjects.into_iter().rev() {
        items.extend(loaded.remove(&(kind, id)));
    }
    Ok(ChatHistoryPage { items, earlier })
}

fn ensure_link_target(connection: &Connection, link: &ChatLink) -> Result<(), Error> {
    let (table, missing): (&str, fn(String) -> Error) = match link.kind {
        ChatLinkKind::Project => {
            return crate::projects::ensure_active(connection, &link.id).map(|_| ());
        }
        ChatLinkKind::Ticket => ("tickets", Error::NotFound),
        ChatLinkKind::Document => ("documents", Error::DocumentNotFound),
        ChatLinkKind::Plan => ("plans", Error::PlanNotFound),
    };
    let exists: bool = connection.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)"),
        [&link.id],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(missing(link.id.clone()))
    }
}

fn target_match_refs(
    connection: &Connection,
    target: &ChatLinkTarget,
) -> Result<Vec<String>, Error> {
    let raw = target.raw().trim().to_owned();
    let mut refs = vec![raw.clone()];
    if matches!(target, ChatLinkTarget::Ticket(_)) && !raw.is_empty() {
        let found: Option<(String, String)> = connection
            .query_row(
                "SELECT id, reference FROM tickets WHERE reference = ?1 OR id = ?1",
                [&raw],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((id, reference)) = found {
            if !refs.contains(&id) {
                refs.push(id);
            }
            if !refs.contains(&reference) {
                refs.push(reference);
            }
        }
    }
    Ok(refs)
}

fn resolve_cli_target(
    connection: &Connection,
    target: &ChatLinkTarget,
    require_active_project: bool,
) -> Result<(ChatLink, Option<String>), Error> {
    let raw = target.raw().trim();
    if raw.is_empty() {
        return Err(Error::InvalidChatLinkTarget(
            "target identifier must not be empty".into(),
        ));
    }
    match target {
        ChatLinkTarget::Ticket(_) => {
            let found: Option<(String, String)> = connection
                .query_row(
                    "SELECT id, reference FROM tickets WHERE reference = ?1 OR id = ?1",
                    [raw],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (id, reference) = found.ok_or_else(|| Error::NotFound(raw.to_owned()))?;
            Ok((
                ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id,
                },
                Some(reference),
            ))
        }
        ChatLinkTarget::Project(_) => {
            let link = ChatLink {
                kind: ChatLinkKind::Project,
                id: raw.to_owned(),
            };
            if require_active_project {
                ensure_link_target(connection, &link)?;
            } else {
                crate::projects::find(connection, &link.id)?;
            }
            Ok((link, None))
        }
        ChatLinkTarget::Plan(_) | ChatLinkTarget::Document(_) => {
            let link = ChatLink {
                kind: target.kind(),
                id: raw.to_owned(),
            };
            ensure_link_target(connection, &link)?;
            Ok((link, None))
        }
    }
}

fn add_link(connection: &Connection, chat_id: &str, link: &ChatLink) -> Result<bool, Error> {
    let kind = name(link.kind)?;
    handover::pass_on(connection, chat_id, link.kind, &link.id)?;
    let linked: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_links WHERE chat_id = ?1 AND kind = ?2 AND target_id = ?3)",
        params![chat_id, kind, link.id],
        |row| row.get(0),
    )?;
    if linked {
        auto_link::set_chat_suppression(connection, chat_id, link, false)?;
        return Ok(false);
    }
    ensure_link_target(connection, link)?;
    auto_link::set_chat_suppression(connection, chat_id, link, false)?;
    connection.execute(
        "INSERT INTO chat_links (chat_id, kind, target_id) VALUES (?1, ?2, ?3)",
        params![chat_id, kind, link.id],
    )?;
    Ok(true)
}

fn add_links(connection: &Connection, id: &str, links: &[ChatLink]) -> Result<bool, Error> {
    read_chat(connection, id)?;
    let mut added = false;
    for link in links {
        added |= add_link(connection, id, link)?;
    }
    auto_link::materialize_chat(connection, id, false)?;
    if added {
        log(connection, id, "chat", id)?;
        trim(connection, id)?;
    }
    Ok(added)
}

fn mutate_chat_link(
    connection: &Connection,
    chat_id: &str,
    link: &ChatLink,
    present: bool,
    validate_target: bool,
) -> Result<bool, Error> {
    auto_link::materialize_chat(connection, chat_id, false)?;
    if present {
        if validate_target {
            add_link(connection, chat_id, link)
        } else {
            auto_link::set_chat_suppression(connection, chat_id, link, false)?;
            Ok(connection.execute(
                "INSERT OR IGNORE INTO chat_links (chat_id, kind, target_id) VALUES (?1, ?2, ?3)",
                params![chat_id, name(link.kind)?, link.id],
            )? > 0)
        }
    } else {
        let deleted = connection.execute(
            "DELETE FROM chat_links WHERE chat_id = ?1 AND kind = ?2 AND target_id = ?3",
            params![chat_id, name(link.kind)?, link.id],
        )? > 0;
        auto_link::set_chat_suppression(connection, chat_id, link, true)?;
        Ok(deleted)
    }
}

fn mutate_sub_agent_ticket_link(
    connection: &Connection,
    chat_id: &str,
    native_id: &str,
    ticket_id: &str,
    present: bool,
    validate_target: bool,
) -> Result<bool, Error> {
    auto_link::materialize_chat(connection, chat_id, false)?;
    let changed = if present {
        if validate_target {
            ensure_link_target(
                connection,
                &ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: ticket_id.to_owned(),
                },
            )?;
        }
        auto_link::set_sub_agent_suppression(connection, chat_id, native_id, ticket_id, false)?;
        connection.execute(
            "INSERT OR IGNORE INTO chat_sub_agent_links (chat_id, sub_agent_id, ticket_id) VALUES (?1, ?2, ?3)",
            params![chat_id, native_id, ticket_id],
        )? > 0
    } else {
        let deleted = connection.execute(
            "DELETE FROM chat_sub_agent_links WHERE chat_id = ?1 AND sub_agent_id = ?2 AND ticket_id = ?3",
            params![chat_id, native_id, ticket_id],
        )? > 0;
        auto_link::set_sub_agent_suppression(connection, chat_id, native_id, ticket_id, true)?;
        deleted
    };
    if changed {
        auto_link::log_sub_agent_change(connection, chat_id, native_id)?;
        trim(connection, chat_id)?;
    }
    Ok(changed)
}

/// Runs `create` once per command ID and returns the ID of the record it created.
/// A command ID deduplicates this ticketd write only; it promises nothing about the harness.
/// Creates a Chat in the caller's transaction. Repeating `command_id` with the same
/// content returns the first Chat.
pub(crate) fn create_chat_in(
    connection: &Connection,
    command_id: Option<&str>,
    chat: NewChat,
) -> Result<Chat, Error> {
    let request = create_chat_request(&chat);
    create_chat_with_request(connection, command_id, chat, request, None)
}

fn create_chat_with_request(
    connection: &Connection,
    command_id: Option<&str>,
    chat: NewChat,
    request: Value,
    codex_account: Option<&CodexAccount>,
) -> Result<Chat, Error> {
    if chat.harness.trim().is_empty() || chat.execution_folder.trim().is_empty() {
        return Err(invalid("a Chat needs a harness and an execution folder"));
    }
    if codex_account.is_some() && chat.harness != "codex" {
        return Err(invalid("a Codex account requires the Codex harness"));
    }
    let codex_account = codex_account.map(serde_json::to_string).transpose()?;
    let id = once(connection, command_id, request, || {
        let id = Uuid::new_v4().to_string();
        let title = chat
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());
        connection.execute(
            "INSERT INTO chats (id, title, harness, execution_folder, folder_managed, codex_account) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, title, chat.harness, chat.execution_folder, chat.folder_managed, codex_account],
        )?;
        for link in &chat.links {
            add_link(connection, &id, link)?;
        }
        log(connection, &id, "chat", &id)?;
        Ok(id)
    })?;
    read_chat(connection, &id)
}

fn create_chat_request(chat: &NewChat) -> Value {
    json!({"operation": "create_chat", "chat": chat})
}

fn creation_requests(
    chat: &NewChat,
    picks: ChatStartPicks<'_>,
    text: &str,
    files: &[ChatAttachmentContent],
) -> (Value, Value, Value) {
    let legacy = create_chat_request(chat);
    let mut settings_only = legacy.clone();
    settings_only["start_picks"] = json!(picks);
    let mut request = settings_only.clone();
    request["first_message"] = json!({
        "text_sha256": format!("{:x}", Sha256::digest(text.as_bytes())),
        "attachments": files.iter().map(ChatAttachmentContent::identity).collect::<Vec<_>>(),
    });
    (request, settings_only, legacy)
}

fn replay_chat_creation(
    connection: &Connection,
    command_id: &str,
    request: &Value,
    settings_only: &Value,
    legacy: &Value,
) -> Result<Option<ChatCreationReplay>, Error> {
    let Some((stored, outcome)) = request_outcome(connection, command_id)? else {
        return Ok(None);
    };
    let allow_legacy = request["start_picks"].get("codex_account").is_none();
    let request = request.to_string();
    let settings_only = settings_only.to_string();
    let legacy = legacy.to_string();
    let replay = if stored == request || stored == settings_only {
        ChatCreationReplay::Exact
    } else if allow_legacy && stored == legacy {
        ChatCreationReplay::Legacy
    } else {
        return Err(Error::RequestConflict(command_id.to_owned()));
    };
    let id: String = serde_json::from_str(&outcome)?;
    Ok(Some(replay(read_chat(connection, &id)?)))
}

fn once(
    connection: &Connection,
    command_id: Option<&str>,
    request: Value,
    create: impl FnOnce() -> Result<String, Error>,
) -> Result<String, Error> {
    let Some(command_id) = command_id else {
        return create();
    };
    let request = request.to_string();
    if let Some(id) = crate::write_scope::replay_outcome(connection, command_id, &request)? {
        return Ok(id);
    }
    let id = create()?;
    save_outcome(connection, command_id, &request, &id)?;
    Ok(id)
}

const AUTOMATION_PROMPT_REQUEST_SUFFIX: &str = ":first";

fn automation_prompt_command_id(chat_id: &str) -> String {
    format!("{chat_id}{AUTOMATION_PROMPT_REQUEST_SUFFIX}")
}

fn require_ordinary_submission(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<(), Error> {
    // An interrupted shutdown can leave the Prompt in the queue. Its marked
    // receipt still limits delivery to the owning Automation run.
    if matches!(
        automation_prompt_receipt(connection, chat_id)?,
        Some(AutomationPromptReceipt::Marked(id)) if id == message_id
    ) || numbered_prompt_owner(connection, chat_id, message_id)?.is_some()
    {
        return Err(invalid(
            "only the owning Automation run can submit this Prompt",
        ));
    }
    Ok(())
}

enum AutomationPromptReceipt {
    Marked(String),
    Unmarked(String),
}

fn automation_prompt_receipt(
    connection: &Connection,
    chat_id: &str,
) -> Result<Option<AutomationPromptReceipt>, Error> {
    Ok(connection
        .query_row(
            "SELECT json_extract(outcome, '$'), json_type(request, '$.input_source') IS NOT NULL
             FROM request_outcomes
             WHERE id = ?1 AND json_extract(request, '$.operation') = 'save_chat_input'
                 AND json_extract(request, '$.chat_id') = ?2
                 AND (json_type(request, '$.input_source') IS NULL
                      OR json_extract(request, '$.input_source') = 'automation_prompt')",
            params![automation_prompt_command_id(chat_id), chat_id],
            |row| {
                let id = row.get(0)?;
                Ok(if row.get(1)? {
                    AutomationPromptReceipt::Marked(id)
                } else {
                    AutomationPromptReceipt::Unmarked(id)
                })
            },
        )
        .optional()?)
}

/// A numbered Prompt keeps its run identity even after the Chat changes hands.
fn numbered_prompt_owner(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT json_extract(request, '$.run_id') FROM request_outcomes
         WHERE json_extract(request, '$.input_source') = 'run_prompt'
           AND json_extract(request, '$.chat_id') = ?1
           AND json_extract(outcome, '$') = ?2",
        )?
        .query_row(params![chat_id, message_id], |row| row.get(0))
        .optional()?)
}

fn reserved_prompt_request(connection: &Connection, id: &str) -> Result<bool, Error> {
    let Some((owner, number)) = id.rsplit_once(':') else {
        return Ok(false);
    };
    // The original reservation used a Chat ID, whereas a numbered Prompt uses a run ID.
    let sql = if number == "first" {
        "SELECT EXISTS(SELECT 1 FROM chats JOIN automation_runs
          ON automation_runs.id = chats.automation_run_id
          WHERE chats.id = ?1 AND automation_runs.status = 'running')"
    } else if number.parse::<u32>().is_ok() {
        "SELECT EXISTS(SELECT 1 FROM automation_runs WHERE id = ?1 AND status = 'running')"
    } else {
        return Ok(false);
    };
    Ok(connection
        .prepare_cached(sql)?
        .query_row([owner], |row| row.get(0))?)
}

#[derive(Clone, Copy, Default)]
struct InputReplacement<'a> {
    replaces: &'a [String],
    links: &'a [ChatLink],
}

impl<'a> InputReplacement<'a> {
    fn for_edit(edit: Option<&'a ChatQueueEdit>) -> Result<Self, Error> {
        match edit {
            Some(edit) if edit.replaces.is_empty() => {
                Err(invalid("choose a queued message to edit"))
            }
            Some(edit) => Ok(Self {
                replaces: &edit.replaces,
                links: &edit.links,
            }),
            None => Ok(Self::default()),
        }
    }

    fn for_change(change: Option<&'a ChatInputChange>) -> Result<Self, Error> {
        match change {
            Some(ChatInputChange::Link(links)) => Ok(Self {
                links,
                ..Self::default()
            }),
            Some(ChatInputChange::Edit(edit)) => Self::for_edit(Some(edit)),
            None => Ok(Self::default()),
        }
    }
}

/// Input and its receipt identity, prepared together before the durable write.
/// The borrowed input cannot change between preparation and save.
pub struct PreparedChatInput<'a> {
    chat_id: &'a str,
    text: &'a str,
    files: &'a [ChatAttachmentContent],
    replacement: InputReplacement<'a>,
    request: Option<(&'a str, Value)>,
}

impl<'a> PreparedChatInput<'a> {
    pub fn new(
        command_id: Option<&'a str>,
        chat_id: &'a str,
        text: &'a str,
        files: &'a [ChatAttachmentContent],
        change: Option<&'a ChatInputChange>,
    ) -> Result<Self, Error> {
        Self::for_replacement(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement::for_change(change)?,
        )
    }

    fn for_replacement(
        command_id: Option<&'a str>,
        chat_id: &'a str,
        text: &'a str,
        files: &'a [ChatAttachmentContent],
        replacement: InputReplacement<'a>,
    ) -> Result<Self, Error> {
        if !replacement.replaces.is_empty() && command_id.is_none() {
            return Err(invalid("Editing queued input requires a command ID"));
        }
        let request = command_id
            .map(|id| {
                save_input_request(chat_id, text, files, replacement).map(|request| (id, request))
            })
            .transpose()?;
        Ok(Self {
            chat_id,
            text,
            files,
            replacement,
            request,
        })
    }
}

fn validate_legacy_input_links(
    connection: &Connection,
    command_id: &str,
    request: &Value,
) -> Result<bool, Error> {
    let key = format!("chat_queue_edit_links:{command_id}");
    if let Some((previous, _)) = request_outcome(connection, &key)? {
        let previous: Value = serde_json::from_str(&previous)?;
        // A public request could use this ID even before the prefix was used for links.
        if previous["operation"] == "chat_queue_edit_links" {
            if previous["chat_id"] != request["chat_id"]
                || previous["links"] != sorted_input_links(request)
            {
                return Err(Error::RequestConflict(command_id.to_owned()));
            }
            return Ok(true);
        }
    }
    Ok(false)
}

fn read_input_receipt(
    connection: &Connection,
    command_id: &str,
    request: &Value,
    chat_id: &str,
    source: InputSource<'_>,
) -> Result<Option<ChatInputReceipt>, Error> {
    let Some((previous, outcome)) = request_outcome(connection, command_id)? else {
        // Some older versions could save links before saving the input.
        validate_legacy_input_links(connection, command_id, request)?;
        return Ok(None);
    };
    let mut previous: Value = serde_json::from_str(&previous)?;
    let Some(fields) = previous.as_object_mut() else {
        return Err(Error::RequestConflict(command_id.to_owned()));
    };
    let saved_source = fields.remove("input_source");
    let saved_run = fields.remove("run_id");
    let links_ordered = fields.remove("links_ordered") == Some(Value::Bool(true));
    let split_links_receipt = !fields.contains_key("links");
    if !links_ordered {
        // Older receipts remembered the set of links, discarding their insertion order.
        if !split_links_receipt && fields.get("links") != Some(&sorted_input_links(request)) {
            return Err(Error::RequestConflict(command_id.to_owned()));
        }
        fields.insert("links".to_owned(), request["links"].clone());
    }
    if previous != *request {
        return Err(Error::RequestConflict(command_id.to_owned()));
    }
    if split_links_receipt
        && !validate_legacy_input_links(connection, command_id, request)?
        && request["links"] != json!([])
    {
        return Err(Error::RequestConflict(command_id.to_owned()));
    }
    let same_source = match (saved_source.as_ref(), source) {
        // Old receipts cannot prove a takeover. While the Chat still has an owner,
        // let only a new command ID initiate one.
        (None, InputSource::AutomationReply) => {
            crate::automation_runs::chat_owner(connection, chat_id)?.is_none()
        }
        // A historical receipt can recover ordinary input but cannot authorize a Prompt.
        (
            None,
            InputSource::AutomationPrompt(_)
            | InputSource::RunPrompt(_)
            | InputSource::PlanningPrompt(_),
        ) => false,
        (Some(saved), InputSource::RunPrompt(run_id)) => {
            saved == "run_prompt" && saved_run.as_ref().and_then(Value::as_str) == Some(run_id)
        }
        (None, InputSource::Person | InputSource::PlanningOpening(_)) => true,
        // A lost takeover reply can be retried through the now ordinary Chat.
        (Some(saved), InputSource::Person) if saved == "automation_reply" => {
            crate::automation_runs::chat_owner(connection, chat_id)?.is_none()
        }
        (Some(saved), _) => saved == source.receipt_name(),
    };
    if !same_source {
        return Err(Error::RequestConflict(command_id.to_owned()));
    }
    let id: String = serde_json::from_str(&outcome)?;
    let message = read_message(connection, &id)?;
    Ok(Some(ChatInputReceipt { id, message }))
}

fn sorted_input_links(request: &Value) -> Value {
    let mut links = request["links"].as_array().cloned().unwrap_or_default();
    links.sort_unstable_by(|left, right| {
        [left[0].as_str(), left[1].as_str()].cmp(&[right[0].as_str(), right[1].as_str()])
    });
    Value::Array(links)
}

#[derive(Clone, Copy)]
enum InputSource<'a> {
    Person,
    AutomationReply,
    AutomationPrompt(&'a str),
    RunPrompt(&'a str),
    PlanningPrompt(&'a str),
    /// The person's own words, which open a handover as a planning Turn.
    PlanningOpening(&'a str),
}

impl InputSource<'_> {
    fn receipt_name(self) -> &'static str {
        match self {
            Self::Person | Self::PlanningOpening(_) => "person",
            Self::AutomationReply => "automation_reply",
            Self::AutomationPrompt(_) => "automation_prompt",
            Self::RunPrompt(_) => "run_prompt",
            Self::PlanningPrompt(_) => "planning_prompt",
        }
    }
}

fn save_input_request(
    chat_id: &str,
    text: &str,
    files: &[ChatAttachmentContent],
    replacement: InputReplacement<'_>,
) -> Result<Value, Error> {
    let InputReplacement { links, replaces } = replacement;
    let mut seen = HashSet::new();
    let links = links
        .iter()
        .filter(|link| seen.insert((link.kind, link.id.as_str())))
        .map(|link| Ok((name(link.kind)?, link.id.as_str())))
        .collect::<Result<Vec<_>, Error>>()?;
    let mut request = json!({
        "operation": "save_chat_input",
        "chat_id": chat_id,
        "text": text,
        "links": links,
    });
    if !files.is_empty() {
        request["attachments"] =
            Value::Array(files.iter().map(ChatAttachmentContent::identity).collect());
    }
    if !replaces.is_empty() {
        request["replaces"] = json!(replaces);
    }
    Ok(request)
}

fn delete_user_input(connection: &Connection, message_id: &str) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM chat_submission_attempts WHERE message_id = ?1",
        [message_id],
    )?;
    connection.execute("DELETE FROM chat_messages WHERE id = ?1", [message_id])?;
    connection.execute(
        "DELETE FROM chat_held_messages WHERE message_id = ?1",
        [message_id],
    )?;
    Ok(())
}

/// The last `CHAT_TOOL_OUTPUT_LIMIT` bytes of `output`, and whether its start was dropped.
fn bounded(output: &str) -> (&str, bool) {
    if output.len() <= CHAT_TOOL_OUTPUT_LIMIT {
        return (output, false);
    }
    let mut start = output.len() - CHAT_TOOL_OUTPUT_LIMIT;
    while !output.is_char_boundary(start) {
        start += 1;
    }
    (&output[start..], true)
}

/// Whether a record with this ID exists, refusing one that belongs to another Chat.
fn owned(connection: &Connection, table: &str, chat_id: &str, id: &str) -> Result<bool, Error> {
    let owner: Option<String> = connection
        .prepare_cached(&format!("SELECT chat_id FROM {table} WHERE id = ?1"))?
        .query_row([id], |row| row.get(0))
        .optional()?;
    match owner {
        None => Ok(false),
        Some(owner) if owner == chat_id => Ok(true),
        Some(_) => Err(invalid(format!("'{id}' belongs to another Chat"))),
    }
}

fn require_turn(connection: &Connection, chat_id: &str, turn_id: &str) -> Result<(), Error> {
    if owned(connection, "chat_turns", chat_id, turn_id)? {
        Ok(())
    } else {
        Err(invalid(format!(
            "turn '{turn_id}' was not recorded for this Chat"
        )))
    }
}

fn observe_delivery(
    connection: &Connection,
    chat_id: &str,
    attempt_id: &str,
    delivery: ChatDelivery,
    detail: Option<&str>,
) -> Result<(), Error> {
    let (message_id, current) = connection
        .prepare_cached(
            "SELECT message_id, delivery FROM chat_submission_attempts WHERE id = ?1 AND chat_id = ?2",
        )?
        .query_row(params![attempt_id, chat_id], |row| {
            Ok((row.get::<_, String>(0)?, named::<ChatDelivery>(row, 1)?))
        })
        .optional()?
        .ok_or_else(|| {
            invalid(format!(
                "submission attempt '{attempt_id}' was not recorded for this Chat"
            ))
        })?;
    if current == delivery {
        return Ok(());
    }
    // Only an open question can be settled; a settled observation is never rewritten.
    if !matches!(current, ChatDelivery::Possible | ChatDelivery::Uncertain) {
        return Err(invalid(format!(
            "submission attempt '{attempt_id}' is already recorded as {}",
            name(current)?
        )));
    }
    connection
        .prepare_cached(
            "UPDATE chat_submission_attempts SET delivery = ?2, detail = COALESCE(?3, detail) WHERE id = ?1",
        )?
        .execute(params![attempt_id, name(delivery)?, detail])?;
    match delivery {
        ChatDelivery::Acknowledged => {
            crate::connector_calls::settle_later_notes(connection, chat_id, attempt_id, true)?;
            crate::design_waiting::publish_confirmed(connection, Some(attempt_id))?;
        }
        ChatDelivery::NotDelivered | ChatDelivery::Rejected => {
            crate::connector_calls::settle_later_notes(connection, chat_id, attempt_id, false)?;
        }
        ChatDelivery::Possible | ChatDelivery::Uncertain => {}
    }
    let attempt = attempt_id;
    let evidence = match delivery {
        ChatDelivery::Acknowledged => Some(Evidence::Accepted {
            attempt,
            turn: None,
        }),
        ChatDelivery::NotDelivered | ChatDelivery::Rejected => Some(Evidence::NotSent {
            attempt,
            reason: detail,
        }),
        ChatDelivery::Uncertain => Some(Evidence::Uncertain { attempt }),
        ChatDelivery::Possible => None,
    };
    if let Some(evidence) = evidence {
        handover::settle_opening(connection, chat_id, evidence);
    }
    log(connection, chat_id, "message", &message_id)?;
    Ok(())
}

fn expire_interactions(
    connection: &Connection,
    chat_id: &str,
    turn_id: Option<&str>,
    include_parts: bool,
) -> Result<(), Error> {
    let mut statement = connection.prepare_cached(
        "SELECT id FROM chat_interactions WHERE chat_id = ?1 AND state = 'pending' AND (?2 IS NULL OR turn_id = ?2) AND (?3 OR kind <> 'connector_approval')",
    )?;
    let pending = statement
        .query_map(params![chat_id, turn_id, include_parts], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    for id in pending {
        connection
            .prepare_cached(&format!(
                "UPDATE chat_interactions SET state = 'expired', resolved_at = {NOW} WHERE id = ?1"
            ))?
            .execute([&id])?;
        log(connection, chat_id, "interaction", &id)?;
    }
    Ok(())
}

const SUB_AGENT_SETTLEMENT_REQUEST: &str = r#"{"operation":"chat_sub_agent_input_settlement"}"#;

fn sub_agent_settlement_receipt(id: &str) -> String {
    format!("chat-sub-agent-input-settlement:{id}")
}

fn sub_agent_settlement_outcome(connection: &Connection, id: &str) -> Result<Option<bool>, Error> {
    crate::write_scope::replay_outcome(
        connection,
        &sub_agent_settlement_receipt(id),
        SUB_AGENT_SETTLEMENT_REQUEST,
    )
}

fn settle_sub_agent_input(
    connection: &Connection,
    chat_id: &str,
    native_id: &str,
    attempt_id: &str,
    outcome: &ChatSubAgentInputOutcome,
) -> Result<bool, Error> {
    let Some((message_id, delivery, acknowledged_run)) = connection
        .prepare_cached(
            "SELECT m.id, a.delivery, m.native_sub_agent_run_id FROM chat_submission_attempts a
             JOIN chat_messages m ON m.id = a.message_id
             WHERE a.id = ?1 AND a.chat_id = ?2 AND m.sub_agent_id = ?3 AND m.role = 'user'",
        )?
        .query_row(params![attempt_id, chat_id, native_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                named::<ChatDelivery>(row, 1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .optional()?
    else {
        return Ok(false);
    };
    let acknowledged = delivery == ChatDelivery::Acknowledged;
    let (native_run_id, ending) = match outcome {
        ChatSubAgentInputOutcome::Accepted { native_run_id } => (native_run_id.as_str(), None),
        ChatSubAgentInputOutcome::AcceptedEnded {
            native_run_id,
            state,
            stopped_by,
            detail,
        } => (
            native_run_id.as_str(),
            Some((*state, *stopped_by, None, detail.as_deref())),
        ),
        ChatSubAgentInputOutcome::NotSent | ChatSubAgentInputOutcome::Uncertain if acknowledged => {
            return Ok(true);
        }
        ChatSubAgentInputOutcome::NotSent => {
            delete_user_input(connection, &message_id)?;
            let position = log(connection, chat_id, "message", &message_id)?;
            advance_change_floor(connection, chat_id, position)?;
            trim(connection, chat_id)?;
            return Ok(false);
        }
        ChatSubAgentInputOutcome::Uncertain => {
            observe_delivery(
                connection,
                chat_id,
                attempt_id,
                ChatDelivery::Uncertain,
                None,
            )?;
            trim(connection, chat_id)?;
            return Ok(false);
        }
    };
    // Preserve the first acceptance if an echo and reply disagree. Save a
    // matching terminal run before publishing or reprojecting its message.
    if let Some(ending) = ending
        && (!acknowledged || acknowledged_run.as_deref() == Some(native_run_id))
    {
        sub_agents::record_terminal_input(connection, chat_id, native_id, native_run_id, ending)?;
    }
    if acknowledged {
        log(connection, chat_id, "message", &message_id)?;
    } else {
        connection
            .prepare_cached("UPDATE chat_messages SET native_sub_agent_run_id = ?2 WHERE id = ?1")?
            .execute(params![message_id, native_run_id])?;
        observe_delivery(
            connection,
            chat_id,
            attempt_id,
            ChatDelivery::Acknowledged,
            None,
        )?;
    }
    trim(connection, chat_id)?;
    Ok(true)
}

pub(crate) fn observe(
    connection: &Connection,
    chat_id: &str,
    observation: &ChatObservation,
    receipt: Option<&mut ChatTurnReceipt>,
) -> Result<(), Error> {
    match observation {
        ChatObservation::SubmissionNotDelivered { attempt_id, detail } => observe_delivery(
            connection,
            chat_id,
            attempt_id,
            ChatDelivery::NotDelivered,
            detail.as_deref(),
        ),
        ChatObservation::SubmissionRejected { attempt_id, detail } => observe_delivery(
            connection,
            chat_id,
            attempt_id,
            ChatDelivery::Rejected,
            detail.as_deref(),
        ),
        ChatObservation::SubmissionAcknowledged { attempt_id } => observe_delivery(
            connection,
            chat_id,
            attempt_id,
            ChatDelivery::Acknowledged,
            None,
        ),
        ChatObservation::SubmissionUncertain { attempt_id, detail } => observe_delivery(
            connection,
            chat_id,
            attempt_id,
            ChatDelivery::Uncertain,
            detail.as_deref(),
        ),
        ChatObservation::SubmissionProcessing {
            attempt_id,
            turn_id,
        } => {
            require_turn(connection, chat_id, turn_id)?;
            let message_id: Option<String> = connection
                .prepare_cached(
                    "UPDATE chat_submission_attempts SET turn_id = ?3 WHERE id = ?1 AND chat_id = ?2 RETURNING message_id",
                )?
                .query_row(params![attempt_id, chat_id, turn_id], |row| row.get(0))
                .optional()?;
            let message_id = message_id.ok_or_else(|| {
                invalid(format!(
                    "submission attempt '{attempt_id}' was not recorded for this Chat"
                ))
            })?;
            crate::connector_calls::settle_later_notes(connection, chat_id, attempt_id, true)?;
            crate::design_waiting::publish_confirmed(connection, Some(attempt_id))?;
            handover::settle_opening(
                connection,
                chat_id,
                Evidence::Accepted {
                    attempt: attempt_id,
                    turn: Some(turn_id),
                },
            );
            log(connection, chat_id, "message", &message_id)?;
            Ok(())
        }
        ChatObservation::TurnStarted {
            turn_id,
            native_turn_id,
            origin,
            harness,
            native_session_id,
        } => {
            if owned(connection, "chat_turns", chat_id, turn_id)? {
                return Ok(());
            }
            let active: Option<String> = connection
                .prepare_cached(
                    "SELECT id FROM chat_turns WHERE chat_id = ?1 AND state = 'active'",
                )?
                .query_row([chat_id], |row| row.get(0))
                .optional()?;
            if let Some(active) = active {
                return Err(invalid(format!(
                    "turn '{active}' is still active; a Chat has one active turn"
                )));
            }
            let position = log(connection, chat_id, "turn", turn_id)?;
            let started_at = receipt::record_turn_boundary(
                connection,
                chat_id,
                receipt::Boundary::Start(turn_id),
                receipt,
            )?;
            connection
                .prepare_cached(&format!(
                    "INSERT INTO chat_turns (id, chat_id, position, native_turn_id, state, started_at, origin_by, origin_sub_agent, harness, native_session_id)
                     VALUES (?1, ?2, ?3, ?4, 'active', COALESCE(?5, {NOW}), ?6, ?7,
                        COALESCE(?8, (SELECT harness FROM chats WHERE id = ?2)), ?9)"
                ))?
                .execute(params![
                    turn_id,
                    chat_id,
                    position,
                    native_turn_id,
                    started_at,
                    origin.as_ref().map(|origin| name(origin.by)).transpose()?,
                    origin
                        .as_ref()
                        .and_then(|origin| origin.sub_agent.as_deref()),
                    harness,
                    native_session_id,
                ])?;
            let harness = match harness {
                Some(harness) => harness.clone(),
                None => read_chat(connection, chat_id)?.harness,
            };
            handover::settle_opening(
                connection,
                chat_id,
                Evidence::TurnStarted {
                    turn: turn_id,
                    harness: &harness,
                },
            );
            Ok(())
        }
        ChatObservation::TurnEnded {
            turn_id,
            state,
            detail,
            problem,
            problem_resets_at,
            ending,
        } => {
            require_turn(connection, chat_id, turn_id)?;
            let resets_at = problem_resets_at.filter(|at| (0..=CHAT_RESET_TIME_MAX).contains(at));
            if *state == ChatTurnState::Active {
                return Err(invalid("a turn cannot end as active"));
            }
            let (current, has_ended): (ChatTurnState, bool) = connection
                .prepare_cached("SELECT state, ended_at IS NOT NULL FROM chat_turns WHERE id = ?1")?
                .query_row([turn_id], |row| Ok((named(row, 0)?, row.get(1)?)))?;
            if current == *state {
                return Ok(());
            }
            // Later evidence can settle an unknown outcome; an observed outcome stands.
            if !matches!(current, ChatTurnState::Active | ChatTurnState::Unknown) {
                return Err(invalid(format!(
                    "turn '{turn_id}' already ended as {}",
                    name(current)?
                )));
            }
            log(connection, chat_id, "turn", turn_id)?;
            let ended_at = if has_ended {
                None
            } else {
                receipt::record_turn_boundary(
                    connection,
                    chat_id,
                    receipt::Boundary::End(turn_id),
                    receipt,
                )?
            };
            connection
                .prepare_cached(&format!(
                    "UPDATE chat_turns SET state = ?2, detail = ?3, problem = ?4,
                     problem_resets_at = ?5, ending = ?6,
                     ended_at = COALESCE(ended_at, ?7, {NOW}) WHERE id = ?1"
                ))?
                .execute(params![
                    turn_id,
                    name(*state)?,
                    detail,
                    problem,
                    resets_at,
                    ending,
                    ended_at
                ])?;
            sub_agents::end_turn(connection, chat_id, turn_id, *state, ending.as_deref())?;
            expire_interactions(connection, chat_id, Some(turn_id), false)
        }
        ChatObservation::TurnModel { turn_id, model } => {
            require_turn(connection, chat_id, turn_id)?;
            connection
                .prepare_cached("UPDATE chat_turns SET model = ?2 WHERE id = ?1")?
                .execute([turn_id, model])?;
            log(connection, chat_id, "turn", turn_id)?;
            Ok(())
        }
        ChatObservation::TurnBranchPoint {
            turn_id,
            branch_point_id,
        } => {
            require_turn(connection, chat_id, turn_id)?;
            let point = branch_point_id.trim();
            if point.is_empty() {
                return Ok(());
            }
            connection
                .prepare_cached(
                    "UPDATE chat_turns SET branch_point_id = ?3
                     WHERE chat_id = ?1 AND id = ?2 AND (branch_point_id IS NULL OR branch_point_id != ?3)",
                )?
                .execute(params![chat_id, turn_id, point])?;
            Ok(())
        }
        ChatObservation::CaptureAgentChanges { turn_id } => {
            let changes = receipt::read_changes(connection, chat_id, turn_id, true)?;
            if receipt::incomplete(connection, chat_id, turn_id)? {
                observe(
                    connection,
                    chat_id,
                    &ChatObservation::Notice {
                        notice_id: format!("{turn_id}:incomplete-attribution"),
                        text: "Ticket attribution for this Turn is incomplete because its original Workspace cutoff was unavailable.".into(),
                        from_harness: false,
                    },
                    None,
                )?;
            }
            if changes.is_empty() {
                return Ok(());
            }
            observe(
                connection,
                chat_id,
                &ChatObservation::Tool {
                    tool_id: format!("{turn_id}:ticketd-changes"),
                    turn_id: Some(turn_id.clone()),
                    owner: ChatOwner::Main,
                    name: AGENT_CHANGES_RECORD_NAME.to_owned(),
                    input: serde_json::to_string(&changes)?,
                    state: ChatToolState::Completed,
                    output: None,
                },
                None,
            )
        }
        ChatObservation::SessionIdentified {
            native_session_id,
            origin,
            harness,
            turns,
        } => {
            let harness = match harness {
                Some(harness) => harness.clone(),
                None => read_chat(connection, chat_id)?.harness,
            };
            if !turns.is_empty() {
                connection.execute(
                    "UPDATE chat_turns SET native_session_id = ?2
                     WHERE chat_id = ?1 AND harness = ?3 AND native_session_id IS NULL
                       AND id IN (SELECT value FROM json_each(?4))",
                    params![
                        chat_id,
                        native_session_id,
                        harness,
                        serde_json::to_string(turns)?
                    ],
                )?;
            }
            record_session(connection, chat_id, native_session_id, *origin, &harness)
        }
        ChatObservation::EffectiveSettings { settings } => {
            set_effective_settings(connection, chat_id, settings)?;
            log(connection, chat_id, "chat", chat_id)?;
            Ok(())
        }
        ChatObservation::AssistantText {
            message_id,
            turn_id,
            owner,
            text,
            complete,
        } => {
            if let Some(turn_id) = turn_id {
                require_turn(connection, chat_id, turn_id)?;
            }
            if owned(connection, "chat_messages", chat_id, message_id)? {
                let updated = connection
                    .prepare_cached(
                        "UPDATE chat_messages SET text = ?2, complete = ?3 WHERE id = ?1 AND role = 'assistant'",
                    )?
                    .execute(params![message_id, text, complete])?;
                if updated == 0 {
                    return Err(invalid(format!(
                        "'{message_id}' is user input, not assistant text"
                    )));
                }
                log(connection, chat_id, "message", message_id)?;
            } else {
                let position = log(connection, chat_id, "message", message_id)?;
                connection
                    .prepare_cached(
                        "INSERT INTO chat_messages (id, chat_id, position, role, text, complete, turn_id, sub_agent_id) VALUES (?1, ?2, ?3, 'assistant', ?4, ?5, ?6, ?7)",
                    )?
                    .execute(params![message_id, chat_id, position, text, complete, turn_id, owner.column()])?;
            }
            Ok(())
        }
        ChatObservation::AssistantTextAppend {
            message_id,
            turn_id,
            offset,
            text,
        } => {
            require_turn(connection, chat_id, turn_id)?;
            if owned(connection, "chat_messages", chat_id, message_id)? {
                let updated = connection
                    .prepare_cached(
                        "UPDATE chat_messages SET text = text || ?2
                         WHERE id = ?1 AND role = 'assistant' AND sub_agent_id IS NULL
                         AND turn_id = ?3 AND NOT complete AND length(CAST(text AS BLOB)) = ?4",
                    )?
                    .execute(params![message_id, text, turn_id, offset])?;
                if updated == 0 {
                    return Err(invalid(format!(
                        "streamed checkpoint for '{message_id}' does not follow its stored text"
                    )));
                }
                log(connection, chat_id, "message", message_id)?;
            } else {
                if *offset != 0 {
                    return Err(invalid(format!(
                        "streamed checkpoint for '{message_id}' has no stored prefix"
                    )));
                }
                let position = log(connection, chat_id, "message", message_id)?;
                connection
                    .prepare_cached(
                        "INSERT INTO chat_messages (id, chat_id, position, role, text, complete, turn_id)
                         VALUES (?1, ?2, ?3, 'assistant', ?4, 0, ?5)",
                    )?
                    .execute(params![message_id, chat_id, position, text, turn_id])?;
            }
            Ok(())
        }
        ChatObservation::Tool {
            tool_id,
            turn_id,
            owner,
            name: tool_name,
            input,
            state,
            output,
        } => {
            if let Some(turn_id) = turn_id {
                require_turn(connection, chat_id, turn_id)?;
            }
            let (output, truncated) = match output.as_deref().map(bounded) {
                Some((output, truncated)) => (Some(output), truncated),
                None => (None, false),
            };
            if owned(connection, "chat_tools", chat_id, tool_id)? {
                connection
                    .prepare_cached(
                        "UPDATE chat_tools SET name = ?2, input = ?3, state = ?4, output = ?5, output_truncated = ?6 WHERE id = ?1",
                    )?
                    .execute(params![tool_id, tool_name, input, name(*state)?, output, truncated])?;
                if *state != ChatToolState::Running {
                    credit::close_window(connection, tool_id)?;
                }
                log(connection, chat_id, "tool", tool_id)?;
            } else {
                let position = log(connection, chat_id, "tool", tool_id)?;
                connection
                    .prepare_cached(&format!(
                        "INSERT INTO chat_tools (id, chat_id, position, turn_id, sub_agent_id, name, input, state, output, output_truncated, started_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, {NOW})"
                    ))?
                    .execute(params![tool_id, chat_id, position, turn_id, owner.column(), tool_name, input, name(*state)?, output, truncated])?;
            }
            Ok(())
        }
        ChatObservation::ShellStep { tool_id, writes } => {
            credit::open_window(connection, chat_id, tool_id, writes)
        }
        ChatObservation::LinkContextRecorded {
            tool_id,
            silent_link_seq,
        } => {
            if !owned(connection, "chat_tools", chat_id, tool_id)? {
                return Err(invalid(format!(
                    "tool '{tool_id}' was not recorded for this Chat"
                )));
            }
            receipt::record_context_silent_link_seq(connection, chat_id, tool_id, *silent_link_seq)
        }
        ChatObservation::InteractionRequested {
            interaction_id,
            turn_id,
            owner,
            kind,
            native_request_id,
            prompt,
            reason,
            tool_id,
        } => {
            if let Some(turn_id) = turn_id {
                require_turn(connection, chat_id, turn_id)?;
            }
            if owned(connection, "chat_interactions", chat_id, interaction_id)? {
                return Ok(());
            }
            let position = log(connection, chat_id, "interaction", interaction_id)?;
            let shortened;
            let reason = if *kind == ChatInteractionKind::ConnectorApproval {
                reason.as_deref()
            } else {
                shortened = reason
                    .as_deref()
                    .map(|reason| reason.chars().take(CHAT_NOTICE_LIMIT).collect::<String>());
                shortened.as_deref()
            };
            connection
                .prepare_cached(&format!(
                    "INSERT INTO chat_interactions (id, chat_id, position, turn_id, sub_agent_id, kind, native_request_id, prompt, reason, state, tool_id, asked_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', ?10, {NOW})"
                ))?
                .execute(params![interaction_id, chat_id, position, turn_id, owner.column(), name(*kind)?, native_request_id, prompt, reason, tool_id])?;
            Ok(())
        }
        ChatObservation::SubAgentStarted {
            native_id,
            parent,
            tool_id,
            turn_id,
            native_run_id,
            background,
            payload,
        } => sub_agents::observe(
            connection,
            chat_id,
            sub_agents::Change::Started {
                native_id,
                parent: parent.as_deref(),
                tool_id: tool_id.as_deref(),
                turn_id: turn_id.as_deref(),
                native_run_id: native_run_id.as_deref(),
                background: *background,
                payload,
            },
        ),
        ChatObservation::SubAgentUpdated {
            native_id,
            native_run_id,
            background,
            payload,
        } => sub_agents::observe(
            connection,
            chat_id,
            sub_agents::Change::Updated {
                native_id,
                native_run_id: native_run_id.as_deref(),
                background: *background,
                payload: payload.as_deref(),
            },
        ),
        ChatObservation::SubAgentEnded {
            native_id,
            native_run_id,
            state,
            stopped_by,
            stop_reason,
            detail,
        } => sub_agents::observe(
            connection,
            chat_id,
            sub_agents::Change::Ended {
                native_id,
                native_run_id: native_run_id.as_deref(),
                state: *state,
                stopped_by: *stopped_by,
                stop_reason: stop_reason.as_deref(),
                detail: detail.as_deref(),
            },
        ),
        ChatObservation::SubAgentInputSettled {
            native_id,
            attempt_id,
            outcome,
            reply_id,
        } => {
            let accepted =
                settle_sub_agent_input(connection, chat_id, native_id, attempt_id, outcome)?;
            if let Some(id) = reply_id {
                crate::write_scope::save_outcome(
                    connection,
                    &sub_agent_settlement_receipt(id),
                    SUB_AGENT_SETTLEMENT_REQUEST,
                    &accepted,
                )?;
            }
            Ok(())
        }
        ChatObservation::BackgroundTaskStarted {
            native_id,
            run_id,
            kind,
            owner,
            tool_id,
            turn_id,
            title,
            command,
            output_file,
        } => background_tasks::observe(
            connection,
            chat_id,
            background_tasks::Change::Started {
                native_id,
                run_id: run_id.as_deref(),
                kind: *kind,
                owner: owner.as_deref(),
                tool_id: tool_id.as_deref(),
                turn_id: turn_id.as_deref(),
                title: title.as_deref(),
                command: command.as_deref(),
                output_file: output_file.as_deref(),
            },
        ),
        ChatObservation::BackgroundTaskUpdated {
            native_id,
            run_id,
            title,
            summary,
            tool_id,
            output_file,
        } => background_tasks::observe(
            connection,
            chat_id,
            background_tasks::Change::Updated {
                native_id,
                run_id: run_id.as_deref(),
                title: title.as_deref(),
                summary: summary.as_deref(),
                tool_id: tool_id.as_deref(),
                output_file: output_file.as_deref(),
            },
        ),
        ChatObservation::BackgroundTaskOutput {
            native_id,
            run_id,
            text,
            dropped_bytes,
        } => background_tasks::observe(
            connection,
            chat_id,
            background_tasks::Change::Output {
                native_id,
                run_id: run_id.as_deref(),
                text,
                dropped_bytes: *dropped_bytes,
            },
        ),
        ChatObservation::BackgroundTaskEnded {
            native_id,
            run_id,
            state,
            stopped_by,
            stop_reason,
            summary,
            detail,
            exit_code,
            output_file,
        } => background_tasks::observe(
            connection,
            chat_id,
            background_tasks::Change::Ended {
                native_id,
                run_id: run_id.as_deref(),
                state: *state,
                stopped_by: *stopped_by,
                stop_reason: stop_reason.as_deref(),
                summary: summary.as_deref(),
                detail: detail.as_deref(),
                exit_code: *exit_code,
                output_file: output_file.as_deref(),
            },
        ),
        ChatObservation::InteractionResolved {
            interaction_id,
            state,
            response,
        } => {
            if *state == ChatInteractionState::Pending {
                return Err(invalid("an interaction cannot resolve as pending"));
            }
            let current: Option<(ChatInteractionState, ChatInteractionKind)> = connection
                .prepare_cached(
                    "SELECT state, kind FROM chat_interactions WHERE id = ?1 AND chat_id = ?2",
                )?
                .query_row(params![interaction_id, chat_id], |row| {
                    Ok((named(row, 0)?, named(row, 1)?))
                })
                .optional()?;
            let (current, kind) = current.ok_or_else(|| {
                invalid(format!(
                    "interaction '{interaction_id}' was not recorded for this Chat"
                ))
            })?;
            if current == *state {
                return Ok(());
            }
            if current != ChatInteractionState::Pending {
                return Err(invalid(format!(
                    "interaction '{interaction_id}' is already {}; only a current request can be answered",
                    name(current)?
                )));
            }
            if kind == ChatInteractionKind::ConnectorApproval
                && *state == ChatInteractionState::Answered
                && response.as_deref() == Some("always_allow")
                && !crate::connector_calls::changes::remember_approval(
                    connection,
                    chat_id,
                    interaction_id,
                )?
            {
                return Err(invalid(
                    "The connector's tool settings changed. Ask for approval again.",
                ));
            }
            connection
                .prepare_cached(&format!(
                    "UPDATE chat_interactions SET state = ?2, response = ?3, resolved_at = {NOW} WHERE id = ?1"
                ))?
                .execute(params![interaction_id, name(*state)?, response])?;
            log(connection, chat_id, "interaction", interaction_id)?;
            Ok(())
        }
        ChatObservation::Notice {
            notice_id,
            text,
            from_harness,
        } => {
            if owned(connection, "chat_notices", chat_id, notice_id)? {
                return Ok(());
            }
            let text: String = text.chars().take(CHAT_NOTICE_LIMIT).collect();
            let position = log(connection, chat_id, "notice", notice_id)?;
            connection
                .prepare_cached(
                    "INSERT INTO chat_notices (id, chat_id, position, text, from_harness) VALUES (?1, ?2, ?3, ?4, ?5)",
                )?
                .execute(params![notice_id, chat_id, position, text, from_harness])?;
            Ok(())
        }
        ChatObservation::SubAgentsStopped { notice_id, count } => {
            if owned(connection, "chat_notices", chat_id, notice_id)? {
                return Ok(());
            }
            let noun = if *count == 1 {
                "sub-agent"
            } else {
                "sub-agents"
            };
            let position = log(connection, chat_id, "notice", notice_id)?;
            connection
                .prepare_cached(
                    "INSERT INTO chat_notices (id, chat_id, position, text, from_harness, sub_agents_stopped) VALUES (?1, ?2, ?3, ?4, 0, ?5)",
                )?
                .execute(params![notice_id, chat_id, position, format!("You stopped {count} {noun}."), count])?;
            Ok(())
        }
    }
}

/// The saved input `message_id` of this Chat.
fn require_input(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<ChatMessage, Error> {
    let not_input = || invalid(format!("'{message_id}' is not saved input of this Chat"));
    if !owned(connection, "chat_messages", chat_id, message_id)? {
        return Err(not_input());
    }
    read_message(connection, message_id)?
        .filter(|message| message.role == ChatRole::User && message.owner == ChatOwner::Main)
        .ok_or_else(not_input)
}

fn owns_running_chat(connection: &Connection, chat_id: &str, run_id: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM chats JOIN automation_runs
              ON automation_runs.id = chats.automation_run_id
              WHERE chats.id = ?1 AND automation_runs.id = ?2
              AND automation_runs.status = 'running')",
        params![chat_id, run_id],
        |row| row.get(0),
    )?)
}

/// Whether this owner of an unattended Chat may still send in it. A planning Turn
/// belongs to no run: it owns its Chat while its claim holds.
fn unattended_owns(connection: &Connection, chat_id: &str, owner: &str) -> Result<bool, Error> {
    if crate::today::is_planning_claim(owner) {
        crate::today::planning_owns(connection, chat_id, owner)
    } else {
        owns_running_chat(connection, chat_id, owner)
    }
}

/// The one message this owner of an unattended Chat may send.
fn unattended_prompt(
    connection: &Connection,
    chat_id: &str,
    owner: &str,
) -> Result<Option<String>, Error> {
    if crate::today::is_planning_claim(owner) {
        return Ok(connection
            .query_row(
                "SELECT json_extract(outcome, '$') FROM request_outcomes
                 WHERE id = ?1 AND json_extract(request, '$.operation') = 'save_chat_input'
                     AND json_extract(request, '$.chat_id') = ?2
                     AND json_extract(request, '$.input_source') = 'planning_prompt'",
                params![owner, chat_id],
                |row| row.get(0),
            )
            .optional()?);
    }
    Ok(match automation_prompt_receipt(connection, chat_id)? {
        Some(AutomationPromptReceipt::Marked(id)) => Some(id),
        _ => None,
    })
}

fn set_aside_input(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
    move_from_queue: bool,
) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO chat_submission_attempts (id, chat_id, message_id, intent, delivery, decision) VALUES (?1, ?2, ?3, ?4, 'not_delivered', 'discarded')",
        params![
            uuid::Uuid::new_v4().to_string(),
            chat_id,
            message_id,
            name(ChatSubmissionIntent::NewTurn)?
        ],
    )?;
    let sequence = log(connection, chat_id, "message", message_id)?;
    if move_from_queue {
        connection.execute(
            "UPDATE chat_messages SET position = ?1 WHERE id = ?2",
            params![sequence, message_id],
        )?;
    }
    Ok(())
}

/// The marked receipt identifies the Prompt before its supervisor returns the save
/// outcome. Late delivery evidence still takes precedence.
pub(crate) fn set_aside_run_prompts(
    connection: &Connection,
    chat_id: &str,
    run_id: &str,
    notice: Option<&str>,
) -> Result<(), Error> {
    let mut ids = connection
        .prepare_cached(
            "SELECT json_extract(outcome, '$') FROM request_outcomes
         WHERE json_extract(request, '$.input_source') = 'run_prompt'
           AND json_extract(request, '$.chat_id') = ?1
           AND json_extract(request, '$.run_id') = ?2",
        )?
        .query_map(params![chat_id, run_id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    match automation_prompt_receipt(connection, chat_id)? {
        Some(AutomationPromptReceipt::Marked(id)) => ids.push(id),
        // The ID alone cannot distinguish the person's input from an old Prompt.
        // Keep the row for review without automatically dispatching it on takeover.
        Some(AutomationPromptReceipt::Unmarked(id))
            if read_message(connection, &id)?.is_some_and(|message| message.queued) =>
        {
            connection.execute("UPDATE chats SET queue_paused = 1 WHERE id = ?1", [chat_id])?;
        }
        Some(AutomationPromptReceipt::Unmarked(_)) | None => {}
    }
    let mut settled = false;
    for id in ids {
        let Some(message) = read_message(connection, &id)? else {
            continue;
        };
        match message.standing() {
            ChatInputStanding::Delivered | ChatInputStanding::SetAside => continue,
            ChatInputStanding::AwaitsDecision => {
                decide(
                    connection,
                    chat_id,
                    &message,
                    ChatDeliveryDecision::Discarded,
                )?;
            }
            ChatInputStanding::Queued => set_aside_input(connection, chat_id, &id, true)?,
            ChatInputStanding::Sending => set_aside_input(connection, chat_id, &id, false)?,
        }
        settled = true;
    }
    if !settled {
        return Ok(());
    }
    if let Some(text) = notice {
        observe(
            connection,
            chat_id,
            &ChatObservation::Notice {
                notice_id: Uuid::new_v4().to_string(),
                text: text.to_owned(),
                from_harness: false,
            },
            None,
        )?;
    }
    trim(connection, chat_id)
}

fn store_message_note(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
    note: &ChatMessageNote,
) -> Result<(), Error> {
    let stored = serde_json::to_string(note)?;
    let changed = connection.execute(
        "UPDATE chat_messages SET note = ?3 WHERE id = ?2 AND chat_id = ?1 AND role = 'user'",
        params![chat_id, message_id, stored],
    )?;
    if changed == 0 {
        return Err(invalid("the message the note belongs to is missing"));
    }
    log(connection, chat_id, "message", message_id)?;
    sub_agents::set_notice(connection, chat_id, &[])?;
    background_tasks::set_notice(connection, chat_id, &[])
}

/// Records the person's decision on the submission of `message` whose delivery is
/// still unknown. A later decision replaces an earlier one that was not carried out.
fn decide(
    connection: &Connection,
    chat_id: &str,
    message: &ChatMessage,
    decision: ChatDeliveryDecision,
) -> Result<i64, Error> {
    handover::require_not_closed_opening(connection, &message.id)?;
    let attempt = message
        .open_question()
        .filter(|_| message.awaits_decision())
        .filter(|_| {
            handover::pending_openings(connection, &[&message.id]).is_ok_and(|ids| ids.is_empty())
        })
        .ok_or_else(|| Error::ChatSubmissionUnresolved(message.id.clone()))?;
    connection.execute(
        "UPDATE chat_submission_attempts SET decision = ?2 WHERE id = ?1",
        params![attempt.id, name(decision)?],
    )?;
    log(connection, chat_id, "message", &message.id)
}

/// Records that nothing more will be observed from this Chat's runtime: the active turn's
/// outcome is unknown, possible submissions are uncertain, and open requests expire.
fn lose_contact(
    connection: &Connection,
    chat_id: &str,
    detail: &str,
    ending: &str,
    receipt: Option<&mut ChatTurnReceipt>,
    include_parts: bool,
) -> Result<(), Error> {
    let ids = |sql: &str| -> Result<Vec<String>, Error> {
        let mut statement = connection.prepare(sql)?;
        let ids = statement
            .query_map([chat_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    };
    crate::artifacts::attempts::end_for_chat(connection, chat_id)?;
    let mut receipt = receipt;
    for id in ids("SELECT id FROM chat_turns WHERE chat_id = ?1 AND state = 'active'")? {
        let ended_at = receipt::record_turn_boundary(
            connection,
            chat_id,
            receipt::Boundary::End(&id),
            receipt.as_deref_mut(),
        )?;
        log(connection, chat_id, "turn", &id)?;
        connection.execute(
            &format!("UPDATE chat_turns SET state = 'unknown', detail = ?2, ending = ?3, ended_at = COALESCE(?4, {NOW}) WHERE id = ?1"),
            params![id, detail, ending, ended_at],
        )?;
        if ended_at.is_some() {
            // Legacy writes can share the end's millisecond. Capture before another
            // connection can commit a write with that timestamp.
            observe(
                connection,
                chat_id,
                &ChatObservation::CaptureAgentChanges { turn_id: id },
                None,
            )?;
        }
    }
    for id in ids("SELECT id FROM chat_tools WHERE chat_id = ?1 AND state = 'running'")? {
        connection.execute(
            "UPDATE chat_tools SET state = 'unknown' WHERE id = ?1",
            [&id],
        )?;
        log(connection, chat_id, "tool", &id)?;
    }
    credit::close_windows(connection, chat_id)?;
    expire_interactions(connection, chat_id, None, include_parts)?;
    sub_agents::lose_contact(connection, chat_id)?;
    background_tasks::lose_contact(connection, chat_id)?;
    for id in ids("SELECT DISTINCT a.message_id
         FROM chat_messages m
         CROSS JOIN chat_submission_attempts a ON a.message_id = m.id
         WHERE m.chat_id = ?1
           AND a.chat_id = ?1
           AND a.delivery = 'possible'
           AND a.turn_id IS NULL")?
    {
        connection.execute(
            "UPDATE chat_submission_attempts SET delivery = 'uncertain', detail = ?2 WHERE message_id = ?1 AND delivery = 'possible' AND turn_id IS NULL",
            params![id, detail],
        )?;
        log(connection, chat_id, "message", &id)?;
    }
    handover::settle_opening(connection, chat_id, Evidence::ContactLost);
    trim(connection, chat_id)
}

/// Removes the Chats matching `filter` (a condition on `chats`) with every record
/// they hold. Only run retention deletes a Chat; a person's Chats are trashed.
pub(crate) fn delete_where(
    connection: &Connection,
    filter: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<(), Error> {
    crate::dispatch::before_authority_change(connection)?;
    // What kept the pictures of the notes their messages shared in use.
    connection.execute(
        &format!(
            "DELETE FROM embedded_attachments WHERE source_id IN (
                 SELECT id FROM chat_input_notes
                 WHERE chat_id IN (SELECT id FROM chats WHERE {filter}))"
        ),
        params,
    )?;
    // Children before the rows they reference.
    for table in [
        "chat_link_observations",
        "chat_sub_agent_link_suppressions",
        "chat_link_suppressions",
        "chat_sub_agent_links",
        "chat_record_writes",
        "chat_artifact_versions",
        "chat_changes",
        "chat_context_receipts",
        "chat_handover_briefs",
        "chat_held_messages",
        "chat_handover_files",
        "chat_handovers",
        "chat_agent_requests",
        "chat_input_notes",
        "design_message_comments",
        "design_messages",
        "chat_boards",
        "note_chat_origins",
        "chat_participants",
        "chat_session_resets",
        "chat_session_participants",
        "chat_background_tasks",
        "chat_sub_agent_runs",
        "chat_sub_agents",
        "chat_step_windows",
        "chat_notices",
        "chat_interactions",
        "chat_tools",
        "chat_submission_attempts",
        "chat_messages",
        "chat_turns",
        "chat_sessions",
        "chat_links",
    ] {
        connection.execute(
            &format!("DELETE FROM {table} WHERE chat_id IN (SELECT id FROM chats WHERE {filter})"),
            params,
        )?;
    }
    connection.execute(&format!("DELETE FROM chats WHERE {filter}"), params)?;
    Ok(())
}

fn record_session(
    connection: &Connection,
    id: &str,
    native_session_id: &str,
    origin: ChatSessionOrigin,
    harness: &str,
) -> Result<(), Error> {
    // A native ID can be reused by another Harness or Codex account.
    let current: Option<String> = connection
        .prepare_cached(
            "SELECT s.native_session_id FROM chat_sessions s
             JOIN chats c ON c.id = s.chat_id
             LEFT JOIN chat_session_participants p ON p.session_id = s.id
             WHERE s.chat_id = ?1 AND s.harness = ?2
               AND json_extract(s.codex_account, '$.id') IS
                   json_extract(CASE WHEN c.harness = ?2 THEN c.codex_account END, '$.id')
               AND p.participant IS (SELECT participant FROM chat_participants WHERE chat_id = ?1)
             ORDER BY s.position DESC LIMIT 1",
        )?
        .query_row(params![id, harness], |row| row.get(0))
        .optional()?;
    if current.as_deref() == Some(native_session_id) {
        return Ok(());
    }
    let session = Uuid::new_v4().to_string();
    let position = log(connection, id, "session", &session)?;
    connection.execute(
        "INSERT INTO chat_sessions (id, chat_id, position, native_session_id, origin, harness, codex_account)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT codex_account FROM chats WHERE id = ?2 AND harness = ?6))",
        params![session, id, position, native_session_id, name(origin)?, harness],
    )?;
    if let Some(participant) = addressing::participant(connection, id)? {
        connection.execute(
            "INSERT INTO chat_session_participants (session_id, chat_id, participant) VALUES (?1, ?2, ?3)",
            params![session, id, participant],
        )?;
    }
    log(connection, id, "chat", id)?;
    Ok(())
}

fn set_effective_settings(connection: &Connection, id: &str, settings: &str) -> Result<(), Error> {
    let settings: String = settings
        .chars()
        .take(CHAT_EFFECTIVE_SETTINGS_LIMIT)
        .collect();
    connection
        .prepare_cached("UPDATE chats SET effective_settings = ?2 WHERE id = ?1")?
        .execute(params![id, settings])?;
    Ok(())
}

fn set_queue_paused(connection: &Connection, id: &str, paused: bool) -> Result<(), Error> {
    connection
        .prepare_cached("UPDATE chats SET queue_paused = ?2 WHERE id = ?1")?
        .execute(params![id, paused])?;
    if paused {
        clear_continue_at(connection, id)?;
    }
    handover::record_pause(connection, id, paused)?;
    Ok(())
}

fn clear_continue_at(connection: &Connection, id: &str) -> Result<(), Error> {
    connection
        .prepare_cached(
            "UPDATE chats SET continue_at = NULL WHERE id = ?1 AND continue_at IS NOT NULL",
        )?
        .execute([id])?;
    handover::drop_restart(connection, id)
}

fn normalize_continue_at(raw: &str) -> Result<String, Error> {
    let parsed = chrono::DateTime::parse_from_rfc3339(raw.trim())
        .map_err(|_| invalid("continue time must be an RFC 3339 timestamp"))?
        .with_timezone(&chrono::Utc);
    if !(0..=CHAT_RESET_TIME_MAX).contains(&parsed.timestamp()) {
        return Err(invalid("continue time is out of range"));
    }
    Ok(parsed.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

fn read_sub_agent_link_pairs(
    connection: &Connection,
    chat_id: &str,
) -> Result<Vec<(String, String)>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT sub_agent_id, ticket_id FROM chat_sub_agent_links WHERE chat_id = ?1 ORDER BY rowid",
    )?;
    let mut pairs = statement
        .query_map([chat_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    auto_link::resolve_sub_agent_links_in_memory(connection, chat_id, &mut pairs)?;
    Ok(pairs)
}

fn read_sub_agent_link_pairs_for_chats(
    connection: &Connection,
    chat_ids: &[&str],
) -> Result<HashMap<String, Vec<(String, String)>>, Error> {
    if chat_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let json = serde_json::to_string(chat_ids)?;
    let mut by_chat: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut statement = connection.prepare_cached(
        "SELECT chat_id, sub_agent_id, ticket_id FROM chat_sub_agent_links
         WHERE chat_id IN (SELECT value FROM json_each(?1))
         ORDER BY chat_id, rowid",
    )?;
    for row in statement.query_map([&json], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })? {
        let (chat_id, sub_agent_id, ticket_id) = row?;
        by_chat
            .entry(chat_id)
            .or_default()
            .push((sub_agent_id, ticket_id));
    }
    drop(statement);
    auto_link::resolve_sub_agent_links_in_memory_batch(connection, chat_ids, &mut by_chat)?;
    Ok(by_chat)
}

fn linked_record_select(kind: ChatLinkKind) -> String {
    match kind {
        ChatLinkKind::Project => "SELECT NULL, substr(name, 1, 200), 0 FROM projects".to_owned(),
        ChatLinkKind::Ticket => {
            "SELECT reference, substr(title, 1, 200), trashed FROM tickets".to_owned()
        }
        ChatLinkKind::Document => format!(
            "SELECT NULL, {}, d.trashed FROM documents d",
            crate::documents::HEADING
        ),
        ChatLinkKind::Plan => "SELECT NULL, substr(name, 1, 200), 0 FROM plans".to_owned(),
    }
}

fn linked_record_fields(row: &Row<'_>) -> rusqlite::Result<(Option<String>, String, bool)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

fn load_linked_ticket_details(
    connection: &Connection,
    ticket_ids: &[&str],
) -> Result<HashMap<String, SubAgentLinkedTicket>, Error> {
    if ticket_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids = serde_json::to_string(ticket_ids)?;
    let mut statement = connection.prepare_cached(&format!(
        "SELECT id, reference, substr(title, 1, 200), status, trashed, {}
         FROM tickets t WHERE id IN (SELECT value FROM json_each(?1))",
        crate::statuses::ref_sql("t")
    ))?;
    let rows = statement
        .query_map([&ids], |row| {
            let ticket = SubAgentLinkedTicket {
                id: row.get(0)?,
                reference: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
                trashed: row.get(4)?,
                project_status: row.get(5)?,
            };
            Ok((ticket.id.clone(), ticket))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    Ok(rows)
}

impl Workspace {
    /// A live Chat command can be retried without waiting through the normal
    /// Workspace busy timeout and delaying Harness events.
    pub fn try_chat_write<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.with_chat_busy_timeout(std::time::Duration::ZERO, operation)
    }

    /// Like [`Self::try_chat_write`], but waits up to `timeout` for a brief competing
    /// Workspace writer (such as another Chat's journal commit) before returning
    /// [`crate::FailureKind::WorkspaceLocked`].
    pub fn try_chat_write_within<T>(
        &mut self,
        timeout: std::time::Duration,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.with_chat_busy_timeout(timeout, operation)
    }

    /// Acquires the write lock once, within both the busy wait and the deadline.
    /// Once a write starts, returns its actual result even if the deadline passes.
    pub fn try_chat_write_before<T>(
        &mut self,
        wait: std::time::Duration,
        deadline: std::time::Instant,
        operation: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.with_chat_busy_timeout(wait, |workspace| {
            let previous = workspace
                .chat_write_budget
                .replace(write_scope::ChatWriteBudget { deadline, wait });
            let result = operation(workspace);
            workspace.chat_write_budget = previous;
            result
        })
    }

    /// One immediate transaction: records and their change entries commit together or not at all.
    pub(crate) fn chat_write<T>(
        &self,
        write: impl FnOnce(&Connection) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.connection.is_autocommit() {
            write_scope::run_chat(&self.connection, true, self.chat_write_budget, write)
        } else {
            write_scope::run_savepoint(&self.connection, || write(&self.connection))
        }
    }

    fn update_chat(
        &mut self,
        id: &str,
        update: impl FnOnce(&Connection) -> Result<(), Error>,
    ) -> Result<Chat, Error> {
        self.update_chat_if(id, || true, update)
    }

    fn update_chat_if(
        &mut self,
        id: &str,
        still_current: impl FnOnce() -> bool,
        update: impl FnOnce(&Connection) -> Result<(), Error>,
    ) -> Result<Chat, Error> {
        self.chat_write(|connection| {
            let chat = read_chat(connection, id)?;
            if !still_current() {
                return Ok(chat);
            }
            update(connection)?;
            log(connection, id, "chat", id)?;
            trim(connection, id)?;
            read_chat(connection, id)
        })
    }

    /// Create a Chat. Repeating `command_id` with the same content returns the first Chat.
    pub fn create_chat(&mut self, command_id: Option<&str>, chat: NewChat) -> Result<Chat, Error> {
        self.chat_write(|connection| create_chat_in(connection, command_id, chat))
    }

    /// The profile snapshot of a recorded create, including System login (`Some(None)`).
    /// A command without a receipt returns `None`.
    pub fn chat_creation_account(
        &self,
        command_id: &str,
    ) -> Result<Option<Option<CodexAccount>>, Error> {
        let Some((stored, _)) = request_outcome(&self.connection, command_id)? else {
            return Ok(None);
        };
        let request: Value = serde_json::from_str(&stored)?;
        if request["operation"] != "create_chat" {
            return Err(Error::RequestConflict(command_id.to_owned()));
        }
        Ok(Some(
            request
                .pointer("/start_picks/codex_account")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?,
        ))
    }

    /// What the request that created this Chat picked, until a session used it: none
    /// once a turn ran or a session reported its model.
    pub fn chat_unused_start_picks(&self, chat_id: &str) -> Result<UnusedStartPicks, Error> {
        let picks: Option<String> = self
            .connection
            .query_row(
                "SELECT json_extract(request, '$.start_picks') FROM request_outcomes, chats
                 WHERE chats.id = ?1
                   AND json_extract(request, '$.operation') = 'create_chat'
                   AND json_extract(outcome, '$') = ?1
                   AND json_extract(chats.effective_settings, '$.model') IS NULL
                   AND NOT EXISTS(SELECT 1 FROM chat_turns WHERE chat_id = ?1)",
                [chat_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        Ok(picks
            .map(|picks| serde_json::from_str(&picks))
            .transpose()?
            .unwrap_or_default())
    }

    /// Finds the Chat created by this request without starting a new write.
    pub fn replay_chat_creation(
        &self,
        command_id: &str,
        chat: &NewChat,
        picks: ChatStartPicks<'_>,
        text: &str,
        files: &[ChatAttachmentContent],
    ) -> Result<Option<ChatCreationReplay>, Error> {
        let (request, settings_only, legacy) = creation_requests(chat, picks, text, files);
        crate::read_scope::run(&self.connection, |connection| {
            replay_chat_creation(connection, command_id, &request, &settings_only, &legacy)
        })
    }

    /// Binds the selected settings and first input before the host prepares the
    /// execution folder and saves the input itself.
    pub fn create_chat_for_first_message(
        &mut self,
        command_id: &str,
        chat: NewChat,
        picks: ChatStartPicks<'_>,
        text: &str,
        files: &[ChatAttachmentContent],
    ) -> Result<Chat, Error> {
        self.create_chat_for_first_message_at(command_id, chat, picks, text, files, None)
    }

    /// Creates the Chat and attaches the stable checkout ID in the same transaction.
    pub fn create_chat_for_first_message_in_worktree(
        &mut self,
        command_id: &str,
        chat: NewChat,
        picks: ChatStartPicks<'_>,
        text: &str,
        files: &[ChatAttachmentContent],
        worktree_id: Uuid,
    ) -> Result<Chat, Error> {
        self.create_chat_for_first_message_at(
            command_id,
            chat,
            picks,
            text,
            files,
            Some(worktree_id),
        )
    }

    fn create_chat_for_first_message_at(
        &mut self,
        command_id: &str,
        chat: NewChat,
        picks: ChatStartPicks<'_>,
        text: &str,
        files: &[ChatAttachmentContent],
        worktree_id: Option<Uuid>,
    ) -> Result<Chat, Error> {
        let (request, settings_only, legacy) = creation_requests(&chat, picks, text, files);
        self.chat_write(|connection| {
            if let Some(ChatCreationReplay::Exact(chat) | ChatCreationReplay::Legacy(chat)) =
                replay_chat_creation(connection, command_id, &request, &settings_only, &legacy)?
            {
                if crate::managed_worktrees::chat_worktree_id(connection, &chat.id)? != worktree_id
                {
                    return Err(Error::RequestConflict(command_id.to_owned()));
                }
                return Ok(chat);
            }
            if worktree_id.is_none() && !chat.folder_managed {
                crate::managed_worktrees::require_worktree_selection(
                    connection,
                    std::path::Path::new(&chat.execution_folder),
                )?;
            }
            if text.trim().is_empty() && files.is_empty() {
                return Err(invalid("Chat input must not be empty"));
            }
            if !files.is_empty() {
                let limit = crate::attachments::upload_limit(connection)?;
                for file in files {
                    file.ensure_fits(limit)?;
                }
            }
            let created = create_chat_with_request(
                connection,
                Some(command_id),
                chat,
                request,
                picks.codex_account,
            )?;
            if let Some(id) = worktree_id {
                crate::managed_worktrees::attach_chat(connection, &created, id)?;
            }
            Ok(created)
        })
    }

    /// Creates a Chat branched from an earlier message in `branch.source_chat_id`, copying setup
    /// and optional forked native session without copying earlier transcript items.
    pub fn create_chat_for_branch(
        &mut self,
        command_id: &str,
        branch: NewBranchChat<'_>,
    ) -> Result<Chat, Error> {
        let NewBranchChat {
            chat,
            source_chat_id,
            source_message_id,
            forked_native_session_id,
            codex_account,
            effective_settings,
            worktree_id,
        } = branch;
        let request = json!({
            "operation": "create_chat_for_branch",
            "chat": chat,
            "source_chat_id": source_chat_id,
            "source_message_id": source_message_id,
            "forked_native_session_id": forked_native_session_id,
            "codex_account": codex_account,
            "worktree_id": worktree_id,
        });
        self.chat_write(|connection| {
            handover::require_not_opening(connection, source_message_id)?;
            let created =
                create_chat_with_request(connection, Some(command_id), chat, request, codex_account)?;
            connection.execute(
                "UPDATE chats SET continued_from_chat_id = ?2, continued_from_message_id = ?3 WHERE id = ?1",
                params![created.id, source_chat_id, source_message_id],
            )?;
            // The branch is still beside the board its source was started beside.
            connection.execute(
                "INSERT OR IGNORE INTO chat_boards (chat_id, board_id)
                 SELECT ?1, board_id FROM chat_boards WHERE chat_id = ?2",
                params![created.id, source_chat_id],
            )?;
            if let Some(settings) = effective_settings {
                set_effective_settings(connection, &created.id, settings)?;
            }
            if let Some(native_id) = forked_native_session_id.filter(|id| !id.trim().is_empty()) {
                let session_id = Uuid::new_v4().to_string();
                let position = log(connection, &created.id, "session", &session_id)?;
                connection.execute(
                    "INSERT INTO chat_sessions (id, chat_id, position, native_session_id, origin, harness, codex_account)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT codex_account FROM chats WHERE id = ?2))",
                    params![
                        session_id,
                        created.id,
                        position,
                        native_id,
                        name(ChatSessionOrigin::NativeResume)?,
                        created.harness
                    ],
                )?;
            }
            if let Some(id) = worktree_id {
                crate::managed_worktrees::attach_chat(connection, &created, id)?;
            }
            read_chat(connection, &created.id)
        })
    }

    /// Maps every editable turn-starting main-lane user message in `chat_id` to how a
    /// new Chat can branch from before it.
    pub fn chat_branch_targets(
        &self,
        chat_id: &str,
    ) -> Result<HashMap<String, ChatBranchTarget>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let chat = read_chat(connection, chat_id)?;
            if chat.trashed {
                return Ok(HashMap::new());
            }
            let can_branch =
                |harness: &str| crate::harnesses::descriptor(harness).filter(|d| d.can_branch);
            let fresh_pos: Option<i64> = connection.query_row(
                "SELECT MAX(position) FROM chat_sessions WHERE chat_id = ?1 AND origin = 'fresh_session'",
                [chat_id],
                |row| row.get(0),
            )?;
            let since = fresh_pos.unwrap_or(i64::MIN);
            struct TurnPoint {
                id: String,
                position: i64,
                state: ChatTurnState,
                native_turn_id: Option<String>,
                branch_point_id: Option<String>,
                harness: String,
                native_session_id: Option<String>,
            }
            let mut turn_stmt = connection.prepare(
                "SELECT id, position, state, native_turn_id, branch_point_id, harness, native_session_id
                   FROM chat_turns
                  WHERE chat_id = ?1 AND position > ?2
                  ORDER BY position ASC",
            )?;
            let turns: Vec<TurnPoint> = turn_stmt
                .query_map(params![chat_id, since], |row| {
                    Ok(TurnPoint {
                        id: row.get(0)?,
                        position: row.get(1)?,
                        state: named(row, 2)?,
                        native_turn_id: row.get(3)?,
                        branch_point_id: row.get(4)?,
                        harness: row.get(5)?,
                        native_session_id: row.get(6)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            let last_binding_change: Option<i64> = connection.query_row(
                "SELECT MAX(position) FROM chat_handovers
                  WHERE chat_id = ?1 AND phase = 'accepted'
                    AND (from_harness <> to_harness
                         OR json_extract(from_account, '$.id') IS NOT to_account)",
                [chat_id],
                |row| row.get(0),
            )?;
            let on_current_binding = |turn: &TurnPoint| {
                turn.harness == chat.harness
                    && last_binding_change.is_none_or(|position| turn.position >= position)
            };
            // An exact ID is usable only if the recorded sessions agree on its account.
            let mut account_stmt = connection.prepare_cached(
                "SELECT s.codex_account, EXISTS (
                     SELECT 1 FROM chat_sessions other
                      WHERE other.chat_id = s.chat_id AND other.harness = s.harness
                        AND other.native_session_id = s.native_session_id
                        AND json_extract(other.codex_account, '$.id')
                            IS NOT json_extract(s.codex_account, '$.id')
                 )
                   FROM chat_sessions s
                  WHERE s.chat_id = ?1 AND s.harness = ?2 AND s.native_session_id = ?3
                  ORDER BY s.position DESC LIMIT 1",
            )?;
            let mut home = |turn: &TurnPoint,
                            session: Option<&str>|
             -> Result<Option<ChatBranchHome>, Error> {
                let codex_account = if turn.harness == "codex" {
                    let stored: Option<(Option<String>, bool)> = account_stmt
                        .query_row(params![chat_id, turn.harness, session], |row| {
                            Ok((row.get(0)?, row.get(1)?))
                        })
                        .optional()?;
                    match stored {
                        Some((_, true)) => return Ok(None),
                        Some((account, false)) => account
                            .map(|account| serde_json::from_str(&account))
                            .transpose()?,
                        None if on_current_binding(turn) => chat.codex_account.clone(),
                        None => return Ok(None),
                    }
                } else {
                    None
                };
                Ok(Some(ChatBranchHome {
                    harness: turn.harness.clone(),
                    codex_account,
                }))
            };
            let turn_by_id: HashMap<&str, &TurnPoint> =
                turns.iter().map(|turn| (turn.id.as_str(), turn)).collect();
            let mut prev_by_turn: HashMap<&str, Option<&TurnPoint>> = HashMap::new();
            let mut previous: Option<&TurnPoint> = None;
            for turn in &turns {
                prev_by_turn.insert(&turn.id, previous);
                previous = Some(turn);
            }
            let mut msg_stmt = connection.prepare_cached(&format!(
                "SELECT id, turn_id
                   FROM chat_messages m
                  WHERE chat_id = ?1
                    AND NOT {OPENING}
                    AND position > ?2
                    AND role = 'user'
                    AND sub_agent_id IS NULL
                    AND queue_position IS NULL
                    AND editing = 0
                  ORDER BY position ASC",
                OPENING = handover::OPENING
            ))?;
            let messages: Vec<(String, Option<String>)> = msg_stmt
                .query_map(params![chat_id, since], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })?
                .collect::<Result<_, _>>()?;
            if messages.is_empty() {
                return Ok(HashMap::new());
            }
            let message_ids: Vec<&str> = messages.iter().map(|(id, _)| id.as_str()).collect();
            let ids_json = serde_json::to_string(&message_ids)?;
            let mut attempt_stmt = connection.prepare_cached(
                "SELECT message_id, intent, turn_id
                   FROM chat_submission_attempts
                  WHERE message_id IN (SELECT value FROM json_each(?1))
                    AND chat_id = ?2
                  ORDER BY message_id, rowid ASC",
            )?;
            let mut last_intent: HashMap<String, ChatSubmissionIntent> = HashMap::new();
            let mut last_turn: HashMap<String, String> = HashMap::new();
            for row in attempt_stmt.query_map(params![ids_json, chat_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    named::<ChatSubmissionIntent>(row, 1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })? {
                let (message_id, intent, turn_id) = row?;
                last_intent.insert(message_id.clone(), intent);
                if let Some(turn_id) = turn_id {
                    last_turn.insert(message_id, turn_id);
                }
            }
            let mut targets = HashMap::new();
            let mut seen_turns: HashSet<String> = HashSet::new();
            for (message_id, msg_turn_id) in messages {
                if last_intent.get(&message_id) == Some(&ChatSubmissionIntent::Steer) {
                    continue;
                }
                let Some(turn_id) = last_turn.remove(&message_id).or(msg_turn_id) else {
                    continue;
                };
                let Some(prev) = prev_by_turn.get(turn_id.as_str()).copied() else {
                    continue;
                };
                let own = turn_by_id.get(turn_id.as_str()).copied();
                if !seen_turns.insert(turn_id) {
                    continue;
                }
                match prev {
                    None => {
                        // Nothing came before: it starts afresh where it was answered.
                        if let Some(own) = own
                            && can_branch(&own.harness).is_some()
                            && (fresh_pos.is_some() || chat.continued_from_chat_id.is_none())
                            && let Some(on) = home(own, own.native_session_id.as_deref())?
                        {
                            targets.insert(message_id, ChatBranchTarget::NewSession { on });
                        }
                    }
                    Some(prev_turn) => {
                        if prev_turn.state == ChatTurnState::Active {
                            continue;
                        }
                        let Some(descriptor) = can_branch(&prev_turn.harness) else {
                            continue;
                        };
                        // The legacy fallback is only safe within the same binding.
                        let current = on_current_binding(prev_turn)
                            .then_some(chat.native_session_id.as_deref())
                            .flatten();
                        let Some(session) = prev_turn
                            .native_session_id
                            .as_deref()
                            .or(current)
                            .filter(|s| !s.is_empty())
                        else {
                            continue;
                        };
                        let up_to = match descriptor.branch_point_source {
                            crate::harnesses::BranchPointSource::NativeTurnId => {
                                prev_turn.native_turn_id.as_deref()
                            }
                            crate::harnesses::BranchPointSource::BranchPointId => {
                                prev_turn.branch_point_id.as_deref()
                            }
                            crate::harnesses::BranchPointSource::None => None,
                        }
                        .filter(|id| !id.is_empty());
                        if let Some(up_to) = up_to
                            && let Some(on) = home(prev_turn, Some(session))?
                        {
                            targets.insert(
                                message_id,
                                ChatBranchTarget::Fork {
                                    session: session.to_owned(),
                                    up_to: up_to.to_owned(),
                                    on,
                                },
                            );
                        }
                    }
                }
            }
            Ok(targets)
        })
    }

    /// Preflight before allocating an external resource for a first send.
    pub fn validate_chat_links(&self, links: &[ChatLink]) -> Result<(), Error> {
        for link in links {
            ensure_link_target(&self.connection, link)?;
        }
        Ok(())
    }

    pub fn chat(&self, id: &str) -> Result<Chat, Error> {
        crate::read_scope::run(&self.connection, |connection| read_chat(connection, id))
    }

    /// The Chat's most recent turn, whatever its state.
    pub fn chat_latest_turn(&self, chat_id: &str) -> Result<Option<ChatTurn>, Error> {
        Ok(self
            .connection
            .prepare_cached(&format!(
                "SELECT {TURN_COLUMNS} FROM chat_turns WHERE chat_id = ?1 ORDER BY position DESC LIMIT 1"
            ))?
            .query_row([chat_id], turn_from_row)
            .optional()?)
    }

    /// The requests of the Chat that wait for an answer, whatever the history window of a
    /// snapshot reached: a request an older burst of history has pushed out of it is still
    /// answerable, and its asker is read from here.
    pub fn chat_pending_interactions(&self, chat_id: &str) -> Result<Vec<ChatItem>, Error> {
        self.read(|_| {
            let mut statement = self.connection.prepare_cached(
                "SELECT id FROM chat_interactions WHERE chat_id = ?1 AND state = 'pending' ORDER BY position",
            )?;
            let ids = statement
                .query_map([chat_id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            if ids.is_empty() {
                return Ok(Vec::new());
            }
            let refs: Vec<(&str, &str)> = ids.iter().map(|id| ("interaction", id.as_str())).collect();
            let mut loaded = read_items(&self.connection, &refs)?;
            let mut pending = Vec::with_capacity(ids.len());
            for id in ids {
                pending.extend(loaded.remove(&("interaction".to_owned(), id)));
            }
            Ok(pending)
        })
    }

    /// The Chat's linked records as they are now, in link order.
    pub fn chat_linked_records(&self, id: &str) -> Result<Vec<ChatLinkedRecord>, Error> {
        self.read(|_| {
            let links = read_chat(&self.connection, id)?.links;
            read_chat_linked_records(&self.connection, &links)
        })
    }

    /// [`Self::chat_linked_records`] reusing the resolved links on an already-loaded [`Chat`].
    pub fn chat_linked_records_for(&self, chat: &Chat) -> Result<Vec<ChatLinkedRecord>, Error> {
        self.read(|_| read_chat_linked_records(&self.connection, &chat.links))
    }

    /// One row per supplied Chat, in its resolved link order. The Chat already includes
    /// pending auto-links and suppressions that a join on chat_links alone would miss.
    pub fn chat_list_tickets(&self, chats: &[Chat]) -> Result<Vec<Vec<ChatListTicket>>, Error> {
        let mut ids = HashMap::<_, Vec<_>>::new();
        for link in chats.iter().flat_map(|chat| &chat.links) {
            ids.entry(link.kind).or_default().push(link.id.as_str());
        }
        if ids.is_empty() {
            return Ok(vec![Vec::new(); chats.len()]);
        }
        self.read(|_| {
            let ticket_ids = ids.remove(&ChatLinkKind::Ticket).unwrap_or_default();
            let tickets = load_linked_ticket_details(&self.connection, &ticket_ids)?;
            // List rows discard other labels, but corrupt linked records must still fail the read.
            for (kind, targets) in ids {
                let sql = format!(
                    "{} WHERE id IN (SELECT value FROM json_each(?1))",
                    linked_record_select(kind)
                );
                let mut statement = self.connection.prepare_cached(&sql)?;
                let mut rows = statement.query([serde_json::to_string(&targets)?])?;
                while let Some(row) = rows.next()? {
                    linked_record_fields(row)?;
                }
            }

            let mut rows = Vec::with_capacity(chats.len());
            for chat in chats {
                let mut row = Vec::new();
                for link in &chat.links {
                    if link.kind == ChatLinkKind::Ticket
                        && let Some(ticket) = tickets.get(&link.id)
                    {
                        row.push(ChatListTicket {
                            id: ticket.id.clone(),
                            reference: ticket.reference.clone(),
                            title: ticket.title.clone(),
                            status: ticket.status.parse()?,
                            project_status: ticket.project_status.clone(),
                        });
                    }
                }
                rows.push(row);
            }
            Ok(rows)
        })
    }

    /// Chats with the most recently changed first.
    // ponytail: unpaged; add a limit when workspaces hold thousands of Chats.
    pub fn list_chats(&self, filter: ChatListFilter) -> Result<Vec<Chat>, Error> {
        // A pending auto-link can become a stored link between the two reads.
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT {CHAT_COLUMNS} FROM chats WHERE {} ORDER BY {}",
                list_scope(filter),
                chat_list_order(filter)
            ))?;
            let mut chats = statement
                .query_map([], chat_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            hydrate_chat_list(connection, &mut chats)?;
            Ok(chats)
        })
    }

    /// Non-trashed, non-automation Chats directly linked to `link`, in Active then Archived order.
    pub fn chats_linked_to(&self, link: &ChatLink) -> Result<Vec<Chat>, Error> {
        let kind = name(link.kind)?;
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT {CHAT_COLUMNS} FROM chats
                 WHERE {FOLDER_PEER_SCOPE}
                   AND id IN (
                       SELECT chat_id FROM chat_links WHERE kind = ?1 AND target_id = ?2
                       UNION ALL
                       SELECT chat_id FROM chat_link_observations
                       WHERE resolved = 0 AND kind = ?1 AND target_id = ?2
                   )
                 ORDER BY archived, CASE WHEN archived = 0 THEN pinned END DESC, {LIST_ORDER}"
            ))?;
            let mut chats = statement
                .query_map(params![kind, link.id], chat_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            hydrate_chat_list(connection, &mut chats)?;
            chats.retain(|chat| {
                chat.links
                    .iter()
                    .any(|existing| existing.kind == link.kind && existing.id == link.id)
            });
            Ok(chats)
        })
    }

    /// Non-trashed, non-automation Chats matching `ids`, in Active then Archived order.
    pub fn visible_chats_by_ids(&self, ids: &[String]) -> Result<Vec<Chat>, Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids_json = serde_json::to_string(ids)?;
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT {CHAT_COLUMNS} FROM chats
                 WHERE {FOLDER_PEER_SCOPE} AND id IN (SELECT value FROM json_each(?1))
                 ORDER BY archived, CASE WHEN archived = 0 THEN pinned END DESC, {LIST_ORDER}"
            ))?;
            let mut chats = statement
                .query_map([&ids_json], chat_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            hydrate_chat_list(connection, &mut chats)?;
            Ok(chats)
        })
    }

    /// How many non-trashed, non-automation Chats currently use `folder` as their execution folder.
    pub fn count_chats_using_folder(&self, folder: &str) -> Result<usize, Error> {
        self.read(|_| {
            let count: i64 = self
                .connection
                .prepare_cached(&format!(
                    "SELECT COUNT(*) FROM chats WHERE {FOLDER_PEER_SCOPE} AND execution_folder = ?1"
                ))?
                .query_row([folder], |row| row.get(0))?;
            Ok(usize::try_from(count).unwrap_or(0))
        })
    }

    /// The other Chats in this saved execution folder, in Active then Archived list order.
    pub fn chat_folder_peers(&self, chat: &Chat) -> Result<Vec<FolderChat>, Error> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {FOLDER_PEER_COLUMNS} FROM chats
             WHERE execution_folder = ?1 AND id <> ?2
               AND {FOLDER_PEER_SCOPE}
             ORDER BY archived, CASE WHEN archived = 0 THEN pinned END DESC, {LIST_ORDER}"
        ))?;
        let peers = statement.query_map(
            params![chat.execution_folder, chat.id],
            folder_peer_from_row,
        )?;
        Ok(peers.collect::<Result<_, _>>()?)
    }

    /// The Chats a list shows, as [`Workspace::list_chats`] reads them, each with the
    /// other Chats outside the trash that work in its folder. A fixed number of queries
    /// however many Chats there are.
    pub fn chat_summaries(&self, filter: ChatListFilter) -> Result<Vec<ChatSummary>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare_cached(&format!(
                "SELECT {CHAT_COLUMNS} FROM chats WHERE {} ORDER BY {}",
                list_scope(filter),
                chat_list_order(filter)
            ))?;
            let mut chats = statement
                .query_map([], chat_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            if chats.is_empty() {
                return Ok(Vec::new());
            }
            let ids =
                serde_json::to_string(&chats.iter().map(|chat| &chat.id).collect::<Vec<_>>())?;
            let mut links: HashMap<String, Vec<ChatLink>> = HashMap::new();
            let mut statement = connection.prepare_cached(
                "SELECT chat_id, kind, target_id FROM chat_links WHERE chat_id IN (SELECT value FROM json_each(?1)) ORDER BY rowid",
            )?;
            for link in statement.query_map([&ids], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    ChatLink {
                        kind: named(row, 1)?,
                        id: row.get(2)?,
                    },
                ))
            })? {
                let (chat_id, link) = link?;
                links.entry(chat_id).or_default().push(link);
            }
            let mut turns = active_turns(connection, &ids)?;
            // The summary's folder peers are Active before Archived, newest first
            // within each section, independent of pinning.
            let mut seen_folders: HashSet<&str> = HashSet::new();
            let folders: Vec<&str> = chats
                .iter()
                .map(|chat| chat.execution_folder.as_str())
                .filter(|folder| seen_folders.insert(*folder))
                .collect();
            let folders_json = serde_json::to_string(&folders)?;
            let mut statement = connection.prepare_cached(&format!(
                "SELECT {FOLDER_PEER_COLUMNS}, execution_folder FROM chats
                  WHERE {FOLDER_PEER_SCOPE}
                    AND execution_folder IN (SELECT value FROM json_each(?1))
                  ORDER BY archived, {LIST_ORDER}"
            ))?;
            let mut by_folder: HashMap<String, Vec<FolderChat>> = HashMap::new();
            for found in statement.query_map([&folders_json], |row| {
                Ok((row.get::<_, String>(4)?, folder_peer_from_row(row)?))
            })? {
                let (folder, chat) = found?;
                by_folder.entry(folder).or_default().push(chat);
            }
            for chat in &mut chats {
                chat.links = links.remove(&chat.id).unwrap_or_default();
                chat.active_turn = turns.remove(&chat.id);
            }
            auto_link::resolve_summaries_links_in_memory(connection, &mut chats)?;
            Ok(chats
                .drain(..)
                .map(|chat| {
                    let folder_chats = by_folder
                        .get(&chat.execution_folder)
                        .map(|chats| {
                            chats
                                .iter()
                                .filter(|other| other.id != chat.id)
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    ChatSummary { chat, folder_chats }
                })
                .collect())
        })
    }

    /// Sets an explicit title for a Chat, or clears its title with `None`.
    pub fn set_chat_title(&mut self, id: &str, title: Option<&str>) -> Result<Chat, Error> {
        let title = title.map(str::trim);
        if let Some(title) = title
            && (title.is_empty()
                || title.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
                || title.chars().count() > 1000)
        {
            return Err(invalid(
                "a Chat title must be one non-empty line of at most 1000 characters",
            ));
        }
        self.chat_write(|connection| {
            let chat = read_chat(connection, id)?;
            if chat.trashed {
                return Err(invalid("restore the Chat from trash before renaming it"));
            }
            if chat.title.as_deref() == title && chat.title_is_custom == title.is_some() {
                return Ok(chat);
            }
            connection.execute(
                "UPDATE chats SET title = ?2, title_is_custom = ?3 WHERE id = ?1",
                params![id, title, title.is_some()],
            )?;
            log(connection, id, "chat", id)?;
            trim(connection, id)?;
            read_chat(connection, id)
        })
    }

    /// Gives a Chat the name of what it turned out to be about, unless the person named it.
    pub(crate) fn name_chat_after(&mut self, id: &str, title: &str) -> Result<(), Error> {
        self.chat_write(|connection| {
            let renamed = connection.execute(
                "UPDATE chats SET title = ?2
                 WHERE id = ?1 AND title_is_custom = 0 AND title IS NOT ?2",
                params![id, title.trim()],
            )?;
            if renamed > 0 {
                log(connection, id, "chat", id)?;
                trim(connection, id)?;
            }
            Ok(())
        })
    }

    /// Point the Chat at another folder, for example when its folder is missing after a restore.
    pub fn set_chat_execution_folder(
        &mut self,
        id: &str,
        folder: &str,
        managed: bool,
    ) -> Result<Chat, Error> {
        if folder.trim().is_empty() {
            return Err(invalid("a Chat needs an execution folder"));
        }
        if self.chat_worktree_id(id)?.is_some() {
            let mut chat = self.chat(id)?;
            chat.execution_folder = folder.to_owned();
            if !self.chat_execution_folder_available(&chat)? {
                return Err(crate::managed_worktrees::error(
                    "restore the original worktree, or choose another folder",
                ));
            }
        }
        // Folder recovery can also pick a checkout with no prior Chat link.
        // Hold the shared claim through the write so removal cannot win in between.
        let _worktree_use = self.acquire_managed_worktree_use(Path::new(folder))?;
        self.update_chat(id, |connection| {
            connection.execute(
                "UPDATE chats SET execution_folder = ?2, folder_managed = ?3 WHERE id = ?1",
                params![id, folder, managed],
            )?;
            Ok(())
        })
    }

    /// Logs a change of the Chat record with nothing stored changed, for a change views
    /// must see that lives outside the workspace, such as its folder going missing or
    /// coming back.
    pub fn mark_chat_changed(&mut self, id: &str) -> Result<Chat, Error> {
        self.update_chat(id, |_| Ok(()))
    }

    /// Add or remove a link. The linked record is validated but never changed.
    pub fn set_chat_link(
        &mut self,
        id: &str,
        link: ChatLink,
        present: bool,
    ) -> Result<Chat, Error> {
        self.update_chat(id, |connection| {
            mutate_chat_link(connection, id, &link, present, true)?;
            Ok(())
        })
    }

    /// Adds a message's new links together. Existing links are allowed, including
    /// those to Projects archived since they were linked.
    pub fn add_chat_links(&mut self, id: &str, links: &[ChatLink]) -> Result<bool, Error> {
        self.chat_write(|connection| add_links(connection, id, links))
    }

    /// Explicitly link a target record to the current Chat or sub-agent from the CLI.
    /// Clears any unlink suppression, inserts idempotently, and emits `chat_changes`
    /// only when newly added without triggering live session context re-injection.
    pub fn cli_chat_link(
        &mut self,
        chat_id: &str,
        call_id: Option<&str>,
        target: ChatLinkTarget,
    ) -> Result<CliChatLinkResult, Error> {
        self.cli_chat_link_mutation(chat_id, call_id, target, true)
    }

    /// Explicitly unlink a target record from the current Chat or sub-agent via the CLI.
    /// Deletes from the target's links if present (emitting `chat_changes` if removed)
    /// and records an unlink suppression.
    pub fn cli_chat_unlink(
        &mut self,
        chat_id: &str,
        call_id: Option<&str>,
        target: ChatLinkTarget,
    ) -> Result<CliChatLinkResult, Error> {
        self.cli_chat_link_mutation(chat_id, call_id, target, false)
    }

    fn cli_chat_link_mutation(
        &mut self,
        chat_id: &str,
        call_id: Option<&str>,
        target: ChatLinkTarget,
        present: bool,
    ) -> Result<CliChatLinkResult, Error> {
        self.chat_write(|connection| {
            read_chat(connection, chat_id)?;
            let match_refs = target_match_refs(connection, &target)?;
            let ref_slices: Vec<&str> = match_refs.iter().map(String::as_str).collect();
            let command = if present {
                auto_link::CliLinkCommand::Link { refs: &ref_slices }
            } else {
                auto_link::CliLinkCommand::Unlink { refs: &ref_slices }
            };
            let caller = auto_link::resolve_cli_caller(connection, chat_id, call_id, command)?;
            match caller {
                auto_link::Caller::Ambiguous => Err(invalid(
                    "cannot determine which agent in this Chat ran this command; retry when overlapping commands are not running",
                )),
                auto_link::Caller::SubAgent(native_id) => {
                    if !matches!(target, ChatLinkTarget::Ticket(_)) {
                        return Err(Error::InvalidChatLinkTarget(
                            "sub-agents can only link Tickets".into(),
                        ));
                    }
                    let (link, reference) = resolve_cli_target(connection, &target, present)?;
                    let changed = mutate_sub_agent_ticket_link(
                        connection, chat_id, &native_id, &link.id, present, false,
                    )?;
                    Ok(CliChatLinkResult {
                        scope: ChatLinkScope::SubAgent,
                        chat_id: chat_id.to_owned(),
                        sub_agent_id: Some(native_id),
                        kind: ChatLinkKind::Ticket,
                        id: link.id,
                        reference,
                        changed,
                    })
                }
                auto_link::Caller::MainAgent => {
                    let (link, reference) = resolve_cli_target(connection, &target, present)?;
                    let changed =
                        mutate_chat_link(connection, chat_id, &link, present, false)?;
                    if changed {
                        let seq = log(connection, chat_id, "chat", chat_id)?;
                        record_silent_link_change_seq(connection, chat_id, seq)?;
                        trim(connection, chat_id)?;
                    }
                    Ok(CliChatLinkResult {
                        scope: ChatLinkScope::Chat,
                        chat_id: chat_id.to_owned(),
                        sub_agent_id: None,
                        kind: link.kind,
                        id: link.id,
                        reference,
                        changed,
                    })
                }
            }
        })
    }

    /// Return the active linked records for the current Chat or sub-agent caller.
    pub fn cli_chat_links(
        &self,
        chat_id: &str,
        call_id: Option<&str>,
    ) -> Result<CliChatLinksResult, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            read_chat(connection, chat_id)?;
            let caller = auto_link::resolve_cli_caller(
                connection,
                chat_id,
                call_id,
                auto_link::CliLinkCommand::Links,
            )?;
            match caller {
                auto_link::Caller::Ambiguous => Err(invalid(
                    "cannot determine which agent in this Chat ran this command; retry when overlapping commands are not running",
                )),
                auto_link::Caller::MainAgent => {
                    let links = self.chat_linked_records(chat_id)?;
                    Ok(CliChatLinksResult {
                        scope: ChatLinkScope::Chat,
                        chat_id: chat_id.to_owned(),
                        sub_agent_id: None,
                        links,
                    })
                }
                auto_link::Caller::SubAgent(native_id) => {
                    let pairs = read_sub_agent_link_pairs(connection, chat_id)?;
                    let ticket_ids: Vec<&str> = pairs
                        .iter()
                        .filter(|(sa, _)| sa == &native_id)
                        .map(|(_, tid)| tid.as_str())
                        .collect();
                    let details = load_linked_ticket_details(connection, &ticket_ids)?;
                    let links = ticket_ids
                        .into_iter()
                        .filter_map(|tid| {
                            details.get(tid).map(|ticket| ChatLinkedRecord {
                                kind: ChatLinkKind::Ticket,
                                id: ticket.id.clone(),
                                reference: Some(ticket.reference.clone()),
                                title: ticket.title.clone(),
                                trashed: ticket.trashed,
                            })
                        })
                        .collect();
                    Ok(CliChatLinksResult {
                        scope: ChatLinkScope::SubAgent,
                        chat_id: chat_id.to_owned(),
                        sub_agent_id: Some(native_id),
                        links,
                    })
                }
            }
        })
    }

    /// Archive hides a Chat; it does not stop its work or change its queue.
    pub fn set_chat_archived(&mut self, id: &str, archived: bool) -> Result<Chat, Error> {
        self.update_chat(id, |connection| {
            connection.execute(
                "UPDATE chats SET archived = ?2 WHERE id = ?1",
                params![id, archived],
            )?;
            Ok(())
        })
    }

    /// Move a Chat to or from the trash, keeping its history, queue, links and files.
    /// A trashed Chat accepts no new input or submission; the returned `active_turn`
    /// tells the host what it still has to stop. Restoring never dispatches anything.
    pub fn set_chat_trashed(&mut self, id: &str, trashed: bool) -> Result<Chat, Error> {
        self.update_chat(id, |connection| {
            if trashed {
                crate::dispatch::before_authority_change(connection)?;
            }
            connection.execute(
                "UPDATE chats SET trashed = ?2 WHERE id = ?1",
                params![id, trashed],
            )?;
            if trashed {
                clear_continue_at(connection, id)?;
                handover::cancel_for_chat(connection, id)?;
                crate::artifacts::attempts::end_for_chat(connection, id)?;
            }
            Ok(())
        })
    }

    /// Saves or clears a scheduled continuation time (`RFC 3339`) for a non-trashed Chat.
    pub fn set_chat_continue_at(
        &mut self,
        id: &str,
        continue_at: Option<&str>,
    ) -> Result<Chat, Error> {
        let normalized = continue_at.map(normalize_continue_at).transpose()?;
        self.update_chat(id, |connection| {
            if let Some(at) = normalized.as_deref() {
                if read_chat(connection, id)?.trashed {
                    return Err(Error::ChatTrashed(id.to_owned()));
                }
                handover::require_unheld(connection, id)?;
                connection.execute(
                    "UPDATE chats SET continue_at = ?2 WHERE id = ?1",
                    params![id, at],
                )?;
            } else {
                clear_continue_at(connection, id)?;
            }
            Ok(())
        })
    }

    /// Whether any non-trashed user Chat has a pending scheduled continuation.
    pub fn any_chat_continue_scheduled(&self) -> Result<bool, Error> {
        Ok(self.connection.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chats WHERE trashed = 0 AND automation_run_id IS NULL AND continue_at IS NOT NULL)",
        )?.query_row([], |row| row.get(0))?)
    }

    /// How long until the earliest scheduled Chat continuation comes due: zero when one
    /// is already due or overdue, `None` when none is scheduled.
    pub fn next_chat_continue_due_in(&self) -> Result<Option<std::time::Duration>, Error> {
        self.next_chat_continue_due_in_at(chrono::Utc::now())
    }

    pub fn next_chat_continue_due_in_at(
        &self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<std::time::Duration>, Error> {
        let now_str = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let seconds: Option<f64> = self
            .connection
            .prepare_cached(
                "SELECT MIN((julianday(continue_at) - julianday(?1)) * 86400.0)
                 FROM chats
                 WHERE trashed = 0 AND automation_run_id IS NULL AND continue_at IS NOT NULL",
            )?
            .query_row([now_str], |row| row.get(0))?;
        Ok(seconds.map(|seconds| std::time::Duration::from_secs_f64(seconds.max(0.0))))
    }

    /// The Chats whose scheduled continuation is due at or before `now`, earliest
    /// first. Nothing is taken: each Chat's owner takes its own.
    pub fn chat_continues_due_at(
        &self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<String>, Error> {
        let now_str = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut statement = self.connection.prepare_cached(
            "SELECT id FROM chats
             WHERE trashed = 0 AND automation_run_id IS NULL
               AND continue_at IS NOT NULL
               AND julianday(continue_at) <= julianday(?1)
             ORDER BY julianday(continue_at), id",
        )?;
        let ids = statement
            .query_map([&now_str], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }

    /// Claims and clears one Chat's continuation if it is due at or before `now`.
    /// `true` at most once for each time that was scheduled.
    pub fn take_due_chat_continue_at(
        &mut self,
        id: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool, Error> {
        let now_str = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.chat_write(|connection| {
            let taken = connection.execute(
                "UPDATE chats SET continue_at = NULL
                 WHERE id = ?1 AND trashed = 0 AND automation_run_id IS NULL
                   AND continue_at IS NOT NULL
                   AND julianday(continue_at) <= julianday(?2)",
                params![id, now_str],
            )? > 0;
            if taken {
                log(connection, id, "chat", id)?;
                trim(connection, id)?;
            }
            Ok(taken)
        })
    }

    /// A view's incidental mark-as-seen write makes one attempt without waiting for
    /// another writer and returns the Chat only when the seen state changed.
    pub fn try_mark_chat_seen(&mut self, id: &str) -> Result<Option<Chat>, Error> {
        self.try_chat_write(|workspace| {
            let (chat, changed) = workspace.mark_chat_seen_with_retry(id, false)?;
            Ok(changed.then_some(chat))
        })
    }

    /// The person saw the Chat's outcome: every turn that has ended is seen. Changes
    /// nothing, and logs nothing, when nothing ended unseen.
    pub fn mark_chat_seen(&mut self, id: &str) -> Result<Chat, Error> {
        let (chat, _) = self.mark_chat_seen_with_retry(id, true)?;
        Ok(chat)
    }

    fn mark_chat_seen_with_retry(&mut self, id: &str, retry: bool) -> Result<(Chat, bool), Error> {
        let chat = self.chat(id)?;
        let through = self
            .last_ended_turn(id)?
            .filter(|through| *through > chat.seen_through);
        if through.is_none() && !chat.marked_unread {
            return Ok((chat, false));
        }
        write_scope::run_chat(
            &self.connection,
            retry,
            self.chat_write_budget,
            |connection| {
                // Another view may have marked the same outcome while this write
                // waited. Keep the observed position and log only a change we made.
                let changed = connection.execute(
                    "UPDATE chats SET seen_through = MAX(seen_through, ?2), marked_unread = 0
                     WHERE id = ?1 AND (seen_through < ?2 OR marked_unread = 1)",
                    params![id, through.unwrap_or(0)],
                )? != 0;
                if changed {
                    log(connection, id, "chat", id)?;
                    trim(connection, id)?;
                }
                Ok((read_chat(connection, id)?, changed))
            },
        )
    }

    /// Acknowledge one ending. A stale row cannot dismiss a newer turn.
    pub fn dismiss_chat_turn_attention(&mut self, id: &str, turn_id: &str) -> Result<(), Error> {
        self.change_chat_turn_attention(id, turn_id, true, false)
    }

    /// Change one ending's attention while that exact ending is still current.
    pub fn set_chat_turn_attention_dismissed(
        &mut self,
        id: &str,
        turn_id: &str,
        dismissed: bool,
    ) -> Result<(), Error> {
        self.change_chat_turn_attention(id, turn_id, dismissed, true)
    }

    fn change_chat_turn_attention(
        &mut self,
        id: &str,
        turn_id: &str,
        dismissed: bool,
        must_match: bool,
    ) -> Result<(), Error> {
        self.chat_write(|connection| {
            let changed = connection.execute(
                "UPDATE chats SET attention_dismissed_through = (
                    SELECT CASE WHEN ?3 THEN position ELSE position - 1 END
                    FROM chat_turns WHERE id = ?2 AND chat_id = ?1
                 )
                 WHERE id = ?1 AND trashed = 0 AND EXISTS (
                     SELECT 1 FROM chat_turns turn WHERE turn.id = ?2 AND turn.chat_id = ?1
                       AND turn.state <> 'active'
                       AND CASE WHEN ?3 THEN turn.position > attention_dismissed_through
                           ELSE turn.position = attention_dismissed_through AND archived = 0 END
                       AND NOT EXISTS (SELECT 1 FROM chat_turns newer WHERE newer.chat_id = ?1 AND newer.position > turn.position)
                 )",
                params![id, turn_id, dismissed],
            )?;
            if changed == 0 && must_match {
                return Err(invalid("the Chat's attention changed"));
            } else if changed != 0 {
                log(connection, id, "chat", id)?;
                trim(connection, id)?;
            }
            Ok(())
        })
    }

    /// Mark as unread: the Chat reads as unread until it is next seen. Its last outcome
    /// is not made unseen, so nothing is announced again. A Chat with no ended turn
    /// has nothing to mark.
    pub fn mark_chat_unread(&mut self, id: &str) -> Result<Chat, Error> {
        let chat = self.chat(id)?;
        if chat.marked_unread || self.last_ended_turn(id)?.is_none() {
            return Ok(chat);
        }
        self.update_chat(id, |connection| {
            connection.execute("UPDATE chats SET marked_unread = 1 WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// The person had the transcript in view through `record` (a message, turn, tool,
    /// request, notice or session of this Chat). It only moves forward; a record that
    /// is not this Chat's, or is earlier than what was read, changes nothing. No Chat
    /// change is logged: reading is not a change the views have to follow.
    pub fn mark_chat_read_through(&mut self, id: &str, record: &str) -> Result<Chat, Error> {
        self.mark_chat_read_through_at(id, record, record)
    }

    /// Like [`Self::mark_chat_read_through`] for an item a view shows under an ID of its
    /// own, such as a sub-agent's row: `record` is kept as the item read, and its place in
    /// the history is that of the stored record `anchor` (the sub-agent's run).
    pub fn mark_chat_read_through_at(
        &mut self,
        id: &str,
        record: &str,
        anchor: &str,
    ) -> Result<Chat, Error> {
        let mut chat = self.chat(id)?;
        let (current_position, position): (Option<i64>, Option<i64>) = self
            .connection
            .prepare_cached(
                "SELECT
                     (SELECT read_through_position FROM chats WHERE id = ?1),
                     (SELECT position FROM (
                          SELECT position, id, chat_id FROM chat_sessions
                          UNION ALL SELECT position, id, chat_id FROM chat_messages
                          UNION ALL SELECT position, id, chat_id FROM chat_turns
                          UNION ALL SELECT position, id, chat_id FROM chat_tools
                          UNION ALL SELECT position, id, chat_id FROM chat_interactions
                          UNION ALL SELECT position, id, chat_id FROM chat_notices
                          UNION ALL SELECT position, id, chat_id FROM chat_sub_agent_runs)
                      WHERE chat_id = ?1 AND id = ?2)",
            )?
            .query_row(params![id, anchor], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let (Some(current_position), Some(position)) = (current_position, position) else {
            return Ok(chat);
        };
        if position <= current_position {
            return Ok(chat);
        }
        let updated: Option<Option<String>> = self
            .connection
            .prepare_cached(
                "UPDATE chats SET read_through = ?2, read_through_position = ?3
                 WHERE id = ?1 AND read_through_position < ?3
                 RETURNING read_through",
            )?
            .query_row(params![id, record, position], |row| row.get(0))
            .optional()?;
        if let Some(read_through) = updated {
            chat.read_through = read_through;
        }
        Ok(chat)
    }

    /// Mute stops the Chat's notifications and its share of the app-icon count.
    pub fn set_chat_muted(&mut self, id: &str, muted: bool) -> Result<Chat, Error> {
        self.update_chat(id, |connection| {
            connection.execute(
                "UPDATE chats SET muted = ?2 WHERE id = ?1",
                params![id, muted],
            )?;
            Ok(())
        })
    }

    /// Keeps a Chat at the top of the active list on this device.
    pub fn set_chat_pinned(&mut self, id: &str, pinned: bool) -> Result<Chat, Error> {
        self.chat_write(|connection| {
            let mut chat = read_chat(connection, id)?;
            if chat.pinned != pinned {
                connection.execute(
                    "UPDATE chats SET pinned = ?2 WHERE id = ?1",
                    params![id, pinned],
                )?;
                chat.pinned = pinned;
                log(connection, id, "chat", id)?;
                trim(connection, id)?;
            }
            Ok(chat)
        })
    }

    fn last_ended_turn(&self, id: &str) -> Result<Option<i64>, Error> {
        Ok(self.connection.query_row(
            "SELECT MAX(position) FROM chat_turns WHERE chat_id = ?1 AND state <> 'active'",
            [id],
            |row| row.get(0),
        )?)
    }

    pub fn set_chat_queue_paused(&mut self, id: &str, paused: bool) -> Result<Chat, Error> {
        self.update_chat(id, |connection| set_queue_paused(connection, id, paused))
    }

    /// Resumes the queue if the request is still current once the write lock is held.
    pub fn resume_chat_queue_if(
        &mut self,
        id: &str,
        still_current: impl FnOnce() -> bool,
    ) -> Result<(), Error> {
        self.update_chat_if(id, still_current, |connection| {
            handover::require_unheld(connection, id)?;
            set_queue_paused(connection, id, false)
        })
        .map(|_| ())
    }

    /// Revalidates a queued start before releasing its queue.
    pub fn resume_chat_queue_checked(
        &mut self,
        id: &str,
        still_current: impl Fn() -> bool,
        check: impl FnOnce(&Workspace) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            if still_current() {
                check(workspace)?;
            }
            workspace.resume_chat_queue_if(id, still_current)
        })
    }

    /// Record the harness-session identity now in use. A new identity is appended to the
    /// Chat's history; reporting the current one again changes nothing.
    pub fn record_chat_session(
        &mut self,
        id: &str,
        native_session_id: &str,
        origin: ChatSessionOrigin,
    ) -> Result<Chat, Error> {
        self.chat_write(|connection| {
            let harness = read_chat(connection, id)?.harness;
            record_session(connection, id, native_session_id, origin, &harness)?;
            trim(connection, id)?;
            read_chat(connection, id)
        })
    }

    /// Save user input before any dispatch. It stays queued until a submission is recorded.
    /// Repeating `command_id` with the same content returns the first message.
    pub fn save_chat_input(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
    ) -> Result<ChatMessage, Error> {
        self.save_chat_input_with_attachments(command_id, chat_id, text, &[])
    }

    pub fn save_chat_input_with_attachments(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
    ) -> Result<ChatMessage, Error> {
        self.save_chat_input_replacing(command_id, chat_id, text, files, &[])?
            .into_message()
    }

    /// Save edited input and consume its held originals in the same transaction.
    pub fn save_chat_input_replacing(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        replaces: &[String],
    ) -> Result<ChatInputReceipt, Error> {
        let (receipt, _, _) = self.save_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement {
                replaces,
                ..InputReplacement::default()
            },
            InputSource::Person,
        )?;
        Ok(receipt)
    }

    /// Applies the edited links and saves the input in the same write. Returns
    /// whether new links were added so the host can refresh a running session.
    pub fn save_chat_input_with_edit(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        edit: Option<&ChatQueueEdit>,
    ) -> Result<(ChatInputReceipt, bool), Error> {
        let (receipt, _, links_changed) = self.save_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement::for_edit(edit)?,
            InputSource::Person,
        )?;
        Ok((receipt, links_changed))
    }

    /// Saves a message and its links together, including queued edits.
    pub fn save_chat_input_with_change(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        change: Option<&ChatInputChange>,
    ) -> Result<(ChatInputReceipt, bool), Error> {
        let (receipt, _, links_changed) = self.save_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement::for_change(change)?,
            InputSource::Person,
        )?;
        Ok((receipt, links_changed))
    }

    /// Applies a guarded start at the same admission boundary as ordinary Chat input.
    pub fn save_chat_input_checked(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        change: Option<&ChatInputChange>,
        check: impl FnOnce(&Workspace) -> Result<(), Error>,
    ) -> Result<(ChatInputReceipt, bool), Error> {
        self.in_immediate_write(|workspace| {
            check(workspace)?;
            workspace.save_chat_input_with_change(command_id, chat_id, text, files, change)
        })
    }

    /// Saves a person's reply with the takeover of the run that owns the Chat.
    /// Both writes succeed together. Replaying an existing save leaves ownership alone.
    pub fn save_automation_chat_reply(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        edit: Option<&ChatQueueEdit>,
    ) -> Result<(ChatInputReceipt, Option<crate::AutomationRun>), Error> {
        let (receipt, run, _) = self.save_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement::for_edit(edit)?,
            InputSource::AutomationReply,
        )?;
        Ok((receipt, run))
    }

    pub fn save_automation_chat_reply_with_change(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        change: Option<&ChatInputChange>,
    ) -> Result<(ChatInputReceipt, Option<crate::AutomationRun>), Error> {
        self.save_prepared_automation_chat_reply(PreparedChatInput::new(
            command_id, chat_id, text, files, change,
        )?)
    }

    /// Saves the prepared reply and takes over the run in the same transaction.
    pub fn save_prepared_automation_chat_reply(
        &mut self,
        reply: PreparedChatInput<'_>,
    ) -> Result<(ChatInputReceipt, Option<crate::AutomationRun>), Error> {
        self.save_guarded_automation_chat_reply(reply, |_| {})
    }

    /// Fence the run's Chats before the reply transaction makes the takeover visible.
    pub fn save_guarded_automation_chat_reply(
        &mut self,
        reply: PreparedChatInput<'_>,
        before_commit: impl FnOnce(&crate::AutomationRun),
    ) -> Result<(ChatInputReceipt, Option<crate::AutomationRun>), Error> {
        self.with_chat_busy_timeout(std::time::Duration::ZERO, |workspace| {
            let (receipt, run, _) = workspace.save_prepared_input_with(
                reply,
                InputSource::AutomationReply,
                before_commit,
            )?;
            Ok((receipt, run))
        })
    }

    /// The run's first Prompt may only be created while it still owns this Chat.
    pub fn save_automation_chat_prompt(
        &mut self,
        chat_id: &str,
        run_id: &str,
        text: &str,
    ) -> Result<ChatMessage, Error> {
        let command_id = automation_prompt_command_id(chat_id);
        self.save_input(
            Some(&command_id),
            chat_id,
            text,
            &[],
            InputReplacement::default(),
            InputSource::AutomationPrompt(run_id),
        )?
        .0
        .into_message()
    }

    /// Save one numbered Prompt for the run. Retrying the same number and text
    /// returns its existing message, and a different payload conflicts.
    pub fn save_run_chat_prompt(
        &mut self,
        chat_id: &str,
        run_id: &str,
        number: u32,
        text: &str,
    ) -> Result<ChatMessage, Error> {
        let command_id = format!("{run_id}:{number}");
        self.save_input(
            Some(&command_id),
            chat_id,
            text,
            &[],
            InputReplacement::default(),
            InputSource::RunPrompt(run_id),
        )?
        .0
        .into_message()
    }

    /// Saves the opening of a handover in a planning Chat under the planning Turn it is.
    pub(crate) fn save_planning_opening(
        &mut self,
        command_id: &str,
        claim: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
    ) -> Result<ChatInputReceipt, Error> {
        let (receipt, _, _) = self.save_input(
            Some(command_id),
            chat_id,
            text,
            files,
            InputReplacement::default(),
            InputSource::PlanningOpening(claim),
        )?;
        Ok(receipt)
    }

    /// Save the prompt under its own trusted planning claim.
    pub fn save_planning_prompt(
        &mut self,
        chat_id: &str,
        claim: &str,
        text: &str,
    ) -> Result<ChatMessage, Error> {
        self.save_input(
            Some(claim),
            chat_id,
            text,
            &[],
            InputReplacement::default(),
            InputSource::PlanningPrompt(claim),
        )?
        .0
        .into_message()
    }

    /// Whether the unattended Prompt can still dispatch under this claim.
    pub fn unattended_chat_owned_by_run(&self, chat_id: &str, run_id: &str) -> Result<bool, Error> {
        unattended_owns(&self.connection, chat_id, run_id)
    }

    /// Whether the Prompt can still be dispatched for this running owner.
    pub fn automation_chat_owned_by_run(&self, chat_id: &str, run_id: &str) -> Result<bool, Error> {
        owns_running_chat(&self.connection, chat_id, run_id)
    }

    /// A finished agent step offers no work to take over if its Chat only has
    /// undelivered input and ticketd's local notes.
    pub fn automation_chat_ended_without_work(&self, chat_id: &str) -> Result<bool, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            Ok(connection
                .prepare_cached(
                    "SELECT EXISTS(
                         SELECT 1 FROM chats c
                         JOIN automation_run_steps s
                           ON s.chat_id = c.id AND s.run_id = c.automation_run_id
                         WHERE c.id = ?1
                           AND s.status <> 'running'
                           AND NOT EXISTS (SELECT 1 FROM chat_turns WHERE chat_id = ?1)
                           AND NOT EXISTS (SELECT 1 FROM chat_tools WHERE chat_id = ?1)
                           AND NOT EXISTS (SELECT 1 FROM chat_interactions WHERE chat_id = ?1)
                           AND NOT EXISTS (SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = ?1)
                           AND NOT EXISTS (
                               SELECT 1 FROM chat_sessions
                               WHERE chat_id = ?1 AND origin = 'fresh_session'
                           )
                           AND NOT EXISTS (
                               SELECT 1 FROM chat_notices
                               WHERE chat_id = ?1
                                 AND (from_harness <> 0 OR sub_agents_stopped IS NOT NULL)
                           )
                           AND NOT EXISTS (
                               SELECT 1 FROM chat_messages m
                               WHERE m.chat_id = ?1
                                 AND (
                                     m.role <> 'user'
                                     OR m.turn_id IS NOT NULL
                                     OR EXISTS (
                                         SELECT 1 FROM chat_submission_attempts a
                                         WHERE a.message_id = m.id
                                           AND (a.delivery = 'acknowledged' OR a.turn_id IS NOT NULL)
                                     )
                                     OR (
                                         NOT EXISTS (
                                             SELECT 1 FROM chat_submission_attempts a
                                             WHERE a.message_id = m.id AND a.decision = 'discarded'
                                         )
                                         AND EXISTS (
                                             SELECT 1 FROM chat_submission_attempts a
                                             WHERE a.message_id = m.id
                                               AND a.delivery IN ('possible', 'uncertain')
                                         )
                                     )
                                 )
                           )
                     )",
                )?
                .query_row([chat_id], |row| row.get(0))?)
        })
    }

    fn save_input(
        &mut self,
        command_id: Option<&str>,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        replacement: InputReplacement<'_>,
        source: InputSource<'_>,
    ) -> Result<(ChatInputReceipt, Option<crate::AutomationRun>, bool), Error> {
        let input =
            PreparedChatInput::for_replacement(command_id, chat_id, text, files, replacement)?;
        self.save_prepared_input(input, source)
    }

    fn save_prepared_input(
        &mut self,
        input: PreparedChatInput<'_>,
        source: InputSource<'_>,
    ) -> Result<(ChatInputReceipt, Option<crate::AutomationRun>, bool), Error> {
        self.save_prepared_input_with(input, source, |_| {})
    }

    fn save_prepared_input_with(
        &mut self,
        input: PreparedChatInput<'_>,
        source: InputSource<'_>,
        before_commit: impl FnOnce(&crate::AutomationRun),
    ) -> Result<(ChatInputReceipt, Option<crate::AutomationRun>, bool), Error> {
        let PreparedChatInput {
            chat_id,
            text,
            files,
            replacement,
            request,
        } = input;
        let InputReplacement { replaces, links } = replacement;
        let command_id = request.as_ref().map(|(id, _)| *id);
        self.chat_write(|connection| {
            if let InputSource::AutomationPrompt(run_id) | InputSource::RunPrompt(run_id) = source
                && !owns_running_chat(connection, chat_id, run_id)?
            {
                return Err(invalid("the run no longer owns this Chat"));
            }
            if matches!(source, InputSource::PlanningPrompt(_))
                || crate::today::planning_chat(connection, chat_id)?
            {
                let claim = match source {
                    InputSource::PlanningPrompt(claim) | InputSource::PlanningOpening(claim) => {
                        Some(claim)
                    }
                    InputSource::Person if read_chat(connection, chat_id)?.harness == "antigravity" => command_id,
                    _ => None,
                };
                if !claim
                    .map(|claim| crate::today::planning_owns(connection, chat_id, claim))
                    .transpose()?
                    .unwrap_or(false)
                {
                    return Err(invalid("send planning messages from Today"));
                }
            }
            if let Some((command_id, request)) = &request
                && let Some(receipt) = read_input_receipt(connection, command_id, request, chat_id, source)?
            {
                return Ok((receipt, None, false));
            }
            if !matches!(source, InputSource::AutomationPrompt(_) | InputSource::RunPrompt(_))
                && let Some(command_id) = command_id
                && reserved_prompt_request(connection, command_id)?
            {
                return Err(Error::RequestConflict(command_id.to_owned()));
            }
            if text.trim().is_empty() && files.is_empty() {
                return Err(invalid("Chat input must not be empty"));
            }
            if !files.is_empty() {
                let limit = crate::attachments::upload_limit(connection)?;
                for file in files {
                    file.ensure_fits(limit)?;
                }
            }
            if read_chat(connection, chat_id)?.trashed {
                return Err(Error::ChatTrashed(chat_id.to_owned()));
            }
            let mut requires_link_context = !links.is_empty();
            let kept = handover::kept_place(connection, chat_id, replaces)?;
            for original in replaces {
                let message = require_input(connection, chat_id, original)?;
                if !(message.queued || message.held) || !message.editing {
                    return Err(invalid("the original message is no longer held for editing"));
                }
                requires_link_context |= message.requires_link_context;
                delete_user_input(connection, original)?;
            }
            let links_changed = !links.is_empty() && add_links(connection, chat_id, links)?;
            let run = if matches!(source, InputSource::AutomationReply) {
                crate::automation_runs::take_over_chat(connection, chat_id, true)?
            } else {
                None
            };
            let id = Uuid::new_v4().to_string();
            let position = log(connection, chat_id, "message", &id)?;
            connection.execute(
                "INSERT INTO chat_messages (id, chat_id, position, role, text, complete, requires_link_context) VALUES (?1, ?2, ?3, 'user', ?4, 1, ?5)",
                params![id, chat_id, kept.unwrap_or(position), text, requires_link_context],
            )?;
            if !matches!(source, InputSource::AutomationPrompt(_) | InputSource::RunPrompt(_)) {
                clear_continue_at(connection, chat_id)?;
            }
            if !files.is_empty() {
                attachments::save(connection, &id, files)?;
            }
            if !replaces.is_empty() {
                // Older cursors may already contain a row just replaced.
                advance_change_floor(connection, chat_id, position)?;
            }
            trim(connection, chat_id)?;
            crate::design_messages::input_saved(
                connection,
                &crate::design_messages::SavedInput {
                    chat_id,
                    request_id: command_id.unwrap_or(&id),
                    message_id: &id,
                    text,
                    replaces,
                    by_person: matches!(
                        source,
                        InputSource::Person | InputSource::AutomationReply
                    ),
                },
            )?;
            if let Some((command_id, mut request)) = request {
                request["input_source"] = json!(source.receipt_name());
                if let InputSource::RunPrompt(run_id) = source {
                    request["run_id"] = json!(run_id);
                }
                request["links_ordered"] = Value::Bool(true);
                save_outcome(connection, command_id, &request.to_string(), &id)?;
            }
            let message = read_message(connection, &id)?;
            if let Some(run) = &run {
                before_commit(run);
            }
            Ok((ChatInputReceipt { id, message }, run, links_changed))
        })
    }

    /// Reads the outcome of a person's previously saved input. A retry can succeed even
    /// when the Chat has since become busy and would refuse new attachments.
    pub fn replay_chat_input(
        &self,
        command_id: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
    ) -> Result<Option<ChatMessage>, Error> {
        self.replay_chat_input_replacing(command_id, chat_id, text, files, &[])?
            .map(ChatInputReceipt::into_message)
            .transpose()
    }

    /// Whether an edited input was durably saved. This reads the receipt only, even
    /// if the replacement message itself was later edited or removed.
    pub fn chat_queue_edit_saved(&self, chat_id: &str, command_id: &str) -> Result<bool, Error> {
        Ok(self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM request_outcomes WHERE id = ?1
              AND json_extract(request, '$.operation') = 'save_chat_input'
              AND json_extract(request, '$.chat_id') = ?2
              AND json_array_length(request, '$.replaces') > 0)",
            params![command_id, chat_id],
            |row| row.get(0),
        )?)
    }

    /// Confirms an exact edited send even if its saved replacement was later removed.
    pub fn replay_chat_queue_edit(
        &self,
        command_id: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        replaces: &[String],
    ) -> Result<bool, Error> {
        if replaces.is_empty() {
            return Ok(false);
        }
        Ok(self
            .replay_chat_input_replacing(command_id, chat_id, text, files, replaces)?
            .is_some())
    }

    /// Reads the exact saved receipt even after its replacement row was withdrawn.
    pub fn replay_chat_input_replacing(
        &self,
        command_id: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        replaces: &[String],
    ) -> Result<Option<ChatInputReceipt>, Error> {
        self.replay_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement {
                replaces,
                ..InputReplacement::default()
            },
            InputSource::Person,
        )
    }

    /// Validates a saved edit without taking the writer or reapplying links.
    /// A historical save with no link receipt still replays its original outcome.
    pub fn replay_chat_input_with_edit(
        &self,
        command_id: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        edit: Option<&ChatQueueEdit>,
    ) -> Result<Option<ChatInputReceipt>, Error> {
        self.replay_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement::for_edit(edit)?,
            InputSource::Person,
        )
    }

    pub fn replay_chat_input_with_change(
        &self,
        command_id: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        change: Option<&ChatInputChange>,
    ) -> Result<Option<ChatInputReceipt>, Error> {
        self.replay_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement::for_change(change)?,
            InputSource::Person,
        )
    }

    /// Replays an Automation takeover reply without taking over the run.
    pub fn replay_automation_chat_reply_with_change(
        &self,
        command_id: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        change: Option<&ChatInputChange>,
    ) -> Result<Option<ChatInputReceipt>, Error> {
        self.replay_input(
            command_id,
            chat_id,
            text,
            files,
            InputReplacement::for_change(change)?,
            InputSource::AutomationReply,
        )
    }

    fn replay_input(
        &self,
        command_id: &str,
        chat_id: &str,
        text: &str,
        files: &[ChatAttachmentContent],
        replacement: InputReplacement<'_>,
        source: InputSource<'_>,
    ) -> Result<Option<ChatInputReceipt>, Error> {
        let request = save_input_request(chat_id, text, files, replacement)?;
        crate::read_scope::run(&self.connection, |connection| {
            read_input_receipt(connection, command_id, &request, chat_id, source)
        })
    }

    /// Withdraw queued or held input the person no longer wants sent. Refused once a submission
    /// may have reached the harness: that input is history, not queue.
    pub fn withdraw_chat_input(&mut self, chat_id: &str, message_id: &str) -> Result<Chat, Error> {
        self.chat_write(|connection| {
            read_chat(connection, chat_id)?;
            if !withdraw_waiting_input(connection, chat_id, message_id)? {
                return Err(invalid("this input is not in the queue"));
            }
            read_chat(connection, chat_id)
        })
    }

    /// Holds queued input for editing without withdrawing its text and snapshots.
    /// A retry returns the same outcome after a lost acknowledgement.
    pub fn confirm_chat_queue_edit(
        &mut self,
        chat_id: &str,
        message_id: &str,
        transfer_id: &str,
    ) -> Result<bool, Error> {
        self.chat_write(|connection| {
            let request = json!({
                "operation": "confirm_chat_queue_edit",
                "chat_id": chat_id,
                "message_id": message_id,
            });
            let outcome = once(connection, Some(transfer_id), request, || {
                if !input_is_waiting(connection, chat_id, message_id)? {
                    return Ok(String::new());
                }
                crate::design_messages::refuse_edit(connection, message_id)?;
                connection.execute(
                    "UPDATE chat_messages SET editing = 1 WHERE id = ?1",
                    [message_id],
                )?;
                log(connection, chat_id, "message", message_id)?;
                log(connection, chat_id, "chat", chat_id)?;
                trim(connection, chat_id)?;
                Ok(message_id.to_owned())
            })?;
            Ok(!outcome.is_empty())
        })
    }

    /// Set queued input aside without sending it: it moves from the queue to the end of
    /// the history as input that was never delivered and is never sent. For input the
    /// person did not write, which must not wait to go out for them.
    pub fn set_aside_queued_chat_input(
        &mut self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<ChatMessage, Error> {
        self.chat_write(|connection| {
            let message = require_input(connection, chat_id, message_id)?;
            if !message.queued || message.editing {
                return Err(invalid("this input is not in the queue"));
            }
            set_aside_input(connection, chat_id, message_id, true)?;
            trim(connection, chat_id)?;
            read_message(connection, message_id)?.ok_or_else(|| invalid("saved input is missing"))
        })
    }

    /// The text of the Chat's first message from the person, which its title was cut
    /// from; `None` while it has none. Read on its own, because a snapshot holds
    /// only the latest items. First means first saved (insertion order), not first
    /// in the transcript: sending queued input moves its position.
    pub fn chat_first_input_text(&self, chat_id: &str) -> Result<Option<String>, Error> {
        read_chat(&self.connection, chat_id)?;
        Ok(self
            .connection
            .query_row(
                "SELECT text FROM chat_messages WHERE chat_id = ?1 AND role = 'user' AND sub_agent_id IS NULL
                 ORDER BY rowid LIMIT 1",
                [chat_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Changes the order of visible queued input without moving transcript items.
    /// `sending` is what the Chat host is already holding for dispatch.
    pub fn reorder_queued_message(
        &mut self,
        chat_id: &str,
        expected_order: &[String],
        order: &[String],
        sending: &[String],
    ) -> Result<(), Error> {
        self.chat_write(|connection| {
            if read_chat(connection, chat_id)?.trashed {
                return Err(Error::ChatTrashed(chat_id.to_owned()));
            }
            let positions = queue_positions(connection, chat_id)?;
            let visible: Vec<_> = positions
                .iter()
                .filter(|(id, _)| !sending.contains(id))
                .collect();
            let current: Vec<_> = visible.iter().map(|(id, _)| id.as_str()).collect();
            if current == order {
                return Ok(());
            }
            if current != expected_order {
                return Err(invalid(
                    "the Chat queue changed; refresh it before reordering",
                ));
            }
            if order.len() != current.len()
                || order.iter().collect::<HashSet<_>>() != expected_order.iter().collect()
            {
                return Err(invalid(
                    "the new order must include each queued message once",
                ));
            }
            let mut update = connection
                .prepare_cached("UPDATE chat_messages SET queue_position = ?2 WHERE id = ?1")?;
            for (id, (previous, position)) in order.iter().zip(visible) {
                if id != previous {
                    update.execute(params![id, position])?;
                }
            }
            log(connection, chat_id, "chat", chat_id)?;
            trim(connection, chat_id)?;
            Ok(())
        })
    }

    /// Queued input in dispatch order, including originals held for editing.
    pub fn chat_queue(&self, chat_id: &str) -> Result<Vec<ChatMessage>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            ensure_chat_exists(connection, chat_id)?;
            let positions = queue_positions(connection, chat_id)?;
            if positions.is_empty() {
                return Ok(Vec::new());
            }
            let refs: Vec<(&str, &str)> = positions
                .iter()
                .map(|(id, _)| ("message", id.as_str()))
                .collect();
            let mut loaded = read_items(connection, &refs)?;
            let mut queue = Vec::with_capacity(positions.len());
            for (id, _) in positions {
                if let Some(ChatItem::Message(message)) = loaded.remove(&("message".to_owned(), id))
                    && message.queued
                {
                    queue.push(message);
                }
            }
            Ok(queue)
        })
    }

    /// Whether saved input needs linked-record context, including input awaiting resend.
    pub fn chat_input_requires_link_context(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<bool, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            Ok(require_input(connection, chat_id, message_id)?.requires_link_context)
        })
    }

    /// Saves a direct sub-agent message and its possible submission before transport.
    /// It cannot enter the Main Chat queue, including after a crash.
    pub fn begin_chat_sub_agent_input(
        &mut self,
        chat_id: &str,
        native_id: &str,
        attempt_id: &str,
        text: &str,
        intent: ChatSubmissionIntent,
    ) -> Result<(), Error> {
        if text.trim().is_empty() {
            return Err(invalid("Chat input must not be empty"));
        }
        self.chat_write(|connection| {
            let chat = read_chat(connection, chat_id)?;
            if chat.trashed {
                return Err(Error::ChatTrashed(chat_id.to_owned()));
            }
            let unattended = connection.query_row(
                "SELECT automation_run_id IS NOT NULL FROM chats WHERE id = ?1",
                [chat_id],
                |row| row.get::<_, bool>(0),
            )?;
            if unattended {
                return Err(invalid("direct sub-agent input is unavailable in Automation Chats"));
            }
            handover::require_unheld(connection, chat_id)?;
            let record = sub_agents::record_id(chat_id, native_id);
            if !owned(connection, "chat_sub_agents", chat_id, &record)? {
                return Err(invalid("the sub-agent does not belong to this Chat"));
            }
            let message_id = Uuid::new_v4().to_string();
            let position = log(connection, chat_id, "message", &message_id)?;
            connection.execute(
                "INSERT INTO chat_messages (id, chat_id, position, role, text, complete, sub_agent_id)
                 VALUES (?1, ?2, ?3, 'user', ?4, 1, ?5)",
                params![message_id, chat_id, position, text, native_id],
            )?;
            connection.execute(
                "INSERT INTO chat_submission_attempts (id, chat_id, message_id, intent, delivery)
                 VALUES (?1, ?2, ?3, ?4, 'possible')",
                params![attempt_id, chat_id, message_id, name(intent)?],
            )?;
            Ok(())
        })
    }

    /// Records evidence only for the named sub-agent's submission. An input echo and
    /// the reply may arrive in either order. Keep the first acceptance and remove
    /// messages that definitely did not go out.
    pub fn settle_chat_sub_agent_input(
        &mut self,
        chat_id: &str,
        native_id: &str,
        attempt_id: &str,
        outcome: ChatSubAgentInputOutcome,
    ) -> Result<bool, Error> {
        self.chat_write(|connection| {
            settle_sub_agent_input(connection, chat_id, native_id, attempt_id, &outcome)
        })
    }

    /// Record, before handing input to the harness, that it may be about to receive it.
    /// `attempt_id` is the host's submission identity; repeating it records nothing new.
    /// Refused while an earlier attempt for the same input may have been delivered, so
    /// unknown delivery can never turn into a second submission.
    pub fn record_chat_submission(
        &mut self,
        chat_id: &str,
        message_id: &str,
        attempt_id: &str,
        intent: ChatSubmissionIntent,
    ) -> Result<ChatMessage, Error> {
        self.record_chat_dispatch(
            chat_id,
            message_id,
            attempt_id,
            ChatDispatch::Direct(intent),
            None,
        )?
        .map(|receipt| receipt.message)
        .ok_or_else(|| invalid("saved input is missing"))
    }

    /// `record_chat_submission` for input sent from the queue. Queued input has no place
    /// in the transcript until it is sent, so it is moved to the end of the history:
    /// read again later, it stands before its own reply, as a live view showed it.
    pub fn record_chat_queue_submission(
        &mut self,
        chat_id: &str,
        message_id: &str,
        attempt_id: &str,
        intent: ChatSubmissionIntent,
    ) -> Result<ChatMessage, Error> {
        self.try_record_chat_queue_submission(chat_id, message_id, attempt_id, intent)?
            .ok_or_else(|| invalid("saved input is missing"))
    }

    /// While the host selected a review handoff, Undo may have withdrawn it.
    pub fn try_record_chat_queue_submission(
        &mut self,
        chat_id: &str,
        message_id: &str,
        attempt_id: &str,
        intent: ChatSubmissionIntent,
    ) -> Result<Option<ChatMessage>, Error> {
        Ok(self
            .record_chat_dispatch(
                chat_id,
                message_id,
                attempt_id,
                ChatDispatch::Queued(intent),
                None,
            )?
            .map(|receipt| receipt.message))
    }

    /// Records the run's Prompt only while that run still owns the Chat.
    pub fn record_automation_chat_submission(
        &mut self,
        chat_id: &str,
        run_id: &str,
        message_id: &str,
        attempt_id: &str,
    ) -> Result<Option<ChatMessage>, Error> {
        Ok(self
            .record_chat_dispatch(
                chat_id,
                message_id,
                attempt_id,
                ChatDispatch::Automation(run_id),
                None,
            )?
            .map(|receipt| receipt.message))
    }

    /// Claim the input and consume its restart notice in one transaction. A stale
    /// resend or withdrawn handoff leaves the notice for the next accepted input.
    pub fn record_chat_dispatch(
        &mut self,
        chat_id: &str,
        message_id: &str,
        attempt_id: &str,
        dispatch: ChatDispatch<'_>,
        note: Option<&ChatMessageNote>,
    ) -> Result<Option<ChatDispatchReceipt>, Error> {
        self.record_chat_dispatch_with_connector_outcomes(
            chat_id, message_id, attempt_id, dispatch, note, None,
        )
    }

    /// Collect pending connector outcomes for this recipient's next ordinary input.
    /// The outer option controls collection. The inner value is the invited recipient,
    /// or the ordinary Chat agent when absent.
    pub fn record_chat_dispatch_with_connector_outcomes(
        &mut self,
        chat_id: &str,
        message_id: &str,
        attempt_id: &str,
        dispatch: ChatDispatch<'_>,
        note: Option<&ChatMessageNote>,
        recipient: Option<Option<&str>>,
    ) -> Result<Option<ChatDispatchReceipt>, Error> {
        self.chat_write(|connection| {
            let from_queue = matches!(dispatch, ChatDispatch::Queued(_));
            let mut numbered_prompt = false;
            if let ChatDispatch::Automation(owner) = dispatch {
                if !unattended_owns(connection, chat_id, owner)? {
                    return Ok(None);
                }
                numbered_prompt = numbered_prompt_owner(connection, chat_id, message_id)?
                    .as_deref()
                    == Some(owner);
                if !numbered_prompt
                    && unattended_prompt(connection, chat_id, owner)?.as_deref() != Some(message_id)
                {
                    return Err(invalid("only the Automation Prompt can be submitted"));
                }
            } else {
                require_ordinary_submission(connection, chat_id, message_id)?;
            }
            let chat = read_chat(connection, chat_id)?;
            if chat.trashed {
                return Err(Error::ChatTrashed(chat_id.to_owned()));
            }
            let message = match require_input(connection, chat_id, message_id) {
                Err(Error::Chat(_))
                    if from_queue
                        && review_handoff::was_withdrawn(connection, chat_id, message_id)? =>
                {
                    return Ok(None);
                }
                other => other?,
            };
            let recorded: Option<String> = connection
                .query_row(
                    "SELECT message_id FROM chat_submission_attempts WHERE id = ?1",
                    [attempt_id],
                    |row| row.get(0),
                )
                .optional()?;
            match recorded {
                Some(recorded) if recorded == message_id => {
                    return Ok(Some(ChatDispatchReceipt {
                        message,
                        note: Ok(()),
                        connector_outcomes: crate::connector_calls::read_later_notes(
                            connection, attempt_id,
                        )?,
                    }));
                }
                Some(_) => return Err(Error::RequestConflict(attempt_id.to_owned())),
                None => {}
            }
            if numbered_prompt && !message.attempts.is_empty() {
                return Err(Error::ChatSubmissionUnresolved(message_id.to_owned()));
            }
            // The handover's own message is the one thing the hold lets past, once.
            let opening = matches!(
                dispatch,
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn)
            ) && handover::is_unsent_opening(connection, chat_id, message_id)?;
            if opening {
                self.require_chat_handover_context(chat_id, message_id)?;
            } else {
                handover::require_unheld(connection, chat_id)?;
            }
            review_handoff::require_original_session(connection, &chat, message_id)?;
            let intent = match dispatch {
                ChatDispatch::Direct(intent) | ChatDispatch::Queued(intent) => intent,
                ChatDispatch::Automation(_) | ChatDispatch::Resend => ChatSubmissionIntent::NewTurn,
            };
            let sequence = if let ChatDispatch::Resend = dispatch {
                decide(connection, chat_id, &message, ChatDeliveryDecision::Resent)?
            } else {
                if message.editing {
                    return Err(invalid("this input is held for editing"));
                }
                if !message.queued && !opening {
                    return Err(Error::ChatSubmissionUnresolved(message_id.to_owned()));
                }
                workflow_guide::freeze(connection, chat_id)?;
                log(connection, chat_id, "message", message_id)?
            };
            connection.execute(
                "INSERT INTO chat_submission_attempts (id, chat_id, message_id, intent, delivery)
                 VALUES (?1, ?2, ?3, ?4, 'possible')",
                params![attempt_id, chat_id, message_id, name(intent)?],
            )?;
            receipt::record_boundary(
                connection,
                chat_id,
                receipt::Boundary::Submission(attempt_id),
            )?;
            if opening {
                handover::record_attempt(connection, chat_id, attempt_id)?;
            }
            // Positions are change sequences, so this one is unused and the latest.
            if from_queue && message.attempts.is_empty() {
                connection.execute(
                    "UPDATE chat_messages SET position = ?1 WHERE id = ?2",
                    params![sequence, message_id],
                )?;
            }
            // What the source was still to be told is not the destination's.
            let note = note.filter(|_| !opening);
            let recipient = recipient.filter(|_| !opening);
            let note = match note {
                Some(note)
                    if message.note.is_none()
                        && !matches!(dispatch, ChatDispatch::Automation(_)) =>
                {
                    // A refusal rolls back just the note. A busy write rolls back the
                    // attempt too, so the host can retry without a possible delivery.
                    match write_scope::run_savepoint(connection, || {
                        store_message_note(connection, chat_id, message_id, note)
                    }) {
                        Err(error) if error.kind() == crate::FailureKind::WorkspaceLocked => {
                            return Err(error);
                        }
                        result => result,
                    }
                }
                _ => Ok(()),
            };
            trim(connection, chat_id)?;
            let message = read_message(connection, message_id)?
                .ok_or_else(|| invalid("saved input is missing"))?;
            let connector_outcomes = match recipient {
                Some(participant) if !matches!(dispatch, ChatDispatch::Automation(_)) => {
                    crate::connector_calls::attach_later_notes(
                        connection,
                        chat_id,
                        participant,
                        attempt_id,
                    )?
                }
                _ => Vec::new(),
            };
            Ok(Some(ChatDispatchReceipt {
                message,
                note,
                connector_outcomes,
            }))
        })
    }

    /// Record that the person asked for input whose delivery is uncertain to be sent
    /// again. The uncertain attempt keeps what was observed and gains the decision; the
    /// new submission is its own attempt, recorded as possible before the hand-off.
    /// Refused unless the input awaits the person's decision, so this can never follow
    /// from anything but their request. Repeating `attempt_id` records
    /// nothing new.
    pub fn record_chat_resubmission(
        &mut self,
        chat_id: &str,
        message_id: &str,
        attempt_id: &str,
    ) -> Result<ChatMessage, Error> {
        self.record_chat_dispatch(chat_id, message_id, attempt_id, ChatDispatch::Resend, None)?
            .map(|receipt| receipt.message)
            .ok_or_else(|| invalid("saved input is missing"))
    }

    /// Record that the person set aside input whose delivery is uncertain. The message
    /// and its attempt stay in history as uncertain; it is never sent again.
    pub fn discard_uncertain_chat_submission(
        &mut self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<ChatMessage, Error> {
        self.chat_write(|connection| {
            let message = require_input(connection, chat_id, message_id)?;
            decide(
                connection,
                chat_id,
                &message,
                ChatDeliveryDecision::Discarded,
            )?;
            trim(connection, chat_id)?;
            read_message(connection, message_id)?.ok_or_else(|| invalid("saved input is missing"))
        })
    }

    /// Restore the decision prompt while the discarded attempt is still the
    /// latest input. Restoring the prompt never submits the message.
    pub fn undo_discard_uncertain_chat_submission(
        &mut self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<(), Error> {
        self.chat_write(|connection| {
            let chat = read_chat(connection, chat_id)?;
            if chat.archived || chat.trashed {
                return Err(invalid("the Chat no longer needs an answer"));
            }
            let message = require_input(connection, chat_id, message_id)?;
            handover::require_not_closed_opening(connection, message_id)?;
            let attempt = message
                .open_question()
                .filter(|attempt| attempt.decision == Some(ChatDeliveryDecision::Discarded))
                .ok_or_else(|| Error::ChatSubmissionUnresolved(message_id.to_owned()))?;
            let has_newer_input: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_messages WHERE chat_id = ?1
                    AND position > ?2 AND role = 'user')",
                params![chat_id, message.position],
                |row| row.get(0),
            )?;
            if has_newer_input {
                return Err(invalid("the Chat has newer input"));
            }
            connection.execute(
                "UPDATE chat_submission_attempts SET decision = NULL WHERE id = ?1",
                [&attempt.id],
            )?;
            log(connection, chat_id, "message", message_id)?;
            Ok(())
        })
    }

    /// Keep the settings the harness reported as in effect, replacing an earlier report.
    /// Cut to `CHAT_EFFECTIVE_SETTINGS_LIMIT` characters.
    pub fn set_chat_effective_settings(&mut self, id: &str, settings: &str) -> Result<Chat, Error> {
        self.update_chat(id, |connection| {
            set_effective_settings(connection, id, settings)
        })
    }

    /// Record observations in order, atomically with their change entries, and return the
    /// change sequence afterwards. If one is invalid, none is recorded. Observations for a
    /// trashed Chat are accepted so that stopping its work is still recorded.
    pub fn record_chat_observations(
        &mut self,
        chat_id: &str,
        observations: Vec<ChatObservation>,
    ) -> Result<i64, Error> {
        self.record_chat_observation_batch(chat_id, observations, None)
    }

    /// Record a batch for an observed Turn end, retaining the first readable
    /// boundary even if the transaction fails and the batch needs to be retried.
    pub fn record_chat_turn_observations(
        &mut self,
        chat_id: &str,
        observations: Vec<ChatObservation>,
        receipt: &mut ChatTurnReceipt,
    ) -> Result<i64, Error> {
        self.record_chat_observation_batch(chat_id, observations, Some(receipt))
    }

    fn record_chat_observation_batch(
        &mut self,
        chat_id: &str,
        observations: Vec<ChatObservation>,
        mut receipt: Option<&mut ChatTurnReceipt>,
    ) -> Result<i64, Error> {
        self.chat_write(|connection| {
            ensure_chat_exists(connection, chat_id)?;
            if let Some(receipt) = receipt.as_deref_mut() {
                receipt.capture_end(connection)?;
            }
            for observation in &observations {
                observe(connection, chat_id, observation, receipt.as_deref_mut())?;
            }
            auto_link::materialize_chat(connection, chat_id, false)?;
            trim(connection, chat_id)?;
            head(connection)
        })
    }

    /// Record that the runtime behind one Chat, or behind every Chat when `chat_id` is
    /// `None`, is gone: active turns become unknown, possible submissions uncertain,
    /// running tools unknown and open requests expired. Queued input is left queued and
    /// nothing is resubmitted. Returns the Chats that had something to reconcile.
    ///
    /// At startup or after a storage failure, the stored state may outlive the runtime
    /// behind it. The host supplies `ending` for the active turn.
    pub fn mark_chat_contact_lost(
        &mut self,
        chat_id: Option<&str>,
        detail: &str,
        ending: &str,
    ) -> Result<Vec<String>, Error> {
        self.reconcile_chat_contact_loss(chat_id, detail, ending, None, true)
    }

    /// Settle a live runtime's loss and capture the observed active Turn's agent
    /// changes in the transaction that first ends it.
    pub fn mark_chat_runtime_lost(
        &mut self,
        chat_id: &str,
        receipt: Option<&mut ChatTurnReceipt>,
        detail: &str,
        ending: &str,
    ) -> Result<(), Error> {
        self.reconcile_chat_contact_loss(Some(chat_id), detail, ending, receipt, false)?;
        Ok(())
    }

    fn reconcile_chat_contact_loss(
        &mut self,
        chat_id: Option<&str>,
        detail: &str,
        ending: &str,
        mut receipt: Option<&mut ChatTurnReceipt>,
        include_parts: bool,
    ) -> Result<Vec<String>, Error> {
        self.chat_write(|connection| {
            let affected = if let Some(id) = chat_id {
                read_chat(connection, id)?;
                let mut statement = connection.prepare_cached(
                    "SELECT id FROM chats WHERE id = ?1 AND (
                         EXISTS (SELECT 1 FROM chat_turns WHERE chat_id = chats.id AND state = 'active')
                      OR EXISTS (SELECT 1 FROM chat_tools WHERE chat_id = chats.id AND state = 'running')
                      OR EXISTS (SELECT 1 FROM chat_interactions WHERE chat_id = chats.id AND state = 'pending')
                      OR EXISTS (SELECT 1 FROM chat_sub_agent_runs WHERE chat_id = chats.id AND state = 'running')
                      OR EXISTS (SELECT 1 FROM chat_background_tasks WHERE chat_id = chats.id AND state = 'running')
                      OR EXISTS (
                             SELECT 1 FROM chat_messages m
                             CROSS JOIN chat_submission_attempts a ON a.message_id = m.id
                             WHERE m.chat_id = chats.id
                               AND a.chat_id = chats.id
                               AND a.delivery = 'possible'
                               AND a.turn_id IS NULL
                         ))
                     ORDER BY rowid",
                )?;
                statement
                    .query_map([id], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                let mut statement = connection.prepare_cached(
                    "SELECT id FROM chats WHERE id IN (
                         SELECT chat_id FROM chat_turns WHERE state = 'active'
                         UNION
                         SELECT chat_id FROM chat_tools WHERE state = 'running'
                         UNION
                         SELECT chat_id FROM chat_interactions WHERE state = 'pending'
                         UNION
                         SELECT chat_id FROM chat_sub_agent_runs WHERE state = 'running'
                         UNION
                         SELECT chat_id FROM chat_background_tasks WHERE state = 'running'
                         UNION
                         SELECT chat_id FROM chat_submission_attempts
                         WHERE delivery = 'possible' AND turn_id IS NULL
                     )
                     ORDER BY rowid",
                )?;
                statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?
            };
            for id in &affected {
                lose_contact(connection, id, detail, ending, receipt.as_deref_mut(), include_parts)?;
            }
            Ok(affected)
        })
    }

    /// Marks this connection as writing for the Chat `chat_id` (the CLI run by that
    /// Chat's harness, see `CHAT_ID_VARIABLE`): the status moves and Activities it
    /// records are credited to that Chat. Connection-scoped like `act_as_local_person`;
    /// TEMP triggers keep every write path unchanged.
    pub fn act_for_chat(&mut self, chat_id: &str) -> Result<(), Error> {
        self.act_for_chat_call(chat_id, None)
    }

    /// Like [`Self::act_for_chat`], for a harness that names each command it runs:
    /// `call_id` (blank counts as none) is kept with every write, and tells exactly which
    /// Step, so which agent, made it.
    pub fn act_for_chat_call(&mut self, chat_id: &str, call_id: Option<&str>) -> Result<(), Error> {
        let call_id = call_id.map(str::trim).filter(|id| !id.is_empty());
        receipt::prepare_writer(&self.connection, chat_id, call_id)?;
        crate::templates::limit_builder_chat(&self.connection, chat_id)
    }

    /// The agent each tagged status move and Activity on a ticket is credited to, as far as
    /// it can be told exactly: see `ChatWriteCredit`.
    pub fn ticket_write_credits(&self, reference: &str) -> Result<TicketWriteCredits, Error> {
        self.read(|_| {
            let id = crate::relationships::id(&self.connection, reference)?;
            credit::ticket_credits(&self.connection, &id, reference)
        })
    }

    /// [`Self::ticket_write_credits`] for only the Activities `activity_ids` and the status
    /// moves `status_numbers` (their numbers in the history feed): what a page of the
    /// ticket's feed shows, without attributing every other write on the ticket.
    pub fn ticket_write_credits_for(
        &self,
        reference: &str,
        activity_ids: &[String],
        status_numbers: &[i64],
    ) -> Result<TicketWriteCredits, Error> {
        self.read(|_| {
            let id = crate::relationships::id(&self.connection, reference)?;
            credit::ticket_credits_scoped(
                &self.connection,
                &id,
                reference,
                Some((activity_ids, status_numbers)),
            )
        })
    }

    /// A ticket's history with the agent each status move is credited to: see
    /// [`Self::ticket_write_credits`]. Other entries carry none.
    pub fn ticket_history_credits(
        &self,
        reference: &str,
    ) -> Result<Vec<(crate::HistoryEntry, Option<ChatWriteCredit>)>, Error> {
        self.read(|_| {
            let id = crate::relationships::id(&self.connection, reference)?;
            let entries = crate::history::read(&self.connection, &id)?;
            let numbers = crate::history::numbers(&self.connection, &id)?;
            let mut credits = credit::ticket_credits(&self.connection, &id, reference)?;
            Ok(entries
                .into_iter()
                .zip(numbers)
                .map(|(entry, number)| (entry, credits.statuses.remove(&number)))
                .collect())
        })
    }

    /// One sub-agent of a Chat, by the harness's own ID for it, with its runs.
    pub fn chat_sub_agent(
        &self,
        chat_id: &str,
        native_id: &str,
    ) -> Result<Option<ChatSubAgent>, Error> {
        self.read(|_| {
            sub_agents::read_record(&self.connection, &sub_agents::record_id(chat_id, native_id))
        })
    }

    /// Tickets linked to each sub-agent of `chat_id`, keyed by sub-agent `native_id` and
    /// ordered by insertion, resolving any unresolved observations in memory without writes.
    pub fn sub_agent_linked_tickets(
        &self,
        chat_id: &str,
    ) -> Result<HashMap<String, Vec<SubAgentLinkedTicket>>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            read_chat(connection, chat_id)?;
            let pairs = read_sub_agent_link_pairs(connection, chat_id)?;
            let ticket_ids: Vec<&str> = pairs.iter().map(|(_, tid)| tid.as_str()).collect();
            let details = load_linked_ticket_details(connection, &ticket_ids)?;
            let mut by_agent: HashMap<String, Vec<SubAgentLinkedTicket>> = HashMap::new();
            for (native_id, ticket_id) in pairs {
                if let Some(ticket) = details.get(&ticket_id) {
                    by_agent.entry(native_id).or_default().push(ticket.clone());
                }
            }
            Ok(by_agent)
        })
    }

    /// Attach or detach a Ticket link on a Chat's sub-agent, updating unlink suppressions
    /// and emitting `chat_changes` when the link set changes.
    pub fn set_sub_agent_ticket_link(
        &mut self,
        chat_id: &str,
        sub_agent_native_id: &str,
        ticket_id: &str,
        present: bool,
    ) -> Result<bool, Error> {
        let native_id = sub_agent_native_id.trim();
        if native_id.is_empty() {
            return Err(invalid("sub-agent ID must not be empty"));
        }
        self.chat_write(|connection| {
            read_chat(connection, chat_id)?;
            let record_id = sub_agents::record_id(chat_id, native_id);
            if !owned(connection, "chat_sub_agents", chat_id, &record_id)? {
                return Err(invalid(format!(
                    "sub-agent '{native_id}' does not belong to Chat '{chat_id}'"
                )));
            }
            mutate_sub_agent_ticket_link(connection, chat_id, native_id, ticket_id, present, true)
        })
    }

    /// All non-trashed Chat sub-agents linked to `ticket_id`, including unresolved
    /// observations resolved in memory.
    pub fn ticket_linked_sub_agents(
        &self,
        ticket_id: &str,
    ) -> Result<Vec<TicketLinkedSubAgent>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare_cached(
                "SELECT DISTINCT l.chat_id FROM chat_sub_agent_links l
                 JOIN chats c ON c.id = l.chat_id
                 WHERE c.trashed = 0 AND l.ticket_id = ?1
                 UNION
                 SELECT DISTINCT o.chat_id FROM chat_link_observations o
                 JOIN chats c ON c.id = o.chat_id
                 WHERE c.trashed = 0 AND o.resolved = 0
                   AND o.kind = 'ticket' AND o.target_id = ?1
                 ORDER BY 1",
            )?;
            let chat_ids = statement
                .query_map([ticket_id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            if chat_ids.is_empty() {
                return Ok(Vec::new());
            }
            let chat_refs: Vec<&str> = chat_ids.iter().map(String::as_str).collect();
            let mut by_chat = read_sub_agent_link_pairs_for_chats(connection, &chat_refs)?;
            let mut linked = Vec::new();
            for chat_id in chat_ids {
                if let Some(pairs) = by_chat.remove(&chat_id) {
                    for (sub_agent_id, tid) in pairs {
                        if tid == ticket_id {
                            linked.push(TicketLinkedSubAgent {
                                chat_id: chat_id.clone(),
                                sub_agent_id,
                            });
                        }
                    }
                }
            }
            Ok(linked)
        })
    }

    /// The tickets (ID and reference) that currently have a running sub-agent linked in
    /// `chat_sub_agent_links` (excluding trashed Chats), including unresolved observations.
    pub fn tickets_with_running_linked_sub_agents(&self) -> Result<Vec<(String, String)>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare_cached(
                "SELECT s.chat_id, s.native_id
                 FROM chat_sub_agents s
                 JOIN chats c ON c.id = s.chat_id
                 JOIN chat_sub_agent_runs r ON r.sub_agent_id = s.id
                 WHERE c.trashed = 0
                   AND r.terminal_only = 0
                   AND r.run = (
                       SELECT MAX(r2.run)
                       FROM chat_sub_agent_runs r2
                       WHERE r2.sub_agent_id = s.id AND r2.terminal_only = 0
                   )
                   AND r.state = 'running'",
            )?;
            let mut running_by_chat: HashMap<String, std::collections::HashSet<String>> =
                HashMap::new();
            for row in statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })? {
                let (chat_id, native_id) = row?;
                running_by_chat
                    .entry(chat_id)
                    .or_default()
                    .insert(native_id);
            }
            drop(statement);
            if running_by_chat.is_empty() {
                return Ok(Vec::new());
            }
            let chat_refs: Vec<&str> = running_by_chat.keys().map(String::as_str).collect();
            let mut by_chat = read_sub_agent_link_pairs_for_chats(connection, &chat_refs)?;
            let mut ticket_ids: Vec<String> = Vec::new();
            for (chat_id, running_agents) in running_by_chat {
                if let Some(pairs) = by_chat.remove(&chat_id) {
                    for (sub_agent_id, ticket_id) in pairs {
                        if running_agents.contains(&sub_agent_id) {
                            ticket_ids.push(ticket_id);
                        }
                    }
                }
            }
            if ticket_ids.is_empty() {
                return Ok(Vec::new());
            }
            let ids = serde_json::to_string(&ticket_ids)?;
            let mut statement = connection.prepare_cached(
                "SELECT DISTINCT id, reference FROM tickets
                 WHERE id IN (SELECT value FROM json_each(?1))
                 ORDER BY reference",
            )?;
            let tickets = statement
                .query_map([&ids], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            Ok(tickets)
        })
    }

    /// The agents of Chats on this computer with a credited write on the ticket, and
    /// whether each is running now (a sub-agent's latest run is; the main agent has an
    /// active turn): the label "{model} is working on this ticket" reads this.
    pub fn ticket_writing_agents(&self, reference: &str) -> Result<Vec<TicketWritingAgent>, Error> {
        self.read(|_| {
            let id = crate::relationships::id(&self.connection, reference)?;
            credit::writing_agents(&self.connection, &id, reference)
        })
    }

    /// [`Self::ticket_writing_agents`] of several tickets (ID and reference), by ticket ID,
    /// in the Chats with something running now: what the label can name. Each Chat's Steps are
    /// read once, however many of the tickets it wrote on.
    pub fn writing_agents_at_work(
        &self,
        tickets: &BTreeMap<String, String>,
    ) -> Result<HashMap<String, Vec<TicketWritingAgent>>, Error> {
        self.read(|_| credit::writing_agents_at_work(&self.connection, tickets))
    }

    /// The tickets (ID and reference) that a Chat with something running now has a
    /// credited write on: where a ticket label may be showing or about to. Reading each
    /// ticket's [`Self::ticket_writing_agents`] says exactly who runs.
    pub fn tickets_with_running_writers(&self) -> Result<Vec<(String, String)>, Error> {
        self.read(|_| {
            let running_ids: Vec<String> = self
                .connection
                .prepare_cached(
                    "SELECT id FROM chats WHERE trashed = 0 AND id IN (
                         SELECT chat_id FROM chat_turns WHERE state = 'active'
                         UNION ALL
                         SELECT chat_id FROM chat_sub_agent_runs WHERE state = 'running'
                     )",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            if running_ids.is_empty() {
                return Ok(Vec::new());
            }
            let ids = serde_json::to_string(&running_ids)?;
            let mut statement = self.connection.prepare_cached(
                "SELECT t.id, t.reference
                 FROM chat_record_writes w
                 JOIN activities a ON a.id = w.activity_id
                 JOIN tickets t ON t.id = a.ticket_id
                 WHERE w.activity_id >= ''
                   AND w.activity_id < X''
                   AND typeof(w.activity_id) = 'text'
                   AND w.explicit_work = 0
                   AND w.chat_id IN (SELECT value FROM json_each(?1))
                 UNION
                 SELECT t.id, t.reference
                 FROM chat_record_writes w
                 JOIN ticket_history h ON h.number = w.history_number AND h.kind = 'status'
                 JOIN tickets t ON t.id = h.ticket_id
                 WHERE w.history_number >= -9223372036854775807
                   AND w.history_number < ''
                   AND typeof(w.history_number) = 'integer'
                   AND w.chat_id IN (SELECT value FROM json_each(?1))
                 ORDER BY 2",
            )?;
            let tickets = statement
                .query_map([&ids], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            Ok(tickets)
        })
    }

    /// The reference of the ticket with this ID, if there is one.
    pub fn ticket_reference_of(&self, id: &str) -> Result<Option<String>, Error> {
        self.read(|_| {
            Ok(self
                .connection
                .query_row("SELECT reference FROM tickets WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .optional()?)
        })
    }

    /// The status of the ticket with this ID, if there is one.
    pub fn ticket_status_of(&self, id: &str) -> Result<Option<crate::Status>, Error> {
        self.read(|_| {
            let mut statement = self
                .connection
                .prepare_cached("SELECT status FROM tickets WHERE id = ?1")?;
            let status: Option<String> = statement.query_row([id], |row| row.get(0)).optional()?;
            Ok(status.map(|status| status.parse()).transpose()?)
        })
    }

    /// What the Chat's agent changed in tickets during the Turn, oldest first.
    /// New writes with this Chat's identity count in durable commit order, from its
    /// first correlated submission or observed Turn start, whichever came first.
    /// A Turn with older boundaries falls back to the available timestamps.
    /// Writes without a Chat identity count from the observed Turn start and only
    /// when the agent name matches the harness and no other Chat of that harness
    /// had a Turn running at the time.
    // Documents carry no agent name yet, so a created Document is not listed.
    pub fn chat_turn_agent_changes(
        &self,
        chat_id: &str,
        turn_id: &str,
    ) -> Result<Vec<ChatAgentChange>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            receipt::read_changes(connection, chat_id, turn_id, false)
        })
    }

    /// All materialized `(chat_id, sub_agent_id, ticket_id)` links, sorted deterministically
    /// for desktop overview change detection.
    pub fn all_sub_agent_link_pairs(&self) -> Result<Vec<(String, String, String)>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare(
                "SELECT chat_id, sub_agent_id, ticket_id
                 FROM chat_sub_agent_links
                 ORDER BY chat_id, sub_agent_id, ticket_id",
            )?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Latest change sequence recorded when an agent-driven or CLI Chat link mutation
    /// changed `chat_links` without an explicit UI `links_changed` refresh.
    pub fn chat_silent_link_change_seq(&self, chat_id: &str) -> Result<i64, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            Ok(connection
                .prepare_cached("SELECT silent_link_change_seq FROM chats WHERE id = ?1")?
                .query_row([chat_id], |row| row.get::<_, i64>(0))
                .optional()?
                .unwrap_or(0))
        })
    }

    /// The input of the Chat's latest tool record named `name`, such as the context a
    /// session was last given.
    pub fn chat_latest_tool_input(
        &self,
        chat_id: &str,
        name: &str,
    ) -> Result<Option<String>, Error> {
        Ok(self
            .chat_latest_tool_input_with_position(chat_id, name)?
            .map(|(input, _)| input))
    }

    /// The input and `chat_changes` position of the Chat's latest tool record named `name`.
    pub fn chat_latest_tool_input_with_position(
        &self,
        chat_id: &str,
        name: &str,
    ) -> Result<Option<(String, i64)>, Error> {
        Ok(self
            .chat_latest_context_record(chat_id, name)?
            .map(|record| (record.input, record.position)))
    }

    /// The Chat's latest recorded context tool, including its `chat_changes` position and
    /// the causal `chats.silent_link_change_seq` captured when that context was read.
    pub fn chat_latest_context_record(
        &self,
        chat_id: &str,
        name: &str,
    ) -> Result<Option<ChatContextRecord>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let Some((tool_id, input, position)) = connection
                .prepare_cached(
                    "SELECT id, input, position FROM chat_tools WHERE chat_id = ?1 AND name = ?2 ORDER BY position DESC LIMIT 1",
                )?
                .query_row(params![chat_id, name], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .optional()?
            else {
                return Ok(None);
            };
            let silent_link_seq = receipt::context_silent_link_seq(connection, chat_id, &tool_id)?;
            Ok(Some(ChatContextRecord {
                input,
                position,
                silent_link_seq,
            }))
        })
    }

    /// The Chat and its latest `limit` history items, with the change sequence to follow from.
    pub fn chat_snapshot(&self, chat_id: &str, limit: usize) -> Result<ChatSnapshot, Error> {
        self.chat_history_window(chat_id, limit, None, false)
    }

    /// Snapshot from the oldest item already displayed, optionally adding one page
    /// before it. The window keeps its starting position as the Chat grows.
    pub fn chat_history_window(
        &self,
        chat_id: &str,
        page_size: usize,
        start: Option<i64>,
        load_earlier: bool,
    ) -> Result<ChatSnapshot, Error> {
        crate::read_scope::run(&self.connection, |transaction| {
            let chat = read_chat(transaction, chat_id)?;
            let page = if let Some(start) = start {
                let mut prefix = read_history(
                    transaction,
                    chat_id,
                    i64::MIN,
                    start,
                    Some(if load_earlier { page_size } else { 0 }),
                )?;
                let rest = read_history(transaction, chat_id, start, i64::MAX, None)?;
                prefix.items.extend(rest.items);
                prefix
            } else {
                read_history(transaction, chat_id, i64::MIN, i64::MAX, Some(page_size))?
            };
            let sequence = head(transaction)?;
            Ok(ChatSnapshot {
                chat,
                sequence,
                items: page.items,
                earlier: page.earlier,
                sub_agents: sub_agents::read_all(transaction, chat_id)?,
                background_tasks: background_tasks::read_all(transaction, chat_id)?,
                turn_harnesses: turn_harness::read(transaction, chat_id)?,
            })
        })
    }

    /// The sub-agents the next message has to tell the harness about: the ones that lost
    /// contact and are still lost, oldest first. Empty when there is nothing to tell.
    pub fn chat_restart_notice(&self, chat_id: &str) -> Result<Vec<ChatSubAgent>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            ensure_chat_exists(connection, chat_id)?;
            let kept = sub_agents::notice(connection, chat_id)?;
            if kept.is_empty() {
                return Ok(Vec::new());
            }
            let record_ids: Vec<String> = kept
                .iter()
                .map(|native_id| sub_agents::record_id(chat_id, native_id))
                .collect();
            let id_refs: Vec<&str> = record_ids.iter().map(String::as_str).collect();
            let mut records = sub_agents::read_records_by_ids(connection, &id_refs)?;
            let mut lost = Vec::new();
            for record_id in record_ids {
                if let Some(record) = records.remove(&record_id)
                    && record.latest().map(|run| run.state) == Some(ChatSubAgentState::Lost)
                {
                    lost.push(record);
                }
            }
            Ok(lost)
        })
    }

    /// Every background task of the Chat, oldest first.
    pub fn chat_background_tasks(&self, chat_id: &str) -> Result<Vec<ChatBackgroundTask>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            ensure_chat_exists(connection, chat_id)?;
            background_tasks::read_all(connection, chat_id)
        })
    }

    /// Retained run metadata used to handle incoming task frames without a Workspace read.
    pub fn chat_background_task_runs(
        &self,
        chat_id: &str,
    ) -> Result<std::collections::HashMap<String, ChatBackgroundTaskRuns>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            ensure_chat_exists(connection, chat_id)?;
            background_tasks::read_runs(connection, chat_id)
        })
    }

    /// One background task by the harness's ID for it, or `None` when the Chat has none.
    pub fn chat_background_task(
        &self,
        chat_id: &str,
        native_id: &str,
    ) -> Result<Option<ChatBackgroundTask>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            ensure_chat_exists(connection, chat_id)?;
            background_tasks::read_record(
                connection,
                &background_tasks::record_id(chat_id, native_id),
            )
        })
    }

    /// The background tasks the next message has to tell the harness about: the ones that
    /// lost contact and are still lost, oldest first. Empty when there is nothing to tell.
    pub fn chat_background_restart_notice(
        &self,
        chat_id: &str,
    ) -> Result<Vec<ChatBackgroundTask>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            ensure_chat_exists(connection, chat_id)?;
            let kept = background_tasks::notice(connection, chat_id)?;
            if kept.is_empty() {
                return Ok(Vec::new());
            }
            let record_ids: Vec<String> = kept
                .iter()
                .map(|native_id| background_tasks::record_id(chat_id, native_id))
                .collect();
            let id_refs: Vec<&str> = record_ids.iter().map(String::as_str).collect();
            let mut tasks = background_tasks::read_records_by_ids(connection, &id_refs)?;
            let mut lost = Vec::new();
            for record_id in record_ids {
                if let Some(task) = tasks.remove(&record_id)
                    && task.state == BackgroundTaskState::Lost
                {
                    lost.push(task);
                }
            }
            Ok(lost)
        })
    }

    /// Keeps `note` as what ticketd added to the person's message `message_id` for the
    /// harness, and clears the Chat's notice: it has been told.
    pub fn record_chat_message_note(
        &mut self,
        chat_id: &str,
        message_id: &str,
        note: &ChatMessageNote,
    ) -> Result<(), Error> {
        self.chat_write(|connection| store_message_note(connection, chat_id, message_id, note))
    }

    /// One stored message, tool, or turn belonging to this Chat.
    pub fn chat_history_item(&self, chat_id: &str, id: &str) -> Result<Option<ChatItem>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let kind = connection
                .query_row(
                    "SELECT kind FROM (
                         SELECT 'message' AS kind FROM chat_messages WHERE chat_id = ?1 AND id = ?2
                         UNION ALL SELECT 'tool' FROM chat_tools WHERE chat_id = ?1 AND id = ?2
                         UNION ALL SELECT 'turn' FROM chat_turns WHERE chat_id = ?1 AND id = ?2
                     ) LIMIT 1",
                    params![chat_id, id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            match kind {
                Some(kind) => read_item(connection, &kind, id),
                None => Ok(None),
            }
        })
    }

    /// Up to `limit` history items before `before`, a position from an item already read.
    pub fn chat_history(
        &self,
        chat_id: &str,
        before: i64,
        limit: usize,
    ) -> Result<ChatHistoryPage, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            read_chat(connection, chat_id)?;
            read_history(connection, chat_id, i64::MIN, before, Some(limit))
        })
    }

    /// The Chats written after change `after`, each with its latest change: what an
    /// overview reads again, leaving the other Chats as they were.
    pub fn chats_changed_since(&self, after: i64) -> Result<Vec<(String, i64)>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT chat_id, MAX(sequence) FROM chat_changes NOT INDEXED WHERE sequence > ?1 GROUP BY chat_id",
        )?;
        let changed = statement
            .query_map([after], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(changed)
    }

    /// Sub-agent Step evidence before a visible history window, without command output or
    /// start times: those are stored behind the output, so reading them reads all of it.
    pub fn chat_sub_agent_tools_before(
        &self,
        chat_id: &str,
        before: i64,
    ) -> Result<Vec<ChatTool>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, position, turn_id, name, input, state, NULL, 0, NULL, sub_agent_id
             FROM chat_tools WHERE chat_id = ?1 AND position < ?2 AND sub_agent_id IS NOT NULL",
        )?;
        Ok(statement
            .query_map(params![chat_id, before], tool_from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// Completed Steps of the agent who reported these files, within the same turn.
    pub fn chat_steps_for_report(
        &self,
        chat_id: &str,
        report: &ChatTool,
    ) -> Result<Vec<ChatTool>, Error> {
        // A report without a turn cannot establish which earlier edit it covers.
        let Some(turn_id) = &report.turn_id else {
            return Ok(Vec::new());
        };
        let mut statement = self.connection.prepare_cached(
            "SELECT id, position, turn_id, name, input, state, NULL, 0, started_at, sub_agent_id
             FROM chat_tools WHERE chat_id = ?1 AND turn_id = ?2 AND sub_agent_id IS ?3
               AND state = 'completed' AND id <> ?4
               AND position >= COALESCE((SELECT position FROM chat_turns WHERE id = ?2), 0)
             ORDER BY position DESC",
        )?;
        Ok(statement
            .query_map(
                params![chat_id, turn_id, report.owner.column(), report.id],
                tool_from_row,
            )?
            .collect::<Result<_, _>>()?)
    }

    /// Recorded Steps from the same participant and Turn, in application order.
    pub fn chat_turn_steps(
        &self,
        chat_id: &str,
        source: &ChatTool,
    ) -> Result<Vec<ChatTool>, Error> {
        let Some(turn_id) = &source.turn_id else {
            return Ok(vec![source.clone()]);
        };
        let mut statement = self.connection.prepare_cached(
            "SELECT id, position, turn_id, name, input, state, NULL, 0, started_at, sub_agent_id
             FROM chat_tools WHERE chat_id = ?1 AND turn_id = ?2 AND sub_agent_id IS ?3
               AND position >= COALESCE((SELECT position FROM chat_turns WHERE id = ?2), 0)
             ORDER BY position",
        )?;
        Ok(statement
            .query_map(
                params![chat_id, turn_id, source.owner.column()],
                tool_from_row,
            )?
            .collect::<Result<_, _>>()?)
    }

    /// The Steps belonging to this screenshot's Turn or sub-agent run.
    pub fn chat_turn_screenshot_steps(
        &self,
        chat_id: &str,
        source: &ChatTool,
    ) -> Result<Vec<ChatTool>, Error> {
        let ChatOwner::SubAgent { native_id } = &source.owner else {
            return self.chat_turn_steps(chat_id, source);
        };
        let Some(agent) = self.chat_sub_agent(chat_id, native_id)? else {
            return Ok(vec![source.clone()]);
        };
        let Some(run) = agent.run_at(source.position) else {
            return Ok(vec![source.clone()]);
        };
        let mut runs = agent.runs.iter().filter(|run| !run.terminal_only);
        let first = runs.next().map(|run| run.position);
        let start = (first != Some(run.position)).then_some(run.position);
        let end = runs
            .find(|next| next.position > run.position)
            .map(|next| next.position);
        let mut statement = self.connection.prepare_cached(
            "SELECT id, position, turn_id, name, input, state, NULL, 0, started_at, sub_agent_id
             FROM chat_tools WHERE chat_id = ?1 AND sub_agent_id = ?2
               AND (?3 IS NULL OR position >= ?3) AND (?4 IS NULL OR position < ?4)
             ORDER BY position",
        )?;
        Ok(statement
            .query_map(params![chat_id, native_id, start, end], tool_from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// The Chat's ordered Step evidence, without the potentially large command output.
    pub fn chat_comparison_steps(&self, chat_id: &str) -> Result<Vec<ChatTool>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, position, turn_id, name, input, state, NULL, 0, started_at, sub_agent_id
             FROM chat_tools WHERE chat_id = ?1
               AND position >= COALESCE((SELECT position FROM chat_turns WHERE id = turn_id), 0)
             ORDER BY position",
        )?;
        Ok(statement
            .query_map([chat_id], tool_from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// The whole stored output of one of the Chat's tool calls; `None` when it has none
    /// or the call is not the Chat's. Views carry only its last lines.
    pub fn chat_tool_output(&self, chat_id: &str, tool_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .connection
            .prepare_cached("SELECT output FROM chat_tools WHERE chat_id = ?1 AND id = ?2")?
            .query_row(params![chat_id, tool_id], |row| row.get(0))
            .optional()?
            .flatten())
    }

    /// The latest change sequence across all Chats; it moves on every Chat write.
    pub fn chat_change_sequence(&self) -> Result<i64, Error> {
        head(&self.connection)
    }

    /// [`Self::chat_change_sequence`] with the workspace it counts in. A restore replaces the
    /// workspace, whose count can then stand lower: what was kept from the other is not current.
    pub fn chat_change_cursor(&self) -> Result<(String, i64), Error> {
        self.read(|_| {
            Ok((
                journal::workspace_generation(&self.connection)?,
                head(&self.connection)?,
            ))
        })
    }

    /// Records of one Chat that changed after `after`, in order, at most `limit` at a time.
    /// Returns `Resync` when the cursor is older than the retained tail or is not from
    /// this workspace's log (for example after a restore).
    pub fn chat_changes(
        &self,
        chat_id: &str,
        after: i64,
        limit: usize,
    ) -> Result<ChatCatchUp, Error> {
        crate::read_scope::run(&self.connection, |transaction| {
            let trimmed_through: i64 = transaction
                .prepare_cached("SELECT changes_trimmed_through FROM chats WHERE id = ?1")?
                .query_row([chat_id], |row| row.get(0))
                .optional()?
                .ok_or_else(|| Error::ChatNotFound(chat_id.to_owned()))?;
            if after < trimmed_through || after > head(transaction)? {
                return Ok(ChatCatchUp::Resync);
            }
            let mut statement = transaction.prepare_cached(
                "SELECT kind, subject_id, MAX(sequence) AS latest FROM chat_changes
                 WHERE chat_id = ?1 AND sequence > ?2 GROUP BY kind, subject_id ORDER BY latest LIMIT ?3",
            )?;
            let mut subjects = statement
                .query_map(params![chat_id, after, limit as i64 + 1], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let more = subjects.len() > limit;
            subjects.truncate(limit);
            let sequence = subjects.last().map_or(after, |subject| subject.2);
            let item_refs: Vec<(&str, &str)> = subjects
                .iter()
                .filter(|(kind, _, _)| {
                    !matches!(kind.as_str(), "chat" | "sub_agent" | "background_task")
                })
                .map(|(kind, id, _)| (kind.as_str(), id.as_str()))
                .collect();
            let mut items = if item_refs.is_empty() {
                HashMap::new()
            } else {
                read_items(transaction, &item_refs)?
            };
            let sub_agent_ids: Vec<&str> = subjects
                .iter()
                .filter(|(kind, _, _)| kind == "sub_agent")
                .map(|(_, id, _)| id.as_str())
                .collect();
            let mut sub_agent_map = sub_agents::read_records_by_ids(transaction, &sub_agent_ids)?;
            let task_ids: Vec<&str> = subjects
                .iter()
                .filter(|(kind, _, _)| kind == "background_task")
                .map(|(_, id, _)| id.as_str())
                .collect();
            let mut task_map = background_tasks::read_records_by_ids(transaction, &task_ids)?;
            let mut changes = Vec::with_capacity(subjects.len());
            for (kind, id, sequence) in subjects {
                let record = if kind == "chat" {
                    Some(ChatRecord::Chat(read_chat(transaction, &id)?))
                } else if kind == "sub_agent" {
                    sub_agent_map.remove(&id).map(ChatRecord::SubAgent)
                } else if kind == "background_task" {
                    task_map.remove(&id).map(ChatRecord::BackgroundTask)
                } else {
                    items.remove(&(kind, id)).map(ChatRecord::Item)
                };
                changes.extend(record.map(|record| ChatChange { sequence, record }));
            }
            Ok(ChatCatchUp::Changes {
                changes,
                sequence,
                more,
            })
        })
    }
}
