//! The sync run: download files changed elsewhere, merge them with what this
//! device holds against the last-synced copy, and upload what changed here.
//!
//! Nothing here deletes a record, and a failing storage call ends the run with
//! everything still marked for the next one.

use crate::format::{ChangeToken::Unchanged, Storage, Table};
use crate::workflows::tag_conversion::merge as classification;

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "sync_conflicts",
        "device-local Workspace sync state",
        Unchanged,
    ),
    Table::omitted("sync_files", "device-local Workspace sync state", Unchanged),
    Table::omitted(
        "sync_notices",
        "device-local Workspace sync state",
        Unchanged,
    ),
]);

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io::Cursor,
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    DirtyRecord, RecordKind,
    capture::mark_dirty,
    merge::{BlockedBy, Conflict, Fields, Merged, loop_edges, merge, merge_part},
    remote::{RemoteError, RemoteFile, RemoteKey, RemoteKind, RemoteStorage},
    ticket_tags::{self, LayoutStatus},
};
use crate::{
    DocumentRole, Error, InstructionMode, SyncKind, SyncPartKind, SyncRecord, SyncValue,
    TicketTagColor, Workspace,
    agent_memory::may_keep,
    sync_files::{
        ApplyContext, DUPLICATE_RESTORE_PROJECT_STATUS, EVIDENCE_CONTENT_FIELDS,
        FIELD_PROMOTION_FENCE, FieldDefsCache, GUIDE_FIELD, GuideSelection, MAX_FILE_BYTES,
        PROJECT_GUIDE_FIELD, PROJECT_STATUS, PROJECT_STATUS_SOURCE, UploadLabelCache,
        archive_displaced_evidence, copy_ticket_entries, find_record, find_record_with_vocab,
        from_newer_version, is_guid, merge_evidence_part, resolve_ticket_names,
        resolve_ticket_references, workflow_guide_trashed, write_source,
    },
};

mod record_pages;
pub(super) mod transfers;

macro_rules! sql_now {
    () => {
        "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')"
    };
}
/// The header comment naming the desktop that wrote a file.
const DEVICE_LINE: &str = "# synced from: ";
const AUTOMATION_UPLOAD_MARKER: &str = "# upload attempt: ";
const STATUS_ORIGIN_LINE: &str = "# status origin: ";
const EVIDENCE_WRITER_LINE: &str = "# evidence history writer: ";
const PAGED_EVIDENCE_LINE: &str = "# paged evidence cache: ";
const NAMED_LINE: &str = "# names by hand: ";
const COMMAND_MODE: [&str; 3] = ["harness", "run_commands", "any_command"];
const COMMAND_LIST: &str = "allowed_commands";
const COMMAND_POLICY: &str = "command_policy";
const HARNESS_CHOICE: &str = "Harness ";
const COMMANDS_ON: &str = "Command execution on";
const COMMANDS_OFF: &str = "Command execution off";
const COMMANDS_ANY: &str = "Any command when enabled";
const COMMANDS_LISTED: &str = "Only listed commands when enabled";
const LISTED_COMMAND: &str = "Listed command ";
/// The kind and the Project's status of a ticket are one value.
const STATUS_VISIT_CONFLICT: &str = "status_visit";
const STATUS_PAIR: [&str; 2] = ["status", PROJECT_STATUS];
const RESTORE_PAIR: [&str; 2] = ["duplicate_restore", DUPLICATE_RESTORE_PROJECT_STATUS];
const STATUS_CHOICE: &str = "Status ";
const PROJECT_STATUS_CHOICE: &str = "Project status ";

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct CleanUploadWatermark {
    folder: String,
    data_version: i64,
    schema_version: i64,
    total_changes: i64,
}

fn connection_db_stamp(connection: &Connection) -> Result<(i64, i64, i64), Error> {
    let data_version: i64 = connection.query_row("PRAGMA data_version", [], |row| row.get(0))?;
    let schema_version: i64 =
        connection.query_row("PRAGMA schema_version", [], |row| row.get(0))?;
    let total_changes: i64 = connection
        .prepare_cached("SELECT total_changes()")?
        .query_row([], |row| row.get(0))?;
    Ok((data_version, schema_version, total_changes))
}

fn clean_upload_watermark_matches(
    connection: &Connection,
    slot: &Option<CleanUploadWatermark>,
    folder: &str,
) -> Result<bool, Error> {
    let Some(entry) = slot.as_ref() else {
        return Ok(false);
    };
    if entry.folder != folder {
        return Ok(false);
    }
    let (data_version, schema_version, total_changes) = connection_db_stamp(connection)?;
    Ok(entry.data_version == data_version
        && entry.schema_version == schema_version
        && entry.total_changes == total_changes)
}

fn record_clean_upload_watermark(
    connection: &Connection,
    slot: &mut Option<CleanUploadWatermark>,
    folder: &str,
) -> Result<(), Error> {
    let (data_version, schema_version, total_changes) = connection_db_stamp(connection)?;
    *slot = Some(CleanUploadWatermark {
        folder: folder.to_owned(),
        data_version,
        schema_version,
        total_changes,
    });
    Ok(())
}

pub(super) fn matching_clean_upload_watermark(
    connection: &Connection,
    slot: &mut Option<CleanUploadWatermark>,
) -> Option<CleanUploadWatermark> {
    let existing = slot.as_ref()?;
    if let Ok((data_version, schema_version, total_changes)) = connection_db_stamp(connection)
        && existing.data_version == data_version
        && existing.schema_version == schema_version
        && existing.total_changes == total_changes
    {
        return slot.clone();
    }
    *slot = None;
    None
}

pub(super) fn advance_clean_upload_watermark(
    connection: &Connection,
    slot: &mut Option<CleanUploadWatermark>,
    token: Option<CleanUploadWatermark>,
) {
    if let Some(watermark) = token
        && let Ok((data_version, schema_version, total_changes)) = connection_db_stamp(connection)
        && data_version == watermark.data_version
        && schema_version == watermark.schema_version
    {
        *slot = Some(CleanUploadWatermark {
            total_changes,
            ..watermark
        });
    } else {
        *slot = None;
    }
}

enum PreparedUpload {
    Skipped,
    Ready(Box<UploadPayload>),
}

struct UploadTracker<'a> {
    done: usize,
    total: usize,
    observe: &'a mut dyn FnMut(Option<SyncUploadProgress>),
}

impl UploadTracker<'_> {
    fn step(&mut self) {
        self.done += 1;
        (self.observe)(Some(SyncUploadProgress {
            done: self.done,
            total: self.total,
        }));
    }
}

struct UploadPayload {
    kind: SyncKind,
    id: String,
    display_name: String,
    stored: Stored,
    local: SyncRecord,
    text: String,
    ticket_format: Option<i64>,
    page_evidence_history: bool,
    has_upload_receipt: bool,
}

enum RemoteUploadOutcome {
    Oversized,
    Written {
        file: Box<RemoteFile>,
        /// The text this upload displaced, or why the storage could not say.
        replaced: Result<Option<String>, Error>,
        written_paged: bool,
    },
    PreconditionFailed {
        current: Option<Box<RemoteFile>>,
    },
}

fn execute_remote_upload(
    remote: &dyn RemoteStorage,
    folder: &str,
    payload: &UploadPayload,
) -> Result<RemoteUploadOutcome, Error> {
    let mut text = Cow::Borrowed(payload.text.as_str());
    if payload.page_evidence_history
        && let Some(root) = record_pages::write(
            remote,
            folder,
            payload.kind,
            payload.ticket_format,
            &payload.text,
        )?
    {
        text = Cow::Owned(root);
    }
    if text.len() as u64 > MAX_FILE_BYTES {
        return Ok(RemoteUploadOutcome::Oversized);
    }
    let written_paged = record_pages::is_paged(payload.kind, &text);
    let key = RemoteKey::new(remote_kind(payload.kind), payload.id.clone());
    let write = |expected: Option<&str>| {
        remote.write(
            folder,
            &key,
            &payload.display_name,
            expected,
            &mut Cursor::new(text.as_bytes()),
        )
    };
    let written = match write(payload.stored.version.as_deref()) {
        // The file is gone from the storage: put it back.
        Err(RemoteError::PreconditionFailed { current: None }) => write(None),
        result => result,
    };
    match written {
        Ok(file) => {
            let replaced = match payload.stored.version.as_deref() {
                // A conditional write was refused if anything had slipped in.
                Some(expected)
                    if expected != file.version
                        && !remote.capabilities().conditional_writes
                        && (!payload.has_upload_receipt
                            || payload.stored.file.as_deref() == Some(file.file_id.as_str())) =>
                {
                    replaced_revision(
                        remote,
                        folder,
                        &key,
                        expected,
                        &file.version,
                        if payload.has_upload_receipt {
                            RevisionHistory::Required
                        } else {
                            RevisionHistory::BestEffort
                        },
                    )
                }
                _ => Ok(None),
            };
            Ok(RemoteUploadOutcome::Written {
                file: Box::new(file),
                replaced,
                written_paged,
            })
        }
        Err(RemoteError::PreconditionFailed { current }) => {
            Ok(RemoteUploadOutcome::PreconditionFailed { current })
        }
        Err(error) => Err(error.into()),
    }
}

fn field_is_on(fields: &Fields, field: &str) -> bool {
    matches!(fields.get(field), Some(SyncValue::Flag(true)))
}

fn command_harness(fields: &Fields) -> Option<&str> {
    match fields.get("harness") {
        Some(SyncValue::Text(harness)) => Some(harness),
        _ => None,
    }
}

fn unrestricted_harness(fields: &Fields) -> Option<&str> {
    command_harness(fields)
        .filter(|_| field_is_on(fields, "run_commands") && field_is_on(fields, "any_command"))
}

// Review already renders sets as a list. Keep all the values needed to apply a
// device's exact policy in that one choice, even if command execution is off.
fn command_policy_value(fields: &Fields) -> Option<SyncValue> {
    let harness = command_harness(fields)?;
    let mut values = BTreeSet::from([
        format!("{HARNESS_CHOICE}{harness}"),
        if field_is_on(fields, "run_commands") {
            COMMANDS_ON
        } else {
            COMMANDS_OFF
        }
        .to_owned(),
        if field_is_on(fields, "any_command") {
            COMMANDS_ANY
        } else {
            COMMANDS_LISTED
        }
        .to_owned(),
    ]);
    if let Some(SyncValue::Set(commands)) = fields.get(COMMAND_LIST) {
        values.extend(
            commands
                .iter()
                .map(|command| format!("{LISTED_COMMAND}{command}")),
        );
    }
    Some(SyncValue::Set(values))
}

fn apply_command_policy(fields: &mut Fields, value: Option<&SyncValue>) -> Result<(), Error> {
    let Some(SyncValue::Set(values)) = value else {
        return Err(Error::SyncReviewChanged);
    };
    let harness = values
        .iter()
        .find_map(|value| value.strip_prefix(HARNESS_CHOICE))
        .ok_or(Error::SyncReviewChanged)?;
    let commands = values
        .iter()
        .filter_map(|value| value.strip_prefix(LISTED_COMMAND).map(str::to_owned))
        .collect();
    fields.insert("harness".into(), SyncValue::Text(harness.into()));
    fields.insert(
        "run_commands".into(),
        SyncValue::Flag(values.contains(COMMANDS_ON)),
    );
    fields.insert(
        "any_command".into(),
        SyncValue::Flag(values.contains(COMMANDS_ANY)),
    );
    fields.insert(COMMAND_LIST.into(), SyncValue::Set(commands));
    Ok(())
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(concat!(
        "-- The last-synced copy of each file. `wanted` and `applied` are set while a
         -- relationship of the record waits for a record that has not arrived.
         CREATE TABLE IF NOT EXISTS sync_files (kind TEXT NOT NULL, id TEXT NOT NULL, version TEXT, content TEXT, wanted TEXT, applied TEXT, PRIMARY KEY(kind, id));
         CREATE TABLE IF NOT EXISTS sync_conflicts (kind TEXT NOT NULL, id TEXT NOT NULL, field TEXT NOT NULL, base TEXT, remote TEXT, remote_device TEXT, detected_at TEXT NOT NULL DEFAULT (",
        sql_now!(),
        "), read INTEGER NOT NULL DEFAULT 0, remote_changed_at TEXT, PRIMARY KEY(kind, id, field));
         CREATE TABLE IF NOT EXISTS sync_notices (id TEXT PRIMARY KEY, timestamp TEXT NOT NULL DEFAULT (",
        sql_now!(),
        "), read INTEGER NOT NULL DEFAULT 0, notice TEXT NOT NULL, cause TEXT NOT NULL UNIQUE);"
    ))?;
    // `remote_changed_at` is here for a Workspace that made the table before it had one.
    for (table, column) in [
        ("dependencies", "created_at"),
        ("sync_conflicts", "remote_changed_at"),
    ] {
        let present: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |row| row.get(0),
        )?;
        if !present {
            connection.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT;"))?;
        }
    }
    // The time orders dependencies the same way on every device. An applied
    // file sets it from the file; one made here gets this device's clock.
    connection.execute_batch(concat!(
        "CREATE TRIGGER IF NOT EXISTS sync_dependency_time AFTER INSERT ON dependencies WHEN NEW.created_at IS NULL BEGIN
            UPDATE dependencies SET created_at = ",
        sql_now!(),
        " WHERE blocker_id = NEW.blocker_id AND dependent_id = NEW.dependent_id;
         END;"
    ))?;
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// One field that needs review because concurrent changes to a record do not
/// combine safely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflictField {
    /// A header field name or `body`; `<section GUID>:<field>` inside an
    /// Activity or Implementation evidence section.
    pub field: String,
    pub base: Option<SyncValue>,
    /// The value this Workspace holds now.
    pub local: Option<SyncValue>,
    pub remote: Option<SyncValue>,
    /// The desktop the remote value came from, when its file names one.
    pub remote_device: Option<String>,
    /// When this device last changed the field. Known for the `title`, `body`,
    /// `status` and `trashed` of a ticket or Document, while version history keeps it.
    pub local_changed_at: Option<String>,
    /// When the storage received the file holding the remote value, if it could say.
    pub remote_changed_at: Option<String>,
    pub detected_at: String,
}

impl SyncConflictField {
    /// The stable identity of a ticket tag group being reviewed.
    pub fn ticket_tag_group_id(&self) -> Option<&str> {
        ticket_tags::group_id(&self.field)
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A record that needs review, with every field still in conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflict {
    pub kind: SyncKind,
    pub id: String,
    /// The Ticket reference; `None` for other kinds.
    pub reference: Option<String>,
    pub title: String,
    pub detected_at: String,
    pub read: bool,
    pub fields: Vec<SyncConflictField>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncChoice {
    Local,
    Remote,
    Edited(String),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResolution {
    pub field: String,
    pub choice: SyncChoice,
    /// The `detected_at` of the field as the person saw it. It moves whenever
    /// the other value does, so a choice is never applied to a value that was
    /// not shown.
    pub detected_at: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Something sync did or needs help completing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SyncNoticeKind {
    /// A dependency that closed a loop was removed from `reference`.
    DependencyRemoved {
        ticket_id: String,
        reference: String,
        title: String,
        /// Always `blocked_by`: the notice is about the blocked ticket.
        relation: String,
        /// The Ticket reference of the ticket that no longer blocks it.
        other: String,
    },
    /// A parent link that closed a loop was removed from the child `reference`.
    ParentRemoved {
        ticket_id: String,
        reference: String,
        title: String,
        other: String,
    },
    /// A file in the storage could not be used and was left alone.
    UnreadableFile { path: String, reason: String },
    /// A file that could not be read (`reason`) was replaced by this desktop's
    /// version of the record. Recorded as already read: nothing is left to do.
    ReplacedFile { path: String, reason: String },
    /// A record of this desktop is too large for a file and was not uploaded.
    OversizedRecord { path: String, reason: String },
    /// An incoming tag change would leave more than one value in a group.
    TagAssignmentsWaiting {
        reference: Option<String>,
        title: String,
        #[serde(default = "ticket_kind")]
        record_kind: SyncKind,
        #[serde(default)]
        record_id: String,
        candidates: Vec<String>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncNotice {
    pub id: String,
    pub timestamp: String,
    pub read: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// For a notice about a Ticket's file, that Ticket's reference while the
    /// Ticket is in this Workspace, so the notice can open it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_reference: Option<String>,
    #[serde(flatten)]
    pub notice: SyncNoticeKind,
}

fn ticket_kind() -> SyncKind {
    SyncKind::Ticket
}

fn remote_kind(kind: SyncKind) -> RemoteKind {
    match kind {
        SyncKind::Project => RemoteKind::Project,
        SyncKind::Document => RemoteKind::Document,
        SyncKind::Board => RemoteKind::Board,
        SyncKind::Note => RemoteKind::Note,
        SyncKind::AttachmentTags => RemoteKind::AttachmentTags,
        SyncKind::Artifact => RemoteKind::Artifact,
        SyncKind::WorkspaceInstructions => RemoteKind::WorkspaceInstructions,
        SyncKind::Plan => RemoteKind::Plan,
        SyncKind::PlanReview => RemoteKind::PlanReview,
        SyncKind::Ticket => RemoteKind::Ticket,
        SyncKind::TicketTagLayout => RemoteKind::TicketTagLayout,
        SyncKind::TicketTagAppearance => RemoteKind::TicketTagAppearance,
        SyncKind::AutomationAgent => RemoteKind::AutomationAgent,
        SyncKind::Automation => RemoteKind::Automation,
        SyncKind::AgentMemory => RemoteKind::AgentMemory,
        SyncKind::ProjectStatus => RemoteKind::ProjectStatus,
        SyncKind::TicketType => RemoteKind::TicketType,
        SyncKind::Workflow => RemoteKind::Workflow,
        SyncKind::TicketField => RemoteKind::TicketField,
        SyncKind::TicketFieldOption => RemoteKind::TicketFieldOption,
        SyncKind::ProjectField => RemoteKind::ProjectField,
        SyncKind::RecordOrigin => RemoteKind::RecordOrigin,
        SyncKind::Discussion => RemoteKind::Discussion,
        SyncKind::TodayTodo => RemoteKind::TodayTodo,
        SyncKind::TodayTick => RemoteKind::TodayTick,
        SyncKind::ReviewDecision => RemoteKind::ReviewDecision,
    }
}

pub(super) fn dirty_kind(kind: SyncKind) -> RecordKind {
    match kind {
        SyncKind::Project => RecordKind::Project,
        SyncKind::Document => RecordKind::Document,
        SyncKind::Board => RecordKind::Board,
        SyncKind::Note => RecordKind::Note,
        SyncKind::AttachmentTags => RecordKind::AttachmentTags,
        SyncKind::Artifact => RecordKind::Artifact,
        SyncKind::WorkspaceInstructions => RecordKind::WorkspaceInstructions,
        SyncKind::Plan => RecordKind::Plan,
        SyncKind::PlanReview => RecordKind::PlanReview,
        SyncKind::Ticket => RecordKind::Ticket,
        SyncKind::TicketTagLayout => RecordKind::TicketTagLayout,
        SyncKind::TicketTagAppearance => RecordKind::TicketTagAppearance,
        SyncKind::AutomationAgent => RecordKind::AutomationAgent,
        SyncKind::Automation => RecordKind::Automation,
        SyncKind::AgentMemory => RecordKind::AgentMemory,
        SyncKind::ProjectStatus => RecordKind::ProjectStatus,
        SyncKind::TicketType => RecordKind::TicketType,
        SyncKind::Workflow => RecordKind::Workflow,
        SyncKind::TicketField => RecordKind::TicketField,
        SyncKind::TicketFieldOption => RecordKind::TicketFieldOption,
        SyncKind::ProjectField => RecordKind::ProjectField,
        SyncKind::RecordOrigin => RecordKind::RecordOrigin,
        SyncKind::Discussion => RecordKind::Discussion,
        SyncKind::TodayTodo => RecordKind::TodayTodo,
        SyncKind::TodayTick => RecordKind::TodayTick,
        SyncKind::ReviewDecision => RecordKind::ReviewDecision,
    }
}

/// The kind as the sync tables spell it, which is also how the storage does.
fn name(kind: SyncKind) -> &'static str {
    kind.name()
}

/// What this device remembers of one record's file.
#[derive(Default)]
struct Stored {
    /// The storage's identity of the file that version belongs to.
    file: Option<String>,
    /// When the storage made that file.
    file_created: Option<String>,
    /// The remote version last merged or written.
    version: Option<String>,
    /// The file as last synced: the base of the next merge.
    base: Option<SyncRecord>,
    status_origin: Option<String>,
    paged_evidence: bool,
    /// The record this device should hold, kept while part of it could not be
    /// applied because a record it names has not arrived.
    wanted: Option<SyncRecord>,
    /// What the Workspace held right after that partial apply.
    applied: Option<SyncRecord>,
    /// The file in the storage is one only a newer ticketd reads: it is not
    /// replaced from here.
    newer: bool,
    /// The file in the storage holds names written by hand, so it is written again
    /// with the ids although the record did not change.
    named: bool,
    /// Whether displaced tag assignments are awaiting reconciliation after a layout change.
    has_displaced_tags: bool,
}

fn stored(connection: &Connection, kind: SyncKind, id: &str) -> Result<Stored, Error> {
    let row: Option<([Option<String>; 6], bool, bool)> = match connection.prepare_cached(
        "SELECT version, content, wanted, applied, file, file_created, newer, displaced_tag_assignments IS NOT NULL FROM sync_files WHERE kind = ?1 AND id = ?2",
    ) {
        Ok(mut statement) => statement
            .query_row(params![name(kind), id], |row| {
                Ok((
                    [
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ],
                    row.get(6)?,
                    row.get(7)?,
                ))
            })
            .optional()?,
        Err(
            rusqlite::Error::SqlInputError {
                msg: ref message, ..
            }
            | rusqlite::Error::SqliteFailure(_, Some(ref message)),
        ) if message.contains("displaced_tag_assignments") => {
            connection
                .prepare_cached(
                    "SELECT version, content, wanted, applied, file, file_created, newer FROM sync_files WHERE kind = ?1 AND id = ?2",
                )?
                .query_row(params![name(kind), id], |row| {
                    Ok((
                        [
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ],
                        row.get(6)?,
                        false,
                    ))
                })
                .optional()?
        }
        Err(error) => return Err(error.into()),
    };
    let Some(([version, base, wanted, applied, file, file_created], newer, has_displaced_tags)) =
        row
    else {
        return Ok(Stored::default());
    };
    // A copy this version cannot read is no copy: the record is then merged as
    // one that never synced, where a differing value goes to review instead of
    // being taken or sent silently.
    let parse = |text: Option<String>| text.and_then(|text| SyncRecord::parse(&text).ok());
    Ok(Stored {
        file,
        file_created,
        version,
        status_origin: base
            .as_deref()
            .and_then(status_origin_of)
            .map(str::to_owned),
        paged_evidence: base.as_deref().is_some_and(was_paged),
        named: base.as_deref().is_some_and(was_named),
        base: parse(base),
        wanted: parse(wanted),
        applied: parse(applied),
        newer,
        has_displaced_tags,
    })
}

/// The reader release kept the type in the merge base or the pending merge.
/// Project it before capture learns about chosen_type, so upgrading changes no uploads.
pub(super) fn adopt_workflow_type_choices(connection: &Connection) -> Result<(), Error> {
    let mut files = connection.prepare(
        "SELECT f.id, COALESCE(f.wanted, f.content)
         FROM sync_files f JOIN tickets t ON t.id = f.id
         WHERE f.kind = 'ticket'
           AND instr(COALESCE(f.wanted, f.content), char(10) || 'type: ') > 0",
    )?;
    let mut rows = files.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let file: String = row.get(1)?;
        if let Ok(record) = SyncRecord::parse(&file)
            && let Some(SyncValue::Text(chosen)) = record.fields.get(crate::sync_files::TICKET_TYPE)
            && !record.holds_names()
        {
            connection
                .prepare_cached("UPDATE tickets SET chosen_type = ?2 WHERE id = ?1")?
                .execute(params![id, chosen])?;
        }
    }
    Ok(())
}

/// Adopt the entries the format-25 reader retained without storing them. Capture
/// is suspended so the same record is still the last-synced copy after upgrading.
pub(super) fn adopt_workflow_setup(connection: &Connection) -> Result<(), Error> {
    let applying: bool =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    let mut files = connection.prepare(
        "SELECT kind, COALESCE(wanted, content) FROM sync_files
         WHERE (kind = 'ticket_type' AND instr(COALESCE(wanted, content), char(10) || 'workflow: ') > 0)
            OR (kind = 'project_status' AND instr(COALESCE(wanted, content), char(10) || 'start: ') > 0)",
    )?;
    let mut rows = files.query([])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let file: String = row.get(1)?;
        let Ok(record) = SyncRecord::parse(&file) else {
            continue;
        };
        match kind.as_str() {
            "ticket_type" if record.kind == SyncKind::TicketType => {
                if let Some(workflow) = crate::sync_files::text(&record.fields, "workflow") {
                    connection
                        .prepare_cached("UPDATE ticket_types SET workflow_id = ?2 WHERE id = ?1")?
                        .execute(params![record.id, workflow])?;
                }
            }
            "project_status" if record.kind == SyncKind::ProjectStatus => {
                if let Some(SyncValue::Flag(start)) = record.fields.get("start") {
                    connection
                        .prepare_cached(
                            "INSERT INTO workflow_steps (status_id, start)
                         SELECT id, ?2 FROM project_statuses WHERE id = ?1",
                        )?
                        .execute(params![record.id, start])?;
                }
            }
            _ => {}
        }
    }
    connection.execute("UPDATE sync_capture SET applying = ?1", [applying])?;
    Ok(())
}

/// The format-25 reader stored outcome metadata in the sync copy without
/// projecting it. Its unchanged remote heads will not be downloaded again.
pub(crate) fn adopt_step_always_asks(connection: &Connection) -> Result<(), Error> {
    // A read-ahead build kept the entry in the file without a column for it.
    let mut files = connection.prepare(
        "SELECT f.id FROM sync_files f
          WHERE f.kind = 'project_status'
            AND EXISTS(SELECT 1 FROM project_statuses s WHERE s.id = f.id)
            AND instr(COALESCE(f.wanted, f.content), char(10) || 'always_asks: true') > 0",
    )?;
    let ids = files
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        return Ok(());
    }
    let applying: bool =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    for id in ids {
        connection.execute(
            "INSERT INTO workflow_steps (status_id, always_asks) VALUES (?1, 1)
             ON CONFLICT(status_id) DO UPDATE SET always_asks = 1",
            [id],
        )?;
    }
    connection.execute("UPDATE sync_capture SET applying = ?1", [applying])?;
    Ok(())
}

/// projecting it. Its unchanged remote heads will not be downloaded again.
pub(super) fn adopt_workflow_outcomes(connection: &Connection) -> Result<(), Error> {
    let applying: bool =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    let mut files = connection.prepare(
        "SELECT f.kind, f.id, COALESCE(f.wanted, f.content) FROM sync_files f
         WHERE (f.kind = 'project_status'
           AND EXISTS(SELECT 1 FROM project_statuses s WHERE s.id = f.id)
           AND (instr(COALESCE(f.wanted, f.content), char(10) || 'outcome_') > 0
             OR instr(COALESCE(f.wanted, f.content), char(10) || 'only_outcomes: ') > 0))
         OR (f.kind = 'record_origin'
           AND EXISTS(SELECT 1 FROM record_origins o WHERE o.id = f.id)
           AND instr(COALESCE(f.wanted, f.content), char(10) || 'outcome: ') > 0)",
    )?;
    let mut rows = files.query([])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let id: String = row.get(1)?;
        let file: String = row.get(2)?;
        let Ok(record) = SyncRecord::parse(&file) else {
            continue;
        };
        if record.kind.name() != kind || record.id != id {
            continue;
        }
        match record.kind {
            SyncKind::ProjectStatus => {
                let result =
                    crate::workflows::outcomes::apply_fields(connection, &id, &record.fields);
                // A retained opaque outcome may use a shape this build cannot
                // store. Leave the cached and remote copies untouched.
                match result {
                    Ok(()) | Err(Error::SyncFile(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            SyncKind::RecordOrigin => {
                if let Some(outcome) = crate::sync_files::text(&record.fields, "outcome")
                    && serde_json::from_str::<crate::WorkflowResultOrigin>(outcome).is_ok()
                {
                    connection
                        .prepare_cached(
                            "UPDATE record_origins SET workflow_outcome = ?2
                             WHERE id = ?1 AND workflow_outcome IS NULL",
                        )?
                        .execute(params![id, outcome])?;
                }
            }
            _ => {}
        }
    }
    connection.execute("UPDATE sync_capture SET applying = ?1", [applying])?;
    Ok(())
}

/// Project ownership and attribution retained by earlier readers without
/// scheduling a change to the already-synced files.
pub(super) fn adopt_workflow_chat_fields(connection: &Connection) -> Result<(), Error> {
    let applying: bool =
        connection.query_row("SELECT applying FROM sync_capture", [], |row| row.get(0))?;
    connection.execute("UPDATE sync_capture SET applying = 1", [])?;
    let mut files = connection.prepare(
        "SELECT COALESCE(f.wanted, f.content) FROM sync_files f
         WHERE (f.kind = 'project_status'
           AND EXISTS(SELECT 1 FROM project_statuses s WHERE s.id = f.id)
           AND (instr(COALESCE(f.wanted, f.content), char(10) || 'who: ') > 0
             OR instr(COALESCE(f.wanted, f.content), char(10) || 'says: ') > 0))
         OR (f.kind = 'record_origin'
           AND EXISTS(SELECT 1 FROM record_origins o WHERE o.id = f.id)
           AND instr(COALESCE(f.wanted, f.content), char(10) || 'agent: ') > 0)",
    )?;
    let mut rows = files.query([])?;
    while let Some(row) = rows.next()? {
        let file: String = row.get(0)?;
        let Ok(record) = SyncRecord::parse(&file) else {
            continue;
        };
        let text = |key| crate::sync_files::text(&record.fields, key);
        match record.kind {
            SyncKind::ProjectStatus => {
                let who = text("who")
                    .and_then(|who| crate::workflows::definitions::owner_from_wire(who).ok());
                crate::workflows::definitions::store_owner_fields(
                    connection,
                    &record.id,
                    who.as_ref(),
                    text("says").unwrap_or_default(),
                    record.fields.get("always_asks") == Some(&crate::SyncValue::Flag(true)),
                )?;
            }
            SyncKind::RecordOrigin => {
                if let Some(agent) = text("agent") {
                    connection
                        .prepare_cached("UPDATE record_origins SET agent_id = ?2 WHERE id = ?1")?
                        .execute(params![record.id, agent])?;
                }
            }
            _ => {}
        }
    }
    connection.execute("UPDATE sync_capture SET applying = ?1", [applying])?;
    Ok(())
}

fn store(connection: &Connection, kind: SyncKind, id: &str, stored: &Stored) -> Result<(), Error> {
    let text = |record: &Option<SyncRecord>| -> Result<Option<String>, Error> {
        Ok(match record {
            Some(record) if may_keep(connection, record)? => Some(record.to_markdown()),
            _ => None,
        })
    };
    let mut base = text(&stored.base)?;
    if let Some(origin) = stored.status_origin.as_deref()
        && let Some(text) = base.as_mut()
        && let Some(first_line) = text.find('\n')
    {
        text.insert_str(first_line + 1, &format!("{STATUS_ORIGIN_LINE}{origin}\n"));
    }
    if stored.paged_evidence
        && let Some(text) = base.as_mut()
    {
        mark_paged(text);
    }
    if stored.named
        && let Some(text) = base.as_mut()
    {
        mark_named(text);
    }
    connection
        .prepare_cached(
            "INSERT INTO sync_files (kind, id, version, content, wanted, applied, newer, file, file_created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(kind, id) DO UPDATE SET version = excluded.version, content = excluded.content, wanted = excluded.wanted, applied = excluded.applied, newer = excluded.newer, file = excluded.file, file_created = excluded.file_created",
        )?
        .execute(params![
            name(kind),
            id,
            stored.version,
            base,
            text(&stored.wanted)?,
            text(&stored.applied)?,
            stored.newer,
            stored.file,
            stored.file_created
        ])?;
    Ok(())
}

/// Remember what this upload wrote as the record's last-synced copy without
/// re-reading or re-parsing `wanted`/`applied`. Call this in the transaction
/// that records the upload.
fn store_written(connection: &Connection, upload: DisplacedRecord) -> Result<(), Error> {
    let (kind, file) = (upload.written.kind, upload.published);
    let id = file.key.id;
    if kind == SyncKind::Automation {
        clear_displaced_record(connection, kind, &id)?;
    }
    let content = if may_keep(connection, &upload.written)? {
        let mut text = upload.written.to_markdown();
        if let Some(origin) = upload.written_origin.as_deref()
            && let Some(first_line) = text.find('\n')
        {
            text.insert_str(first_line + 1, &format!("{STATUS_ORIGIN_LINE}{origin}\n"));
        }
        if upload.written_paged {
            mark_paged(&mut text);
        }
        Some(text)
    } else {
        None
    };
    connection
        .prepare_cached(
            "INSERT INTO sync_files (kind, id, version, content, newer, file, file_created)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)
             ON CONFLICT(kind, id) DO UPDATE SET
                 version = excluded.version,
                 content = excluded.content,
                 file = excluded.file,
                 file_created = excluded.file_created",
        )?
        .execute(params![
            name(kind),
            id,
            file.version,
            content,
            file.file_id,
            file.created
        ])?;
    Ok(())
}

/// Views poll the change token; conflicts and notices are part of what they show.
pub(super) fn touch(connection: &Connection) -> Result<(), Error> {
    connection
        .prepare_cached("UPDATE workspace_changes SET token = token + 1")?
        .execute([])?;
    Ok(())
}

pub(super) fn notify(
    connection: &Connection,
    cause: &str,
    notice: &SyncNoticeKind,
) -> Result<(), Error> {
    notify_once(connection, cause, notice, false).map(|_| ())
}

/// Record a notice unless its cause already has one; says whether it was new.
fn notify_once(
    connection: &Connection,
    cause: &str,
    notice: &SyncNoticeKind,
    read: bool,
) -> Result<bool, Error> {
    let notice =
        serde_json::to_string(notice).map_err(|error| Error::SyncFile(error.to_string()))?;
    // One notice per cause, however many runs meet it again.
    let recorded = connection
        .prepare_cached(
            "INSERT OR IGNORE INTO sync_notices (id, notice, cause, read) VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![
            format!("notice-{}", Uuid::new_v4()),
            notice,
            cause,
            read
        ])?;
    if recorded > 0 {
        touch(connection)?;
    }
    Ok(recorded > 0)
}

/// A note's name is kept beside the text in review, not shown as a field of it.
const NOTE_NAME: &str = "kind = 'note' AND field = 'author'";

/// The names no text in review needs any more.
fn drop_stray_names(connection: &Connection, id: &str) -> Result<(), Error> {
    connection
        .prepare_cached(&format!(
            "DELETE FROM sync_conflicts WHERE {NOTE_NAME} AND id = ?1 AND NOT EXISTS(
                 SELECT 1 FROM sync_conflicts b
                 WHERE b.kind = 'note' AND b.id = ?1 AND b.field = 'body')"
        ))?
        .execute([id])?;
    Ok(())
}

fn record_conflicts(
    connection: &Connection,
    kind: SyncKind,
    id: &str,
    device: Option<&str>,
    conflicts: &[Conflict],
) -> Result<(), Error> {
    if conflicts.is_empty() {
        return Ok(());
    }
    let mut statement = connection.prepare_cached(concat!(
        "INSERT INTO sync_conflicts (kind, id, field, base, remote, remote_device) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(kind, id, field) DO UPDATE SET base = excluded.base, remote = excluded.remote, remote_device = excluded.remote_device, remote_changed_at = NULL, detected_at = ",
        sql_now!(),
        ", read = 0"
    ))?;
    for conflict in conflicts {
        statement.execute(params![
            name(kind),
            id,
            conflict.field,
            conflict.base.as_ref().map(json).transpose()?,
            conflict.remote.as_ref().map(json).transpose()?,
            device
        ])?;
    }
    drop(statement);
    touch(connection)?;
    Ok(())
}

/// The Ticket whose file a notice's cause is about: an unreadable, replaced
/// or oversized Ticket file (see `skip`, `note_replaced`, `withdraw_oversized`).
fn ticket_file_of(cause: &str) -> Option<&str> {
    let mut parts = cause.split(':');
    match (parts.next()?, parts.next()?, parts.next()?) {
        ("unreadable" | "replaced" | "oversized" | "identity-collision", kind, id)
            if kind == name(SyncKind::Ticket) && !id.is_empty() =>
        {
            Some(id)
        }
        _ => None,
    }
}

fn identity_collision_cause(kind: SyncKind, id: &str) -> String {
    format!("identity-collision:{}:{id}", name(kind))
}

fn unreadable_cause(kind: SyncKind, file: &RemoteFile) -> String {
    format!("unreadable:{}:{}:{}", name(kind), file.key.id, file.version)
}

/// Take back the notices about a record's file in the storage that could not
/// be read: the file reads again or is gone.
fn withdraw_unreadable(connection: &Connection, kind: SyncKind, id: &str) -> Result<(), Error> {
    let prefix = format!("unreadable:{}:{id}:", name(kind));
    let upper = format!("unreadable:{}:{id};", name(kind));
    let withdrawn = connection
        .prepare_cached(
            "DELETE FROM sync_notices WHERE (cause >= ?1 AND cause < ?2) OR cause = ?3",
        )?
        .execute(params![prefix, upper, identity_collision_cause(kind, id)])?;
    if withdrawn > 0 {
        touch(connection)?;
    }
    Ok(())
}

/// This desktop replaced a record's file that could not be read. What was in
/// that file is now only in the storage's version history, so its notice is
/// kept as a trace: already read, and under a cause that the file reading
/// again does not withdraw.
fn note_replaced(connection: &Connection, kind: SyncKind, id: &str) -> Result<(), Error> {
    let prefix = format!("unreadable:{}:{id}:", name(kind));
    let upper = format!("unreadable:{}:{id};", name(kind));
    let kept = connection
        .prepare_cached(
            "UPDATE OR REPLACE sync_notices SET read = 1, cause = 'replaced:' || substr(cause, ?3), notice = json_set(notice, '$.kind', 'replaced_file') WHERE cause >= ?1 AND cause < ?2",
        )?
        .execute(params![prefix, upper, "unreadable:".len() + 1])?;
    if kept > 0 {
        touch(connection)?;
    }
    Ok(())
}

/// Take back the notice that a record is too large to upload.
fn withdraw_oversized(connection: &Connection, kind: SyncKind, id: &str) -> Result<(), Error> {
    let withdrawn = connection
        .prepare_cached("DELETE FROM sync_notices WHERE cause = ?1")?
        .execute([format!("oversized:{}:{id}", name(kind))])?;
    if withdrawn > 0 {
        touch(connection)?;
    }
    Ok(())
}

/// Private metadata on a notice holding a file back from upload.
#[derive(Deserialize, Serialize)]
struct CollisionHolder {
    ticket_id: String,
    provider: String,
    external_id: String,
    url: String,
}

impl CollisionHolder {
    fn from_record(record: &SyncRecord) -> Option<Self> {
        Some(Self {
            ticket_id: record.id.clone(),
            provider: source_field(record, "source_provider")?.to_owned(),
            external_id: source_field(record, "source_external_id")?.to_owned(),
            url: source_field(record, "source_url")?.to_owned(),
        })
    }

    fn still_blocks(&self, connection: &Connection) -> Result<bool, Error> {
        let current_url: Option<String> = connection
            .query_row(
                "SELECT url FROM external_identities WHERE ticket_id = ?1 AND provider = ?2 AND external_id = ?3",
                params![self.ticket_id, self.provider, self.external_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(current_url.is_some_and(|url| {
            crate::source::legacy_issue_origin_matches(&self.provider, &self.url, &url)
        }))
    }
}

fn source_field<'a>(record: &'a SyncRecord, name: &str) -> Option<&'a str> {
    match record.fields.get(name) {
        Some(SyncValue::Text(text)) => Some(text.as_str()),
        _ => None,
    }
}

#[derive(PartialEq, Eq)]
enum Download {
    Needed,
    NotNeeded,
    /// Unchanged, and a local record still holds the identity it collides with.
    Held,
}

type SyncedFilesMap =
    std::collections::HashMap<SyncKind, std::collections::HashMap<String, (Option<String>, bool)>>;
type CollisionsMap = std::collections::HashMap<String, Option<String>>;

fn wait_for_setup_definition(
    connection: &Connection,
    kind: SyncKind,
    file: &RemoteFile,
) -> Result<Option<Download>, Error> {
    let dependency: Option<String> = connection
        .prepare_cached("SELECT notice -> '$.setup_dependency' FROM sync_notices WHERE cause = ?1")?
        .query_row([unreadable_cause(kind, file)], |row| {
            row.get::<_, Option<String>>(0)
        })
        .optional()?
        .flatten();
    let Some(dependency) = dependency else {
        return Ok(None);
    };
    let dependency: crate::sync_files::SetupDependency = serde_json::from_str(&dependency)?;
    Ok(Some(if dependency.ready(connection)? {
        Download::Needed
    } else {
        Download::Held
    }))
}

fn needs_download_cached(
    connection: &Connection,
    kind: SyncKind,
    file: &RemoteFile,
    synced_files: &SyncedFilesMap,
    collisions: &CollisionsMap,
) -> Result<Download, Error> {
    let Some((Some(version), held)) = synced_files
        .get(&kind)
        .and_then(|by_id| by_id.get(file.key.id.as_str()))
    else {
        return Ok(Download::Needed);
    };
    if version != &file.version {
        return Ok(Download::Needed);
    }
    if *held && let Some(download) = wait_for_setup_definition(connection, kind, file)? {
        return Ok(download);
    }
    let cause = identity_collision_cause(kind, &file.key.id);
    let Some(holder) = collisions.get(&cause) else {
        return Ok(Download::NotNeeded);
    };
    let Some(holder) = holder else {
        return Ok(Download::Needed);
    };
    match serde_json::from_str::<Option<CollisionHolder>>(holder) {
        Ok(Some(holder)) if holder.still_blocks(connection)? => Ok(Download::Held),
        Ok(None) => Ok(Download::NotNeeded),
        Ok(Some(_)) | Err(_) => Ok(Download::Needed),
    }
}

/// Read an unchanged collision-held file again when its local blocker changed.
fn needs_download(
    connection: &Connection,
    kind: SyncKind,
    file: &RemoteFile,
) -> Result<Download, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT f.version, f.newer, n.cause IS NOT NULL, n.notice -> '$.collision_holder'
         FROM sync_files f LEFT JOIN sync_notices n ON n.cause = ?3
         WHERE f.kind = ?1 AND f.id = ?2",
    )?;
    let saved: Option<(Option<String>, bool, bool, Option<String>)> = statement
        .query_row(
            params![
                name(kind),
                file.key.id,
                identity_collision_cause(kind, &file.key.id)
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((Some(version), held, collision, holder)) = saved else {
        return Ok(Download::Needed);
    };
    if version != file.version {
        return Ok(Download::Needed);
    }
    if held && let Some(download) = wait_for_setup_definition(connection, kind, file)? {
        return Ok(download);
    }
    if !collision {
        return Ok(Download::NotNeeded);
    }
    // An old notice with no holder metadata gets one retry to record its holder.
    let Some(holder) = holder else {
        return Ok(Download::Needed);
    };
    match serde_json::from_str::<Option<CollisionHolder>>(&holder) {
        Ok(Some(holder)) if holder.still_blocks(connection)? => Ok(Download::Held),
        // A retry failed validation before it could check the identity.
        Ok(None) => Ok(Download::NotNeeded),
        Ok(Some(_)) | Err(_) => Ok(Download::Needed),
    }
}

/// Detect a conflicting site for this external identity, or return its other
/// holder if it can be treated as the same issue.
fn source_holder(
    connection: &Connection,
    record: &SyncRecord,
    collision: &mut Option<CollisionHolder>,
) -> Result<Option<String>, Error> {
    let (Some(provider), Some(external)) = (
        source_field(record, "source_provider"),
        source_field(record, "source_external_id"),
    ) else {
        return Ok(None);
    };
    let holder: Option<(String, String)> = connection
        .prepare_cached(
            "SELECT ticket_id, url FROM external_identities WHERE provider = ?1 AND external_id = ?2",
        )?
        .query_row(params![provider, external], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((ticket, stored_url)) = holder else {
        return Ok(None);
    };
    if let Some(incoming_url) = source_field(record, "source_url")
        && !crate::source::legacy_issue_origin_matches(provider, &stored_url, incoming_url)
    {
        *collision = Some(CollisionHolder {
            ticket_id: ticket,
            provider: provider.to_owned(),
            external_id: external.to_owned(),
            url: stored_url,
        });
        return Err(Error::SyncFileIdentityCollision);
    }
    Ok((ticket != record.id).then_some(ticket))
}

/// Take the source fields off a ticket and make it a Duplicate of `canonical`,
/// the ticket that keeps the source. A ticket that already is a Duplicate
/// stays the duplicate it was.
fn duplicate_without_source(record: &mut SyncRecord, canonical: &str) {
    let fields = &mut record.fields;
    fields.retain(|name, _| !name.starts_with("source_"));
    let duplicate = SyncValue::Text("Duplicate".into());
    if fields.get("status") == Some(&duplicate) {
        return;
    }
    let project_status = fields.remove(PROJECT_STATUS);
    if let Some(status) = fields.insert("status".into(), duplicate) {
        fields.insert("duplicate_restore".into(), status);
    }
    match project_status {
        Some(id) => fields.insert(DUPLICATE_RESTORE_PROJECT_STATUS.into(), id),
        None => fields.remove(DUPLICATE_RESTORE_PROJECT_STATUS),
    };
    fields.insert("duplicate_of".into(), SyncValue::Text(canonical.into()));
}

/// The two relationships sync removes to break a loop, as the ticket file
/// fields that carry the removals to every desktop.
const REMOVED: [(&str, &str); 2] = [
    ("blocked_by_removed", "dependency"),
    ("parent_removed", "parent"),
];

/// The removals this desktop has recorded for a ticket, as the items of its
/// file's `blocked_by_removed` and `parent_removed` fields: the other ticket's
/// GUID, followed by the time the dependency was made when it has one.
pub(crate) fn removed_by_sync(
    connection: &Connection,
    ticket: &str,
) -> Result<[(&'static str, BTreeSet<String>); 2], Error> {
    let mut found = REMOVED.map(|(field, _)| (field, BTreeSet::new()));
    let mut statement = connection
        .prepare_cached("SELECT cause FROM sync_notices WHERE cause >= ?1 AND cause < ?2")?;
    for ((_, items), (_, cause)) in found.iter_mut().zip(REMOVED) {
        let prefix = format!("{cause}:{ticket}:");
        let upper = format!("{cause}:{ticket};");
        let causes =
            statement.query_map(params![&prefix, &upper], |row| row.get::<_, String>(0))?;
        for cause in causes {
            // `<other GUID>` or `<other GUID>:<time>`; a GUID holds no colon.
            let cause = cause?;
            let rest = cause.strip_prefix(&prefix).unwrap_or_default();
            let (other, time) = rest.split_once(':').unwrap_or((rest, ""));
            items.insert(format!("{other} {time}").trim_end().to_owned());
        }
    }
    Ok(found)
}

/// Record that sync removed a relationship of `ticket` to break a loop: one
/// notice and one history entry on each of the two tickets, once per desktop
/// however often and from wherever the removal is learned. `false` when one of
/// the tickets is not in this Workspace yet.
fn note_removed(
    connection: &Connection,
    field: &str,
    ticket: &str,
    item: &str,
    read: bool,
) -> Result<bool, Error> {
    let (other_id, time) = item.split_once(' ').unwrap_or((item, ""));
    let named = |id: &str| -> Result<Option<(String, String)>, Error> {
        Ok(connection
            .query_row(
                "SELECT reference, title FROM tickets WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    };
    let (Some((reference, title)), Some((other, _))) = (named(ticket)?, named(other_id)?) else {
        return Ok(false);
    };
    let dependency = field == "blocked_by_removed";
    let (cause, kind, relations, notice) = if dependency {
        (
            format!("dependency:{ticket}:{other_id}:{time}"),
            "sync_dependency_removed",
            ["blocked_by", "blocks"],
            SyncNoticeKind::DependencyRemoved {
                ticket_id: ticket.to_owned(),
                reference: reference.clone(),
                title,
                relation: "blocked_by".into(),
                other: other.clone(),
            },
        )
    } else {
        (
            // `time` is the number of a removal after the first of this link.
            format!("parent:{ticket}:{other_id}:{time}")
                .trim_end_matches(':')
                .to_owned(),
            "sync_parent_removed",
            ["parent", "child"],
            SyncNoticeKind::ParentRemoved {
                ticket_id: ticket.to_owned(),
                reference: reference.clone(),
                title,
                other: other.clone(),
            },
        )
    };
    if notify_once(connection, &cause, &notice, read)? {
        for (ticket, other, relation) in [
            (ticket, &other, relations[0]),
            (other_id, &reference, relations[1]),
        ] {
            connection.execute(
                "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value) VALUES (?1, ?2, ?3, ?4)",
                params![ticket, kind, other, relation],
            )?;
        }
    }
    Ok(true)
}

/// Record the removals a ticket's file carries. `false` while one of them
/// names a ticket that has not arrived.
fn note_removals(connection: &Connection, record: &SyncRecord, read: bool) -> Result<bool, Error> {
    let mut all = true;
    for (field, _) in REMOVED {
        if let Some(SyncValue::Set(items)) = record.fields.get(field) {
            for item in items {
                all &= note_removed(connection, field, &record.id, item, read)?;
            }
        }
    }
    Ok(all)
}

/// The fields a refresh from the tracker writes. They describe one refresh and
/// go together; who holds authority over the ticket is a decision made on a
/// desktop and is merged like any other field.
const REFRESHED: [&str; 7] = [
    "source_state_category",
    "source_state_name",
    "source_partition",
    "source_updated_at",
    "source_locator",
    "source_display",
    "source_url",
];
const SOURCE_LINK: [&str; 3] = ["source_external_id", "source_origin", "source_linked_at"];

fn observation_field(name: &str, updating_github_identity: bool) -> bool {
    REFRESHED.contains(&name) || (updating_github_identity && SOURCE_LINK.contains(&name))
}

fn refresh_fields(
    record: &SyncRecord,
    updating_github_identity: bool,
) -> BTreeMap<String, SyncValue> {
    record
        .fields
        .iter()
        .filter(|(name, _)| observation_field(name, updating_github_identity))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn later_refresh(
    ours: BTreeMap<String, SyncValue>,
    theirs: BTreeMap<String, SyncValue>,
) -> BTreeMap<String, SyncValue> {
    let time = |group: &BTreeMap<String, SyncValue>| match group.get("source_updated_at") {
        Some(SyncValue::Text(time)) => chrono::DateTime::parse_from_rfc3339(time).ok(),
        _ => None,
    };
    // Equal times fall back to the values, so both devices pick the same side.
    if (time(&theirs), &theirs) > (time(&ours), &ours) {
        theirs
    } else {
        ours
    }
}

fn source_identity(record: &SyncRecord) -> Option<(&SyncValue, &SyncValue)> {
    Some((
        record.fields.get("source_provider")?,
        record.fields.get("source_external_id")?,
    ))
}

fn github_issue_id(record: &SyncRecord) -> Option<&str> {
    match source_identity(record) {
        Some((SyncValue::Text(provider), SyncValue::Text(id))) if provider == "github" => Some(id),
        _ => None,
    }
}

fn github_issue_number(record: &SyncRecord) -> Option<&str> {
    let id = github_issue_id(record)?;
    let number = id
        .strip_prefix('@')
        .and_then(|scoped| scoped.rsplit_once(':'))
        .map_or(id, |(_, number)| number);
    number.parse::<u64>().ok().map(|_| number)
}

/// A bare ID alone cannot authorize a hand-edited change of site.
fn legacy_github_site_matches(local: &SyncRecord, remote: &SyncRecord, number: &str) -> bool {
    fn url(record: &SyncRecord) -> &str {
        match record.fields.get("source_url") {
            Some(SyncValue::Text(url)) => url,
            _ => "",
        }
    }
    github_issue_number(local) != Some(number)
        || github_issue_id(local) == github_issue_id(remote)
        || crate::source::legacy_issue_origin_matches("github", url(local), url(remote))
}

/// A legacy review can be settled as a group only when its remote values are
/// all present in the last-synced observation of the same issue. An upload may
/// already have moved that base past the values still waiting for review.
pub(crate) fn migrate_source_state_conflicts(connection: &Connection) -> Result<(), Error> {
    const OBSERVATION: &str =
        "kind = 'ticket' AND field IN ('source_state', 'source_closure_reason',
        'source_state_category', 'source_state_name', 'source_updated_at',
        'source_locator', 'source_display', 'source_url')";
    let affected: Vec<String> = connection
        .prepare(&format!(
            "SELECT DISTINCT id FROM sync_conflicts WHERE {OBSERVATION}"
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for id in affected {
        let kind = SyncKind::Ticket;
        let local = crate::sync_files::read_ticket_before_source_presentation(connection, &id)?;
        translate_legacy_state_conflicts(connection, &id, local.as_ref())?;
        let Some(mut local) = local else {
            continue;
        };
        let Some(remote) = stored(connection, kind, &id)?.base else {
            continue;
        };
        if source_identity(&local).is_none() || source_identity(&local) != source_identity(&remote)
        {
            continue;
        }
        match source_holder(connection, &remote, &mut None) {
            Ok(_) => {}
            Err(Error::SyncFileIdentityCollision) => continue,
            Err(error) => return Err(error),
        }
        let mut statement = connection.prepare(&format!(
            "SELECT field, remote FROM sync_conflicts WHERE {OBSERVATION} AND id = ?1"
        ))?;
        let reviews = statement
            .query_map([&id], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut matches_remote = true;
        for (field, value) in reviews {
            matches_remote &= conflict_value(connection, &remote, &field)?.as_deref()
                == from_json(value)?.as_ref();
        }
        if !matches_remote {
            continue;
        }

        let ours = refresh_fields(&local, false);
        let theirs = refresh_fields(&remote, false);
        let later = later_refresh(ours.clone(), theirs.clone());
        if later != ours {
            local
                .fields
                .retain(|name, _| !REFRESHED.contains(&name.as_str()));
            local.fields.extend(later);
            write_source(connection, &local)?;
        } else if later != theirs {
            mark_dirty(connection, RecordKind::Ticket, &id)?;
        }
        connection.execute(
            &format!("DELETE FROM sync_conflicts WHERE {OBSERVATION} AND id = ?1"),
            [&id],
        )?;
    }
    Ok(())
}

fn translate_legacy_state_conflicts(
    connection: &Connection,
    id: &str,
    local: Option<&SyncRecord>,
) -> Result<(), Error> {
    const OLD_FIELDS: &str =
        "kind = 'ticket' AND id = ?1 AND field IN ('source_state', 'source_closure_reason')";
    struct Values {
        base: Option<SyncValue>,
        remote: Option<SyncValue>,
    }
    fn text(value: Option<&SyncValue>) -> Option<&str> {
        match value {
            Some(SyncValue::Text(text)) => Some(text),
            _ => None,
        }
    }
    let read = |field: &str| -> Result<Option<Values>, Error> {
        connection.query_row(
            "SELECT base, remote FROM sync_conflicts WHERE kind = 'ticket' AND id = ?1 AND field = ?2",
            params![id, field],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?.map(|(base, remote)| {
            Ok(Values { base: from_json(base)?, remote: from_json(remote)? })
        }).transpose()
    };
    let state = read("source_state")?;
    let reason = read("source_closure_reason")?;
    if state.is_none() && reason.is_none() {
        return Ok(());
    }
    let provider =
        text(local.and_then(|record| record.fields.get("source_provider"))).unwrap_or_default();
    let convert = |value: fn(&Values) -> Option<&SyncValue>| {
        // If the old review only contained the reason, each side describes a
        // closure. A missing reason by itself supplies no terminal category.
        let state = state
            .as_ref()
            .map_or(Some("closed"), |states| text(value(states)));
        let reason = reason.as_ref().and_then(|reasons| text(value(reasons)));
        state.map(|state| crate::source::legacy_state(provider, state, reason))
    };
    let base = convert(|values| values.base.as_ref());
    let remote = convert(|values| values.remote.as_ref());
    let category = |state: Option<&crate::source::ExternalState>| {
        state.map(|state| SyncValue::Text(state.category.as_str().to_owned()))
    };
    let label = |state: Option<crate::source::ExternalState>| {
        state.and_then(|state| state.name).map(SyncValue::Text)
    };
    for (field, base, remote) in [
        (
            "source_state_category",
            category(base.as_ref()),
            category(remote.as_ref()),
        ),
        ("source_state_name", label(base), label(remote)),
    ] {
        if field == "source_state_name" && base == remote {
            continue;
        }
        connection.execute(
            &format!("INSERT INTO sync_conflicts (kind, id, field, base, remote, remote_device, detected_at, read, remote_changed_at)
                SELECT kind, id, ?2, ?3, ?4, remote_device, detected_at, MIN(read) OVER (), remote_changed_at
                FROM sync_conflicts WHERE {OLD_FIELDS} ORDER BY detected_at DESC, field LIMIT 1"),
            params![id, field, base.as_ref().map(json).transpose()?, remote.as_ref().map(json).transpose()?],
        )?;
    }
    connection.execute(
        &format!("DELETE FROM sync_conflicts WHERE {OLD_FIELDS}"),
        [id],
    )?;
    Ok(())
}

/// When both sides refreshed, the later `source_updated_at` wins for the
/// refreshed fields as a whole. For a previously linked GitHub issue, host
/// verification and repository transfers can update the ID as part of that
/// observation. Authority still merges independently.
fn settle_source(
    base: Option<&SyncRecord>,
    local: &SyncRecord,
    remote: &SyncRecord,
    merged: &mut Merged,
) {
    let (our_identity, their_identity) = (source_identity(local), source_identity(remote));
    let updating_github_identity = our_identity != their_identity
        && github_issue_id(local).is_some()
        && github_issue_id(remote).is_some()
        && base.is_some_and(|base| {
            github_issue_id(base).is_some()
                && ["source_origin", "source_linked_at"].iter().all(|field| {
                    let before = base.fields.get(*field);
                    local.fields.get(*field) == before && remote.fields.get(*field) == before
                })
        });
    if our_identity != their_identity && !updating_github_identity {
        let previous = base.and_then(source_identity);
        let keep = if our_identity == previous {
            remote
        } else if their_identity == previous {
            local
        } else {
            // Concurrent publications of the same ticket can create two
            // different issues. The lower identity wins on every device.
            match (our_identity, their_identity) {
                (Some(ours), Some(theirs)) if ours <= theirs => local,
                (_, Some(_)) => remote,
                _ => local,
            }
        };
        // Status and its duplicate link describe the chosen issue when two
        // different external identities competed for the same ticket.
        let keep_status = our_identity.is_some()
            && their_identity.is_some()
            && matches!(
                keep.fields.get("source_authority"),
                Some(SyncValue::Text(authority)) if authority == "external"
            );
        let source_field = |name: &str| {
            name.starts_with("source_")
                || (keep_status
                    && (name == "duplicate_of"
                        || STATUS_PAIR.contains(&name)
                        || RESTORE_PAIR.contains(&name)))
        };
        merged.fields.retain(|name, _| !source_field(name));
        merged.fields.extend(
            keep.fields
                .iter()
                .filter(|(name, _)| source_field(name))
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        merged
            .conflicts
            .retain(|conflict| !source_field(&conflict.field));
        return;
    }

    let group = |record: &SyncRecord| refresh_fields(record, updating_github_identity);
    let (ours, theirs) = (group(local), group(remote));
    let before = base.map(group).unwrap_or_default();
    if ours == theirs || ours == before || theirs == before {
        return;
    }
    let later = later_refresh(ours, theirs);
    let refreshed = |name: &str| observation_field(name, updating_github_identity);
    merged.fields.retain(|name, _| !refreshed(name));
    merged.fields.extend(later);
    merged
        .conflicts
        .retain(|conflict| !refreshed(&conflict.field));
}

/// A command grant depends on the harness and both switches. Keep the local
/// policy for review when both devices made different changes to it, while
/// continuing to merge allowlists edited under the same harness and switches.
fn merge_agent_command_policy(base: &Fields, local: &Fields, remote: &Fields, merged: &mut Merged) {
    let same_mode = |left: &Fields, right: &Fields| {
        COMMAND_MODE
            .iter()
            .all(|field| left.get(*field) == right.get(*field))
    };
    let same_policy = |left: &Fields, right: &Fields| {
        same_mode(left, right) && left.get(COMMAND_LIST) == right.get(COMMAND_LIST)
    };
    if same_mode(local, remote) || same_policy(local, base) || same_policy(remote, base) {
        return;
    }
    merged
        .conflicts
        .retain(|conflict| !command_policy_field(&conflict.field));
    for field in COMMAND_MODE.into_iter().chain([COMMAND_LIST]) {
        if let Some(ours) = local.get(field) {
            merged.fields.insert(field.to_owned(), ours.clone());
        } else {
            merged.fields.remove(field);
        }
    }
    merged.conflicts.push(Conflict {
        field: COMMAND_POLICY.to_owned(),
        base: command_policy_value(base),
        local: command_policy_value(local),
        remote: command_policy_value(remote),
    });
    merged.conflicts.sort_by(|a, b| a.field.cmp(&b.field));
}

fn command_policy_field(field: &str) -> bool {
    COMMAND_MODE.contains(&field) || field == COMMAND_LIST
}

/// A status as one value to review: the kind alone, as before Projects had
/// statuses of their own, or the kind with the Project's status.
fn status_value(fields: &Fields) -> Option<SyncValue> {
    let Some(SyncValue::Text(project_status)) = fields.get(PROJECT_STATUS) else {
        return fields.get("status").cloned();
    };
    let Some(SyncValue::Text(status)) = fields.get("status") else {
        return None;
    };
    Some(SyncValue::Set(BTreeSet::from([
        format!("{STATUS_CHOICE}{status}"),
        format!("{PROJECT_STATUS_CHOICE}{project_status}"),
    ])))
}

/// Put a reviewed status on the record, as the kind alone or with its Project's status.
fn apply_status(fields: &mut Fields, value: Option<&SyncValue>) -> Result<(), Error> {
    let (status, project_status) = match value {
        Some(SyncValue::Text(status)) => (status.as_str(), None),
        Some(SyncValue::Set(values)) => (
            values
                .iter()
                .find_map(|value| value.strip_prefix(STATUS_CHOICE))
                .ok_or(Error::SyncReviewChanged)?,
            values
                .iter()
                .find_map(|value| value.strip_prefix(PROJECT_STATUS_CHOICE)),
        ),
        _ => return Err(Error::SyncReviewChanged),
    };
    fields.insert("status".into(), SyncValue::Text(status.into()));
    match project_status {
        Some(id) => fields.insert(PROJECT_STATUS.into(), SyncValue::Text(id.into())),
        None => fields.remove(PROJECT_STATUS),
    };
    Ok(())
}

/// Two fields that are one value: both come from the same side. `None` when each
/// side gave them a different value, or when neither has the second field and the
/// plain merge of the first is already right.
fn pair_side<'a>(
    base: Option<&'a Fields>,
    local: &'a Fields,
    remote: &'a Fields,
    names: [&str; 2],
) -> Option<Option<&'a Fields>> {
    let sides = [base, Some(local), Some(remote)];
    if sides
        .into_iter()
        .flatten()
        .all(|fields| !fields.contains_key(names[1]))
    {
        return None;
    }
    let pair = |fields: &'a Fields| names.map(|name| fields.get(name));
    let (ours, theirs, before) = (pair(local), pair(remote), base.map(pair));
    // Without a last-synced copy, the side that names more of the same kind has it.
    let unsynced = base.is_none() && ours[0] == theirs[0];
    Some(
        if ours == theirs || before == Some(theirs) || (unsynced && theirs[1].is_none()) {
            Some(local)
        } else if before == Some(ours) || (unsynced && ours[1].is_none()) {
            Some(remote)
        } else {
            None
        },
    )
}

fn take_pair(merged: &mut Merged, side: &Fields, names: [&str; 2]) {
    for name in names {
        match side.get(name) {
            Some(value) => merged.fields.insert(name.to_owned(), value.clone()),
            None => merged.fields.remove(name),
        };
    }
    merged
        .conflicts
        .retain(|conflict| !names.contains(&conflict.field.as_str()));
}

fn merge_status_pairs(base: Option<&Fields>, local: &Fields, remote: &Fields, merged: &mut Merged) {
    if let Some(side) = pair_side(base, local, remote, STATUS_PAIR) {
        take_pair(merged, side.unwrap_or(local), STATUS_PAIR);
        if side.is_none() {
            merged.conflicts.push(Conflict {
                field: "status".into(),
                base: base.and_then(status_value),
                local: status_value(local),
                remote: status_value(remote),
            });
            merged.conflicts.sort_by(|a, b| a.field.cmp(&b.field));
        }
    }
    if let Some(side) = pair_side(base, local, remote, RESTORE_PAIR) {
        let restores = |fields: &Fields| fields.contains_key(RESTORE_PAIR[0]);
        match side {
            Some(side) => take_pair(merged, side, RESTORE_PAIR),
            // As for the kind alone: bookkeeping, so every desktop keeps the same one.
            None if restores(local) && restores(remote) => {
                let pair = |fields: &Fields| RESTORE_PAIR.map(|name| fields.get(name).cloned());
                let side = if pair(remote) > pair(local) {
                    remote
                } else {
                    local
                };
                take_pair(merged, side, RESTORE_PAIR);
            }
            // Removed on one side and changed on the other: the value is in review.
            None => match local.get(RESTORE_PAIR[1]) {
                Some(value) => {
                    merged.fields.insert(RESTORE_PAIR[1].into(), value.clone());
                }
                None => {
                    merged.fields.remove(RESTORE_PAIR[1]);
                }
            },
        }
        merged
            .conflicts
            .retain(|conflict| conflict.field != RESTORE_PAIR[1]);
    }
}

/// Compare status spellings in the workflow where the resulting classification lives.
fn normalize_classification_status_review(
    connection: &Connection,
    base: &Fields,
    local: &Fields,
    remote: &Fields,
    merged: &mut Merged,
) -> Result<(), Error> {
    if !merged
        .conflicts
        .iter()
        .any(|conflict| conflict.field == "status")
    {
        return Ok(());
    }
    use crate::sync_files::text;
    let kind = |fields: &Fields| {
        text(fields, "status").and_then(|kind| kind.parse::<crate::Status>().ok())
    };
    let (before, local_kind, remote_kind) = (kind(base), kind(local), kind(remote));
    match (local_kind, remote_kind) {
        (Some(ours), Some(theirs)) if ours == theirs => {
            let project = text(&merged.fields, "project");
            let type_id = crate::sync_files::effective_file_type(connection, &merged.fields)?;
            let carried = |fields: &Fields| {
                let step = text(fields, PROJECT_STATUS);
                crate::statuses::carried_for_type(
                    connection,
                    step,
                    project,
                    type_id.as_deref(),
                    ours,
                )
            };
            if carried(local)? == carried(remote)? {
                take_pair(merged, remote, STATUS_PAIR);
            }
        }
        (Some(ours), Some(theirs)) if Some(ours) == before && Some(theirs) != before => {
            take_pair(merged, remote, STATUS_PAIR);
        }
        (Some(ours), Some(theirs)) if Some(theirs) == before && Some(ours) != before => {
            take_pair(merged, local, STATUS_PAIR);
        }
        _ => {}
    }
    Ok(())
}

fn topic_role(fields: &Fields) -> bool {
    matches!(
        fields.get("role"),
        Some(SyncValue::Text(role))
            if matches!(DocumentRole::from_key(role), Some(DocumentRole::Instructions(_)))
    )
}

/// A mode belongs to a Project topic slot. For example, a demotion for a
/// duplicate slot can arrive while another device is changing its mode.
fn reconcile_document_scope(fields: &mut Fields) {
    if !topic_role(fields) {
        fields.remove("project");
    }
    if fields.contains_key("project") {
        fields
            .entry("instruction_mode".into())
            .or_insert_with(|| SyncValue::Text(InstructionMode::default().as_str().to_owned()));
    } else {
        fields.remove("instruction_mode");
    }
}

/// Where a note lies and how it looks are never worth a review. When both sides
/// changed them, the greater value wins, so both desktops pick the same one. A
/// place is one value: its board and position move together.
fn settle_note_layout(base: &Fields, local: &Fields, remote: &Fields, merged: &mut Merged) {
    let groups: [&[&str]; 4] = [&["board", "y", "x"], &["width"], &["color"], &["group"]];
    for group in groups {
        let value = |fields: &Fields| {
            group
                .iter()
                .map(|field| fields.get(*field).cloned())
                .collect::<Vec<_>>()
        };
        // Both moved it, even if in different parts of the place.
        let (before, ours, theirs) = (value(base), value(local), value(remote));
        if ours == before || theirs == before || ours == theirs {
            continue;
        }
        let winner = if value(remote) > value(local) {
            remote
        } else {
            local
        };
        for field in group {
            match winner.get(*field) {
                Some(value) => merged.fields.insert((*field).to_owned(), value.clone()),
                None => merged.fields.remove(*field),
            };
        }
        merged
            .conflicts
            .retain(|conflict| !group.contains(&conflict.field.as_str()));
    }
}

/// Who wrote a note's text goes wherever the text goes, and is never a decision
/// of its own. A text in review keeps both names, for the choice to take along.
/// New text also outlasts an Undo that took the note back on another desktop.
fn settle_note_text(base: &Fields, local: &Fields, remote: &Fields, merged: &mut Merged) {
    const AUTHOR: &str = "author";
    merged.conflicts.retain(|conflict| conflict.field != AUTHOR);
    let rewritten = |fields: &Fields| fields.get("body") != base.get("body");
    let clashed = merged.conflicts.iter().any(|c| c.field == "body");
    let author = if clashed {
        merged.conflicts.push(Conflict {
            field: AUTHOR.into(),
            base: base.get(AUTHOR).cloned(),
            local: local.get(AUTHOR).cloned(),
            remote: remote.get(AUTHOR).cloned(),
        });
        local.get(AUTHOR)
    } else if local.get("body") == remote.get("body") {
        // The same words under two names: the person's, or else the same one
        // of the two on every desktop.
        match (local.get(AUTHOR), remote.get(AUTHOR)) {
            (ours, theirs) if ours == base.get(AUTHOR) => theirs,
            (ours, theirs) if theirs == base.get(AUTHOR) => ours,
            (ours, theirs) => ours.min(theirs),
        }
    } else if rewritten(local) {
        local.get(AUTHOR)
    } else {
        remote.get(AUTHOR)
    };
    match author {
        Some(author) => merged.fields.insert(AUTHOR.into(), author.clone()),
        None => merged.fields.remove(AUTHOR),
    };
    let taken_back = |fields: &Fields| fields.get("withdrawn") == Some(&SyncValue::Flag(true));
    if !taken_back(base)
        && local.get("body") != remote.get("body")
        && ((taken_back(local) && rewritten(remote)) || (taken_back(remote) && rewritten(local)))
    {
        merged.fields.remove("withdrawn");
    }
}

/// Two desktops that trashed the same note or board keep the later time: when it
/// happened is not a decision.
fn settle_trash_time(local: &Fields, remote: &Fields, merged: &mut Merged) {
    merged.conflicts.retain(|conflict| {
        if conflict.field != "trashed_at" {
            return true;
        }
        let (ours, theirs) = (local.get("trashed_at"), remote.get("trashed_at"));
        if let Some(later) = ours.max(theirs) {
            merged.fields.insert("trashed_at".into(), later.clone());
        }
        false
    });
}

/// Merge two versions of a record against their last-synced copy. Sections are
/// matched by GUID; one removed on a side that the other side changed is kept.
/// Conflicts keep the local value and name sections as `<GUID>:<field>`.
/// Times that follow from what each desktop did are not decisions: the later change
/// time stands, and a discussion both desktops resolved was resolved the first time.
fn settle_discussion(top: &mut Merged) {
    let fields = &mut top.fields;
    top.conflicts.retain(|conflict| {
        let (Some(local), Some(remote)) = (&conflict.local, &conflict.remote) else {
            return true;
        };
        let kept = match conflict.field.as_str() {
            "updated_at" => local.max(remote),
            "resolved_at" if conflict.base.is_none() => local.min(remote),
            _ => return true,
        };
        fields.insert(conflict.field.clone(), kept.clone());
        false
    });
}

fn hold_legacy_changes_to_a_promoted_field(
    base: &Fields,
    local: &SyncRecord,
    remote: &SyncRecord,
    top: &mut Merged,
) {
    let protected = Some(&SyncValue::Flag(true));
    if !matches!(
        local.kind,
        SyncKind::TicketField | SyncKind::TicketFieldOption
    ) || local.fields.get(FIELD_PROMOTION_FENCE) != protected
        || remote.fields.get(FIELD_PROMOTION_FENCE) == protected
    {
        return;
    }
    // A legacy write may land before the protected copy is published. Its absence
    // of the marker cannot remove it or make a definition edit safe to merge.
    top.fields
        .insert(FIELD_PROMOTION_FENCE.into(), SyncValue::Flag(true));
    top.conflicts
        .retain(|conflict| conflict.field != FIELD_PROMOTION_FENCE);
    for key in ["name", "type", "field", "color", "position", "trashed"] {
        let (previous, ours, theirs) =
            (base.get(key), local.fields.get(key), remote.fields.get(key));
        if theirs == previous
            || theirs == ours
            || top.conflicts.iter().any(|conflict| conflict.field == key)
        {
            continue;
        }
        top.conflicts.push(Conflict {
            field: key.to_owned(),
            base: previous.cloned(),
            local: ours.cloned(),
            remote: theirs.cloned(),
        });
        if let Some(value) = ours {
            top.fields.insert(key.to_owned(), value.clone());
        } else {
            top.fields.remove(key);
        }
    }
    top.conflicts
        .sort_by(|left, right| left.field.cmp(&right.field));
}

fn merge_records(
    connection: Option<&Connection>,
    base: Option<&SyncRecord>,
    local: &SyncRecord,
    remote: &SyncRecord,
    assume_neutral: bool,
) -> Result<(SyncRecord, Vec<Conflict>), Error> {
    if crate::today::sync::owns(local.kind) {
        return Ok((
            crate::today::sync::merge(base, local, remote)?.clone(),
            Vec::new(),
        ));
    }
    let defaults =
        if local.kind == SyncKind::TicketTagAppearance && base.is_none() && assume_neutral {
            // Before the first appearance file, the tag's color is already Neutral.
            BTreeMap::from([(
                "color".into(),
                SyncValue::Text(TicketTagColor::Neutral.as_str().into()),
            )])
        } else {
            BTreeMap::new()
        };
    if local.kind == SyncKind::AgentMemory {
        // Held for review inside the record, so that every desktop withholds it.
        return Ok((crate::agent_memory::merge(base, local, remote), Vec::new()));
    }
    let base_fields = base.map_or(&defaults, |base| &base.fields);
    let mut top = merge(base_fields, &local.fields, &remote.fields);
    if local.kind == SyncKind::TicketType && base.is_none() {
        let name = |record: &SyncRecord| match record.fields.get("name") {
            Some(SyncValue::Text(name)) => crate::workflows::name_key(name),
            _ => String::new(),
        };
        // Concurrent creation under the same key can differ only in capitalization.
        if name(local) == name(remote)
            && let Some(name) = remote.fields.get("name")
        {
            top.fields.insert("name".into(), name.clone());
            top.conflicts.retain(|conflict| conflict.field != "name");
        }
    }
    // Where a status, an option or a field stands: nobody can answer a question about a
    // number, so the file's is taken and every desktop ends with it.
    top.conflicts.retain(|conflict| {
        if (conflict.field != "position" || local.kind == SyncKind::Workflow)
            && !(local.kind == SyncKind::ProjectField && conflict.field == "position_override")
        {
            return true;
        }
        if let Some(theirs) = &conflict.remote {
            top.fields.insert(conflict.field.clone(), theirs.clone());
        }
        false
    });
    hold_legacy_changes_to_a_promoted_field(base_fields, local, remote, &mut top);
    if ticket_tags::collection(local.kind).is_some() {
        for marker in [ticket_tags::GROUP_VALUES, ticket_tags::SCOPED_TICKET] {
            if [base_fields, &local.fields, &remote.fields]
                .into_iter()
                .any(|fields| fields.contains_key(marker))
            {
                top.fields.insert(marker.into(), SyncValue::Flag(true));
                top.conflicts.retain(|conflict| conflict.field != marker);
            }
        }
    }
    if local.kind == SyncKind::AutomationAgent {
        merge_agent_command_policy(base_fields, &local.fields, &remote.fields, &mut top);
        use crate::connector_calls::automation::{REQUESTS_FIELD, drop_tools_without_connector};
        if let Some(SyncValue::Set(requests)) = top.fields.get_mut(REQUESTS_FIELD) {
            drop_tools_without_connector(requests);
            if requests.is_empty() {
                top.fields.remove(REQUESTS_FIELD);
            }
        }
    }
    if local.kind == SyncKind::Document {
        reconcile_document_scope(&mut top.fields);
        top.conflicts
            .retain(|conflict| match conflict.field.as_str() {
                "instruction_mode" => top.fields.contains_key("project"),
                "project" => topic_role(&top.fields),
                _ => true,
            });
    }
    if local.kind == SyncKind::Note {
        settle_note_layout(base_fields, &local.fields, &remote.fields, &mut top);
        settle_note_text(base_fields, &local.fields, &remote.fields, &mut top);
    }
    if matches!(local.kind, SyncKind::Board | SyncKind::Note) {
        settle_trash_time(&local.fields, &remote.fields, &mut top);
    }
    if local.kind == SyncKind::Discussion {
        settle_discussion(&mut top);
    }
    if local.kind == SyncKind::Ticket {
        let vocabulary = connection
            .map(classification::Vocabulary::load)
            .transpose()?;
        if let Some(vocabulary) = &vocabulary {
            vocabulary.reconcile(base_fields, &local.fields, &remote.fields, &mut top)?;
        }
        merge_status_pairs(
            base.map(|base| &base.fields),
            &local.fields,
            &remote.fields,
            &mut top,
        );
        if let (Some(connection), Some(vocabulary)) = (connection, vocabulary)
            && [base_fields, &local.fields, &remote.fields]
                .into_iter()
                .any(|fields| vocabulary.has_alias(fields))
        {
            normalize_classification_status_review(
                connection,
                base_fields,
                &local.fields,
                &remote.fields,
                &mut top,
            )?;
        }
    }
    settle_source(base, local, remote, &mut top);
    // The status a Duplicate returns to is bookkeeping, not a decision. Two
    // desktops that made the ticket a Duplicate from different statuses keep
    // the same one of the two.
    top.conflicts.retain(|conflict| {
        let (Some(ours), Some(theirs)) = (&conflict.local, &conflict.remote) else {
            return true;
        };
        if conflict.field != "duplicate_restore" {
            return true;
        }
        if theirs > ours {
            top.fields.insert(conflict.field.clone(), theirs.clone());
        }
        false
    });
    let mut conflicts = top.conflicts;
    fn index_parts(record: &SyncRecord) -> std::collections::HashMap<&str, &crate::SyncPart> {
        let mut indexed = std::collections::HashMap::with_capacity(record.parts.len());
        for part in &record.parts {
            indexed.entry(part.id.as_str()).or_insert(part);
        }
        indexed
    }
    let base_parts = base.map(index_parts);
    let local_parts = index_parts(local);
    let remote_parts = index_parts(remote);
    let ids: BTreeSet<&str> = local
        .parts
        .iter()
        .chain(&remote.parts)
        .map(|part| part.id.as_str())
        .collect();
    let mut parts = Vec::with_capacity(ids.len());
    for id in ids {
        let (b, l, r) = (
            base_parts.as_ref().and_then(|map| map.get(id).copied()),
            local_parts.get(id).copied(),
            remote_parts.get(id).copied(),
        );
        let kept = match (b, l, r) {
            // Artifact sections are never removed: a side without one has not seen it.
            (_, Some(kept), None) | (_, None, Some(kept))
                if matches!(
                    kept.kind,
                    SyncPartKind::ArtifactVersion
                        | SyncPartKind::ArtifactChoice
                        | SyncPartKind::ArtifactAcceptance
                        | SyncPartKind::ArtifactGrouping
                        | SyncPartKind::ArtifactRelease
                ) =>
            {
                Some(kept.clone())
            }
            (b, Some(l), Some(r)) => {
                let (part, part_conflicts) = if l.kind == SyncPartKind::Evidence {
                    merge_evidence_part(b, l, r)?
                } else {
                    merge_part(b, l, r)
                };
                conflicts.extend(part_conflicts.into_iter().map(|conflict| Conflict {
                    field: format!("{id}:{}", conflict.field),
                    ..conflict
                }));
                Some(part)
            }
            // Nothing deletes a comment or an outcome, so a side without one never
            // removes it.
            (Some(_), Some(kept), None) | (Some(_), None, Some(kept))
                if matches!(kept.kind, SyncPartKind::Comment | SyncPartKind::Outcome) =>
            {
                Some(kept.clone())
            }
            // Removed on one side: gone, unless the other side changed it meanwhile.
            (Some(b), Some(changed), None) | (Some(b), None, Some(changed)) => {
                (changed != b).then(|| changed.clone())
            }
            (None, Some(added), None) | (None, None, Some(added)) => Some(added.clone()),
            (_, None, None) => None,
        };
        parts.extend(kept);
    }
    parts.sort_by(|a, b| a.order().cmp(&b.order()));
    let mut merged = SyncRecord {
        kind: local.kind,
        id: local.id.clone(),
        fields: top.fields,
        parts,
    };
    crate::artifacts::grouping::sync::merge_twins(local, remote, &mut merged, &mut conflicts);
    Ok((merged, conflicts))
}

fn projected_copy(
    connection: &Connection,
    record: &SyncRecord,
    vocab: Option<&ticket_tags::TagVocabulary>,
) -> Result<SyncRecord, Error> {
    let mut projected = record.clone();
    ticket_tags::project_with_vocab(connection, &mut projected, vocab)?;
    Ok(projected)
}

/// A first sighting of a guide in Trash can overtake its old selection. An
/// explicit re-selection of a guide already known to be trashed waits for Undo.
fn clear_stale_guide_choice(
    connection: &Connection,
    record: &mut SyncRecord,
    field: &str,
    first_sighting: impl FnOnce(&str) -> bool,
) -> Result<bool, Error> {
    if let Some(SyncValue::Text(value)) = record.fields.get(field)
        && let Some(GuideSelection::Active(guide)) = GuideSelection::parse(value)
        && first_sighting(guide)
        && workflow_guide_trashed(connection, guide)? == Some(true)
    {
        let trashed = SyncValue::Text(format!("trashed {guide}"));
        record.fields.insert(field.to_owned(), trashed);
        return Ok(true);
    }
    Ok(false)
}

/// A Document can arrive in Trash before the setting that cleared its guide
/// choice. That setting supersedes the Restore marker derived from the Document.
fn align_guide_choice_after_synced_trash(
    connection: &Connection,
    base: Option<&SyncRecord>,
    local: &mut SyncRecord,
    remote: &SyncRecord,
) -> Result<(), Error> {
    fn choice(record: &SyncRecord) -> Option<GuideSelection<'_>> {
        crate::sync_files::text(&record.fields, GUIDE_FIELD).and_then(GuideSelection::parse)
    }
    if !remote.fields.contains_key(GUIDE_FIELD)
        && let Some(GuideSelection::Active(guide)) = base.and_then(choice)
        && let Some(GuideSelection::Trashed(trashed)) = choice(local)
        && guide == trashed
        && crate::versions::latest_document_trash_was_synced(connection, guide)?
    {
        local
            .fields
            .insert(GUIDE_FIELD.to_owned(), SyncValue::Text(guide.to_owned()));
    }
    Ok(())
}

/// Preserve fields the Workspace cannot yet store when the merged record
/// differs from the remote head, including removal of an existing field.
fn pending_record(
    connection: &Connection,
    merged: &SyncRecord,
    published: Option<&SyncRecord>,
    fully_applied: bool,
    vocab: Option<&ticket_tags::TagVocabulary>,
) -> Result<(Option<SyncRecord>, Option<SyncRecord>), Error> {
    let unpublished = published
        .is_some_and(|published| merged.has_different_unstored_workflow_entries(published));
    if fully_applied && !unpublished {
        return Ok((None, None));
    }
    // A missing Attachment identity has no applied state. An existing
    // Attachment with no tags has an empty sidecar instead.
    let mut applied = find_record_with_vocab(connection, merged.kind, &merged.id, vocab)?
        .or_else(|| (merged.kind == SyncKind::TicketTagLayout).then(ticket_tags::empty_layout));
    if let (Some(applied), Some(published)) = (&mut applied, published) {
        applied.retain_workflow_entries(published);
    }
    Ok((Some(merged.clone()), applied))
}

fn settle_stranded_tickets(
    connection: &Connection,
    stranded: impl IntoIterator<Item = String>,
) -> Result<bool, Error> {
    let mut settled = false;
    for id in stranded {
        let kind = SyncKind::Ticket;
        let mut stored = stored(connection, kind, &id)?;
        let Some(intended) = local_view(connection, kind, &id, &stored, None)? else {
            continue;
        };
        crate::statuses::reshow(connection, &id)?;
        (stored.wanted, stored.applied) =
            pending_record(connection, &intended, stored.base.as_ref(), false, None)?;
        // A ticket that never synced is found by its mark, not by its missing state.
        if stored.version.is_none() {
            mark_dirty(connection, RecordKind::Ticket, &id)?;
        }
        store(connection, kind, &id, &stored)?;
        settled = true;
    }
    Ok(settled)
}

/// Changing whether a Type is active can change both type and status in the
/// same SQL write. Remember the synced choices before that derived write.
fn type_status_choices(
    connection: &Connection,
    type_id: &str,
) -> Result<Vec<(String, SyncRecord, Stored)>, Error> {
    let mut choices = Vec::new();
    let mut statement = connection.prepare_cached(
        "SELECT id FROM tickets WHERE chosen_type = ?1 AND project_status_id IS NOT NULL",
    )?;
    for id in statement.query_map([type_id], |row| row.get::<_, String>(0))? {
        let id = id?;
        let saved = stored(connection, SyncKind::Ticket, &id)?;
        if let Some(intended) = local_view(connection, SyncKind::Ticket, &id, &saved, None)? {
            choices.push((id, intended, saved));
        }
    }
    Ok(choices)
}

fn keep_type_status_choices(
    connection: &Connection,
    choices: Vec<(String, SyncRecord, Stored)>,
) -> Result<(), Error> {
    for (id, intended, mut saved) in choices {
        let (waiting, applied) =
            pending_record(connection, &intended, saved.base.as_ref(), false, None)?;
        if applied
            .as_ref()
            .and_then(|record| record.fields.get(PROJECT_STATUS))
            != intended.fields.get(PROJECT_STATUS)
        {
            (saved.wanted, saved.applied) = (waiting, applied);
            store(connection, SyncKind::Ticket, &id, &saved)?;
        }
    }
    Ok(())
}

/// Keep the file's status while a tag's meaning changes the step shown here.
pub(crate) fn preserve_status_during_type_projection(
    connection: &Connection,
    id: &str,
    project: impl FnOnce(Option<&str>) -> Result<(), Error>,
) -> Result<(), Error> {
    let saved = stored(connection, SyncKind::Ticket, id)?;
    if let Some(intended) = local_view(connection, SyncKind::Ticket, id, &saved, None)? {
        project(crate::sync_files::text(&intended.fields, PROJECT_STATUS))?;
        keep_type_status_choices(connection, vec![(id.to_owned(), intended, saved)])
    } else {
        project(None)
    }
}

/// A status that arrived can leave a ticket here naming one it can no longer show. The
/// ticket takes the one it would take on a move, and the status it named waits, as one
/// that has not arrived does. Nothing is uploaded: every desktop does the same.
fn settle_statuses(
    connection: &Connection,
    kind: SyncKind,
    record_id: &str,
) -> Result<bool, Error> {
    let mut pending = PendingStatusSettle::default();
    pending.add(kind, record_id);
    pending.flush(connection)
}

/// Keep the received status in sync state when its current owner cannot display it.
/// The stored ticket still carries the same kind and capture is suspended.
fn settle_statuses_many(
    connection: &Connection,
    pending: &PendingStatusSettle,
) -> Result<bool, Error> {
    static STRANDED_SQL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let owner = crate::statuses::owner_sql_for_type("t.project_id", "t.type_id");
        format!(
            "WITH
                changed_projects(id) AS (SELECT value FROM json_each(?1)),
                changed_statuses(id) AS (SELECT value FROM json_each(?2)),
                changed_types(id) AS (SELECT value FROM json_each(?3)),
                changed_workflows(id) AS (SELECT value FROM json_each(?4)),
                candidates(id) AS (
                    SELECT t.id FROM tickets t JOIN changed_projects p ON t.project_id = p.id
                    UNION
                    SELECT t.id FROM tickets t JOIN changed_types k ON t.type_id = k.id
                    UNION
                    SELECT t.id FROM tickets t
                      JOIN ticket_types k ON k.id = t.type_id
                      JOIN changed_workflows w ON k.workflow_id = w.id
                    UNION
                    SELECT t.id FROM tickets t
                      JOIN ticket_types k ON k.id = t.type_id
                      JOIN json_each(k.projects) rule ON rule.key = t.project_id
                      JOIN changed_workflows w ON w.id = rule.value
                    UNION
                    SELECT t.id FROM tickets t
                      JOIN ticket_types k ON k.id = t.type_id
                      JOIN workflows copy ON copy.project_id = t.project_id AND copy.copy_of = k.workflow_id
                      JOIN changed_workflows w ON w.id = copy.id
                    UNION
                    SELECT t.id FROM tickets t JOIN changed_statuses s ON t.project_status_id = s.id
                    UNION
                    SELECT t.id FROM tickets t JOIN project_statuses ps ON ps.project_id = t.project_id
                      JOIN changed_statuses s ON ps.id = s.id
                )
            SELECT t.id FROM candidates c JOIN tickets t ON t.id = c.id
            WHERE t.project_status_id IS NOT NULL
              AND NOT EXISTS (
                  SELECT 1 FROM project_statuses s WHERE s.id = t.project_status_id
                    AND (s.project_id IS {owner} OR (
                         s.project_id = char(1) AND s.id = '{waiting}'
                    )) AND s.kind = t.status AND s.trashed = 0
              )",
            waiting = crate::statuses::NEEDS_INFO_STATUS_ID,
        )
    });
    let stranded = connection
        .prepare_cached(&STRANDED_SQL)?
        .query_map(
            params![
                serde_json::to_string(&pending.projects)?,
                serde_json::to_string(&pending.statuses)?,
                serde_json::to_string(&pending.types)?,
                serde_json::to_string(&pending.workflows)?,
            ],
            |row| row.get::<_, String>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    settle_stranded_tickets(connection, stranded)
}

fn still_waiting_for_status(connection: &Connection, stored: &Stored) -> Result<bool, Error> {
    let (Some(wanted), Some(applied)) = (&stored.wanted, &stored.applied) else {
        return Ok(false);
    };
    if wanted.kind != SyncKind::Ticket
        || wanted.parts != applied.parts
        || wanted
            .fields
            .keys()
            .chain(applied.fields.keys())
            .any(|field| {
                field != PROJECT_STATUS && wanted.fields.get(field) != applied.fields.get(field)
            })
    {
        return Ok(false);
    }
    let text = |field| crate::sync_files::text(&wanted.fields, field);
    let (Some(id), Some(kind)) = (text(PROJECT_STATUS), text("status")) else {
        return Ok(false);
    };
    let type_id = crate::sync_files::effective_file_type(connection, &wanted.fields)?;
    Ok(!crate::statuses::belongs_for_type(
        connection,
        id,
        text("project"),
        type_id.as_deref(),
        kind.parse()?,
    )?)
}

/// Without a last-synced copy, which a restore and a disconnect forget, a ticket that
/// shows what the file's status would be shown as here still means that status, and
/// waits for it again. The local one must not win: the deletion that took the status
/// may have been undone elsewhere since.
fn wait_for_status_again(
    connection: &Connection,
    local: &mut SyncRecord,
    incoming: &SyncRecord,
) -> Result<(), Error> {
    let text = |record: &SyncRecord, field: &str| match record.fields.get(field) {
        Some(SyncValue::Text(value)) => Some(value.clone()),
        _ => None,
    };
    let (Some(wanted), Some(kind)) = (text(incoming, PROJECT_STATUS), text(local, "status")) else {
        return Ok(());
    };
    let project = text(local, "project");
    if text(incoming, "status").as_ref() != Some(&kind) || text(incoming, "project") != project {
        return Ok(());
    }
    let (kind, project) = (kind.parse()?, project.as_deref());
    let type_id = crate::sync_files::effective_file_type(connection, &local.fields)?;
    let type_id = type_id.as_deref();
    if !crate::statuses::belongs_for_type(connection, &wanted, project, type_id, kind)?
        && crate::statuses::carried_for_type(connection, Some(&wanted), project, type_id, kind)?
            == text(local, PROJECT_STATUS)
    {
        local
            .fields
            .insert(PROJECT_STATUS.into(), SyncValue::Text(wanted));
    }
    Ok(())
}

/// The record this device means to hold: what the Workspace holds, plus any
/// relationship still waiting for its target.
fn local_view(
    connection: &Connection,
    kind: SyncKind,
    id: &str,
    stored: &Stored,
    vocab: Option<&ticket_tags::TagVocabulary>,
) -> Result<Option<SyncRecord>, Error> {
    let Some(mut local) = find_record_with_vocab(connection, kind, id, vocab)? else {
        return Ok(None);
    };
    if let Some(base) = &stored.base {
        local.retain_workflow_entries(base);
        if ticket_tags::collection(kind).is_some() {
            ticket_tags::project_local(connection, &mut local, base, vocab)?;
        }
    }
    Ok(Some(match (&stored.applied, &stored.wanted) {
        (Some(applied), Some(wanted)) if ticket_tags::collection(kind).is_some() => {
            let mut applied = projected_copy(connection, applied, vocab)?;
            if let Some(base) = &stored.base {
                ticket_tags::project_local(connection, &mut applied, base, vocab)?;
            }
            let wanted = projected_copy(connection, wanted, vocab)?;
            ticket_tags::align_pending_tag_aliases(
                connection,
                &mut applied,
                &mut local,
                &wanted,
                vocab,
            )?;
            merge_records(Some(connection), Some(&applied), &local, &wanted, true)?.0
        }
        (Some(applied), Some(wanted)) if kind == SyncKind::Project => {
            let mut applied = Cow::Borrowed(applied);
            if let Some(SyncValue::Text(value)) = applied.fields.get(PROJECT_GUIDE_FIELD)
                && let Some(GuideSelection::Trashed(guide)) = GuideSelection::parse(value)
                && wanted.fields.get(PROJECT_GUIDE_FIELD)
                    == Some(&SyncValue::Text(guide.to_owned()))
                && workflow_guide_trashed(connection, guide)? != Some(true)
            {
                // Restoring the Document drops the projected Trash marker. The
                // pending selection still applies unless the person changed it.
                applied
                    .to_mut()
                    .fields
                    .insert(PROJECT_GUIDE_FIELD.into(), SyncValue::Text("none".into()));
            }
            merge_records(Some(connection), Some(&applied), &local, wanted, true)?.0
        }
        (Some(applied), Some(wanted)) => {
            merge_records(Some(connection), Some(applied), &local, wanted, true)?.0
        }
        _ => local,
    }))
}

pub(crate) fn cancel_waiting_project_guide(
    connection: &Connection,
    project_id: &str,
) -> Result<(), Error> {
    let mut waiting = stored(connection, SyncKind::Project, project_id)?;
    if let (Some(wanted), Some(applied)) = (&mut waiting.wanted, &mut waiting.applied)
        && wanted.fields.get(PROJECT_GUIDE_FIELD) != applied.fields.get(PROJECT_GUIDE_FIELD)
    {
        // This explicit choice replaces the waiting guide. Keep any unrelated
        // fields that are still waiting.
        wanted.fields.remove(PROJECT_GUIDE_FIELD);
        applied.fields.remove(PROJECT_GUIDE_FIELD);
        store(connection, SyncKind::Project, project_id, &waiting)?;
        mark_dirty(connection, RecordKind::Project, project_id)?;
    }
    Ok(())
}

fn conflict_value<'a>(
    connection: &Connection,
    record: &'a SyncRecord,
    field: &str,
) -> Result<Option<Cow<'a, SyncValue>>, Error> {
    if record.kind == SyncKind::Ticket && field == classification::CLASSIFICATION {
        return Ok(classification::Vocabulary::load(connection)?
            .conflict_value(&record.fields)?
            .map(Cow::Owned));
    }
    if record.kind == SyncKind::AutomationAgent && field == COMMAND_POLICY {
        return Ok(command_policy_value(&record.fields).map(Cow::Owned));
    }
    if record.kind == SyncKind::Ticket && field == "status" {
        return Ok(status_value(&record.fields).map(Cow::Owned));
    }
    Ok(match field.split_once(':') {
        Some((part, field)) => record
            .parts
            .iter()
            .find(|candidate| candidate.id == part)
            .and_then(|part| part.fields.get(field)),
        None => record.fields.get(field),
    }
    .map(Cow::Borrowed))
}

fn set_at(record: &mut SyncRecord, field: &str, value: Option<SyncValue>) {
    let (fields, field) = match field.split_once(':') {
        Some((part, field)) => {
            match record
                .parts
                .iter_mut()
                .find(|candidate| candidate.id == part)
            {
                Some(part) => (&mut part.fields, field),
                None => return,
            }
        }
        None => (&mut record.fields, field),
    };
    match value {
        Some(value) => fields.insert(field.to_owned(), value),
        None => fields.remove(field),
    };
}

fn json<T: Serialize>(value: &T) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|error| Error::SyncFile(error.to_string()))
}

fn from_json(text: Option<String>) -> Result<Option<SyncValue>, Error> {
    match text {
        Some(text) => {
            serde_json::from_str(&text).map_err(|error| Error::SyncFile(error.to_string()))
        }
        None => Ok(None),
    }
}

fn header_comment<'a>(file: &'a str, marker: &str) -> Option<&'a str> {
    file.lines()
        .skip(1)
        .take_while(|line| line.trim_end() != "---")
        .find_map(|line| line.strip_prefix(marker))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn status_origin_of(file: &str) -> Option<&str> {
    header_comment(file, STATUS_ORIGIN_LINE).filter(|id| is_guid(id))
}

/// The desktop a file says it was written by.
fn device_of(file: &str) -> Option<String> {
    header_comment(file, DEVICE_LINE).map(str::to_owned)
}

fn was_paged(file: &str) -> bool {
    header_comment(file, PAGED_EVIDENCE_LINE) == Some("yes")
}

fn mark_paged(file: &mut String) {
    if let Some(first_line) = file.find('\n') {
        file.insert_str(first_line + 1, "# paged evidence cache: yes\n");
    }
}

fn was_named(file: &str) -> bool {
    header_comment(file, NAMED_LINE) == Some("yes")
}

/// Marks the last synced copy, as `mark_paged` does; the file in the storage never
/// carries it.
fn mark_named(file: &mut String) {
    if let Some(first_line) = file.find('\n') {
        file.insert_str(first_line + 1, &format!("{NAMED_LINE}yes\n"));
    }
}

fn with_header_comments(
    file: &str,
    device: &str,
    status_origin: Option<&str>,
    kind: SyncKind,
) -> String {
    let device: String = device.chars().filter(|c| !c.is_control()).collect();
    let Some((first, rest)) = file.split_once('\n') else {
        return file.to_owned();
    };
    let mut header = format!("{first}\n");
    if !device.trim().is_empty() {
        header.push_str(&format!("{DEVICE_LINE}{}\n", device.trim()));
    }
    if let Some(id) = status_origin {
        header.push_str(&format!("{STATUS_ORIGIN_LINE}{id}\n"));
    }
    if matches!(kind, SyncKind::Ticket | SyncKind::Plan) {
        header.push_str("# evidence history writer: yes\n");
    }
    header.push_str(rest);
    header
}

/// A failure that condemns one file, not the run: the file is skipped with a notice.
fn is_file_fault(error: &Error) -> bool {
    match error {
        Error::SyncFile(_)
        | Error::SyncFileFromNewer(_)
        | Error::SyncFileIdentityCollision
        | Error::FixedInstructionsTitle => true,
        Error::Database(rusqlite::Error::SqliteFailure(failure, _)) => {
            failure.code == rusqlite::ErrorCode::ConstraintViolation
        }
        _ => false,
    }
}

fn is_newer_file(error: &Error, file: &str) -> bool {
    matches!(error, Error::SyncFileFromNewer(_))
        || (matches!(error, Error::SyncFile(_)) && from_newer_version(file))
}

/// Whether another file than the one last synced still shares its history. One
/// made later does: a desktop wrote it from the same content after the first
/// went missing, so the copy kept here remains the base of the merge. One made
/// earlier is an old file that came back, and a time that cannot be read
/// proves nothing: its content is merged as a record that never synced, so a
/// value that differs waits for review instead of replacing a newer edit.
fn made_no_earlier(created: &str, known: Option<&str>) -> bool {
    let time = |text: &str| chrono::DateTime::parse_from_rfc3339(text).ok();
    match (time(created), known.and_then(time)) {
        (Some(created), Some(known)) => created >= known,
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RevisionHistory {
    BestEffort,
    Required,
}

/// The text of a version another device wrote between this device's last sync
/// and its update, when the storage accepted the update anyway. Drive checks
/// the expected version just before it uploads, so a write landing in between
/// is replaced as the current version and only its revision remains. Not
/// needed when the storage's writes are conditional.
fn replaced_revision(
    remote: &dyn RemoteStorage,
    folder: &str,
    key: &RemoteKey,
    expected: &str,
    written: &str,
    history: RevisionHistory,
) -> Result<Option<String>, Error> {
    if written == expected {
        return Ok(None);
    }
    let revisions = match remote.revisions(folder, key) {
        Ok(revisions) => revisions,
        Err(RemoteError::NotFound) if history == RevisionHistory::BestEffort => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let before = revisions
        .iter()
        .position(|revision| revision.version == written)
        .and_then(|ours| ours.checked_sub(1))
        .map(|index| &revisions[index]);
    let Some(before) = before else {
        return match history {
            RevisionHistory::BestEffort => Ok(None),
            RevisionHistory::Required => Err(RemoteError::NotFound.into()),
        };
    };
    if before.version == expected || before.size > MAX_FILE_BYTES {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    match remote.download(folder, key, &before.version, &mut bytes) {
        Ok(()) => Ok(String::from_utf8(bytes).ok()),
        Err(RemoteError::NotFound) if history == RevisionHistory::BestEffort => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Read the exact layout version that won a conditional write. Its membership
/// can be compared without applying the file or advancing the merge base.
fn winning_layout(
    remote: &dyn RemoteStorage,
    folder: &str,
    key: &RemoteKey,
    file: &RemoteFile,
) -> Result<Option<SyncRecord>, Error> {
    if file.key != *key || file.size > MAX_FILE_BYTES {
        return Ok(None);
    }
    let Ok(size) = usize::try_from(file.size) else {
        return Ok(None);
    };
    let mut bytes = vec![0; size];
    let mut output = Cursor::new(bytes.as_mut_slice());
    match remote.download(folder, key, &file.version, &mut output) {
        Ok(()) => {}
        Err(RemoteError::NotFound) => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    if output.position() != file.size {
        return Ok(None);
    }
    let record = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| SyncRecord::parse(text).ok());
    Ok(record.filter(|record| record.kind == SyncKind::TicketTagLayout && record.id == key.id))
}

fn is_layout_file(kind: SyncKind, id: &str) -> bool {
    kind == SyncKind::TicketTagLayout && id == ticket_tags::LAYOUT_ID
}

/// When a changed record goes up: one stage after the other, in this order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum UploadStage {
    /// Before the records that hold its groups and tags.
    TagLayout,
    TagAppearance,
    /// Before tickets that name these definitions.
    Workflows,
    Statuses,
    TicketTypes,
    /// Several at once: none of these has to be in the storage before another.
    Records,
    /// After the changed Documents, which this setting can name.
    Instructions,
    /// One at a time, each after the Files it names. Last, because a File that
    /// cannot be stored ends the run.
    Artifacts,
}

impl UploadStage {
    fn of(kind: SyncKind) -> Self {
        match kind {
            SyncKind::TicketTagLayout => Self::TagLayout,
            SyncKind::TicketTagAppearance => Self::TagAppearance,
            SyncKind::Workflow => Self::Workflows,
            SyncKind::ProjectStatus => Self::Statuses,
            SyncKind::TicketType => Self::TicketTypes,
            SyncKind::Project
            | SyncKind::Document
            | SyncKind::AttachmentTags
            | SyncKind::Plan
            | SyncKind::Ticket
            | SyncKind::Board
            | SyncKind::Note
            | SyncKind::AutomationAgent
            | SyncKind::Automation
            | SyncKind::AgentMemory
            | SyncKind::RecordOrigin
            | SyncKind::Discussion
            | SyncKind::TodayTodo
            | SyncKind::TodayTick
            | SyncKind::ReviewDecision
            | SyncKind::PlanReview
            | SyncKind::TicketField
            | SyncKind::TicketFieldOption
            | SyncKind::ProjectField => Self::Records,
            SyncKind::WorkspaceInstructions => Self::Instructions,
            SyncKind::Artifact => Self::Artifacts,
        }
    }
}

/// What the run's listing told the upload step about the storage.
struct Listed<'a> {
    layout: Option<LayoutStatus>,
    payloads: Option<super::artifacts::StoredPayloads>,
    attachment_files: Vec<RemoteFile>,
    manifest: Option<&'a super::attachments::Manifest>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Progress through the fixed cohort of changed records a pass checks for
/// upload. A processed record may have been written, already match the remote,
/// or need another pass. Attachment and download phases are indeterminate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SyncUploadProgress {
    pub done: usize,
    pub total: usize,
}

enum RecordUpload {
    Written,
    Skipped,
}

enum DisplacedMerge {
    Absent,
    Merged,
    HoldForNextListing,
}

#[derive(Clone, Copy)]
enum IncomingRevision<'a> {
    Listed {
        layout_confirmed: bool,
    },
    Displaced {
        written: &'a SyncRecord,
        written_origin: Option<&'a str>,
        written_paged: bool,
    },
}

#[derive(PartialEq, Eq)]
enum UnreadableRecord {
    Invalid,
    Newer,
    WaitingForDependency,
    WaitingForSetup(crate::sync_files::SetupDependency),
}

/// Raw choices and their ancestor from a revision this upload displaced.
#[derive(Serialize, Deserialize)]
struct DisplacedTagAssignments {
    base: SyncRecord,
    incoming: SyncRecord,
    device: Option<String>,
}

// Device-local sync state. Rebinding the device clears it with the merge bases.
const DISPLACED_RECORD: &str = "displaced-paged-record";

/// An upload awaiting confirmation or recovery of the file it displaced.
/// Until then the record keeps its old merge base and waits.
#[derive(Serialize, Deserialize)]
struct DisplacedRecord {
    /// The displaced file. `None` while the storage has not said whether there
    /// is one.
    root: Option<String>,
    #[serde(default)]
    recovery: Option<DisplacedRecovery>,
    /// Digest of the exact Automation update whose response has not been saved.
    /// Until it is confirmed, `published` names the prior file and version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unconfirmed: Option<[u8; 32]>,
    published: RemoteFile,
    written: SyncRecord,
    written_origin: Option<String>,
    written_paged: bool,
}

/// A recovery write can also displace a revision on non-conditional storage.
#[derive(Serialize, Deserialize)]
struct DisplacedRecovery {
    expected: String,
    root: String,
}

fn displaced_record_id(kind: SyncKind, id: &str) -> String {
    format!("{}:{id}", name(kind))
}

fn store_displaced_record(connection: &Connection, record: &DisplacedRecord) -> Result<(), Error> {
    if !may_keep(connection, &record.written)? {
        return Ok(());
    }
    connection.execute(
        "INSERT INTO sync_files (kind, id, content) VALUES (?1, ?2, ?3)
         ON CONFLICT(kind, id) DO UPDATE SET content = excluded.content",
        params![
            DISPLACED_RECORD,
            displaced_record_id(record.written.kind, &record.published.key.id),
            serde_json::to_string(record)?,
        ],
    )?;
    Ok(())
}

pub(crate) fn clear_displaced_record(
    connection: &Connection,
    kind: SyncKind,
    id: &str,
) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM sync_files WHERE kind = ?1 AND id = ?2",
        params![DISPLACED_RECORD, displaced_record_id(kind, id)],
    )?;
    Ok(())
}

// Older migrations use the shared file state. Only current sync accesses
// displaced assignments added in format 115.
fn store_displaced_tags(
    connection: &Connection,
    kind: SyncKind,
    id: &str,
    assignments: Option<&DisplacedTagAssignments>,
) -> Result<(), Error> {
    let text = assignments
        .map(serde_json::to_string)
        .transpose()
        .map_err(|error| Error::SyncFile(error.to_string()))?;
    connection.execute(
        "UPDATE sync_files SET displaced_tag_assignments = ?3 WHERE kind = ?1 AND id = ?2",
        params![name(kind), id, text],
    )?;
    Ok(())
}

/// Lazily pre-indexed set of existing local record IDs per kind and existing
/// `sync_files` keys for one download pass, avoiding redundant `find_record` /
/// `read_record` / `stored` SQL lookups on newly arriving records.
#[derive(Default)]
struct KnownLocal {
    by_kind: std::collections::HashMap<SyncKind, std::collections::HashSet<String>>,
    sync_files: Option<std::collections::HashSet<(SyncKind, String)>>,
}

impl KnownLocal {
    fn with_sync_files(sync_files: std::collections::HashSet<(SyncKind, String)>) -> Self {
        Self {
            by_kind: std::collections::HashMap::new(),
            sync_files: Some(sync_files),
        }
    }

    fn supports(kind: SyncKind) -> bool {
        !matches!(
            kind,
            SyncKind::TicketTagLayout
                | SyncKind::TicketTagAppearance
                | SyncKind::AttachmentTags
                | SyncKind::Artifact
        )
    }

    fn contains(
        &mut self,
        connection: &Connection,
        kind: SyncKind,
        id: &str,
    ) -> Result<Option<bool>, Error> {
        if !Self::supports(kind) {
            return Ok(None);
        }
        let set = match self.by_kind.entry(kind) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let mut statement =
                    connection.prepare_cached(&format!("SELECT id FROM {}", kind.scan_table()))?;
                let ids = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<std::collections::HashSet<_>, _>>()?;
                slot.insert(ids)
            }
        };
        Ok(Some(set.contains(id)))
    }

    fn mark_present(&mut self, kind: SyncKind, id: &str) {
        if let Some(set) = self.by_kind.get_mut(&kind) {
            set.insert(id.to_owned());
        }
    }

    fn has_sync_file(&self, kind: SyncKind, id: &str) -> bool {
        match &self.sync_files {
            Some(set) => set.contains(&(kind, id.to_owned())),
            None => true,
        }
    }

    fn mark_sync_file(&mut self, kind: SyncKind, id: &str) {
        if let Some(set) = &mut self.sync_files {
            set.insert((kind, id.to_owned()));
        }
    }

    fn invalidate_sync_files(&mut self) {
        self.sync_files = None;
    }
}

#[derive(Default)]
struct PendingStatusSettle {
    projects: Vec<String>,
    statuses: Vec<String>,
    types: Vec<String>,
    workflows: Vec<String>,
}

impl PendingStatusSettle {
    fn is_empty(&self) -> bool {
        self.projects.is_empty()
            && self.statuses.is_empty()
            && self.types.is_empty()
            && self.workflows.is_empty()
    }

    fn add(&mut self, kind: SyncKind, id: &str) {
        let ids = match kind {
            SyncKind::Project => &mut self.projects,
            SyncKind::ProjectStatus => &mut self.statuses,
            SyncKind::TicketType => &mut self.types,
            SyncKind::Workflow => &mut self.workflows,
            _ => return,
        };
        ids.push(id.to_owned());
    }

    fn flush(&mut self, connection: &Connection) -> Result<bool, Error> {
        if self.is_empty() {
            return Ok(false);
        }
        settle_statuses_many(connection, &std::mem::take(self))
    }
}

#[derive(Default)]
struct MergeIncomingContext<'a> {
    deferred_link_targets: Option<&'a mut std::collections::HashSet<String>>,
    vocab: Option<&'a ticket_tags::TagVocabulary>,
    known_local: Option<&'a mut KnownLocal>,
    synced_before: Option<bool>,
    field_defs: Option<&'a mut FieldDefsCache>,
    deferred_status_settle: Option<&'a mut PendingStatusSettle>,
    missing_setup: Option<&'a mut Option<crate::sync_files::SetupDependency>>,
    defer_automation_check: bool,
}

enum MembershipHold {
    Changed(ticket_tags::MembershipChanges),
    Unconfirmed,
}

impl MembershipHold {
    fn holds(&self, record: &SyncRecord) -> bool {
        match self {
            Self::Changed(tags) => ticket_tags::uses_membership(record, tags),
            Self::Unconfirmed => {
                matches!(record.fields.get("tags"), Some(SyncValue::Set(tags)) if !tags.is_empty())
                    || record
                        .fields
                        .keys()
                        .any(|field| ticket_tags::group_id(field).is_some())
            }
        }
    }
}

impl Workspace {
    /// The record-syncing step of a run, over a listing of the folder that the
    /// caller already holds: merge what changed elsewhere, then send what
    /// changed here. Returns how many files it wrote to the storage. A storage
    /// failure returns the error with every unsent change still pending.
    pub(super) fn sync_listed(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        device: &str,
        listing: Vec<RemoteFile>,
        manifest: Option<&super::attachments::Manifest>,
        observe: &mut dyn FnMut(Option<SyncUploadProgress>),
    ) -> Result<usize, Error> {
        let layout_version = listing
            .iter()
            .find(|file| {
                file.key.kind == RemoteKind::TicketTagLayout
                    && file.key.id == ticket_tags::LAYOUT_ID
            })
            .map(|file| file.version.clone());
        let attachment_files: Vec<RemoteFile> = listing
            .iter()
            .filter(|file| file.key.kind == RemoteKind::Attachment)
            .cloned()
            .collect();
        let mut tickets_changed = false;
        let held = self.retry_displaced_records(remote, folder, &listing, &mut tickets_changed)?;
        let arrived = self.download(remote, folder, listing, &held, &mut tickets_changed)?;
        self.withdraw_agreed_conflicts()?;
        self.retry_waiting(&arrived, &mut tickets_changed)?;
        let has_grouping_undos: bool = self
            .connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM artifact_grouping_undos)")?
            .query_row([], |row| row.get(0))?;
        if has_grouping_undos {
            self.applying_incoming(None, |workspace| {
                crate::artifacts::grouping::sync::reconcile_all(&workspace.connection)
            })?;
        }
        let layout = layout_version
            .as_deref()
            .map(|version| ticket_tags::layout_status(&self.connection, version))
            .transpose()?;
        if layout == Some(LayoutStatus::Applied) {
            self.retry_displaced_tag_assignments()?;
        }
        ticket_tags::withdraw_obsolete_conflicts(&self.connection)?;
        let should_drop_loops = if tickets_changed {
            true
        } else {
            let synced_before: bool = self
                .connection
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM sync_state WHERE last_synced_at IS NOT NULL)",
                )?
                .query_row([], |row| row.get(0))?;
            !synced_before
                || self
                    .connection
                    .prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM sync_dirty WHERE kind = 'ticket')",
                    )?
                    .query_row([], |row| row.get(0))?
        };
        if should_drop_loops {
            self.drop_loops()?;
        }
        let mut listed = Listed {
            layout,
            payloads: None,
            attachment_files,
            manifest,
        };
        self.upload(remote, folder, device, &mut listed, &held, observe)
    }

    fn retry_displaced_records(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        listing: &[RemoteFile],
        tickets_changed: &mut bool,
    ) -> Result<BTreeSet<RemoteKey>, Error> {
        let receipts = {
            let mut statement = self
                .connection
                .prepare("SELECT content FROM sync_files WHERE kind = ?1 ORDER BY id")?;
            statement
                .query_map([DISPLACED_RECORD], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut held = BTreeSet::new();
        for receipt in receipts {
            let mut record: DisplacedRecord = serde_json::from_str(&receipt)?;
            let kind = record.written.kind;
            let key = record.published.key.clone();
            let found = self
                .confirm_automation_upload(remote, folder, listing, &mut record)
                .and_then(|confirmed| {
                    if !confirmed {
                        clear_displaced_record(&self.connection, kind, &key.id)?;
                        return Ok(DisplacedMerge::HoldForNextListing);
                    }
                    if record.root.is_none()
                        && let Some(expected) = stored(&self.connection, kind, &key.id)?.version
                    {
                        let written = &record.published.version;
                        replaced_revision(
                            remote,
                            folder,
                            &key,
                            &expected,
                            written,
                            if kind == SyncKind::Automation {
                                RevisionHistory::Required
                            } else {
                                RevisionHistory::BestEffort
                            },
                        )
                        .map(|root| record.root = root)?;
                    }
                    self.merge_displaced(remote, folder, &mut record)
                });
            if kind == SyncKind::Automation
                && !listing
                    .iter()
                    .any(|file| file.key == key && file.version == record.published.version)
            {
                held.insert(key.clone());
            }
            match found {
                Ok(DisplacedMerge::HoldForNextListing) => {
                    // The listing was read before recovery and can still point to
                    // the displaced upload. The next pass sees the current head.
                    held.insert(key);
                }
                Ok(DisplacedMerge::Merged) => {
                    if kind == SyncKind::Ticket {
                        *tickets_changed = true;
                    }
                }
                // The displaced file or its history is temporarily unavailable.
                Err(Error::Remote(RemoteError::NotFound)) => {
                    held.insert(key);
                }
                // The storage fails or refuses for this file: the person is told, and the
                // run goes on. Without a connection it ends at its next request.
                Err(Error::Remote(error @ (RemoteError::Offline | RemoteError::Other(_)))) => {
                    notify(
                        &self.connection,
                        &unreadable_cause(kind, &record.published),
                        &SyncNoticeKind::UnreadableFile {
                            path: format!("{}/{}", kind.table(), record.published.name),
                            reason: error.to_string(),
                        },
                    )?;
                    held.insert(key);
                }
                Err(error) if !is_file_fault(&error) => return Err(error),
                // Nothing was displaced, or its root is invalid. Advance to the
                // published copy as an ordinary failed displaced merge would.
                Ok(DisplacedMerge::Absent) | Err(_) => self.in_write_scope(|workspace| {
                    let connection = &workspace.connection;
                    store_written(connection, record)?;
                    mark_dirty(connection, dirty_kind(kind), &key.id)?;
                    withdraw_unreadable(connection, kind, &key.id)?;
                    clear_displaced_record(connection, kind, &key.id)
                })?,
            }
        }
        Ok(held)
    }

    /// A listed head can lag the write. Check the revision history's head
    /// and its exact bytes, marked uniquely when this desktop sent them.
    fn confirm_automation_upload(
        &self,
        remote: &dyn RemoteStorage,
        folder: &str,
        listing: &[RemoteFile],
        record: &mut DisplacedRecord,
    ) -> Result<bool, Error> {
        let Some(attempt) = record.unconfirmed else {
            return Ok(true);
        };
        let key = &record.published.key;
        let listed = listing.iter().find(|file| file.key == *key);
        if listed.is_some_and(|file| file.file_id != record.published.file_id) {
            return Ok(false);
        }
        let revisions = match remote.revisions(folder, key) {
            Ok(revisions) => revisions,
            Err(RemoteError::NotFound) if listed.is_none() => {
                // A missing listing or unavailable history alone does not prove
                // the file disappeared. Check the old version before releasing it.
                return match remote.download(
                    folder,
                    key,
                    &record.published.version,
                    &mut std::io::sink(),
                ) {
                    Err(RemoteError::NotFound) => Ok(false),
                    Ok(()) => Err(RemoteError::NotFound.into()),
                    Err(error) => Err(error.into()),
                };
            }
            Err(error) => return Err(error.into()),
        };
        let head = revisions.last().ok_or(RemoteError::NotFound)?;
        if listed.is_some_and(|file| {
            !revisions
                .iter()
                .any(|revision| revision.version == file.version)
        }) {
            return Err(RemoteError::NotFound.into());
        }
        if head.version == record.published.version
            || (head.size != 0 && head.size != record.published.size)
        {
            return Ok(false);
        }
        let mut bytes = Vec::new();
        remote.download(folder, key, &head.version, &mut bytes)?;
        if <[u8; 32]>::from(Sha256::digest(bytes)) != attempt {
            return Ok(false);
        }
        record.unconfirmed = None;
        record.published.version.clone_from(&head.version);
        store_displaced_record(&self.connection, record)?;
        Ok(true)
    }

    /// Merge the file that an upload displaced, if it had a predecessor to recover.
    fn merge_displaced(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        record: &mut DisplacedRecord,
    ) -> Result<DisplacedMerge, Error> {
        let Some(root) = &record.root else {
            return Ok(DisplacedMerge::Absent);
        };
        let kind = record.written.kind;
        let text = record_pages::read(remote, folder, kind, root)?;
        let merged = self.merge_incoming(
            kind,
            &record.published,
            &text,
            &mut BTreeSet::new(),
            &mut None,
            IncomingRevision::Displaced {
                written: &record.written,
                written_origin: record.written_origin.as_deref(),
                written_paged: record.written_paged,
            },
            MergeIncomingContext::default(),
        );
        if let Err(error) = &merged
            && is_newer_file(error, &text)
        {
            if record.recovery.is_none() {
                record.recovery = Some(DisplacedRecovery {
                    expected: record.published.version.clone(),
                    root: root.clone(),
                });
            }
            return self.recover_displaced(remote, folder, record, error);
        }
        merged.map(|_| DisplacedMerge::Merged)
    }

    fn recover_displaced(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        record: &mut DisplacedRecord,
        error: &Error,
    ) -> Result<DisplacedMerge, Error> {
        let key = &record.published.key;
        let kind = record.written.kind;
        // Each attempt carries the exact bytes it must restore. Persist that
        // receipt before the write so a lost response can be retried by content.
        for _ in 0..2 {
            let Some(recovery) = &record.recovery else {
                break;
            };
            store_displaced_record(&self.connection, record)?;
            let restored = match remote.write(
                folder,
                key,
                &record.published.name,
                Some(&recovery.expected),
                &mut Cursor::new(recovery.root.as_bytes()),
            ) {
                Ok(restored) => restored,
                Err(RemoteError::PreconditionFailed {
                    current: Some(head),
                }) if head.version != recovery.expected => {
                    // Drive may report the recovery write as a different head
                    // if it lost the response and cannot confirm the checksum.
                    let mut bytes = Vec::new();
                    if head.file_id == record.published.file_id
                        && head.size == recovery.root.len() as u64
                    {
                        remote.download(folder, key, &head.version, &mut bytes)?;
                    }
                    if bytes != recovery.root.as_bytes() {
                        // A different head took over. Keep the old merge base for
                        // an ordinary pull next pass.
                        clear_displaced_record(&self.connection, kind, &key.id)?;
                        return Ok(DisplacedMerge::HoldForNextListing);
                    }
                    *head
                }
                Err(RemoteError::PreconditionFailed { .. }) => {
                    // Drive can return no head after a failed update while the
                    // upload that was meant to be replaced is still current.
                    return Err(RemoteError::Other(
                        "could not confirm the current version while restoring a record".into(),
                    )
                    .into());
                }
                Err(error) => return Err(error.into()),
            };
            if restored.file_id != record.published.file_id {
                // The old file is gone. A content-identical replacement has no
                // predecessor from the old file's history.
                clear_displaced_record(&self.connection, kind, &key.id)?;
                return Ok(DisplacedMerge::HoldForNextListing);
            }
            if let Some(root) = replaced_revision(
                remote,
                folder,
                key,
                &recovery.expected,
                &restored.version,
                RevisionHistory::Required,
            )? {
                record.recovery = Some(DisplacedRecovery {
                    expected: restored.version,
                    root,
                });
                store_displaced_record(&self.connection, record)?;
            } else {
                self.in_write_scope(|workspace| {
                    if record.root.as_ref() == Some(&recovery.root) {
                        workspace.skip(kind, &restored, error, UnreadableRecord::Newer, None)?;
                    }
                    clear_displaced_record(&workspace.connection, kind, &restored.key.id)
                })?;
                return Ok(DisplacedMerge::HoldForNextListing);
            }
        }
        // Defer further recovery when the head keeps moving.
        Ok(DisplacedMerge::HoldForNextListing)
    }

    fn download(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        listing: Vec<RemoteFile>,
        held: &BTreeSet<RemoteKey>,
        tickets_changed: &mut bool,
    ) -> Result<BTreeSet<String>, Error> {
        // The records this run brought to this desktop for the first time.
        let mut arrived = BTreeSet::new();
        let mut synced_files: SyncedFilesMap = std::collections::HashMap::new();
        let mut all_sync_files: std::collections::HashSet<(SyncKind, String)> =
            std::collections::HashSet::new();
        {
            let mut statement = self
                .connection
                .prepare_cached("SELECT kind, id, version, newer FROM sync_files")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let kind_name: String = row.get(0)?;
                let Some(kind) = SyncKind::parse(&kind_name) else {
                    continue;
                };
                let id: String = row.get(1)?;
                let version: Option<String> = row.get(2)?;
                let newer: bool = row.get(3)?;
                all_sync_files.insert((kind, id.clone()));
                if version.is_some() || newer {
                    synced_files
                        .entry(kind)
                        .or_default()
                        .insert(id, (version, newer));
                }
            }
        }
        let mut known_local = KnownLocal::with_sync_files(all_sync_files);
        let mut collisions: CollisionsMap = std::collections::HashMap::new();
        {
            let mut statement = self.connection.prepare_cached(
                "SELECT cause, notice -> '$.collision_holder' FROM sync_notices WHERE cause >= 'identity-collision:' AND cause < 'identity-collision;'",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                collisions.insert(row.get(0)?, row.get(1)?);
            }
        }
        self.restore_unlisted(&listing, held, &synced_files)?;
        let mut files: Vec<(SyncKind, RemoteFile)> = listing
            .into_iter()
            .filter_map(|file| Some((SyncKind::parse(file.key.kind.as_str())?, file)))
            .collect();
        // Projects, Documents and Plans first, so most relationships find their target.
        files.sort_by(|a, b| (a.0, &a.1.key.id).cmp(&(b.0, &b.1.key.id)));
        let mut layout_confirmed = false;
        let mut pending = Vec::new();
        let mut deferred_link_targets = std::collections::HashSet::new();
        let mut batch_error = None;
        for (kind, file) in files {
            if held.contains(&file.key) {
                continue;
            }
            let is_layout = is_layout_file(kind, &file.key.id);
            let mut download =
                needs_download_cached(&self.connection, kind, &file, &synced_files, &collisions)?;
            if download == Download::Held && !pending.is_empty() {
                // The record that holds it may be about to change in this batch.
                if let Err(error) = self.download_batch(
                    remote,
                    folder,
                    std::mem::take(&mut pending),
                    &mut arrived,
                    &mut layout_confirmed,
                    &mut deferred_link_targets,
                    &mut known_local,
                    tickets_changed,
                ) {
                    batch_error = Some(error);
                    break;
                }
                download = needs_download(&self.connection, kind, &file)?;
            }
            if download != Download::Needed {
                if is_layout {
                    layout_confirmed = ticket_tags::layout_status(&self.connection, &file.version)?
                        == LayoutStatus::Applied;
                }
                continue;
            }
            if file.size > MAX_FILE_BYTES {
                let reason = format!(
                    "the file is larger than {} MiB, the most a record's file may be",
                    MAX_FILE_BYTES / (1024 * 1024)
                );
                self.skip(
                    kind,
                    &file,
                    &Error::SyncFile(reason),
                    UnreadableRecord::Invalid,
                    None,
                )?;
                known_local.mark_sync_file(kind, &file.key.id);
                continue;
            }
            pending.push((kind, file));
            // Apply the layout file immediately so following tag-collection records see it.
            if (pending.len() >= transfers::BATCH || is_layout)
                && let Err(error) = self.download_batch(
                    remote,
                    folder,
                    std::mem::take(&mut pending),
                    &mut arrived,
                    &mut layout_confirmed,
                    &mut deferred_link_targets,
                    &mut known_local,
                    tickets_changed,
                )
            {
                batch_error = Some(error);
                break;
            }
        }
        if batch_error.is_none()
            && !pending.is_empty()
            && let Err(error) = self.download_batch(
                remote,
                folder,
                pending,
                &mut arrived,
                &mut layout_confirmed,
                &mut deferred_link_targets,
                &mut known_local,
                tickets_changed,
            )
        {
            batch_error = Some(error);
        }
        if !deferred_link_targets.is_empty() {
            self.in_write_scope(|workspace| {
                crate::sync_files::reindex_document_or_plan_mentions(
                    &workspace.connection,
                    &deferred_link_targets,
                )
            })?;
        }
        if let Some(error) = batch_error {
            return Err(error);
        }
        Ok(arrived)
    }

    /// Fetch the files of a batch at once, then merge them in their order.
    // Borrows disjoint per-run batch accumulators alongside the remote handle without bundling transient mutable state.
    #[allow(clippy::too_many_arguments)]
    fn download_batch(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        batch: Vec<(SyncKind, RemoteFile)>,
        arrived: &mut BTreeSet<String>,
        layout_confirmed: &mut bool,
        deferred_link_targets: &mut std::collections::HashSet<String>,
        known_local: &mut KnownLocal,
        tickets_changed: &mut bool,
    ) -> Result<(), Error> {
        let mut fetched = Vec::with_capacity(batch.len());
        transfers::run_batch(
            batch.into_iter().enumerate().collect(),
            |(_, (_, file))| {
                let mut bytes = Vec::new();
                match remote.download(folder, &file.key, &file.version, &mut bytes) {
                    Ok(()) => Ok(Some(bytes)),
                    // Replaced since the listing; the next run sees the newer version.
                    Err(RemoteError::NotFound) => Ok(None),
                    Err(error) => Err(error.into()),
                }
            },
            |(position, (kind, file)), bytes| {
                fetched.push((position, kind, file, bytes));
                Ok(())
            },
        )?;
        fetched.sort_by_key(|(position, ..)| *position);
        enum PreparedDownload {
            Ready {
                kind: SyncKind,
                file: RemoteFile,
                text: String,
                record: Option<String>,
            },
            Utf8Error {
                kind: SyncKind,
                file: RemoteFile,
            },
            WaitingForPages {
                kind: SyncKind,
                file: RemoteFile,
            },
            FileFault {
                kind: SyncKind,
                file: RemoteFile,
                text: String,
                error: Error,
            },
        }
        let mut prepared = Vec::with_capacity(fetched.len());
        let mut trailing_error: Option<Error> = None;
        for (_, kind, file, bytes) in fetched {
            // A failed download ends the run once the files before it are merged.
            let bytes = match bytes {
                Ok(Some(bytes)) => bytes,
                Ok(None) => continue,
                Err(error) => {
                    trailing_error = Some(error);
                    break;
                }
            };
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(_) => {
                    prepared.push(PreparedDownload::Utf8Error { kind, file });
                    continue;
                }
            };
            match record_pages::read(remote, folder, kind, &text) {
                Ok(record) => {
                    let record = match record {
                        std::borrow::Cow::Borrowed(_) => None,
                        std::borrow::Cow::Owned(owned) => Some(owned),
                    };
                    prepared.push(PreparedDownload::Ready {
                        kind,
                        file,
                        text,
                        record,
                    });
                }
                Err(Error::Remote(RemoteError::NotFound)) => {
                    prepared.push(PreparedDownload::WaitingForPages { kind, file });
                }
                Err(error) if is_file_fault(&error) => {
                    prepared.push(PreparedDownload::FileFault {
                        kind,
                        file,
                        text,
                        error,
                    });
                }
                Err(error) => {
                    trailing_error = Some(error);
                    break;
                }
            }
        }
        let mut conflicted: Vec<(SyncKind, RemoteFile)> = Vec::new();
        if !prepared.is_empty() {
            self.in_write_scope(|workspace| {
                let mut vocab = ticket_tags::TagVocabulary::load(&workspace.connection)?;
                let mut field_defs = FieldDefsCache::default();
                let mut pending_status_settle = PendingStatusSettle::default();
                let mut check_automations = false;
                let synced_before: bool = workspace
                    .connection
                    .prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM sync_state WHERE last_synced_at IS NOT NULL)",
                    )?
                    .query_row([], |row| row.get(0))?;
                for item in prepared {
                    match item {
                        PreparedDownload::Ready {
                            kind,
                            file,
                            text,
                            record,
                        } => {
                            if kind == SyncKind::Ticket && !pending_status_settle.is_empty() {
                                let settled = workspace.applying_incoming(None, |workspace| {
                                    pending_status_settle.flush(&workspace.connection)
                                })?;
                                if settled {
                                    known_local.invalidate_sync_files();
                                }
                            }
                            let is_layout = is_layout_file(kind, &file.key.id);
                            let mut collision = None;
                            let mut missing_setup = None;
                            match workspace.merge_incoming(
                                kind,
                                &file,
                                record.as_deref().unwrap_or(&text),
                                arrived,
                                &mut collision,
                                IncomingRevision::Listed {
                                    layout_confirmed: *layout_confirmed,
                                },
                                MergeIncomingContext {
                                    deferred_link_targets: Some(deferred_link_targets),
                                    vocab: Some(&vocab),
                                    known_local: Some(known_local),
                                    synced_before: Some(synced_before),
                                    field_defs: Some(&mut field_defs),
                                    deferred_status_settle: Some(&mut pending_status_settle),
                                    missing_setup: Some(&mut missing_setup),
                                    defer_automation_check: true,
                                },
                            ) {
                                Ok(conflicts) => {
                                    known_local.mark_present(kind, &file.key.id);
                                    known_local.mark_sync_file(kind, &file.key.id);
                                    if kind == SyncKind::Ticket {
                                        *tickets_changed = true;
                                    }
                                    if matches!(
                                        kind,
                                        SyncKind::TicketField | SyncKind::TicketFieldOption
                                    ) {
                                        field_defs.clear();
                                    }
                                    if matches!(
                                        kind,
                                        SyncKind::AutomationAgent
                                            | SyncKind::Automation
                                            | SyncKind::ProjectStatus
                                            | SyncKind::TicketType
                                    ) {
                                        check_automations = true;
                                    }
                                    if is_layout {
                                        *layout_confirmed = ticket_tags::layout_status(
                                            &workspace.connection,
                                            &file.version,
                                        )? == LayoutStatus::Applied;
                                        vocab = ticket_tags::TagVocabulary::load(
                                            &workspace.connection,
                                        )?;
                                    }
                                    if conflicts > 0 {
                                        conflicted.push((kind, file));
                                    }
                                }
                                Err(Error::Remote(RemoteError::NotFound)) => {
                                    let (state, reason) = match missing_setup {
                                        Some(dependency) => {
                                            let reason = dependency.description();
                                            (UnreadableRecord::WaitingForSetup(dependency), reason)
                                        }
                                        None => (
                                            UnreadableRecord::WaitingForDependency,
                                            "Waiting for a record this file uses.",
                                        ),
                                    };
                                    workspace.skip(
                                        kind,
                                        &file,
                                        &Error::SyncFile(reason.into()),
                                        state,
                                        None,
                                    )?;
                                    known_local.mark_sync_file(kind, &file.key.id);
                                }
                                Err(error) if is_file_fault(&error) => {
                                    let state = if is_newer_file(&error, &text) {
                                        UnreadableRecord::Newer
                                    } else {
                                        UnreadableRecord::Invalid
                                    };
                                    workspace.skip(
                                        kind,
                                        &file,
                                        &error,
                                        state,
                                        collision.as_ref(),
                                    )?;
                                    known_local.mark_sync_file(kind, &file.key.id);
                                }
                                Err(error) => return Err(error),
                            }
                        }
                        PreparedDownload::Utf8Error { kind, file } => {
                            let error = Error::SyncFile("the file is not UTF-8 text".into());
                            workspace.skip(kind, &file, &error, UnreadableRecord::Invalid, None)?;
                            known_local.mark_sync_file(kind, &file.key.id);
                        }
                        PreparedDownload::WaitingForPages { kind, file } => {
                            workspace.skip(
                                kind,
                                &file,
                                &Error::SyncFile(
                                    "Waiting for the record's evidence history pages.".into(),
                                ),
                                UnreadableRecord::WaitingForDependency,
                                None,
                            )?;
                            known_local.mark_sync_file(kind, &file.key.id);
                        }
                        PreparedDownload::FileFault {
                            kind,
                            file,
                            text,
                            error,
                        } => {
                            let state = if is_newer_file(&error, &text) {
                                UnreadableRecord::Newer
                            } else {
                                UnreadableRecord::Invalid
                            };
                            workspace.skip(kind, &file, &error, state, None)?;
                            known_local.mark_sync_file(kind, &file.key.id);
                        }
                    }
                }
                if !pending_status_settle.is_empty() {
                    let settled = workspace.applying_incoming(None, |workspace| {
                        pending_status_settle.flush(&workspace.connection)
                    })?;
                    if settled {
                        known_local.invalidate_sync_files();
                    }
                }
                if check_automations {
                    crate::automations::switch_off_unfinished(&workspace.connection)?;
                }
                Ok(())
            })?;
        }
        for (kind, file) in conflicted {
            self.time_conflicts(remote, folder, kind, &file)?;
        }
        if let Some(error) = trailing_error {
            return Err(error);
        }
        Ok(())
    }

    /// Withdraw the fields in review that an edit on this device has since
    /// given the other value: nothing is left to decide.
    fn withdraw_agreed_conflicts(&mut self) -> Result<(), Error> {
        let has_conflicts: bool = self
            .connection
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM sync_conflicts)")?
            .query_row([], |row| row.get(0))?;
        if !has_conflicts {
            return Ok(());
        }
        let rows: Vec<(String, String, String, Option<String>)> = self
            .connection
            .prepare_cached(concat!(
                "SELECT kind, id, field, remote FROM sync_conflicts WHERE ",
                ticket_tags::applicable_conflict!(),
                " AND NOT (kind = 'note' AND field = 'author') ORDER BY kind, id, field",
            ))?
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if rows.is_empty() {
            return Ok(());
        }
        type ConflictFields = Vec<(String, Option<String>)>;
        let mut grouped: BTreeMap<(SyncKind, String), ConflictFields> = BTreeMap::new();
        for (kind_name, id, field, remote) in rows {
            if let Some(kind) = SyncKind::parse(&kind_name) {
                grouped.entry((kind, id)).or_default().push((field, remote));
            }
        }
        let mut withdrawn = false;
        let mut delete = self.connection.prepare_cached(
            "DELETE FROM sync_conflicts WHERE kind = ?1 AND id = ?2 AND field = ?3",
        )?;
        for ((kind, id), fields) in grouped {
            let mut record = match self.export_sync_record(kind, &id) {
                Ok(record) => record,
                Err(
                    Error::NotFound(_)
                    | Error::ProjectNotFound(_)
                    | Error::DocumentNotFound(_)
                    | Error::PlanNotFound(_)
                    | Error::NoteNotFound(_)
                    | Error::AutomationAgentNotFound(_)
                    | Error::AgentMemoryNotFound(_)
                    | Error::AutomationNotFound(_)
                    | Error::DiscussionNotFound(_),
                ) => continue,
                Err(error) => return Err(error),
            };
            if kind == SyncKind::Ticket
                && let Some(view) = local_view(
                    &self.connection,
                    kind,
                    &id,
                    &stored(&self.connection, kind, &id)?,
                    None,
                )?
            {
                copy_ticket_entries(&view, &mut record);
            }
            for (field, remote) in fields {
                if conflict_value(&self.connection, &record, &field)?.as_deref()
                    == from_json(remote)?.as_ref()
                {
                    delete.execute(params![name(kind), &id, field])?;
                    withdrawn = true;
                }
            }
            if kind == SyncKind::Note {
                drop_stray_names(&self.connection, &id)?;
            }
        }
        drop(delete);
        if withdrawn {
            touch(&self.connection)?;
        }
        Ok(())
    }

    /// Mark for upload every record whose synced file the listing does not
    /// hold. A missing file is never a deletion: if it is really gone the
    /// upload puts it back, and if the listing only left it out the write
    /// finds the file there and changes nothing.
    fn restore_unlisted(
        &mut self,
        listing: &[RemoteFile],
        held: &BTreeSet<RemoteKey>,
        synced_files: &SyncedFilesMap,
    ) -> Result<(), Error> {
        let listed: BTreeSet<(&str, &str)> = listing
            .iter()
            .map(|file| (file.key.kind.as_str(), file.key.id.as_str()))
            .collect();
        let unlisted: Vec<(SyncKind, &str)> = synced_files
            .iter()
            .flat_map(|(kind, by_id)| by_id.keys().map(move |id| (*kind, id.as_str())))
            .filter(|(kind, id)| {
                !listed.contains(&(name(*kind), *id))
                    && (held.is_empty() || !held.contains(&RemoteKey::new(remote_kind(*kind), *id)))
            })
            .collect();
        if unlisted.is_empty() {
            return Ok(());
        }
        // Without a version the upload creates the file, and a later listing
        // that holds it again is merged against the kept copy. A file that was
        // held back as one from a newer ticketd is gone too.
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            let mut reset = connection.prepare_cached(
                "UPDATE sync_files SET version = NULL, newer = 0 WHERE kind = ?1 AND id = ?2",
            )?;
            let mut dirty_items = Vec::with_capacity(unlisted.len());
            for (kind, id) in &unlisted {
                reset.execute(params![name(*kind), id])?;
                dirty_items.push((dirty_kind(*kind), *id));
            }
            drop(reset);
            super::capture::mark_dirty_many(connection, &dirty_items)?;
            for (kind, id) in &unlisted {
                withdraw_unreadable(connection, *kind, id)?;
            }
            Ok(())
        })
    }

    /// Note when the storage received the version the new conflicts came from.
    /// The time is for display only, so a storage that cannot give it now is
    /// not asked again and does not fail the run.
    fn time_conflicts(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        kind: SyncKind,
        file: &RemoteFile,
    ) -> Result<(), Error> {
        let modified = remote.revisions(folder, &file.key).ok().and_then(|all| {
            all.into_iter()
                .find(|revision| revision.version == file.version)
                .map(|revision| revision.modified)
        });
        self.connection.execute(
            "UPDATE sync_conflicts SET remote_changed_at = ?3 WHERE kind = ?1 AND id = ?2 AND remote_changed_at IS NULL",
            params![name(kind), file.key.id, modified],
        )?;
        Ok(())
    }

    /// Leave an unusable file alone and say so once. Its version is remembered so
    /// it is not read again, and a later local change replaces it.
    ///
    /// A file only a newer ticketd reads is different: it is never replaced
    /// from here, and it is read again after each launch of the app (see
    /// `begin_session`), so this desktop takes it once it is updated.
    /// A record waiting for another file is held from upload and retried every run.
    fn skip(
        &mut self,
        kind: SyncKind,
        file: &RemoteFile,
        error: &Error,
        state: UnreadableRecord,
        collision: Option<&CollisionHolder>,
    ) -> Result<(), Error> {
        let id = file.key.id.as_str();
        let transaction = crate::write_scope::begin_savepoint(&mut self.connection)?;
        let mut seen = stored(&transaction, kind, id)?;
        seen.newer = state != UnreadableRecord::Invalid;
        // Which file was last synced stays as it was: nothing of this one
        // was merged, so once corrected it is still compared with that one.
        if state != UnreadableRecord::WaitingForDependency {
            seen.version = Some(file.version.clone());
        }
        store(&transaction, kind, id, &seen)?;
        let reason = match error {
            Error::SyncFile(reason) => reason.clone(),
            error => error.to_string(),
        };
        let cause = if matches!(error, Error::SyncFileIdentityCollision) {
            identity_collision_cause(kind, id)
        } else {
            unreadable_cause(kind, file)
        };
        notify(
            &transaction,
            &cause,
            &SyncNoticeKind::UnreadableFile {
                path: format!("{}/{}", kind.table(), file.name),
                reason,
            },
        )?;
        // A collision hold lasts until the file can be merged. If the retry
        // could not validate it, wait for a new remote version.
        let holder = serde_json::to_string(&collision)
            .map_err(|error| Error::SyncFile(error.to_string()))?;
        transaction.execute(
            "UPDATE sync_notices SET notice = json_set(notice, '$.collision_holder', json(?2)) WHERE cause = ?1",
            params![identity_collision_cause(kind, id), holder],
        )?;
        if let UnreadableRecord::WaitingForSetup(dependency) = state {
            transaction.execute(
                "UPDATE sync_notices SET notice = json_set(notice, '$.setup_dependency', json(?2), '$.reason', ?3) WHERE cause = ?1",
                params![cause, serde_json::to_string(&dependency)?, dependency.description()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Merge one downloaded file into the Workspace and remember it as the
    /// last-synced copy. Returns how many fields newly need review.
    // Passes disjoint incoming record data and mutable merge accumulators across the applying_incoming boundary.
    #[allow(clippy::too_many_arguments)]
    fn merge_incoming(
        &mut self,
        kind: SyncKind,
        from: &RemoteFile,
        file: &str,
        arrived: &mut BTreeSet<String>,
        collision: &mut Option<CollisionHolder>,
        revision: IncomingRevision<'_>,
        mut merge_ctx: MergeIncomingContext<'_>,
    ) -> Result<usize, Error> {
        let id = from.key.id.as_str();
        let (mut remote, legacy_github_id) = SyncRecord::parse_with_legacy_github_id(file)?;
        if remote.kind != kind || remote.id != id {
            return Err(Error::SyncFile(
                "the file's kind and id do not match where it is stored".into(),
            ));
        }
        remote.validate_agent_command_policy()?;
        let device = device_of(file);
        let status_origin = status_origin_of(file);
        let vocab = merge_ctx.vocab;
        self.applying_incoming(device.as_deref(), |workspace| {
            // Whether this desktop has finished a run with this folder. A restore and a
            // disconnect forget that, along with every copy last synced.
            let synced_before: bool = match merge_ctx.synced_before {
                Some(synced) => synced,
                None => workspace
                    .connection
                    .prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM sync_state WHERE last_synced_at IS NOT NULL)",
                    )?
                    .query_row([], |row| row.get(0))?,
            };
            // A hand edit may name a ticket by its reference; records hold GUIDs.
            resolve_ticket_references(&workspace.connection, &mut remote)?;
            // Check the incoming URL before merge can substitute the local
            // one or preserve the conflicting URL for later review.
            source_holder(&workspace.connection, &remote, collision)?;
            let has_sync_file = merge_ctx
                .known_local
                .as_deref()
                .is_none_or(|known| known.has_sync_file(kind, id));
            let mut stored = if has_sync_file {
                stored(&workspace.connection, kind, id)?
            } else {
                Stored::default()
            };
            stored.newer = false;
            if stored
                .file
                .as_deref()
                .is_some_and(|known| known != from.file_id)
                && !made_no_earlier(&from.created, stored.file_created.as_deref())
            {
                stored.base = None;
            }
            // The listing's earlier kinds are applied, so a name that arrived in this
            // run is known.
            let named = resolve_ticket_names(
                &workspace.connection,
                &mut remote,
                stored.base.as_ref(),
                status_origin,
                merge_ctx.field_defs.as_deref_mut(),
            )?;
            if let Some(dependency) =
                crate::sync_files::missing_setup_definition(&workspace.connection, &remote)?
            {
                if let Some(missing) = merge_ctx.missing_setup.as_deref_mut() {
                    *missing = Some(dependency);
                }
                return Err(RemoteError::NotFound.into());
            }
            let waiting_for_attachment = kind == SyncKind::AttachmentTags
                && stored.wanted.is_some()
                && stored.applied.is_none();
            let mut projected = if ticket_tags::collection(kind).is_some() {
                let incoming = projected_copy(&workspace.connection, &remote, vocab)?;
                let base = if waiting_for_attachment {
                    // None of the earlier sidecar was visible when the local
                    // choice was made. Compare against the empty Assignment.
                    Some(ticket_tags::empty_attachment(id))
                } else {
                    stored
                        .base
                        .as_ref()
                        .map(|base| projected_copy(&workspace.connection, base, vocab))
                        .transpose()?
                };
                Some((incoming, base))
            } else {
                None
            };
            let known_absent = match merge_ctx.known_local.as_deref_mut() {
                Some(known) => known.contains(&workspace.connection, kind, id)? == Some(false),
                None => false,
            };
            let mut local = if known_absent {
                None
            } else {
                local_view(&workspace.connection, kind, id, &stored, vocab)?
            };
            if kind == SyncKind::Ticket
                && stored.base.is_none()
                && let Some(local) = &mut local
            {
                wait_for_status_again(&workspace.connection, local, &remote)?;
            }
            let mut deferred_assignment_base = None;
            if let (Some(local), Some((incoming, Some(base))), Some(previous_remote)) =
                (&mut local, &mut projected, &stored.base)
            {
                if !waiting_for_attachment
                    && !matches!(
                        revision,
                        IncomingRevision::Listed {
                            layout_confirmed: true
                        }
                    )
                    && ticket_tags::needs_confirmed_layout(
                        &workspace.connection,
                        &remote,
                        previous_remote,
                        base,
                        local,
                        vocab,
                    )?
                {
                    // Merge the other fields now, leaving the local assignments in place.
                    ticket_tags::copy_assignments(incoming, base);
                    deferred_assignment_base = Some(previous_remote);
                } else {
                    ticket_tags::align_pending_tag_aliases(
                        &workspace.connection,
                        base,
                        local,
                        incoming,
                        vocab,
                    )?;
                }
            }
            let (incoming, base) = projected
                .as_ref()
                .map_or((&remote, stored.base.as_ref()), |(incoming, base)| {
                    (incoming, base.as_ref())
                });
            let compatible_base = if stored.paged_evidence
                && !was_paged(file)
                && header_comment(file, EVIDENCE_WRITER_LINE).is_none()
                && let Some(base) = base
                && matches!(kind, SyncKind::Ticket | SyncKind::Plan)
            {
                // An inline writer that cannot read the paged head may never
                // have seen the evidence it omitted. Keep those items.
                let incoming_ids: BTreeSet<_> =
                    incoming.parts.iter().map(|part| part.id.as_str()).collect();
                let mut base = base.clone();
                base.parts.retain(|part| {
                    part.kind != SyncPartKind::Evidence || incoming_ids.contains(part.id.as_str())
                });
                Some(base)
            } else {
                None
            };
            let had_field_fence = kind == SyncKind::TicketField
                && local
                    .as_ref()
                    .is_some_and(|record| record.fields.contains_key(FIELD_PROMOTION_FENCE));
            let type_was_trashed = kind == SyncKind::TicketType
                && local.as_ref().is_some_and(|record| {
                    record.fields.get("trashed") == Some(&SyncValue::Flag(true))
                });
            let prior_status_policy = if kind == SyncKind::Project {
                local.as_ref().map(|record| (
                    record.fields.get(PROJECT_STATUS_SOURCE).cloned(),
                    record.fields.get("typed_tickets").cloned(),
                ))
            } else {
                None
            };
            let same_status_pair = |left: &Fields, right: &Fields| {
                STATUS_PAIR.into_iter().all(|field| left.get(field) == right.get(field))
            };
            let current_pair_matches_remote = local.as_ref()
                .is_some_and(|local| same_status_pair(&local.fields, &remote.fields));
            let local_visit = if kind == SyncKind::Ticket && current_pair_matches_remote
                && crate::workflows::outcomes::tracks_visit(&workspace.connection, &remote.fields)?
                && let Some(status) = crate::sync_files::text(&remote.fields, "status")
            {
                crate::workflows::outcomes::current_portable_visit(&workspace.connection, id, status)?
            } else {
                None
            };
            let (mut merged, mut conflicts) = match local {
                Some(mut local) => {
                    if legacy_github_id
                        .as_deref()
                        .is_some_and(|number| !legacy_github_site_matches(&local, &remote, number))
                    {
                        *collision = CollisionHolder::from_record(&local);
                        return Err(Error::SyncFileIdentityCollision);
                    }
                    // Two first changes to one Project made the same four statuses:
                    // what each desktop did to them is a change to how they started.
                    // After a restore or a reconnect the difference may be between an
                    // old value and a newer one, so it goes to review.
                    let first = if base.is_none() && synced_before {
                        match kind {
                            SyncKind::Workflow | SyncKind::ProjectStatus => {
                                crate::workflows::first_copy_record(&workspace.connection, id)?
                                    .or_else(|| crate::statuses::first_record(&local))
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    // Likewise a tag's color before its first appearance file was
                    // Neutral. A desktop that has not synced may hold an older color.
                    let neutral = SyncValue::Text(TicketTagColor::Neutral.as_str().into());
                    let assume_neutral =
                        synced_before || local.fields.get("color") == Some(&neutral);
                    if kind == SyncKind::WorkspaceInstructions {
                        align_guide_choice_after_synced_trash(
                            &workspace.connection, base, &mut local, incoming,
                        )?;
                    }
                    merge_records(
                        Some(&workspace.connection),
                        compatible_base.as_ref().or(base).or(first.as_ref()),
                        &local,
                        incoming,
                        assume_neutral,
                    )?
                }
                None => {
                    arrived.insert(id.to_owned());
                    let mut first = incoming.clone();
                    if kind == SyncKind::TicketFieldOption
                        && !first.fields.contains_key(FIELD_PROMOTION_FENCE)
                        && let Some(SyncValue::Text(field)) = first.fields.get("field")
                        && workspace
                            .connection
                            .prepare_cached(
                                "SELECT promotion_fence FROM ticket_fields WHERE id = ?1",
                            )?
                            .query_row([field], |row| row.get::<_, bool>(0))
                            .optional()?
                            .unwrap_or(false)
                    {
                        // Publish a new option under the same fence as its parent.
                        first
                            .fields
                            .insert(FIELD_PROMOTION_FENCE.into(), SyncValue::Flag(true));
                    }
                    (first, Vec::new())
                }
            };
            let guide_field = match kind {
                SyncKind::WorkspaceInstructions => Some(GUIDE_FIELD),
                SyncKind::Project => Some(PROJECT_GUIDE_FIELD),
                _ => None,
            };
            if stored.base.is_none()
                && let Some(field) = guide_field
                && merged.fields.get(field) == remote.fields.get(field)
            {
                clear_stale_guide_choice(&workspace.connection, &mut merged, field, |_| true)?;
            }
            // Two desktops can each import the same external issue before they
            // sync, as two tickets. Only one ticket may hold a source identity:
            // the one published from this Workspace keeps it over an import, then
            // the lower GUID, on every desktop, and the other becomes a Duplicate
            // of it without the source.
            let mut demoted = None;
            if let Some(holder) = source_holder(&workspace.connection, &merged, collision)? {
                let held: String = workspace.connection.query_row(
                    "SELECT origin FROM external_identities WHERE ticket_id = ?1",
                    [&holder],
                    |row| row.get(0),
                )?;
                let incoming = merged.fields.get("source_origin");
                let published = SyncValue::Text("published".into());
                let holder_keeps =
                    (held != "published", holder.as_str()) < (incoming != Some(&published), id);
                if holder_keeps {
                    duplicate_without_source(&mut merged, &holder);
                } else if let Some(mut other) =
                    find_record(&workspace.connection, SyncKind::Ticket, &holder)?
                {
                    // It gives the identity up before the incoming ticket takes it.
                    other.fields.retain(|name, _| !name.starts_with("source_"));
                    workspace.apply_sync_record(&other)?;
                    duplicate_without_source(&mut other, id);
                    demoted = Some(other);
                }
            }
            if let Some(dependency) =
                crate::sync_files::missing_setup_definition(&workspace.connection, &merged)?
            {
                if let Some(missing) = merge_ctx.missing_setup.as_deref_mut() {
                    *missing = Some(dependency);
                }
                return Err(RemoteError::NotFound.into());
            }
            let tracked_visit = kind == SyncKind::Ticket
                && crate::workflows::outcomes::tracks_visit(&workspace.connection, &merged.fields)?;
            let mut accepted_origin = status_origin.filter(|_| {
                kind == SyncKind::Ticket && same_status_pair(&merged.fields, &remote.fields)
            });
            if tracked_visit && let (Some(local), Some(remote)) = (local_visit.as_deref(), accepted_origin)
                && local != remote
            {
                if stored.status_origin.as_deref() == Some(remote) {
                    accepted_origin = None;
                } else if stored.status_origin.as_deref() != Some(local)
                    && !crate::workflow_runs::first_move_wins(&workspace.connection, id, local)?
                {
                    accepted_origin = None;
                    conflicts.push(Conflict {
                        field: STATUS_VISIT_CONFLICT.into(),
                        base: stored.status_origin.clone().map(SyncValue::Text),
                        local: Some(SyncValue::Text(local.into())),
                        remote: Some(SyncValue::Text(remote.into())),
                    });
                }
            }
            if !tracked_visit && !known_absent
                && let Some(origin) = accepted_origin
                && stored.status_origin.as_deref() != Some(origin)
                && let Some(kind @ ("In review" | "Done")) =
                    crate::sync_files::text(&merged.fields, "status")
            {
                crate::history::observe_synced_status(&workspace.connection, id, kind, origin)?;
            }
            let type_choices = if kind == SyncKind::TicketType
                && type_was_trashed != (merged.fields.get("trashed") == Some(&SyncValue::Flag(true)))
            {
                type_status_choices(&workspace.connection, id)?
            } else {
                Vec::new()
            };
            let missing = workspace.apply_sync_record_with_context(
                &merged,
                ApplyContext {
                    status_origin: accepted_origin,
                    deferred_link_targets: merge_ctx.deferred_link_targets,
                    vocab,
                    known_new: known_absent,
                    defer_automation_check: merge_ctx.defer_automation_check,
                },
            )?;
            if tracked_visit
                && let Some(origin) = accepted_origin
                && let Some(kind) = crate::sync_files::text(&merged.fields, "status")
            {
                crate::workflows::outcomes::observe_visit(
                    &workspace.connection, id, kind,
                    crate::sync_files::text(&merged.fields, PROJECT_STATUS), origin,
                )?;
            }
            if !type_choices.is_empty() {
                keep_type_status_choices(&workspace.connection, type_choices)?;
                if let Some(known) = merge_ctx.known_local.as_deref_mut() {
                    known.invalidate_sync_files();
                }
            }
            if kind != SyncKind::Project
                || (!known_absent && prior_status_policy.as_ref().is_some_and(|(source, typed)| {
                    source.as_ref() != merged.fields.get(PROJECT_STATUS_SOURCE)
                        || typed.as_ref() != merged.fields.get("typed_tickets")
                }))
            {
                if let Some(pending) = merge_ctx.deferred_status_settle {
                    pending.add(kind, id);
                } else if settle_statuses(&workspace.connection, kind, id)?
                    && let Some(known) = merge_ctx.known_local.as_deref_mut()
                {
                    known.invalidate_sync_files();
                }
            }
            if kind == SyncKind::TicketField
                && !had_field_fence
                && merged.fields.contains_key(FIELD_PROMOTION_FENCE)
            {
                // An option seen only by this receiver still needs a protected file.
                let connection = &workspace.connection;
                let option_ids: Vec<String> = {
                    let mut options = connection.prepare_cached(
                        "SELECT id FROM ticket_field_options WHERE field_id = ?1 AND promotion_fence = 0",
                    )?;
                    options
                        .query_map([id], |row| row.get(0))?
                        .collect::<Result<_, _>>()?
                };
                if !option_ids.is_empty() {
                    let items: Vec<(RecordKind, &str)> = option_ids
                        .iter()
                        .map(|option| (RecordKind::TicketFieldOption, option.as_str()))
                        .collect();
                    super::capture::mark_dirty_many(connection, &items)?;
                }
            }
            if let Some(other) = demoted {
                workspace.apply_sync_record(&other)?;
                mark_dirty(&workspace.connection, RecordKind::Ticket, &other.id)?;
            }
            let connection = &workspace.connection;
            // A removal that came with a record new to this desktop is old news
            // here: it is recorded as read.
            let noted = note_removals(connection, &merged, arrived.contains(id))?;
            // A field already in review is settled when the other side changed it
            // again without a new conflict, or when it now holds the other value.
            let waiting = {
                let mut statement = connection.prepare_cached(
                    "SELECT field, remote FROM sync_conflicts WHERE kind = ?1 AND id = ?2",
                )?;
                statement
                    .query_map(params![name(kind), id], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
            };
            let mut withdrawn = false;
            for (field, other) in waiting {
                if (kind == SyncKind::Note && field == "author")
                    || (deferred_assignment_base.is_some()
                        && ticket_tags::group_id(&field).is_some())
                    || conflicts.iter().any(|conflict| conflict.field == field)
                {
                    continue;
                }
                let obsolete_visit = field == STATUS_VISIT_CONFLICT
                    && (!tracked_visit
                        || !current_pair_matches_remote
                        || accepted_origin.map(|origin| SyncValue::Text(origin.into())) == from_json(other.clone())?);
                if field == STATUS_VISIT_CONFLICT && !obsolete_visit {
                    continue;
                }
                let replaced_by_policy = kind == SyncKind::AutomationAgent
                    && command_policy_field(&field)
                    && conflicts
                        .iter()
                        .any(|conflict| conflict.field == COMMAND_POLICY);
                let moved = match base {
                    Some(base) => conflict_value(connection, base, &field)?
                        != conflict_value(connection, incoming, &field)?,
                    None => false,
                };
                if obsolete_visit
                    || replaced_by_policy
                    || moved
                    || conflict_value(connection, &merged, &field)?.as_deref() == from_json(other)?.as_ref()
                {
                    connection
                        .prepare_cached(
                            "DELETE FROM sync_conflicts WHERE kind = ?1 AND id = ?2 AND field = ?3",
                        )?
                        .execute(params![name(kind), id, field])?;
                    withdrawn = true;
                }
            }
            let published = match revision {
                IncomingRevision::Listed { .. } => {
                    stored.status_origin = status_origin.map(str::to_owned);
                    stored.paged_evidence = was_paged(file);
                    stored.named = named;
                    if let Some(previous_remote) = deferred_assignment_base {
                        // The next pass can read this revision from the listing.
                        ticket_tags::copy_assignments(&mut remote, previous_remote);
                    }
                    remote
                }
                IncomingRevision::Displaced {
                    written,
                    written_origin,
                    written_paged,
                } => {
                    stored.status_origin = written_origin.map(str::to_owned);
                    stored.paged_evidence = written_paged;
                    stored.named = false;
                    if let Some(previous_remote) = deferred_assignment_base {
                        // The listing now holds our write. Keep the displaced
                        // assignments and their original basis in the same transaction.
                        store_displaced_tags(
                            connection,
                            kind,
                            id,
                            Some(&DisplacedTagAssignments {
                                base: ticket_tags::assignment_snapshot(previous_remote),
                                incoming: ticket_tags::assignment_snapshot(&remote),
                                device: device.clone(),
                            }),
                        )?;
                    }
                    clear_displaced_record(connection, kind, id)?;
                    written.clone()
                }
            };
            if deferred_assignment_base.is_none()
                || matches!(revision, IncomingRevision::Displaced { .. })
            {
                stored.version = Some(from.version.clone());
                stored.file = Some(from.file_id.clone());
                stored.file_created = Some(from.created.clone());
            }
            // What local changes remain shows as a difference from the remote copy.
            if merged != published
                || stored.named
                || matches!(revision, IncomingRevision::Displaced { .. })
            {
                mark_dirty(connection, dirty_kind(kind), id)?;
            }
            (stored.wanted, stored.applied) = pending_record(
                connection, &merged, Some(&published), missing.is_empty() && noted, vocab,
            )?;
            stored.base = Some(published);
            store(connection, kind, id, &stored)?;
            withdraw_unreadable(connection, kind, id)?;
            record_conflicts(connection, kind, id, device.as_deref(), &conflicts)?;
            if kind == SyncKind::Note {
                drop_stray_names(connection, id)?;
            }
            if withdrawn {
                touch(connection)?;
            }
            Ok(conflicts
                .iter()
                .filter(|conflict| !(kind == SyncKind::Note && conflict.field == "author"))
                .count())
        })
    }

    /// Apply again the records whose relationships waited for a record to arrive.
    // Attachment links and other relationships still use this pass; a status
    // alone is re-applied when its definition and the ticket's owner agree.
    fn retry_waiting(
        &mut self,
        arrived: &BTreeSet<String>,
        tickets_changed: &mut bool,
    ) -> Result<(), Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT kind, id FROM sync_files WHERE wanted IS NOT NULL ORDER BY kind, id",
        )?;
        let waiting = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let mut tag_assignments_waiting = BTreeMap::<_, BTreeSet<_>>::new();
        if !waiting.is_empty() {
            self.in_write_scope(|workspace| {
                let mut vocab = ticket_tags::TagVocabulary::load(&workspace.connection)?;
                for (kind, id) in waiting {
                    let Some(kind) = SyncKind::parse(&kind) else {
                        continue;
                    };
                    workspace.applying_incoming(None, |workspace| {
                        let connection = &workspace.connection;
                        let mut stored = stored(connection, kind, &id)?;
                        if still_waiting_for_status(connection, &stored)? {
                            return Ok(());
                        }
                        // A local layout edit while another layout waited is a real
                        // competing edit, even if the remote file did not change again.
                        if kind == SyncKind::TicketTagLayout
                            && let (Some(applied), Some(wanted), Some(local)) = (
                                &stored.applied,
                                &stored.wanted,
                                find_record(connection, kind, &id)?,
                            )
                        {
                            let (_, conflicts) = merge_records(
                                Some(connection),
                                Some(applied),
                                &local,
                                wanted,
                                true,
                            )?;
                            record_conflicts(connection, kind, &id, None, &conflicts)?;
                        }
                        // An Artifact whose Files had not arrived is not here at all yet.
                        let new_artifact = (kind == SyncKind::Artifact && stored.applied.is_none())
                            .then(|| stored.wanted.clone())
                            .flatten();
                        let Some(mut wanted) =
                            local_view(connection, kind, &id, &stored, Some(&vocab))?
                                .or(new_artifact)
                        else {
                            return Ok(());
                        };
                        if kind == SyncKind::AttachmentTags
                            && stored.applied.is_none()
                            && let Some(waiting) = &stored.wanted
                        {
                            let waiting = projected_copy(connection, waiting, Some(&vocab))?;
                            let (merged, conflicts) = merge_records(
                                Some(connection),
                                Some(&ticket_tags::empty_attachment(&id)),
                                &wanted,
                                &waiting,
                                true,
                            )?;
                            record_conflicts(connection, kind, &id, None, &conflicts)?;
                            wanted = merged;
                        }
                        if kind == SyncKind::Project
                            && clear_stale_guide_choice(
                                connection,
                                &mut wanted,
                                PROJECT_GUIDE_FIELD,
                                |guide| arrived.contains(guide),
                            )?
                        {
                            mark_dirty(connection, RecordKind::Project, &id)?;
                        }
                        let missing = workspace.apply_sync_record_with_context(
                            &wanted,
                            ApplyContext {
                                vocab: Some(&vocab),
                                ..ApplyContext::default()
                            },
                        )?;
                        if kind == SyncKind::Ticket {
                            *tickets_changed = true;
                        }
                        settle_statuses(&workspace.connection, kind, &id)?;
                        for target in &missing {
                            if let Some(item) = ticket_tags::waiting_target(&wanted, target) {
                                let candidates = ticket_tags::waiting_candidates(
                                    &workspace.connection,
                                    &wanted,
                                    target,
                                    Some(&vocab),
                                )?;
                                if !candidates.is_empty() {
                                    tag_assignments_waiting
                                        .entry(item)
                                        .or_default()
                                        .extend(candidates);
                                }
                            }
                        }
                        let noted =
                            note_removals(&workspace.connection, &wanted, arrived.contains(&id))?;
                        (stored.wanted, stored.applied) = pending_record(
                            &workspace.connection,
                            &wanted,
                            stored.base.as_ref(),
                            missing.is_empty() && noted,
                            Some(&vocab),
                        )?;
                        store(&workspace.connection, kind, &id, &stored)
                    })?;
                    if kind == SyncKind::TicketTagLayout {
                        vocab = ticket_tags::TagVocabulary::load(&workspace.connection)?;
                    }
                }
                Ok(())
            })?;
        }
        self.note_waiting_tag_assignments(&tag_assignments_waiting)
    }

    /// Reconcile the recovered choices once this pass has applied its layout.
    /// The actual uploaded version remains the ancestry for later downloads.
    fn retry_displaced_tag_assignments(&mut self) -> Result<(), Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT kind, id, displaced_tag_assignments FROM sync_files
             WHERE displaced_tag_assignments IS NOT NULL",
        )?;
        let waiting = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        if waiting.is_empty() {
            return Ok(());
        }
        self.in_write_scope(|workspace| {
            let vocab = ticket_tags::TagVocabulary::load(&workspace.connection)?;
            for (kind, id, text) in waiting {
                let Some(kind) = SyncKind::parse(&kind) else {
                    continue;
                };
                let revision: DisplacedTagAssignments = serde_json::from_str(&text)
                    .map_err(|error| Error::SyncFile(error.to_string()))?;
                workspace.applying_incoming(revision.device.as_deref(), |workspace| {
                    let mut saved = stored(&workspace.connection, kind, &id)?;
                    store_displaced_tags(&workspace.connection, kind, &id, None)?;
                    let Some(mut local) =
                        local_view(&workspace.connection, kind, &id, &saved, Some(&vocab))?
                    else {
                        return Ok(());
                    };
                    let mut base =
                        projected_copy(&workspace.connection, &revision.base, Some(&vocab))?;
                    let incoming =
                        projected_copy(&workspace.connection, &revision.incoming, Some(&vocab))?;
                    let mut choices = ticket_tags::assignment_snapshot(&local);
                    ticket_tags::align_pending_tag_aliases(
                        &workspace.connection,
                        &mut base,
                        &mut choices,
                        &incoming,
                        Some(&vocab),
                    )?;
                    let (merged, conflicts) = merge_records(
                        Some(&workspace.connection),
                        Some(&base),
                        &choices,
                        &incoming,
                        true,
                    )?;
                    ticket_tags::copy_assignments(&mut local, &merged);
                    let missing = workspace.apply_sync_record_with_context(
                        &local,
                        ApplyContext {
                            vocab: Some(&vocab),
                            ..ApplyContext::default()
                        },
                    )?;
                    let connection = &workspace.connection;
                    let noted = note_removals(connection, &local, false)?;
                    (saved.wanted, saved.applied) = pending_record(
                        connection,
                        &local,
                        saved.base.as_ref(),
                        missing.is_empty() && noted,
                        Some(&vocab),
                    )?;
                    record_conflicts(
                        connection,
                        kind,
                        &id,
                        revision.device.as_deref(),
                        &conflicts,
                    )?;
                    mark_dirty(connection, dirty_kind(kind), &id)?;
                    store(connection, kind, &id, &saved)
                })?;
            }
            Ok(())
        })
    }

    fn note_waiting_tag_assignments(
        &mut self,
        waiting: &BTreeMap<(SyncKind, String), BTreeSet<String>>,
    ) -> Result<(), Error> {
        if waiting.is_empty() {
            let has_notices: bool = self
                .connection
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM sync_notices WHERE cause >= 'tag-assignments:' AND cause < 'tag-assignments;')",
                )?
                .query_row([], |row| row.get(0))?;
            if !has_notices {
                return Ok(());
            }
        }
        let causes = waiting
            .keys()
            .map(|(kind, id)| {
                if *kind == SyncKind::Ticket {
                    format!("tag-assignments:{id}")
                } else {
                    format!("tag-assignments:{}:{id}", name(*kind))
                }
            })
            .collect::<Vec<_>>();
        let cleared = self
            .connection
            .prepare_cached(
                "DELETE FROM sync_notices WHERE cause >= 'tag-assignments:' AND cause < 'tag-assignments;'
                 AND cause NOT IN (SELECT value FROM json_each(?1))",
            )?
            .execute([serde_json::to_string(&causes)?])?;
        if cleared != 0 {
            touch(&self.connection)?;
        }
        for (((kind, id), candidates), cause) in waiting.iter().zip(causes) {
            let (reference, title) = match kind {
                SyncKind::Ticket => self.connection.query_row(
                    "SELECT reference, title FROM tickets WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?,
                SyncKind::Document | SyncKind::AttachmentTags => (
                    None,
                    self.connection.query_row(
                        if *kind == SyncKind::Document {
                            "SELECT COALESCE(title, '') FROM documents WHERE id = ?1"
                        } else {
                            "SELECT display_name FROM attachments WHERE id = ?1"
                        },
                        [id],
                        |row| row.get(0),
                    )?,
                ),
                _ => continue,
            };
            let notice = SyncNoticeKind::TagAssignmentsWaiting {
                reference,
                title,
                record_kind: *kind,
                record_id: id.clone(),
                candidates: candidates.iter().cloned().collect(),
            };
            let json = serde_json::to_string(&notice)?;
            let changed = self.connection.execute(
                concat!(
                    "UPDATE sync_notices SET notice = ?2, read = 0, timestamp = ",
                    sql_now!(),
                    "
                           WHERE cause = ?1 AND notice <> ?2"
                ),
                params![cause, json],
            )?;
            if changed != 0 {
                touch(&self.connection)?;
            }
            notify(&self.connection, &cause, &notice)?;
        }
        Ok(())
    }

    /// Remove the later edge of every dependency or parent loop that merging made.
    /// The removal is an ordinary change, so it uploads; every device holding the
    /// same edges removes the same ones.
    fn drop_loops(&mut self) -> Result<(), Error> {
        let edges = |connection: &Connection, sql: &str| -> Result<Vec<BlockedBy>, Error> {
            let mut statement = connection.prepare_cached(sql)?;
            let edges = statement
                .query_map([], |row| {
                    Ok(BlockedBy {
                        blocked: row.get(0)?,
                        blocker: row.get(1)?,
                        order: row.get(2)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            Ok(edges)
        };
        let dependencies = edges(
            &self.connection,
            "SELECT dependent_id, blocker_id, COALESCE(created_at, '') FROM dependencies",
        )?;
        let dep_loops = loop_edges(&dependencies);
        let parents = edges(
            &self.connection,
            "SELECT child_id, parent_id, '' FROM ticket_parents",
        )?;
        let parent_loops = loop_edges(&parents);
        if dep_loops.is_empty() && parent_loops.is_empty() {
            return Ok(());
        }
        let transaction = crate::write_scope::begin_savepoint(&mut self.connection)?;
        // The notice is also what the ticket's file carries the removal in, so
        // a desktop that only receives the repaired file records it as well.
        for edge in dep_loops {
            transaction.execute(
                "DELETE FROM dependencies WHERE dependent_id = ?1 AND blocker_id = ?2",
                params![edge.blocked, edge.blocker],
            )?;
            let item = format!("{} {}", edge.blocker, edge.order);
            note_removed(
                &transaction,
                "blocked_by_removed",
                &edge.blocked,
                item.trim_end(),
                false,
            )?;
        }
        // A parent link carries no time; the GUIDs alone order the links of a loop.
        for edge in parent_loops {
            transaction.execute(
                "DELETE FROM ticket_parents WHERE child_id = ?1",
                [&edge.blocked],
            )?;
            // Nothing in a parent link tells this removal from an earlier one of
            // the same link, made again on purpose since. A later one is
            // numbered: every desktop knows the earlier ones before it meets
            // the loop, so all of them give it the same number.
            let cause = format!("parent:{}:{}", edge.blocked, edge.blocker);
            let earlier: i64 = transaction
                .prepare_cached(
                    "SELECT COUNT(*) FROM sync_notices WHERE cause = ?1 OR (cause >= ?1 || ':' AND cause < ?1 || ';')",
                )?
                .query_row([&cause], |row| row.get(0))?;
            let item = match earlier {
                0 => edge.blocker.clone(),
                earlier => format!("{} {}", edge.blocker, earlier + 1),
            };
            note_removed(&transaction, "parent_removed", &edge.blocked, &item, false)?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn upload(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        device: &str,
        listed: &mut Listed<'_>,
        held: &BTreeSet<RemoteKey>,
        observe: &mut dyn FnMut(Option<SyncUploadProgress>),
    ) -> Result<usize, Error> {
        if clean_upload_watermark_matches(&self.connection, &self.clean_upload_watermark, folder)? {
            return Ok(0);
        }
        // What arrived may have deleted an Agent, or been taught to a deleted one.
        const GONE_AGENTS: &str =
            "agent_id IN (SELECT id FROM automation_agents WHERE trashed = 1)";
        let has_deleted_agent_memory: bool = self
            .connection
            .prepare_cached(&format!(
                "SELECT EXISTS(SELECT 1 FROM agent_memories WHERE forgotten = 0 AND {GONE_AGENTS})
                     OR EXISTS(SELECT 1 FROM agent_memory_suggestions WHERE {GONE_AGENTS})"
            ))?
            .query_row([], |row| row.get(0))?;
        if has_deleted_agent_memory {
            self.in_write_scope(|workspace| {
                crate::agent_memory::forget_deleted_agents(&workspace.connection)
            })?;
        }
        // A record that never synced uploads even if it predates change capture.
        let mut unsynced_items: Vec<(RecordKind, String)> = Vec::new();
        for kind in SyncKind::ALL {
            if kind == SyncKind::AttachmentTags {
                for id in ticket_tags::unsynced_attachment_ids(&self.connection)? {
                    unsynced_items.push((RecordKind::AttachmentTags, id));
                }
                continue;
            }
            if ticket_tags::is_vocabulary(kind) {
                if kind == SyncKind::TicketTagLayout {
                    let missing: bool = self
                        .connection
                        .prepare_cached(
                            "SELECT (EXISTS(SELECT 1 FROM ticket_tag_groups) OR EXISTS(SELECT 1 FROM ticket_tag_appearance))
                             AND NOT EXISTS(SELECT 1 FROM sync_files WHERE kind = 'ticket_tag_layout' AND id = ?1)
                             AND NOT EXISTS(SELECT 1 FROM sync_dirty WHERE kind = 'ticket_tag_layout' AND id = ?1)",
                        )?
                        .query_row([ticket_tags::LAYOUT_ID], |row| row.get(0))?;
                    if missing {
                        unsynced_items.push((
                            RecordKind::TicketTagLayout,
                            ticket_tags::LAYOUT_ID.to_owned(),
                        ));
                    }
                } else {
                    let ids: Vec<String> = self
                        .connection
                        .prepare_cached(
                            "SELECT id FROM ticket_tag_definitions
                             WHERE (group_id IS NOT NULL OR color <> 'neutral' OR description IS NOT NULL OR icon IS NOT NULL)
                               AND NOT EXISTS (SELECT 1 FROM sync_files WHERE kind = 'ticket_tag_appearance' AND id = ticket_tag_definitions.id)
                               AND NOT EXISTS (SELECT 1 FROM sync_dirty WHERE kind = 'ticket_tag_appearance' AND id = ticket_tag_definitions.id)
                             ORDER BY id",
                        )?
                        .query_map([], |row| row.get(0))?
                        .collect::<Result<_, _>>()?;
                    for id in ids {
                        unsynced_items.push((dirty_kind(kind), id));
                    }
                }
                continue;
            }
            if kind == SyncKind::RecordOrigin {
                let mut statement = self.connection.prepare_cached(
                    "SELECT o.id FROM record_origins o
                      WHERE NOT EXISTS (SELECT 1 FROM sync_files sf WHERE sf.kind = 'record_origin' AND sf.id = o.id)
                        AND NOT EXISTS (SELECT 1 FROM sync_dirty sd WHERE sd.kind = 'record_origin' AND sd.id = o.id)
                        AND (o.kind NOT IN ('attachment', 'attachment_link')
                             OR EXISTS (SELECT 1 FROM attachments a WHERE a.id = o.record_id AND a.kind = 'local_snapshot'))",
                )?;
                let unsynced = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                for id in unsynced {
                    unsynced_items.push((RecordKind::RecordOrigin, id));
                }
                continue;
            }
            // Every desktop creates its own Scratchpad, so it has nothing to send
            // until it has groups to name.
            // There is no portable change to send from a Workspace that has
            // never chosen a guide and has never seen the setting file.
            let changed = match kind {
                SyncKind::WorkspaceInstructions => {
                    "AND (t.active_guide_id IS NOT NULL OR t.trashed_guide_id IS NOT NULL)"
                }
                SyncKind::Board => {
                    concat!(
                        "AND (t.id != '",
                        "6b0b1d5e-93a4-4b5f-9a0e-2f4f3f0c7a11",
                        "' OR t.groups != '[]')"
                    )
                }
                _ => "",
            };
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT t.id FROM {} t WHERE NOT EXISTS (SELECT 1 FROM sync_files sf WHERE sf.kind = ?1 AND sf.id = t.id) AND NOT EXISTS (SELECT 1 FROM sync_dirty sd WHERE sd.kind = ?1 AND sd.id = t.id) {changed}",
                kind.scan_table()
            ))?;
            let unsynced = statement
                .query_map([name(kind)], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for id in unsynced {
                unsynced_items.push((dirty_kind(kind), id));
            }
        }
        if !unsynced_items.is_empty() {
            self.in_write_scope(|workspace| {
                let refs: Vec<(RecordKind, &str)> = unsynced_items
                    .iter()
                    .map(|(kind, id)| (*kind, id.as_str()))
                    .collect();
                super::capture::mark_dirty_many(&workspace.connection, &refs)
            })?;
        }
        let mut cohort: Vec<_> = self
            .dirty_records()?
            .into_iter()
            .filter_map(|dirty| {
                SyncKind::ALL
                    .into_iter()
                    .find(|kind| dirty_kind(*kind) == dirty.kind)
                    .map(|kind| (kind, dirty))
            })
            .filter(|(kind, dirty)| {
                held.is_empty() || !held.contains(&RemoteKey::new(remote_kind(*kind), &dirty.id))
            })
            .collect();
        let total = cohort.len();
        if total == 0 {
            if !has_deleted_agent_memory && unsynced_items.is_empty() && held.is_empty() {
                record_clean_upload_watermark(
                    &self.connection,
                    &mut self.clean_upload_watermark,
                    folder,
                )?;
            }
            return Ok(0);
        }
        cohort.sort_by_key(|(kind, _)| UploadStage::of(*kind));
        let mut held_membership = MembershipHold::Changed(BTreeSet::new());
        if cohort
            .iter()
            .any(|(kind, _)| ticket_tags::collection(*kind).is_some())
        {
            if listed.layout == Some(LayoutStatus::Unreadable) {
                held_membership = MembershipHold::Unconfirmed;
            } else {
                let layout = stored(
                    &self.connection,
                    SyncKind::TicketTagLayout,
                    ticket_tags::LAYOUT_ID,
                )?;
                if listed.layout == Some(LayoutStatus::Pending) || layout.wanted.is_some() {
                    held_membership = MembershipHold::Changed(ticket_tags::unpublished_membership(
                        &self.connection,
                        layout.base.as_ref(),
                    )?);
                }
            }
        }
        let collisions: std::collections::HashSet<String> = self
            .connection
            .prepare_cached(
                "SELECT cause FROM sync_notices WHERE cause >= 'identity-collision:' AND cause < 'identity-collision;'",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut vocab = ticket_tags::TagVocabulary::load(&self.connection)?;
        observe(Some(SyncUploadProgress { done: 0, total }));
        let result = (|| {
            let mut uploaded = 0;
            let mut tracker = UploadTracker {
                done: 0,
                total,
                observe: &mut *observe,
            };
            let mut parallel_batch = Vec::new();
            for (kind, dirty) in cohort {
                if UploadStage::of(kind) != UploadStage::Records {
                    if !parallel_batch.is_empty() {
                        uploaded += self.upload_parallel_batch(
                            remote,
                            folder,
                            device,
                            std::mem::take(&mut parallel_batch),
                            &mut held_membership,
                            &collisions,
                            &vocab,
                            &mut tracker,
                        )?;
                    }
                    // Every payload is in the storage before the file that names it.
                    if kind == SyncKind::Artifact {
                        let payloads = match listed.payloads.as_mut() {
                            Some(payloads) => payloads,
                            None => {
                                let built = match listed.manifest {
                                    Some(manifest) => {
                                        super::artifacts::stored_payloads_from_manifest(
                                            manifest,
                                            &listed.attachment_files,
                                        )
                                    }
                                    None => super::artifacts::stored_payloads(
                                        self,
                                        &listed.attachment_files,
                                    )?,
                                };
                                listed.payloads.insert(built)
                            }
                        };
                        if !super::artifacts::upload_payloads(
                            self, remote, folder, &dirty.id, payloads,
                        )? {
                            tracker.step();
                            continue;
                        }
                    }
                    let upload = self.upload_record(
                        remote,
                        folder,
                        device,
                        kind,
                        &dirty,
                        &mut held_membership,
                        &collisions,
                        &vocab,
                    )?;
                    if kind == SyncKind::TicketTagLayout {
                        vocab = ticket_tags::TagVocabulary::load(&self.connection)?;
                    }
                    tracker.step();
                    if matches!(upload, RecordUpload::Written) {
                        uploaded += 1;
                    }
                } else {
                    parallel_batch.push((kind, dirty));
                    if parallel_batch.len() >= transfers::BATCH {
                        uploaded += self.upload_parallel_batch(
                            remote,
                            folder,
                            device,
                            std::mem::take(&mut parallel_batch),
                            &mut held_membership,
                            &collisions,
                            &vocab,
                            &mut tracker,
                        )?;
                    }
                }
            }
            if !parallel_batch.is_empty() {
                uploaded += self.upload_parallel_batch(
                    remote,
                    folder,
                    device,
                    parallel_batch,
                    &mut held_membership,
                    &collisions,
                    &vocab,
                    &mut tracker,
                )?;
            }
            Ok(uploaded)
        })();
        observe(None);
        result
    }

    fn flush_pending_uploads(
        &mut self,
        pending: &mut Vec<(SyncKind, DirtyRecord, DisplacedRecord)>,
        tracker: &mut UploadTracker<'_>,
        uploaded: &mut usize,
    ) -> Result<(), Error> {
        if pending.is_empty() {
            return Ok(());
        }
        let items = std::mem::take(pending);
        let count = items.len();
        self.in_write_scope(|workspace| {
            for (kind, dirty, record) in items {
                let connection = &workspace.connection;
                note_replaced(connection, kind, &dirty.id)?;
                withdraw_oversized(connection, kind, &dirty.id)?;
                store_written(connection, record)?;
                // False when the record changed during the upload: it stays pending.
                workspace.clear_dirty(&dirty)?;
            }
            Ok(())
        })?;
        for _ in 0..count {
            tracker.step();
        }
        *uploaded += count;
        Ok(())
    }

    // Shares disjoint per-run upload context (remote, folder, vocabulary, collision set, tracker) across the worker wave.
    #[allow(clippy::too_many_arguments)]
    fn upload_parallel_batch(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        device: &str,
        batch: Vec<(SyncKind, DirtyRecord)>,
        held_membership: &mut MembershipHold,
        collisions: &std::collections::HashSet<String>,
        vocab: &ticket_tags::TagVocabulary,
        tracker: &mut UploadTracker<'_>,
    ) -> Result<usize, Error> {
        let mut prepared = Vec::new();
        let mut label_cache = UploadLabelCache::default();
        for (kind, dirty) in batch {
            match self.prepare_upload(
                device,
                kind,
                &dirty,
                held_membership,
                collisions,
                vocab,
                Some(&mut label_cache),
            )? {
                PreparedUpload::Skipped => tracker.step(),
                PreparedUpload::Ready(mut payload) => {
                    if kind == SyncKind::Automation && !remote.capabilities().conditional_writes {
                        self.record_automation_upload(&mut payload)?;
                    }
                    prepared.push((dirty, payload));
                }
            }
        }
        if prepared.is_empty() {
            return Ok(0);
        }
        if prepared.len() == 1 {
            let Some((dirty, payload)) = prepared.pop() else {
                return Ok(0);
            };
            let outcome = execute_remote_upload(remote, folder, &payload)?;
            let upload = self.commit_remote_upload(
                remote,
                folder,
                &dirty,
                payload,
                outcome,
                held_membership,
            )?;
            tracker.step();
            return Ok(usize::from(matches!(upload, RecordUpload::Written)));
        }
        // Match `transfers::run_batch`'s 4-worker `sync_channel(0)` backpressure while
        // coalescing already-completed trivial uploads into one SQLite transaction per
        // non-blocking drain wave (so a slow sibling never delays committing finished ones).
        const UPLOAD_WORKERS: usize = 4;
        let workers = UPLOAD_WORKERS.min(prepared.len());
        let waiting = std::sync::Mutex::new(prepared.into_iter());
        let queue = || {
            waiting
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        };
        let next = || queue().next();
        let stop = || queue().by_ref().for_each(drop);
        let run = tracing::Span::current();
        let (results, finished) = std::sync::mpsc::sync_channel(0);
        let mut uploaded = 0;
        let mut pending: Vec<(SyncKind, DirtyRecord, DisplacedRecord)> = Vec::new();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let results = results.clone();
                let (next, stop, run) = (&next, &stop, &run);
                scope.spawn(move || {
                    let _entered = run.enter();
                    while let Some((dirty, payload)) = next() {
                        let result = execute_remote_upload(remote, folder, &payload);
                        if result.is_err() {
                            stop();
                        }
                        if results.send((dirty, payload, result)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(results);
            let mut outcome = Ok(());
            while let Ok(first) = finished.recv() {
                let mut ready = vec![first];
                while let Ok(more) = finished.try_recv() {
                    ready.push(more);
                }
                for (dirty, payload, result) in ready {
                    let done = match result {
                        Ok(RemoteUploadOutcome::Written {
                            file,
                            replaced: Ok(None),
                            written_paged,
                        }) if payload.kind != SyncKind::TicketTagLayout => {
                            let UploadPayload {
                                kind, local, text, ..
                            } = *payload;
                            pending.push((
                                kind,
                                dirty,
                                DisplacedRecord {
                                    root: None,
                                    recovery: None,
                                    unconfirmed: None,
                                    published: *file,
                                    written: local,
                                    written_origin: status_origin_of(&text).map(str::to_owned),
                                    written_paged,
                                },
                            ));
                            Ok(())
                        }
                        other => {
                            let flushed =
                                self.flush_pending_uploads(&mut pending, tracker, &mut uploaded);
                            if flushed.is_err() {
                                stop();
                            }
                            outcome = outcome.and(flushed);
                            match other {
                                Ok(upload_outcome) => self
                                    .commit_remote_upload(
                                        remote,
                                        folder,
                                        &dirty,
                                        payload,
                                        upload_outcome,
                                        held_membership,
                                    )
                                    .map(|upload| {
                                        tracker.step();
                                        uploaded +=
                                            usize::from(matches!(upload, RecordUpload::Written));
                                    }),
                                Err(error) => Err(error),
                            }
                        }
                    };
                    if done.is_err() {
                        stop();
                    }
                    outcome = outcome.and(done);
                }
                let flushed = self.flush_pending_uploads(&mut pending, tracker, &mut uploaded);
                if flushed.is_err() {
                    stop();
                }
                outcome = outcome.and(flushed);
            }
            outcome
        })?;
        Ok(uploaded)
    }

    // Passes disjoint per-run upload context alongside the single dirty record being uploaded.
    #[allow(clippy::too_many_arguments)]
    fn upload_record(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        device: &str,
        kind: SyncKind,
        dirty: &DirtyRecord,
        held_membership: &mut MembershipHold,
        collisions: &std::collections::HashSet<String>,
        vocab: &ticket_tags::TagVocabulary,
    ) -> Result<RecordUpload, Error> {
        let PreparedUpload::Ready(payload) = self.prepare_upload(
            device,
            kind,
            dirty,
            held_membership,
            collisions,
            vocab,
            None,
        )?
        else {
            return Ok(RecordUpload::Skipped);
        };
        let outcome = execute_remote_upload(remote, folder, &payload)?;
        self.commit_remote_upload(remote, folder, dirty, payload, outcome, held_membership)
    }

    // Passes disjoint per-run upload context plus the optional batch label cache before network I/O.
    #[allow(clippy::too_many_arguments)]
    fn prepare_upload(
        &mut self,
        device: &str,
        kind: SyncKind,
        dirty: &DirtyRecord,
        held_membership: &mut MembershipHold,
        collisions: &std::collections::HashSet<String>,
        vocab: &ticket_tags::TagVocabulary,
        mut label_cache: Option<&mut UploadLabelCache>,
    ) -> Result<PreparedUpload, Error> {
        let stored = stored(&self.connection, kind, &dirty.id)?;
        if stored.newer
            || (ticket_tags::collection(kind).is_some() && stored.has_displaced_tags)
            || (!collisions.is_empty()
                && collisions.contains(&identity_collision_cause(kind, &dirty.id)))
            || (kind == SyncKind::TicketTagLayout && stored.wanted.is_some())
        {
            return Ok(PreparedUpload::Skipped);
        }
        let Some(local) = local_view(&self.connection, kind, &dirty.id, &stored, Some(vocab))?
        else {
            withdraw_oversized(&self.connection, kind, &dirty.id)?;
            self.clear_dirty(dirty)?;
            return Ok(PreparedUpload::Skipped);
        };
        if matches!(
            kind,
            SyncKind::Ticket | SyncKind::ProjectStatus | SyncKind::Automation
        ) {
            let pending = stored
                .wanted
                .as_ref()
                .map(|wanted| crate::sync_files::missing_setup_definition(&self.connection, wanted))
                .transpose()?
                .flatten();
            if pending.is_some()
                || crate::sync_files::missing_setup_definition(&self.connection, &local)?.is_some()
            {
                return Ok(PreparedUpload::Skipped);
            }
        }
        // The managed manifest publishes the identity before any assignments.
        if kind == SyncKind::AttachmentTags
            && !self
                .connection
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM sync_attachments WHERE id = ?1 AND version IS NOT NULL)",
                )?
                .query_row([&dirty.id], |row| row.get::<_, bool>(0))?
        {
            return Ok(PreparedUpload::Skipped);
        }
        if ticket_tags::collection(kind).is_some()
            && (held_membership.holds(&local)
                || stored
                    .base
                    .as_ref()
                    .is_some_and(|base| held_membership.holds(base)))
        {
            return Ok(PreparedUpload::Skipped);
        }
        // Marks over-report; only a real difference is worth a write. A file
        // that is gone from the storage (no version) is always written.
        let same_contents = match &stored.base {
            Some(base)
                if ticket_tags::collection(kind).is_some()
                    && base.fields.contains_key(ticket_tags::GROUP_VALUES) =>
            {
                // A new Workspace has no historical memberships to project.
                // Rewrite the stored group fields after a layout move.
                ticket_tags::same_group_values(base, &local)
                    && projected_copy(&self.connection, base, Some(vocab))? == local
            }
            Some(base) => base == &local,
            None => false,
        };
        let tracked_visit = kind == SyncKind::Ticket
            && crate::workflows::outcomes::tracks_visit(&self.connection, &local.fields)?;
        let status_origin = match (kind, local.fields.get("status")) {
            (SyncKind::Ticket, Some(SyncValue::Text(status))) if tracked_visit => {
                crate::workflows::outcomes::current_portable_visit(
                    &self.connection,
                    &local.id,
                    status,
                )?
            }
            (SyncKind::Ticket, Some(SyncValue::Text(status))) => {
                crate::history::current_status_origin(&self.connection, &local.id, status)?
            }
            _ => None,
        };
        let new_review_origin = (tracked_visit
            || crate::sync_files::text(&local.fields, "status") == Some("In review"))
            && status_origin != stored.status_origin;
        if stored.version.is_some() && same_contents && !stored.named && !new_review_origin {
            withdraw_oversized(&self.connection, kind, &dirty.id)?;
            self.clear_dirty(dirty)?;
            return Ok(PreparedUpload::Skipped);
        }
        if ticket_tags::has_ambiguous_choices(&self.connection, &local, Some(vocab))? {
            return Ok(PreparedUpload::Skipped);
        }
        let (text, ticket_format) =
            self.sync_file_text_and_ticket_format_cached(&local, label_cache.as_deref_mut())?;
        let text = with_header_comments(&text, device, status_origin.as_deref(), kind);
        let page_evidence_history = if text.len() as u64 > MAX_FILE_BYTES
            && let Some(without_history) = record_pages::without_evidence_history(&local)
        {
            with_header_comments(
                &self
                    .sync_file_text_and_ticket_format_cached(&without_history, label_cache)?
                    .0,
                device,
                status_origin.as_deref(),
                kind,
            )
            .len() as u64
                <= MAX_FILE_BYTES
        } else {
            false
        };
        // A file the other desktops would skip is not written: the record
        // waits here, and the person is told, until it is short enough.
        if text.len() as u64 > MAX_FILE_BYTES && !page_evidence_history {
            self.notify_oversized(kind, dirty, &local, &stored, held_membership)?;
            return Ok(PreparedUpload::Skipped);
        }
        Ok(PreparedUpload::Ready(Box::new(UploadPayload {
            kind,
            id: dirty.id.clone(),
            display_name: local.display_name(),
            stored,
            local,
            text,
            ticket_format,
            page_evidence_history,
            has_upload_receipt: false,
        })))
    }

    /// Record the exact attempted update before Drive can change its head.
    fn record_automation_upload(&self, payload: &mut UploadPayload) -> Result<(), Error> {
        let (Some(version), Some(file_id)) = (&payload.stored.version, &payload.stored.file) else {
            return Ok(());
        };
        let Some(first_line) = payload.text.find('\n') else {
            return Ok(());
        };
        payload.text.insert_str(
            first_line + 1,
            &format!("{AUTOMATION_UPLOAD_MARKER}{}\n", Uuid::new_v4()),
        );
        if payload.text.len() as u64 > MAX_FILE_BYTES {
            return Ok(());
        }
        payload.has_upload_receipt = true;
        store_displaced_record(
            &self.connection,
            &DisplacedRecord {
                root: None,
                recovery: None,
                unconfirmed: Some(Sha256::digest(payload.text.as_bytes()).into()),
                published: RemoteFile {
                    key: RemoteKey::new(RemoteKind::Automation, &payload.id),
                    name: payload.display_name.clone(),
                    version: version.clone(),
                    size: payload.text.len() as u64,
                    file_id: file_id.clone(),
                    created: payload.stored.file_created.clone().unwrap_or_default(),
                },
                written: payload.local.clone(),
                written_origin: None,
                written_paged: false,
            },
        )
    }

    fn notify_oversized(
        &mut self,
        kind: SyncKind,
        dirty: &DirtyRecord,
        local: &SyncRecord,
        stored: &Stored,
        held_membership: &mut MembershipHold,
    ) -> Result<(), Error> {
        notify(
            &self.connection,
            &format!("oversized:{}:{}", name(kind), dirty.id),
            &SyncNoticeKind::OversizedRecord {
                path: format!("{}/{}", kind.table(), local.display_name()),
                reason: format!(
                    "larger than {} MiB, the most a record's file may be",
                    MAX_FILE_BYTES / (1024 * 1024)
                ),
            },
        )?;
        if kind == SyncKind::TicketTagLayout
            && let MembershipHold::Changed(held) = held_membership
        {
            held.extend(ticket_tags::unpublished_membership(
                &self.connection,
                stored.base.as_ref(),
            )?);
        }
        Ok(())
    }

    fn commit_remote_upload(
        &mut self,
        remote: &dyn RemoteStorage,
        folder: &str,
        dirty: &DirtyRecord,
        payload: Box<UploadPayload>,
        outcome: RemoteUploadOutcome,
        held_membership: &mut MembershipHold,
    ) -> Result<RecordUpload, Error> {
        let UploadPayload {
            kind,
            stored,
            local,
            text,
            ..
        } = *payload;
        match outcome {
            RemoteUploadOutcome::Oversized => {
                self.notify_oversized(kind, dirty, &local, &stored, held_membership)?;
                Ok(RecordUpload::Skipped)
            }
            RemoteUploadOutcome::Written {
                file,
                replaced,
                written_paged,
            } => {
                let (root, found) = match replaced {
                    Ok(root) => (root, Ok(())),
                    Err(error) => (None, Err(error)),
                };
                if root.is_none() && found.is_ok() {
                    let record = DisplacedRecord {
                        root: None,
                        recovery: None,
                        unconfirmed: None,
                        published: *file,
                        written: local,
                        written_origin: status_origin_of(&text).map(str::to_owned),
                        written_paged,
                    };
                    if kind == SyncKind::TicketTagLayout {
                        *held_membership =
                            MembershipHold::Changed(ticket_tags::unpublished_membership(
                                &self.connection,
                                Some(&record.written),
                            )?);
                    }
                    self.in_write_scope(|workspace| {
                        let connection = &workspace.connection;
                        note_replaced(connection, kind, &dirty.id)?;
                        withdraw_oversized(connection, kind, &dirty.id)?;
                        store_written(connection, record)?;
                        // False when the record changed during the upload: it stays pending.
                        workspace.clear_dirty(dirty)?;
                        Ok(())
                    })?;
                    return Ok(RecordUpload::Written);
                }
                self.in_write_scope(|workspace| {
                    let connection = &workspace.connection;
                    note_replaced(connection, kind, &dirty.id)?;
                    withdraw_oversized(connection, kind, &dirty.id)?;
                    Ok(())
                })?;
                let mut record = DisplacedRecord {
                    root,
                    recovery: None,
                    unconfirmed: None,
                    published: *file,
                    written: local,
                    written_origin: status_origin_of(&text).map(str::to_owned),
                    written_paged,
                };
                let merged =
                    match found.and_then(|()| self.merge_displaced(remote, folder, &mut record)) {
                        Ok(merged) => merged,
                        Err(error) if is_file_fault(&error) => DisplacedMerge::Absent,
                        // The file is stored, so the next run goes on from here.
                        Err(error) => {
                            self.in_write_scope(|workspace| {
                                store_displaced_record(&workspace.connection, &record)
                            })?;
                            return match error {
                                // Another file needed by the displaced record has not arrived.
                                Error::Remote(RemoteError::NotFound) => Ok(RecordUpload::Written),
                                error => Err(error),
                            };
                        }
                    };
                if kind == SyncKind::TicketTagLayout {
                    *held_membership =
                        MembershipHold::Changed(ticket_tags::unpublished_membership(
                            &self.connection,
                            Some(&record.written),
                        )?);
                }
                if matches!(merged, DisplacedMerge::Absent) {
                    self.in_write_scope(|workspace| {
                        let connection = &workspace.connection;
                        let displaced = record.root.is_some();
                        store_written(connection, record)?;
                        if displaced {
                            return mark_dirty(connection, dirty.kind, &dirty.id);
                        }
                        // False when the record changed during the upload: it stays pending.
                        workspace.clear_dirty(dirty)?;
                        Ok(())
                    })?;
                }
                Ok(RecordUpload::Written)
            }
            RemoteUploadOutcome::PreconditionFailed { current } => {
                // Changed elsewhere since the download: the next run merges it first.
                if kind == SyncKind::TicketTagLayout {
                    let key = RemoteKey::new(remote_kind(kind), dirty.id.clone());
                    let layout = match current {
                        Some(file) => winning_layout(remote, folder, &key, &file)?,
                        None => None,
                    };
                    *held_membership = if let Some(layout) = layout {
                        MembershipHold::Changed(ticket_tags::unpublished_membership(
                            &self.connection,
                            Some(&layout),
                        )?)
                    } else {
                        // The layout could have changed the membership of any tag.
                        MembershipHold::Unconfirmed
                    };
                }
                Ok(RecordUpload::Skipped)
            }
        }
    }

    /// The records that need review, most recently detected first.
    pub fn sync_conflicts(&self) -> Result<Vec<SyncConflict>, Error> {
        let mut statement = self.connection.prepare(concat!(
            "SELECT kind, id FROM sync_conflicts WHERE ",
            ticket_tags::applicable_conflict!(),
            " GROUP BY kind, id ORDER BY MAX(detected_at) DESC, id",
        ))?;
        let records = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut conflicts = Vec::new();
        for (kind, id) in records {
            if let Some(kind) = SyncKind::parse(&kind) {
                match self.sync_conflict(kind, &id) {
                    Ok(conflict) => conflicts.push(conflict),
                    Err(Error::NotFound(_)) => continue,
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(conflicts)
    }

    /// One record's conflicting fields with both values, for the comparison.
    pub fn sync_conflict(&self, kind: SyncKind, id: &str) -> Result<SyncConflict, Error> {
        let mut record = self.export_sync_record(kind, id)?;
        // What this desktop means to hold includes the entries it cannot store yet.
        if kind == SyncKind::Ticket
            && let Some(view) = local_view(
                &self.connection,
                kind,
                id,
                &stored(&self.connection, kind, id)?,
                None,
            )?
        {
            copy_ticket_entries(&view, &mut record);
        }
        let mut statement = self.connection.prepare_cached(concat!(
            "SELECT field, base, remote, remote_device, detected_at, read, remote_changed_at FROM sync_conflicts WHERE kind = ?1 AND id = ?2 AND ",
            ticket_tags::applicable_conflict!(),
            // `NOTE_NAME`, which `concat!` cannot take.
            " AND NOT (kind = 'note' AND field = 'author') ORDER BY field",
        ))?;
        let rows = statement
            .query_map(params![name(kind), id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, bool>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if rows.is_empty() {
            return Err(Error::NotFound(format!("conflict on {} {id}", name(kind))));
        }
        let read = rows.iter().all(|row| row.5);
        let detected_at = rows
            .iter()
            .map(|row| row.4.clone())
            .max()
            .unwrap_or_default();
        // Version history is the only record of when a field changed here; read once per record.
        let mut local_changed_by_field: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        {
            let mut version_stmt = self.connection.prepare_cached(
                "SELECT changed, replaced_at FROM record_versions WHERE kind = ?1 AND record_id = ?2 AND device IS NULL",
            )?;
            let mut version_rows = version_stmt.query(params![name(kind), id])?;
            while let Some(row) = version_rows.next()? {
                let changed: String = row.get(0)?;
                let replaced_at: String = row.get(1)?;
                for token in changed.split(' ') {
                    if token.is_empty() {
                        continue;
                    }
                    match local_changed_by_field.get_mut(token) {
                        Some(existing) if replaced_at > *existing => {
                            *existing = replaced_at.clone()
                        }
                        Some(_) => {}
                        None => {
                            local_changed_by_field.insert(token.to_owned(), replaced_at.clone());
                        }
                    }
                }
            }
        }
        let mut fields = Vec::with_capacity(rows.len());
        for (field, base, remote, remote_device, detected_at, _, remote_changed_at) in rows {
            let local_changed_at = local_changed_by_field.remove(&field);
            let local = if field == STATUS_VISIT_CONFLICT {
                crate::workflows::outcomes::current_portable_visit(
                    &self.connection,
                    id,
                    crate::sync_files::text(&record.fields, "status").unwrap_or_default(),
                )?
                .map(SyncValue::Text)
            } else {
                conflict_value(&self.connection, &record, &field)?.map(Cow::into_owned)
            };
            fields.push(SyncConflictField {
                local,
                local_changed_at,
                remote_changed_at,
                field,
                base: from_json(base)?,
                remote: from_json(remote)?,
                remote_device,
                detected_at,
            });
        }
        let text = |field: &str| match record.fields.get(field) {
            Some(SyncValue::Text(text)) => Some(text.clone()),
            _ => None,
        };
        Ok(SyncConflict {
            kind,
            id: id.to_owned(),
            reference: text("ref"),
            title: match kind {
                SyncKind::TicketTagLayout => "Ticket tag groups".into(),
                SyncKind::WorkspaceInstructions => "Workflow guide".into(),
                SyncKind::RecordOrigin => "Record origin".into(),
                SyncKind::Artifact => {
                    crate::artifacts::grouping::sync::title(&self.connection, id)?
                }
                SyncKind::Discussion => "Discussion".into(),
                SyncKind::TodayTodo => "To-do".into(),
                SyncKind::TodayTick => "To-do tick".into(),
                SyncKind::ReviewDecision => "Review decision".into(),
                SyncKind::PlanReview => "Plan review".into(),
                SyncKind::ProjectField => self.connection.query_row(
                    "SELECT f.name FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
                      WHERE p.id = ?1",
                    [id],
                    |row| row.get(0),
                )?,
                SyncKind::AttachmentTags => self.connection.query_row(
                    "SELECT display_name FROM attachments WHERE id = ?1",
                    [id],
                    |row| row.get(0),
                )?,
                SyncKind::Note => text("body")
                    .and_then(|body| body.lines().next().map(str::to_owned))
                    .unwrap_or_default(),
                _ => text("title").or_else(|| text("name")).unwrap_or_default(),
            },
            detected_at,
            read,
            fields,
        })
    }

    /// Settle conflicting fields of a record: keep the local value, take the
    /// remote one, or save an edited value. The result is an ordinary change
    /// that uploads on the next run; fields not named stay in review. Nothing
    /// is applied, and [`Error::SyncReviewChanged`] returned, when a field is
    /// no longer in review or its other value is not the one that was shown.
    pub fn resolve_sync_conflict(
        &mut self,
        kind: SyncKind,
        id: &str,
        resolutions: &[SyncResolution],
    ) -> Result<(), Error> {
        // CLI/desktop writes already have a write scope. Keep the direct
        // workflow atomic too, including the pending snapshots and review rows.
        self.in_write_scope(|workspace| workspace.apply_sync_resolution(kind, id, resolutions))
    }

    fn apply_sync_resolution(
        &mut self,
        kind: SyncKind,
        id: &str,
        resolutions: &[SyncResolution],
    ) -> Result<(), Error> {
        let conflict = match self.sync_conflict(kind, id) {
            Err(Error::NotFound(_)) => return Err(Error::SyncReviewChanged),
            conflict => conflict?,
        };
        let mut stored = stored(&self.connection, kind, id)?;
        let mut record = local_view(&self.connection, kind, id, &stored, None)?
            .ok_or_else(|| Error::NotFound(format!("{} {id}", name(kind))))?;
        if kind == SyncKind::Document
            && let Some(project_id) = self.show_document(id)?.project_id
        {
            crate::projects::ensure_active(&self.connection, &project_id)?;
        }
        let local_grant = unrestricted_harness(&record.fields).map(str::to_owned);
        let mut remote_grant = None;
        let evidence_before: Vec<_> = record
            .parts
            .iter()
            .filter(|part| {
                part.kind == SyncPartKind::Evidence
                    && resolutions.iter().any(|resolution| {
                        resolution.field.split_once(':').is_some_and(|(id, field)| {
                            id == part.id
                                && (field == "agent" || EVIDENCE_CONTENT_FIELDS.contains(&field))
                        })
                    })
            })
            .cloned()
            .collect();
        let mut chosen_status_origin = None;
        for resolution in resolutions {
            let field = conflict
                .fields
                .iter()
                .find(|field| field.field == resolution.field)
                .filter(|field| field.detected_at == resolution.detected_at)
                .ok_or(Error::SyncReviewChanged)?;
            if kind == SyncKind::Project && field.field == PROJECT_GUIDE_FIELD {
                crate::projects::ensure_active(&self.connection, id)?;
            }
            if kind == SyncKind::Ticket && field.field == STATUS_VISIT_CONFLICT {
                match &resolution.choice {
                    SyncChoice::Local => {}
                    SyncChoice::Remote => {
                        let Some(SyncValue::Text(origin)) = &field.remote else {
                            return Err(Error::SyncReviewChanged);
                        };
                        chosen_status_origin = Some(origin.clone());
                    }
                    SyncChoice::Edited(_) => return Err(Error::SyncReviewChanged),
                }
                continue;
            }
            match &resolution.choice {
                SyncChoice::Local if kind == SyncKind::TicketTagLayout => {
                    set_at(&mut record, &field.field, field.local.clone());
                }
                SyncChoice::Local => {}
                SyncChoice::Remote
                    if kind == SyncKind::AutomationAgent && field.field == COMMAND_POLICY =>
                {
                    apply_command_policy(&mut record.fields, field.remote.as_ref())?;
                    remote_grant = unrestricted_harness(&record.fields).map(str::to_owned);
                }
                SyncChoice::Remote
                    if kind == SyncKind::Ticket
                        && field.field == classification::CLASSIFICATION =>
                {
                    classification::Vocabulary::load(&self.connection)?
                        .apply_resolution(&mut record.fields, field.remote.as_ref())?;
                }
                SyncChoice::Remote if kind == SyncKind::Ticket && field.field == "status" => {
                    apply_status(&mut record.fields, field.remote.as_ref())?;
                    chosen_status_origin.clone_from(&stored.status_origin);
                }
                SyncChoice::Remote => {
                    set_at(&mut record, &field.field, field.remote.clone());
                }
                SyncChoice::Edited(_)
                    if (kind == SyncKind::AutomationAgent && field.field == COMMAND_POLICY)
                        || (kind == SyncKind::Discussion
                            && matches!(
                                field.field.as_str(),
                                "anchor" | "pinned" | "original_pin" | "resolved_at"
                            ))
                        || field.field == classification::CLASSIFICATION
                        || field.ticket_tag_group_id().is_some()
                        || ticket_tags::is_vocabulary(kind)
                        || matches!(
                            (kind, field.field.as_str()),
                            (SyncKind::Document, "project" | "instruction_mode")
                                | (SyncKind::Project, PROJECT_GUIDE_FIELD)
                        ) =>
                {
                    return Err(Error::SyncReviewChanged);
                }
                // A kind typed in place of both names no Project status.
                SyncChoice::Edited(value)
                    if kind == SyncKind::Ticket
                        && field.field == "status"
                        && record.fields.get("status") != Some(&SyncValue::Text(value.clone())) =>
                {
                    apply_status(&mut record.fields, Some(&SyncValue::Text(value.clone())))?;
                }
                SyncChoice::Edited(value) => {
                    set_at(
                        &mut record,
                        &field.field,
                        Some(SyncValue::Text(value.clone())),
                    );
                }
            }
        }
        for previous in &evidence_before {
            if let Some(current) = record.parts.iter_mut().find(|part| part.id == previous.id) {
                archive_displaced_evidence(current, previous)?;
            }
        }
        if kind == SyncKind::Note
            && let Some(resolution) = resolutions.iter().find(|r| r.field == "body")
        {
            let ours = conflict.fields.iter().find(|field| field.field == "body");
            let ours = ours.and_then(|field| field.local.as_ref());
            self.name_chosen_text(&mut record, resolution, ours)?;
        }
        if kind == SyncKind::Document {
            reconcile_document_scope(&mut record.fields);
            if let Some(SyncValue::Text(project_id)) = record.fields.get("project") {
                match crate::projects::ensure_active(&self.connection, project_id) {
                    // A remotely chosen scope can still be waiting for its Project file.
                    Ok(_) | Err(Error::ProjectNotFound(_)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        // Per-field conflicts left by an older reader can combine permission
        // flags from different desktops. An unrestricted grant needs one owner.
        if kind == SyncKind::AutomationAgent
            && let Some(grant) = unrestricted_harness(&record.fields)
            && local_grant.as_deref() != Some(grant)
            && remote_grant.as_deref() != Some(grant)
        {
            return Err(Error::SyncFile(
                "Open the Automation agent to explicitly allow any command for this harness."
                    .into(),
            ));
        }
        // The other computer's step has the visit its move gave it, not the one this
        // computer last uploaded.
        if kind == SyncKind::Ticket
            && resolutions.iter().any(|resolution| {
                matches!(resolution.choice, SyncChoice::Remote)
                    && matches!(resolution.field.as_str(), "status" | "project_status")
            })
            && let Some(status) = crate::sync_files::text(&record.fields, "status")
            && let Some(origin) = crate::workflow_runs::move_into(
                &self.connection,
                id,
                status,
                crate::sync_files::text(&record.fields, PROJECT_STATUS),
            )?
        {
            chosen_status_origin = Some(origin);
        }
        let missing = self.apply_sync_record_with_context(
            &record,
            ApplyContext {
                status_origin: chosen_status_origin.as_deref(),
                ..ApplyContext::default()
            },
        )?;
        if kind == SyncKind::Ticket
            && crate::workflows::outcomes::tracks_visit(&self.connection, &record.fields)?
            && let Some(status) = crate::sync_files::text(&record.fields, "status")
        {
            if let Some(origin) = chosen_status_origin.as_deref() {
                crate::workflows::outcomes::observe_visit(
                    &self.connection,
                    id,
                    status,
                    crate::sync_files::text(&record.fields, PROJECT_STATUS),
                    origin,
                )?;
            }
            mark_dirty(&self.connection, RecordKind::Ticket, id)?;
        }

        if matches!(
            kind,
            SyncKind::Project | SyncKind::ProjectStatus | SyncKind::TicketType | SyncKind::Workflow
        ) {
            // Publish the chosen record and reconcile affected tickets as incoming data.
            self.applying_incoming(None, |workspace| {
                settle_statuses(&workspace.connection, kind, id)
            })?;
        }
        if !missing.is_empty() || stored.wanted.is_some() {
            // A chosen value that names a record which has not arrived is kept
            // and applied when the record does, and uploads as chosen meanwhile.
            (stored.wanted, stored.applied) = if missing.is_empty() {
                (None, None)
            } else {
                (Some(record), find_record(&self.connection, kind, id)?)
            };
            store(&self.connection, kind, id, &stored)?;
            mark_dirty(&self.connection, dirty_kind(kind), id)?;
        }
        for resolution in resolutions {
            self.connection.execute(
                "DELETE FROM sync_conflicts WHERE kind = ?1 AND id = ?2 AND field = ?3",
                params![name(kind), id, resolution.field],
            )?;
        }
        if kind == SyncKind::Note {
            drop_stray_names(&self.connection, id)?;
        }
        touch(&self.connection)
    }

    /// The text a review settled on takes the name of who wrote it: the other
    /// side's words its name, new words none.
    fn name_chosen_text(
        &self,
        record: &mut SyncRecord,
        body: &SyncResolution,
        // The conflict's own local text: the note itself may be in Trash or withdrawn.
        ours: Option<&SyncValue>,
    ) -> Result<(), Error> {
        let (other, name): (Option<String>, Option<String>) = self.connection.query_row(
            &format!(
                "SELECT (SELECT remote FROM sync_conflicts
                         WHERE kind = 'note' AND id = ?1 AND field = 'body'),
                        (SELECT remote FROM sync_conflicts WHERE {NOTE_NAME} AND id = ?1)"
            ),
            [&record.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let name = match &body.choice {
            SyncChoice::Local => return Ok(()),
            SyncChoice::Remote => from_json(name)?,
            SyncChoice::Edited(text) => {
                let text = Some(SyncValue::Text(text.clone()));
                if from_json(other)? == text {
                    from_json(name)?
                } else if ours == text.as_ref() {
                    // Unchanged from the local words, they keep their name.
                    return Ok(());
                } else {
                    None
                }
            }
        };
        set_at(record, "author", name);
        Ok(())
    }

    /// What sync did that needs no decision, newest first.
    pub fn sync_notices(&self) -> Result<Vec<SyncNotice>, Error> {
        let mut statement = self.connection.prepare_cached(
            "SELECT id, timestamp, read, notice, cause FROM sync_notices ORDER BY timestamp DESC, rowid DESC",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let ticket_ids: Vec<&str> = rows
            .iter()
            .filter_map(|(_, _, _, _, cause)| ticket_file_of(cause))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let mut references: HashMap<String, String> = HashMap::with_capacity(ticket_ids.len());
        if !ticket_ids.is_empty() {
            let ids_json = serde_json::to_string(&ticket_ids)?;
            let mut stmt = self.connection.prepare_cached(
                "SELECT id, reference FROM tickets WHERE id IN (SELECT value FROM json_each(?1))",
            )?;
            let mut cursor = stmt.query([&ids_json])?;
            while let Some(row) = cursor.next()? {
                references.insert(row.get(0)?, row.get(1)?);
            }
        }
        rows.into_iter()
            .map(|(id, timestamp, read, notice, cause)| {
                let ticket_reference =
                    ticket_file_of(&cause).and_then(|ticket| references.get(ticket).cloned());
                Ok(SyncNotice {
                    id,
                    timestamp,
                    read,
                    ticket_reference,
                    notice: serde_json::from_str(&notice)
                        .map_err(|error| Error::SyncFile(error.to_string()))?,
                })
            })
            .collect()
    }

    /// Mark notices (by notice id) and records in review (by GUID) read or unread.
    /// Read state stays on this device.
    pub fn set_sync_read(&mut self, ids: &[String], read: bool) -> Result<(), Error> {
        crate::write_scope::run(&self.connection, |tx| {
            if !ids.is_empty() {
                let ids_json = serde_json::to_string(ids)?;
                tx.prepare_cached(
                    "UPDATE sync_notices SET read = ?2
                     WHERE id IN (SELECT value FROM json_each(?1))",
                )?
                .execute(params![&ids_json, read])?;
                tx.prepare_cached(concat!(
                    "UPDATE sync_conflicts SET read = ?2
                     WHERE id IN (SELECT value FROM json_each(?1)) AND ",
                    ticket_tags::applicable_conflict!(),
                ))?
                .execute(params![&ids_json, read])?;
            }
            touch(tx)
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // A record that fails to parse must fail the test.

    use super::*;

    const ID: &str = "0f3a7c2e-1b0d-4c5e-8f21-6a9b4d2c7e10";
    const TEXT: &str = "field_10000000-0000-4000-8000-000000000001";
    const CHOICES: &str = "field_60000000-0000-4000-8000-000000000006";

    fn ticket(values: &[(&str, SyncValue)]) -> SyncRecord {
        SyncRecord {
            kind: SyncKind::Ticket,
            id: ID.into(),
            fields: values
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect(),
            parts: Vec::new(),
        }
    }

    // The merge needs no desktops: both sides and the last-synced copy are made here.
    #[test]
    fn each_entry_merges_on_its_own_and_several_choices_combine() {
        let text = |value: &str| SyncValue::Text(value.into());
        let set = |values: &[&str]| SyncValue::Set(values.iter().map(|v| (*v).into()).collect());
        let number = |value: &str| SyncValue::Number(value.into());
        let base = ticket(&[
            (TEXT, text("Draft")),
            (CHOICES, set(&["a"])),
            ("assigned_agent", text("one")),
        ]);
        let local = ticket(&[
            (TEXT, text("Mine")),
            (CHOICES, set(&["a", "b"])),
            ("assigned_agent", text("one")),
        ]);
        let remote = ticket(&[
            (TEXT, text("Theirs")),
            (CHOICES, set(&["a", "c"])),
            ("assigned_agent", text("two")),
            ("field_20000000-0000-4000-8000-000000000002", number("12.5")),
        ]);

        let (merged, conflicts) = merge_records(None, Some(&base), &local, &remote, true).unwrap();

        assert_eq!(merged.fields[TEXT], text("Mine"));
        assert_eq!(merged.fields[CHOICES], set(&["a", "b", "c"]));
        assert_eq!(merged.fields["assigned_agent"], text("two"));
        assert_eq!(
            merged.fields["field_20000000-0000-4000-8000-000000000002"],
            number("12.5")
        );
        assert_eq!(
            conflicts
                .iter()
                .map(|conflict| conflict.field.as_str())
                .collect::<Vec<_>>(),
            [TEXT]
        );
    }

    #[test]
    fn the_status_a_duplicate_returns_to_keeps_its_project_status() {
        let text = |value: &str| SyncValue::Text(value.into());
        let restoring = |status: &str, project_status: Option<&str>| {
            let mut record = ticket(&[
                ("status", text("Duplicate")),
                ("duplicate_restore", text(status)),
            ]);
            if let Some(id) = project_status {
                record
                    .fields
                    .insert(DUPLICATE_RESTORE_PROJECT_STATUS.into(), text(id));
            }
            record
        };
        let (local, remote) = (restoring("Todo", Some("z")), restoring("In review", None));

        // Every desktop keeps the same one of the two, without review.
        for (ours, theirs) in [(&local, &remote), (&remote, &local)] {
            let (merged, conflicts) = merge_records(None, None, ours, theirs, true).unwrap();
            assert_eq!(merged.fields, local.fields);
            assert_eq!(conflicts, []);
        }
    }
}
