//! Attempts: a version handed over part by part while people can follow it (ADR 0062).
//!
//! An attempt is this desktop's own record. It is never an Artifact version, and sync and
//! portable export leave it out. Its new contents sit in managed File folders that get no
//! File row until the attempt is finished, so nothing lists, syncs or expires them.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek},
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use uuid::Uuid;

mod combine;
mod combine_whole;
mod design_commands;
mod design_faults;
mod design_look;
mod new_design;
mod working_copy;
pub use combine::{ArtifactCombined, ArtifactCombinedSave};
pub(crate) use design_commands::DESIGN_TOOL_HINT;
pub use design_commands::{
    DESIGN_TOOL, DesignAnswer, DesignAsked, DesignCommand, DesignComment, DesignOpened,
    DesignOutcome, DesignPartFound, DesignPartPage, DesignQuestionExchange, DesignReplied,
    DesignSaved, DesignScreenFile, DesignVersion, design_part,
};
pub use design_faults::{DesignFault, DesignFaultKind, DrawnPage, design_faults};
pub use design_look::{DesignLook, DesignLookPages, DesignLookScreen, DesignLooked, DesignSeen};
pub use new_design::DesignNew;
pub(crate) use working_copy::replaced_zip;
pub use working_copy::{DesignCopy, DesignCopySkip, has_design_copy};

type VerifiedAttemptMembers = (Vec<Result<(), Error>>, HashMap<String, Attachment>);

use super::{
    ARTIFACT_DESIGN_MEMBER, Artifact, ArtifactDesign, ArtifactDesignStatus, ArtifactMember,
    ArtifactSave, ArtifactSaveStatus, ArtifactSource, ArtifactStart, ArtifactType, ArtifactVersion,
    ArtifactViewFile, NewArtifactMember, PENDING_MARKER, Staged, artifact_type, commit_member,
    design, insert_artifact, insert_version, invalid, json_column, locator, name_members,
    next_number, normalize_note, normalize_summary, one_line, path_digest, read_artifact,
    set_current, version_key,
};
use crate::{
    Attachment, AttachmentKind, AttachmentPurgeState, Error, RecordOrigin, Workspace,
    attachment_revisions, attachments, backup, backup_archive,
    format::{ChangeToken::Moves, Table, named::Migration},
    provenance, write_scope,
};

/// Marks a File folder that only an attempt holds, so upload recovery leaves it alone.
const ATTEMPT_MARKER: &str = ".ticketd-artifact-attempt";
const UNIT_LIMIT: usize = 40;
/// The part of a type that is counted rather than named.
const COUNTED_PART: &str = "";
/// The part that holds what an imported canvas became, until screens are handed over.
/// No screen's ID holds a '*'.
const CONVERTED_PART: &str = "*canvas";

/// The turn that was writing when the person stopped an unfinished version, so that the
/// same turn cannot take it up again.
pub(super) const ATTEMPT_STOPS: Migration = Migration {
    id: "artifacts.attempt_stops",
    requires: &["artifacts.attempts"],
    apply: |tx| Ok(tx.execute_batch("ALTER TABLE artifact_attempts ADD COLUMN stopped_turn TEXT")?),
    tables: &[],
};

pub(super) const ATTEMPTS: Migration = Migration {
    id: "artifacts.attempts",
    requires: &["artifacts.versions"],
    apply: |tx| {
        tx.execute_batch(
            "CREATE TABLE artifact_attempts (
                id TEXT NOT NULL PRIMARY KEY,
                -- Null for an Artifact that the finished attempt will create.
                artifact_id TEXT,
                title TEXT NOT NULL,
                summary TEXT,
                type TEXT NOT NULL,
                starting_version_id TEXT,
                number INTEGER NOT NULL,
                design TEXT,
                unit TEXT,
                total INTEGER,
                done INTEGER NOT NULL DEFAULT 0,
                primary_member TEXT,
                note TEXT,
                origin TEXT NOT NULL,
                chat_id TEXT,
                last_activity_at TEXT NOT NULL,
                state TEXT NOT NULL,
                reason TEXT,
                error TEXT,
                -- The failure kind of `error`, so interfaces choose their own words.
                error_code TEXT,
                pending TEXT,
                version_id TEXT
            );
            CREATE INDEX artifact_attempts_by_artifact ON artifact_attempts(artifact_id);
            CREATE TABLE artifact_attempt_files (
                attempt_id TEXT NOT NULL REFERENCES artifact_attempts(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                role TEXT NOT NULL,
                attachment_id TEXT NOT NULL,
                revision_id TEXT NOT NULL,
                payload_id TEXT NOT NULL,
                filename TEXT NOT NULL,
                size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
                sha256 TEXT NOT NULL,
                PRIMARY KEY (attempt_id, name)
            );
            CREATE INDEX artifact_attempt_files_by_file
                ON artifact_attempt_files(attachment_id, payload_id);
            CREATE TABLE artifact_attempt_parts (
                attempt_id TEXT NOT NULL REFERENCES artifact_attempts(id) ON DELETE CASCADE,
                part TEXT NOT NULL,
                name TEXT NOT NULL,
                PRIMARY KEY (attempt_id, part, name)
            );",
        )?;
        Ok(())
    },
    tables: &[
        Table::omitted(
            "artifact_attempts",
            "unfinished work of this desktop",
            Moves,
        ),
        Table::omitted(
            "artifact_attempt_files",
            "unfinished work of this desktop",
            Moves,
        ),
        Table::omitted(
            "artifact_attempt_parts",
            "unfinished work of this desktop",
            Moves,
        ),
    ],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactAttemptState {
    Writing,
    /// Keeps its delivered parts and can be continued.
    Unfinished,
    /// It became the version `version_id`.
    Finished,
}

/// Why an attempt is unfinished.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactAttemptReason {
    Stopped,
    ChatEnded,
    /// `error` says what failed.
    SaveFailed,
    /// Nothing arrived for 10 minutes.
    Quiet,
    /// The Workspace was restored or copied while it was being written.
    Restored,
}

impl ArtifactAttemptReason {
    fn told(self) -> &'static str {
        match self {
            Self::Stopped => "was stopped",
            Self::ChatEnded => "ended with its Chat",
            Self::SaveFailed => "could not be saved",
            Self::Quiet => "was quiet for 10 minutes",
            Self::Restored => "was interrupted by a restore",
        }
    }
}

/// One attempt without its contents.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactAttempt {
    pub id: String,
    /// Absent while the attempt would create a new Artifact.
    pub artifact_id: Option<String>,
    pub title: String,
    pub artifact_type: ArtifactType,
    /// The display number reserved for its version.
    pub number: u32,
    pub starting_version_id: Option<String>,
    pub state: ArtifactAttemptState,
    pub reason: Option<ArtifactAttemptReason>,
    pub error: Option<String>,
    /// The failure kind of a failed save, such as `disk_full`.
    pub error_code: Option<String>,
    /// The one line its version will keep.
    pub note: Option<String>,
    /// Who is writing; absent when nobody said.
    pub agent: Option<String>,
    pub chat_id: Option<String>,
    pub started_at: String,
    pub last_activity_at: String,
    /// Screens of a Design, or the counted total; 0 when nothing was declared.
    pub planned: u32,
    pub done: u32,
    /// What `done` counts for a type other than Design, such as pages.
    pub unit: Option<String>,
    /// The planned screens not handed over yet.
    pub missing: Vec<String>,
    /// The version a finished attempt became.
    pub version_id: Option<String>,
}

/// One planned or delivered part of a Design attempt.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactAttemptPart {
    pub screen: design::DesignScreen,
    pub delivered: bool,
    /// The names of its Files.
    pub files: Vec<String>,
}

/// One attempt with what has arrived.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactAttemptDetail {
    #[serde(flatten)]
    pub attempt: ArtifactAttempt,
    /// The declared screens in order; empty for other types.
    pub parts: Vec<ArtifactAttemptPart>,
    pub files: Vec<ArtifactViewFile>,
    /// The declared list of a Design, including screens that have not arrived.
    pub design: Option<ArtifactDesign>,
    /// The Chat writing it, while that Chat still exists.
    pub chat: Option<crate::ArtifactOriginChat>,
}

/// What an attempt writes.
#[derive(Debug, Clone, Serialize)]
pub enum ArtifactAttemptTarget {
    Artifact {
        artifact_id: String,
        /// The current version the writer saw; current when omitted.
        expected_version_id: Option<String>,
    },
    New {
        title: String,
        summary: Option<String>,
        artifact_type: ArtifactType,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct NewArtifactAttempt {
    pub target: ArtifactAttemptTarget,
    /// The `ticketd-design.json` that declares a Design's screens.
    pub design: Option<PathBuf>,
    pub unit: Option<String>,
    pub total: Option<u32>,
    /// The member that opens first; a Design's first screen when omitted.
    pub primary: Option<String>,
    pub note: Option<String>,
    pub agent: Option<String>,
}

/// One hand over: the complete set of Files of one screen, or of the whole deliverable.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtifactAttemptAdd {
    /// The screen ID of a Design; none for other types.
    pub screen: Option<String>,
    pub members: Vec<NewArtifactMember>,
    /// How far a counted type has come.
    pub done: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtifactAttemptFinish {
    /// The current version to save onto; the starting version when omitted.
    pub expected_version_id: Option<String>,
    /// Make a separate alternative from the starting version instead.
    pub alternative: bool,
    /// The alternative's title; the Artifact's when omitted.
    pub title: Option<String>,
    /// The member that opens first, when the attempt did not name one or names another.
    #[serde(default)]
    pub primary: Option<String>,
    pub agent: Option<String>,
    /// Save the combined result the person looked at, onto the version above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combined: Option<ArtifactCombinedSave>,
}

/// The operation a failed save left to do again.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Pending {
    Add(ArtifactAttemptAdd),
    Finish(ArtifactAttemptFinish),
}

/// Who an attempt is started for by a Design command.
struct SessionStart<'a> {
    chat_id: &'a str,
    version_id: &'a str,
}

struct Record {
    attempt: ArtifactAttempt,
    summary: Option<String>,
    design: Option<ArtifactDesign>,
    total: Option<u32>,
    primary: Option<String>,
}

/// New contents on their way into an attempt.
struct Incoming {
    member: ArtifactMember,
    folder: Option<TempDir>,
    /// A revision of a File that must be recorded in the history.
    existing: bool,
}

enum AttemptCheck {
    Registered(Result<Attachment, Error>),
    Unregistered,
}

type PreparedExisting = Result<(Attachment, attachment_revisions::Revision), Error>;
type SnapshotResult = Result<Attachment, Error>;

enum HoldJob<'a> {
    Path {
        name: String,
        role: String,
        path: &'a Path,
        candidates: Vec<(&'a ArtifactMember, AttemptCheck)>,
    },
    File {
        name: String,
        role: String,
        id: &'a str,
        prepared: Box<PreparedExisting>,
    },
    Member {
        name: String,
        role: String,
        kept: Result<(&'a ArtifactMember, SnapshotResult), Error>,
    },
}

fn verify_attempt_check(
    root: &Path,
    canonical_root: Result<&Path, &crate::attachment_previews::SnapshotFailure>,
    member: &ArtifactMember,
    check: AttemptCheck,
) -> Result<(), Error> {
    match check {
        AttemptCheck::Registered(snapshot) => {
            super::verify_member_under(canonical_root, snapshot, member)
        }
        AttemptCheck::Unregistered => {
            let missing = |reason: String| {
                invalid(format!(
                    "member '{}' is unavailable: {reason}",
                    member.known_as()
                ))
            };
            let path = root.join(locator(
                &member.file_id,
                &member.payload_id,
                &member.filename,
            ));
            let mut file = File::open(path).map_err(|error| missing(error.to_string()))?;
            if backup_archive::digest(&mut file)? != member.sha256 {
                return Err(missing("its stored bytes changed".into()));
            }
            Ok(())
        }
    }
}

fn run_hold_job(
    root: &Path,
    canonical_root: Result<&Path, &crate::attachment_previews::SnapshotFailure>,
    limit: u64,
    job: HoldJob<'_>,
) -> Result<Incoming, Error> {
    match job {
        HoldJob::Path {
            name,
            role,
            path,
            candidates,
        } => {
            if !candidates.is_empty() {
                let digest = path_digest(path);
                for (kept, check) in candidates {
                    if Some(&kept.sha256) == digest.as_ref()
                        && verify_attempt_check(root, canonical_root, kept, check).is_ok()
                    {
                        return Ok(Incoming {
                            member: ArtifactMember {
                                name,
                                role,
                                ..kept.clone()
                            },
                            folder: None,
                            existing: false,
                        });
                    }
                }
            }
            let Staged::New {
                folder,
                file,
                sha256,
            } = super::stage_member_with_limit(root, path, limit)?
            else {
                return Err(invalid("could not copy the file"));
            };
            Ok(Incoming {
                member: ArtifactMember {
                    name,
                    role,
                    file_id: file.id.clone(),
                    revision_id: file.id.clone(),
                    payload_id: file.id.clone(),
                    filename: file.original_filename.clone(),
                    size_bytes: file.size_bytes.unwrap_or_default(),
                    sha256,
                },
                folder: Some(folder),
                existing: false,
            })
        }
        HoldJob::File {
            name,
            role,
            id,
            prepared,
        } => {
            let (file, revision) = (*prepared)?;
            let payload_id = revision.payload_id.clone();
            let revision_id = revision.entry.id.clone();
            let root_path = canonical_root
                .map_err(|failure| invalid(format!("File {id}: {}", failure.message)))?;
            let (_, mut bytes) = crate::attachment_previews::open_retained_snapshot_under(
                root_path,
                &revision.snapshot(file),
            )
            .map_err(|error| invalid(format!("File {id}: {}", error.message)))?;
            let sha256 = backup_archive::digest(&mut bytes)?;
            Ok(Incoming {
                member: ArtifactMember {
                    name,
                    role,
                    file_id: id.to_owned(),
                    revision_id,
                    payload_id,
                    filename: revision.entry.filename,
                    size_bytes: revision.entry.size_bytes,
                    sha256,
                },
                folder: None,
                existing: true,
            })
        }
        HoldJob::Member { name, role, kept } => {
            let (found, snapshot) = kept?;
            super::verify_member_under(canonical_root, snapshot, found)?;
            Ok(Incoming {
                member: ArtifactMember {
                    name,
                    role,
                    ..found.clone()
                },
                folder: None,
                existing: false,
            })
        }
    }
}

/// The state with quiet worked out at the time of reading: there is no timer.
const RECORDS: &str = "SELECT a.id, a.artifact_id, COALESCE(x.title, a.title), a.type, a.number,
        a.starting_version_id,
        CASE WHEN a.state = 'writing'
                AND a.last_activity_at <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')
            THEN 'unfinished' ELSE a.state END,
        CASE WHEN a.state = 'writing'
                AND a.last_activity_at <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')
            THEN 'quiet' ELSE a.reason END,
        a.error, a.origin, a.chat_id, a.last_activity_at, a.done, a.unit, a.version_id,
        a.summary, a.design, a.total, a.primary_member, a.note, a.error_code
     FROM artifact_attempts a LEFT JOIN artifacts x ON x.id = a.artifact_id";

fn text_enum<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    index: usize,
) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(index)?;
    text.map(|text| serde_json::from_value(serde_json::Value::String(text)))
        .transpose()
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                index,
                rusqlite::types::Type::Text,
                error.into(),
            )
        })
}

fn record_row(row: &Row<'_>) -> rusqlite::Result<Record> {
    let origin: RecordOrigin = json_column(row, 9)?;
    let design: Option<ArtifactDesign> = match row.get::<_, Option<String>>(16)? {
        Some(_) => Some(json_column(row, 16)?),
        None => None,
    };
    let total: Option<u32> = row.get(17)?;
    Ok(Record {
        attempt: ArtifactAttempt {
            id: row.get(0)?,
            artifact_id: row.get(1)?,
            title: row.get(2)?,
            artifact_type: artifact_type(row, 3)?,
            number: row.get(4)?,
            starting_version_id: row.get(5)?,
            state: text_enum(row, 6)?.unwrap_or(ArtifactAttemptState::Unfinished),
            reason: text_enum(row, 7)?,
            error: row.get(8)?,
            error_code: row.get(20)?,
            note: row.get(19)?,
            agent: origin.agent(),
            started_at: origin.created_at,
            chat_id: row.get(10)?,
            last_activity_at: row.get(11)?,
            done: row.get(12)?,
            unit: row.get(13)?,
            version_id: row.get(14)?,
            planned: total.unwrap_or_default(),
            missing: Vec::new(),
        },
        summary: row.get(15)?,
        design,
        total,
        primary: row.get(18)?,
    })
}

fn delivered_parts(connection: &Connection, id: &str) -> Result<HashSet<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT DISTINCT part FROM artifact_attempt_parts WHERE attempt_id=?1")?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Count a Design's screens against what arrived.
fn count(connection: &Connection, record: &mut Record) -> Result<(), Error> {
    let Some(design) = &record.design else {
        return Ok(());
    };
    let attempt = &mut record.attempt;
    attempt.planned = design.screens.len() as u32;
    if attempt.state == ArtifactAttemptState::Finished {
        attempt.done = attempt.planned;
        return Ok(());
    }
    let delivered = delivered_parts(connection, &attempt.id)?;
    attempt.missing = design
        .screens
        .iter()
        .filter(|screen| !delivered.contains(&screen.id))
        .map(|screen| screen.id.clone())
        .collect();
    attempt.done = attempt.planned - attempt.missing.len() as u32;
    Ok(())
}

fn read_record(connection: &Connection, id: &str) -> Result<Record, Error> {
    let mut record = connection
        .query_row(&format!("{RECORDS} WHERE a.id = ?1"), [id], record_row)
        .optional()?
        .ok_or_else(|| {
            invalid(format!(
                "attempt '{id}' was not found; artifact attempt status lists them"
            ))
        })?;
    count(connection, &mut record)?;
    Ok(record)
}

/// The Files of the work itself, without the rows of a combined candidate.
fn files(connection: &Connection, id: &str) -> Result<Vec<ArtifactMember>, Error> {
    let mut members = all_files(connection, id)?;
    members.retain(|member| !member.name.starts_with(combine::CANDIDATE));
    Ok(members)
}

/// Everything the attempt holds.
fn all_files(connection: &Connection, id: &str) -> Result<Vec<ArtifactMember>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256
             FROM artifact_attempt_files WHERE attempt_id=?1 ORDER BY rowid",
        )?
        .query_map([id], |row| {
            Ok(ArtifactMember {
                name: row.get(0)?,
                role: row.get(1)?,
                file_id: row.get(2)?,
                revision_id: row.get(3)?,
                payload_id: row.get(4)?,
                filename: row.get(5)?,
                size_bytes: row.get(6)?,
                sha256: row.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

/// Refuse anything but writing, saying why, so a stopped Agent hears it.
fn require_writing(attempt: &ArtifactAttempt) -> Result<(), Error> {
    let id = &attempt.id;
    match attempt.state {
        ArtifactAttemptState::Writing => Ok(()),
        ArtifactAttemptState::Finished => Err(invalid(format!("attempt {id} is already finished"))),
        ArtifactAttemptState::Unfinished => Err(invalid(format!(
            "attempt {id} {}; nothing was changed. Continue it with artifact attempt continue {id} only if you should keep writing",
            attempt
                .reason
                .map_or("is unfinished", ArtifactAttemptReason::told)
        ))),
    }
}

fn require_open(attempt: &ArtifactAttempt) -> Result<(), Error> {
    if attempt.state == ArtifactAttemptState::Finished {
        return Err(invalid(format!(
            "attempt {} is already finished",
            attempt.id
        )));
    }
    Ok(())
}

/// Say what an ID is when it names an attempt where a version or Artifact is wanted.
pub(super) fn refusal(connection: &Connection, id: &str) -> Result<Option<Error>, Error> {
    if !backup::table_exists(connection, "artifact_attempts")? {
        return Ok(None);
    }
    let unfinished: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM artifact_attempts WHERE id=?1 AND state <> 'finished')",
        [id],
        |row| row.get(0),
    )?;
    Ok(unfinished.then(|| {
        invalid(format!(
            "'{id}' is an unfinished attempt, not an Artifact or a version of one; see artifact attempt status {id}"
        ))
    }))
}

/// The highest number any attempt on this Artifact holds.
pub(super) fn reserved_number(connection: &Connection, artifact_id: &str) -> Result<u32, Error> {
    Ok(connection.query_row(
        "SELECT COALESCE(MAX(number), 0) FROM artifact_attempts WHERE artifact_id=?1",
        [artifact_id],
        |row| row.get(0),
    )?)
}

/// Whether an Agent's next version of this Artifact is still on its way.
pub(super) fn is_being_written(connection: &Connection, artifact_id: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM artifact_attempts WHERE artifact_id=?1 AND state <> 'finished')",
        [artifact_id],
        |row| row.get(0),
    )?)
}

/// Whether the person stopped, in one of these turns, the unfinished version that this
/// Chat writes of an Artifact.
pub(crate) fn stopped_in(
    connection: &Connection,
    artifact_id: &str,
    chat_id: &str,
    turn_id: &str,
) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM artifact_attempts
             WHERE artifact_id = ?1 AND chat_id = ?2 AND reason = 'stopped'
               AND stopped_turn = ?3)",
        )?
        .query_row(params![artifact_id, chat_id, turn_id], |row| row.get(0))?)
}

/// A Chat ended: what it was writing is unfinished. Runs inside the caller's write.
pub(crate) fn end_for_chat(connection: &Connection, chat_id: &str) -> Result<usize, Error> {
    if !backup::table_exists(connection, "artifact_attempts")? {
        return Ok(0);
    }
    Ok(connection.execute(
        "UPDATE artifact_attempts SET state = 'unfinished', reason = 'chat_ended'
         WHERE chat_id = ?1 AND state = 'writing'
             AND last_activity_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-10 minutes')",
        [chat_id],
    )?)
}

/// A restored or copied Workspace has no writer: what was being written is unfinished.
pub(crate) fn end_restored(connection: &Connection) -> Result<(), Error> {
    if backup::table_exists(connection, "artifact_attempts")? {
        connection.execute(
            "UPDATE artifact_attempts SET state = 'unfinished', reason = 'restored'
             WHERE state = 'writing'",
            [],
        )?;
    }
    Ok(())
}

fn is_registered(connection: &Connection, file_id: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM attachments WHERE id=?1)",
        [file_id],
        |row| row.get(0),
    )?)
}

fn is_held(connection: &Connection, file_id: &str) -> Result<bool, Error> {
    if !backup::table_exists(connection, "artifact_attempt_files")? {
        return Ok(false);
    }
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM artifact_attempt_files WHERE attachment_id=?1)",
        [file_id],
        |row| row.get(0),
    )?)
}

/// Upload recovery: an attempt's folder is not an upload to register. One that no attempt
/// holds was never committed or was discarded, and goes. The caller holds the upload lock.
pub(crate) fn settle_folder(
    connection: &Connection,
    folder: &Path,
    file_id: &str,
) -> Result<bool, Error> {
    if !folder.join(ATTEMPT_MARKER).is_file() {
        return Ok(false);
    }
    if !is_held(connection, file_id)? {
        fs::remove_dir_all(folder)?;
    }
    Ok(true)
}

fn absolute_sources(members: &mut [NewArtifactMember]) -> Result<(), Error> {
    for member in members {
        if let ArtifactSource::Path(path) = &mut member.source {
            *path = std::path::absolute(&*path)?;
        }
    }
    Ok(())
}

fn check_source(path: &Path) -> Result<(), Error> {
    let metadata = fs::metadata(path).map_err(|error| crate::path_error("file", path, error))?;
    if !metadata.is_file() {
        return Err(invalid(format!(
            "'{}' is not a regular file",
            path.display()
        )));
    }
    Ok(())
}

impl Workspace {
    /// The exact bytes of one of an attempt's Files. A new one has no File row yet.
    pub(crate) fn open_attempt_member(&self, member: &ArtifactMember) -> Result<File, Error> {
        if is_registered(&self.connection, &member.file_id)? {
            return self.open_member(member);
        }
        let missing = |reason: String| {
            invalid(format!(
                "member '{}' is unavailable: {reason}",
                member.known_as()
            ))
        };
        let path = self.attachment_directory()?.join(locator(
            &member.file_id,
            &member.payload_id,
            &member.filename,
        ));
        let mut file = File::open(path).map_err(|error| missing(error.to_string()))?;
        if backup_archive::digest(&mut file)? != member.sha256 {
            return Err(missing("its stored bytes changed".into()));
        }
        file.rewind()?;
        Ok(file)
    }

    /// Ready one member's bytes, reusing equal contents of the attempt or starting version.
    fn hold(
        &self,
        root: &Path,
        member: &NewArtifactMember,
        held: &[ArtifactMember],
        base: Option<&ArtifactVersion>,
    ) -> Result<Incoming, Error> {
        let name = member.name.clone().unwrap_or_default();
        let role = member.role.clone();
        let named = |found: &ArtifactMember| ArtifactMember {
            name: name.clone(),
            role: role.clone(),
            ..found.clone()
        };
        let reused = |member| Incoming {
            member,
            folder: None,
            existing: false,
        };
        let base_members = base.map_or(&[][..], |version| &version.members);
        Ok(match &member.source {
            ArtifactSource::Path(path) | ArtifactSource::ChatCopy { path, .. } => {
                let filename = path.file_name().and_then(|name| name.to_str());
                let size = fs::metadata(path)
                    .ok()
                    .filter(|metadata| metadata.is_file())
                    .map(|metadata| metadata.len());
                let has_candidate = filename.is_some()
                    && size.is_some()
                    && held.iter().chain(base_members).any(|kept| {
                        Some(kept.filename.as_str()) == filename && Some(kept.size_bytes) == size
                    });
                if has_candidate {
                    let digest = path_digest(path);
                    if let Some(found) = held.iter().chain(base_members).find(|kept| {
                        Some(kept.filename.as_str()) == filename
                            && Some(kept.size_bytes) == size
                            && Some(&kept.sha256) == digest.as_ref()
                            && self.open_attempt_member(kept).is_ok()
                    }) {
                        return Ok(reused(named(found)));
                    }
                }
                let Staged::New {
                    folder,
                    file,
                    sha256,
                } = self.stage_member(root, path)?
                else {
                    return Err(invalid("could not copy the file"));
                };
                Incoming {
                    member: ArtifactMember {
                        name,
                        role,
                        file_id: file.id.clone(),
                        revision_id: file.id.clone(),
                        payload_id: file.id.clone(),
                        filename: file.original_filename.clone(),
                        size_bytes: file.size_bytes.unwrap_or_default(),
                        sha256,
                    },
                    folder: Some(folder),
                    existing: false,
                }
            }
            ArtifactSource::File { id, revision } => {
                let (_, found) = attachment_revisions::pinnable_revision(
                    &self.connection,
                    id,
                    revision.as_deref(),
                )?;
                let Staged::Existing {
                    file_id,
                    revision_id,
                    payload_id,
                    sha256,
                } = self.existing_member(id, revision.as_deref())?
                else {
                    return Err(invalid(format!("File {id} is unavailable")));
                };
                Incoming {
                    member: ArtifactMember {
                        name,
                        role,
                        file_id,
                        revision_id,
                        payload_id,
                        filename: found.entry.filename.clone(),
                        size_bytes: found.entry.size_bytes,
                        sha256,
                    },
                    folder: None,
                    existing: true,
                }
            }
            ArtifactSource::Member(source) => {
                let found = base_members
                    .iter()
                    .find(|kept| kept.name == *source)
                    .ok_or_else(|| {
                        invalid(format!("the starting version has no member '{source}'"))
                    })?;
                self.open_member(found)?;
                reused(named(found))
            }
        })
    }

    /// Ready all incoming members, staging in parallel when multiple arrive together.
    fn hold_all(
        &self,
        root: &Path,
        members: &[NewArtifactMember],
        held: &[ArtifactMember],
        base: Option<&ArtifactVersion>,
    ) -> Result<Vec<Incoming>, Error> {
        if members.is_empty() {
            return Ok(Vec::new());
        }
        if members.len() == 1 {
            return Ok(vec![self.hold(root, &members[0], held, base)?]);
        }
        let base_members = base.map_or(&[][..], |version| &version.members);
        let limit = self.attachment_upload_limit()?;
        let kept_ids: Vec<&str> = held
            .iter()
            .chain(base_members)
            .map(|member| member.file_id.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let by_id = super::read_attachments_by_id(&self.connection, &kept_ids)?;
        let mut jobs: Vec<Option<HoldJob<'_>>> = Vec::with_capacity(members.len());
        for member in members {
            let name = member.name.clone().unwrap_or_default();
            let role = member.role.clone();
            let job = match &member.source {
                ArtifactSource::Path(path) | ArtifactSource::ChatCopy { path, .. } => {
                    let filename = path.file_name().and_then(|value| value.to_str());
                    let size = fs::metadata(path)
                        .ok()
                        .filter(|metadata| metadata.is_file())
                        .map(|metadata| metadata.len());
                    let candidates = if filename.is_some() && size.is_some() {
                        held.iter()
                            .chain(base_members)
                            .filter(|kept| {
                                Some(kept.filename.as_str()) == filename
                                    && Some(kept.size_bytes) == size
                            })
                            .map(|kept| {
                                let check = if by_id.contains_key(&kept.file_id) {
                                    AttemptCheck::Registered(super::member_snapshot_file(
                                        &self.connection,
                                        &by_id,
                                        kept,
                                    ))
                                } else {
                                    AttemptCheck::Unregistered
                                };
                                (kept, check)
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    HoldJob::Path {
                        name,
                        role,
                        path,
                        candidates,
                    }
                }
                ArtifactSource::File { id, revision } => HoldJob::File {
                    name,
                    role,
                    id: id.as_str(),
                    prepared: Box::new(attachment_revisions::pinnable_revision(
                        &self.connection,
                        id,
                        revision.as_deref(),
                    )),
                },
                ArtifactSource::Member(source) => {
                    let kept = match base_members.iter().find(|kept| kept.name == *source) {
                        Some(found) => Ok((
                            found,
                            super::member_snapshot_file(&self.connection, &by_id, found),
                        )),
                        None => Err(invalid(format!(
                            "the starting version has no member '{source}'"
                        ))),
                    };
                    HoldJob::Member { name, role, kept }
                }
            };
            jobs.push(Some(job));
        }
        let canonical_root =
            crate::attachment_previews::canonical_attachment_root(&self.connection);
        let root_ref = canonical_root.as_deref();
        let workers = crate::attachment_previews::io_worker_count(jobs.len());
        let chunk_size = jobs.len().div_ceil(workers);
        let mut results: Vec<Option<Result<Incoming, Error>>> =
            (0..jobs.len()).map(|_| None).collect();
        std::thread::scope(|scope| {
            for (job_chunk, out_chunk) in jobs
                .chunks_mut(chunk_size)
                .zip(results.chunks_mut(chunk_size))
            {
                scope.spawn(move || {
                    for (job_slot, out_slot) in job_chunk.iter_mut().zip(out_chunk.iter_mut()) {
                        if let Some(job) = job_slot.take() {
                            *out_slot = Some(run_hold_job(root, root_ref, limit, job));
                        }
                    }
                });
            }
        });
        results.into_iter().flatten().collect()
    }

    /// Put new contents in place and name them on the attempt, inside the caller's write.
    /// Returns whether a staged folder was moved into `root` (caller must sync `root`).
    fn keep(
        tx: &Connection,
        root: &Path,
        attempt_id: &str,
        incoming: &Incoming,
        published: &mut Vec<PathBuf>,
    ) -> Result<bool, Error> {
        let member = &incoming.member;
        let moved = if let Some(folder) = &incoming.folder {
            let marker = File::create(folder.path().join(ATTEMPT_MARKER))?;
            backup_archive::sync_file(&marker)?;
            // Windows does not move a directory with an open file in it.
            drop(marker);
            fs::remove_file(folder.path().join(PENDING_MARKER))?;
            let destination = root.join(&member.file_id);
            fs::rename(folder.path(), &destination)?;
            published.push(destination);
            true
        } else {
            false
        };
        if incoming.existing {
            let (_, revision) = attachment_revisions::pinnable_revision(
                tx,
                &member.file_id,
                Some(&member.revision_id),
            )?;
            revision.store(tx, &member.file_id)?;
        }
        tx.execute(
            "INSERT INTO artifact_attempt_files(attempt_id, name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(attempt_id, name) DO UPDATE SET role = excluded.role,
                 attachment_id = excluded.attachment_id, revision_id = excluded.revision_id,
                 payload_id = excluded.payload_id, filename = excluded.filename,
                 size_bytes = excluded.size_bytes, sha256 = excluded.sha256",
            params![
                attempt_id,
                member.name,
                member.role,
                member.file_id,
                member.revision_id,
                member.payload_id,
                member.filename,
                member.size_bytes,
                member.sha256
            ],
        )?;
        Ok(moved)
    }

    /// Remove the folders of these contents that nothing holds any more.
    fn drop_folders(&self, root: &Path, file_ids: impl IntoIterator<Item = String>) {
        for id in file_ids {
            let folder = root.join(&id);
            let unused = folder.join(ATTEMPT_MARKER).is_file()
                && matches!(is_held(&self.connection, &id), Ok(false))
                && matches!(is_registered(&self.connection, &id), Ok(false));
            if unused && let Err(error) = fs::remove_dir_all(&folder) {
                tracing::warn!(%error, "Could not remove a discarded attempt file");
            }
        }
    }

    /// Open an attempt on an Artifact, or on a new one, and reserve its number.
    pub fn start_artifact_attempt(
        &mut self,
        request_id: &str,
        new: NewArtifactAttempt,
    ) -> Result<ArtifactAttempt, Error> {
        self.start_attempt(request_id, new, None)
    }

    /// As `start_artifact_attempt`. A Design command names the version to start from and
    /// the Chat it works for, which it knows from the live session.
    fn start_attempt(
        &mut self,
        request_id: &str,
        mut new: NewArtifactAttempt,
        session: Option<SessionStart<'_>>,
    ) -> Result<ArtifactAttempt, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        if let Some(path) = &mut new.design {
            *path = std::path::absolute(&*path)?;
        }
        new.note = normalize_note(new.note)?;
        let request = serde_json::to_string(&("start_artifact_attempt", &new))?;
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        let (artifact_id, base, title, summary, artifact_type) = match &new.target {
            ArtifactAttemptTarget::Artifact {
                artifact_id,
                expected_version_id,
            } => {
                let artifact = self.artifact(artifact_id, None)?;
                if artifact.unresolved.is_some() {
                    return Err(invalid(
                        "conflict: current is unresolved; choose a version first",
                    ));
                }
                if let Some(expected) = expected_version_id
                    && *expected != artifact.current_version_id
                {
                    return Err(invalid(format!(
                        "conflict: current is version {}, not the expected {expected}; nothing was started",
                        artifact.current_version_id
                    )));
                }
                let base = match &session {
                    Some(start) => self.artifact(artifact_id, Some(start.version_id))?.version,
                    None => artifact.version,
                };
                (
                    Some(artifact.id),
                    Some(base),
                    artifact.title,
                    artifact.summary,
                    artifact.artifact_type,
                )
            }
            ArtifactAttemptTarget::New {
                title,
                summary,
                artifact_type,
            } => (
                None,
                None,
                one_line(title, "the title", super::TITLE_LIMIT)?,
                normalize_summary(summary.clone())?,
                *artifact_type,
            ),
        };
        let unit = new
            .unit
            .as_deref()
            .map(|unit| one_line(unit, "the unit", UNIT_LIMIT))
            .transpose()?;
        // A Claude Design ZIP becomes an ordinary Design with its first change.
        let converted = match &base {
            Some(base) if artifact_type == ArtifactType::Design => self.converted_canvas(base)?,
            _ => None,
        };
        let design = match (&new.design, artifact_type) {
            (Some(path), ArtifactType::Design) => {
                if unit.is_some() || new.total.is_some() {
                    return Err(invalid(
                        "a Design counts its screens; leave out the unit and total",
                    ));
                }
                check_source(path)?;
                let mut bytes = Vec::new();
                File::open(path)?
                    .take(design::MANIFEST_BYTES + 1)
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > design::MANIFEST_BYTES {
                    return Err(invalid(format!(
                        "{ARTIFACT_DESIGN_MEMBER} is larger than 256 KiB"
                    )));
                }
                Some(design::parse(&bytes, None, &Default::default())?)
            }
            // New Design: the Agent writes the first list into its folder.
            (None, ArtifactType::Design)
                if converted.is_none() && base.is_none() && session.is_some() =>
            {
                Some(ArtifactDesign::default())
            }
            (None, ArtifactType::Design) => Some(match &converted {
                Some(converted) => design::parse(&converted.list, None, &Default::default())?,
                None => self.base_design(base.as_ref())?,
            }),
            (Some(_), _) => return Err(invalid("only a Design declares screens")),
            (None, _) => {
                if new.total == Some(0) {
                    return Err(invalid("the total must be at least 1"));
                }
                None
            }
        };
        let root = self.attachment_directory()?;
        // The list keeps the role it was saved with, or a version with nothing new in it
        // would differ from the one it started from.
        let list_role = base
            .as_ref()
            .and_then(|base| {
                base.members
                    .iter()
                    .find(|member| member.name == ARTIFACT_DESIGN_MEMBER)
            })
            .map_or(design::DESIGN_ROLE, |member| member.role.as_str())
            .to_owned();
        let manifest = new
            .design
            .as_ref()
            .map(|path| {
                let member = NewArtifactMember {
                    name: Some(ARTIFACT_DESIGN_MEMBER.into()),
                    role: list_role.clone(),
                    source: ArtifactSource::Path(path.clone()),
                };
                let mut incoming = self.hold(&root, &member, &[], base.as_ref())?;
                // Exported and reopened by this name, whatever the source was called.
                incoming.member.name = ARTIFACT_DESIGN_MEMBER.into();
                Ok::<_, Error>(incoming)
            })
            .transpose()?;
        // The files of a converted canvas are the attempt's own from the start.
        let staging = TempDir::new()?;
        let held = converted
            .map(|converted| {
                let list = (
                    ARTIFACT_DESIGN_MEMBER.to_owned(),
                    design::DESIGN_ROLE,
                    converted.list.clone(),
                );
                let list = manifest.is_none().then_some(list);
                let members = converted
                    .files
                    .iter()
                    .cloned()
                    .chain(list)
                    .map(|(name, role, bytes)| {
                        let path = staging.path().join(&name);
                        fs::write(&path, bytes)?;
                        Ok(NewArtifactMember {
                            name: Some(name),
                            role: role.to_owned(),
                            source: ArtifactSource::Path(path),
                        })
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                self.hold_all(&root, &members, &[], None)
            })
            .transpose()?
            .unwrap_or_default();
        // Without a list of its own an attempt keeps the starting version's.
        let manifest = match manifest {
            None if design.is_some() && base.is_some() && held.is_empty() => {
                // A single page has no list to keep: this attempt writes it.
                let source = match base.as_ref().map(|base| self.version_list(base)) {
                    Some(Ok(Some(design::VersionList::Page(text)))) => {
                        let path = staging.path().join(ARTIFACT_DESIGN_MEMBER);
                        fs::write(&path, text)?;
                        ArtifactSource::Path(path)
                    }
                    _ => ArtifactSource::Member(ARTIFACT_DESIGN_MEMBER.into()),
                };
                let member = NewArtifactMember {
                    name: Some(ARTIFACT_DESIGN_MEMBER.into()),
                    role: list_role.clone(),
                    source,
                };
                Some(self.hold(&root, &member, &[], base.as_ref())?)
            }
            manifest => manifest,
        };
        let id = Uuid::new_v4().to_string();
        self.publish(request_id, &request, |tx, published| {
            let time = provenance::now(tx)?;
            let origin =
                RecordOrigin::capture(tx, time.clone(), new.agent.as_deref(), Some("Artifact"))?;
            let number = match (&artifact_id, &base) {
                (Some(artifact_id), Some(base)) => next_number(tx, artifact_id, base.number)?,
                _ => 1,
            };
            tx.execute(
                "INSERT INTO artifact_attempts(id, artifact_id, title, summary, type, starting_version_id, number, design, unit, total, primary_member, note, origin, chat_id, last_activity_at, state)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 'writing')",
                params![
                    id,
                    artifact_id,
                    title,
                    summary,
                    artifact_type.as_str(),
                    base.as_ref().map(|base| &base.id),
                    number,
                    design.as_ref().map(serde_json::to_string).transpose()?,
                    unit,
                    new.total,
                    new.primary,
                    new.note,
                    serde_json::to_string(&origin)?,
                    match &session {
                        Some(start) => Some(start.chat_id.to_owned()),
                        None => crate::chats::writer_chat(tx)?,
                    },
                    time
                ],
            )?;
            let mut moved = false;
            for next in manifest.iter().chain(&held) {
                moved |= Self::keep(tx, &root, &id, next, published)?;
                if held.iter().any(|held| held.member.name == next.member.name)
                    && next.member.name != ARTIFACT_DESIGN_MEMBER
                {
                    tx.execute(
                        "INSERT INTO artifact_attempt_parts(attempt_id, part, name)
                         VALUES (?1, ?2, ?3)",
                        params![id, CONVERTED_PART, next.member.name],
                    )?;
                }
            }
            if moved {
                attachments::sync_directory(&root)?;
            }
            Ok(read_record(tx, &id)?.attempt)
        })
    }

    /// The list of screens of the version an attempt starts from.
    fn base_design(&self, base: Option<&ArtifactVersion>) -> Result<ArtifactDesign, Error> {
        if let Some(base) = base
            && let Some(list) = self.version_list(base)?
        {
            return design::parse(list.bytes(), None, &Default::default());
        }
        Err(invalid(if base.is_some() {
            format!(
                "this Design has no list of screens, and only a single page gets one by \
                 itself: name the screens in {ARTIFACT_DESIGN_MEMBER} and give it with \
                 `ticketd artifact attempt start --artifact <id> --design {ARTIFACT_DESIGN_MEMBER}`"
            )
        } else {
            format!("give the Design's screens: --design {ARTIFACT_DESIGN_MEMBER}")
        }))
    }

    /// Hand over one screen, or the newest complete set of another type. Repeating it
    /// changes nothing; other contents replace that part. All of it or nothing.
    pub fn add_artifact_attempt_part(
        &mut self,
        id: &str,
        mut add: ArtifactAttemptAdd,
    ) -> Result<ArtifactAttempt, Error> {
        absolute_sources(&mut add.members)?;
        let _files = self.attachment_backup_lock()?;
        self.add_part(id, add, false)
    }

    fn add_part(
        &mut self,
        id: &str,
        mut add: ArtifactAttemptAdd,
        resume: bool,
    ) -> Result<ArtifactAttempt, Error> {
        let record = read_record(&self.connection, id)?;
        if !resume {
            require_writing(&record.attempt)?;
        }
        if !add.members.is_empty() {
            name_members(&self.connection, &mut add.members)?;
        }
        let part = match (&record.design, &add.screen) {
            (Some(design), Some(screen)) => {
                if add.done.is_some() {
                    return Err(invalid("a Design counts its screens; leave out --done"));
                }
                if !design.screens.iter().any(|planned| planned.id == *screen) {
                    return Err(invalid(format!("the Design plans no screen '{screen}'")));
                }
                if add.members.is_empty() {
                    return Err(invalid("add at least one member"));
                }
                screen.clone()
            }
            (Some(_), None) => return Err(invalid("name the screen these Files belong to")),
            (None, Some(_)) => return Err(invalid("only a Design is handed over by screen")),
            (None, None) => {
                if add.members.is_empty() && add.done.is_none() {
                    return Err(invalid("add a member or say how far you are"));
                }
                if let (Some(done), Some(total)) = (add.done, record.total)
                    && done > total
                {
                    return Err(invalid(format!("{done} is more than the total of {total}")));
                }
                COUNTED_PART.to_owned()
            }
        };
        let base = self.attempt_base(&record.attempt)?;
        let held = files(&self.connection, id)?;
        // Everything that could be wrong with the input is refused before the save starts.
        for member in &add.members {
            match &member.source {
                ArtifactSource::Path(path) | ArtifactSource::ChatCopy { path, .. } => {
                    check_source(path)?
                }
                ArtifactSource::File { id, revision } => {
                    attachment_revisions::pinnable_revision(
                        &self.connection,
                        id,
                        revision.as_deref(),
                    )?;
                }
                ArtifactSource::Member(source) => {
                    if !base
                        .iter()
                        .flat_map(|version| &version.members)
                        .any(|kept| kept.name == *source)
                    {
                        return Err(invalid(format!(
                            "the starting version has no member '{source}'"
                        )));
                    }
                }
            }
            if record.design.is_some() && member.name.as_deref() == Some(ARTIFACT_DESIGN_MEMBER) {
                return Err(invalid(format!(
                    "{ARTIFACT_DESIGN_MEMBER} was given when the attempt started"
                )));
            }
        }
        if let Some(screen) = record
            .design
            .iter()
            .flat_map(|design| &design.screens)
            .find(|screen| screen.id == part)
        {
            let page = &screen.destination.file;
            let arrives = add
                .members
                .iter()
                .any(|member| member.name.as_ref() == Some(page));
            if !arrives && !held.iter().any(|member| member.name == *page) {
                return Err(invalid(format!(
                    "screen '{part}' opens '{page}'; hand that File over with it"
                )));
            }
        }
        let saved = self.save_part(id, &part, &add, base.as_ref(), &held, resume);
        match saved {
            Ok(attempt) => Ok(attempt),
            Err(error) => {
                self.save_failed(id, &error, &Pending::Add(add))?;
                Err(error)
            }
        }
    }

    fn save_part(
        &mut self,
        id: &str,
        part: &str,
        add: &ArtifactAttemptAdd,
        base: Option<&ArtifactVersion>,
        held: &[ArtifactMember],
        resume: bool,
    ) -> Result<ArtifactAttempt, Error> {
        let root = self.attachment_directory()?;
        let incoming = self.hold_all(&root, &add.members, held, base)?;
        let mut published = Vec::new();
        let saved = write_scope::run(&self.connection, |tx| {
            // A person may have stopped it while the Files were copied.
            let record = read_record(tx, id)?;
            if resume {
                require_open(&record.attempt)?;
            } else {
                require_writing(&record.attempt)?;
            }
            let mut dropped = Vec::new();
            if !incoming.is_empty() {
                let mut moved = false;
                for next in &incoming {
                    moved |= Self::keep(tx, &root, id, next, &mut published)?;
                }
                if moved {
                    attachments::sync_directory(&root)?;
                }
                tx.execute(
                    "DELETE FROM artifact_attempt_parts WHERE attempt_id=?1 AND part=?2",
                    params![id, part],
                )?;
                for next in &incoming {
                    tx.execute(
                        "INSERT INTO artifact_attempt_parts(attempt_id, part, name) VALUES (?1, ?2, ?3)",
                        params![id, part, next.member.name],
                    )?;
                }
                // Files that no screen names any more leave with the part they came in.
                const UNNAMED: &str = "attempt_id = ?1 AND name <> ?2 AND name NOT IN
                    (SELECT name FROM artifact_attempt_parts WHERE attempt_id = ?1)";
                dropped = tx
                    .prepare(&format!(
                        "SELECT attachment_id FROM artifact_attempt_files WHERE {UNNAMED}"
                    ))?
                    .query_map([id, ARTIFACT_DESIGN_MEMBER], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                tx.execute(
                    &format!("DELETE FROM artifact_attempt_files WHERE {UNNAMED}"),
                    [id, ARTIFACT_DESIGN_MEMBER],
                )?;
            }
            // Contents that were replaced under the same name.
            dropped.extend(held.iter().map(|member| member.file_id.clone()));
            tx.execute(
                "UPDATE artifact_attempts SET done = COALESCE(?2, done), state = 'writing',
                     reason = NULL, error = NULL, error_code = NULL, pending = NULL,
                     last_activity_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE id = ?1",
                params![id, add.done],
            )?;
            Ok((read_record(tx, id)?.attempt, dropped))
        });
        match saved {
            Ok((attempt, dropped)) => {
                self.drop_folders(&root, dropped);
                Ok(attempt)
            }
            Err(error) => {
                for folder in published {
                    if let Err(error) = fs::remove_dir_all(folder) {
                        tracing::warn!(%error, "Could not remove an unsaved attempt file");
                    }
                }
                Err(error)
            }
        }
    }

    /// Keep the reason and what is left to do. The delivered parts stay as they were.
    fn save_failed(&mut self, id: &str, error: &Error, pending: &Pending) -> Result<(), Error> {
        // A stop that arrived meanwhile is not a failed save.
        if matches!(error, Error::Artifact(_)) {
            return Ok(());
        }
        let pending = serde_json::to_string(pending)?;
        let written = self.connection.execute(
            "UPDATE artifact_attempts SET state = 'unfinished', reason = 'save_failed',
                 error = ?2, pending = ?3, error_code = ?4
             WHERE id = ?1 AND state <> 'finished'",
            params![id, error.to_string(), pending, error.kind().code()],
        );
        if let Err(error) = written {
            // The caller still gets the first error; a full disk can refuse this too.
            tracing::warn!(%error, "Could not record why the attempt was not saved");
        }
        Ok(())
    }

    fn attempt_base(&self, attempt: &ArtifactAttempt) -> Result<Option<ArtifactVersion>, Error> {
        attempt
            .artifact_id
            .as_ref()
            .zip(attempt.starting_version_id.as_ref())
            .map(|(artifact, version)| Ok(self.artifact(artifact, Some(version))?.version))
            .transpose()
    }

    /// Make the delivered Files one ordinary version with the reserved number. When current
    /// moved on, nothing is saved, the attempt stays and the result is the stale conflict.
    pub fn finish_artifact_attempt(
        &mut self,
        request_id: &str,
        id: &str,
        finish: ArtifactAttemptFinish,
    ) -> Result<ArtifactSave, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let _files = self.attachment_backup_lock()?;
        self.finish(request_id, id, finish, false)
    }

    fn finish(
        &mut self,
        request_id: &str,
        id: &str,
        finish: ArtifactAttemptFinish,
        resume: bool,
    ) -> Result<ArtifactSave, Error> {
        let request = serde_json::to_string(&("finish_artifact_attempt", id, &finish))?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        let record = read_record(&self.connection, id)?;
        if !resume {
            require_writing(&record.attempt)?;
        }
        require_open(&record.attempt)?;
        let attempt = &record.attempt;
        if !attempt.missing.is_empty() {
            return Err(invalid(format!(
                "screens are missing: {}; hand them over first",
                attempt.missing.join(", ")
            )));
        }
        if record.design.is_none()
            && let Some(total) = record.total
            && attempt.done < total
        {
            return Err(invalid(format!(
                "{} of {total} {} are done; say --done {total} when the rest is handed over",
                attempt.done,
                attempt.unit.as_deref().unwrap_or("parts")
            )));
        }
        if files(&self.connection, id)?.is_empty() {
            return Err(invalid("nothing was handed over"));
        }
        let (held, primary) = match &finish.combined {
            None => {
                let held = files(&self.connection, id)?;
                let primary = self.attempt_primary(&record, &held, finish.primary.as_ref())?;
                (held, primary)
            }
            Some(seen) => {
                let onto = finish.expected_version_id.clone().unwrap_or_default();
                let candidate = self.combine_onto(id, &seen.decisions, Some(&onto))?;
                // The work changed since the person looked: show it to them again.
                if candidate.answer.candidate != seen.candidate {
                    let artifact_id = attempt.artifact_id.clone().unwrap_or_default();
                    return Ok(ArtifactSave {
                        status: ArtifactSaveStatus::Conflict,
                        expected_version_id: onto,
                        artifact: self.artifact(&artifact_id, None)?,
                    });
                }
                if candidate.answer.choices.iter().any(|c| c.chosen.is_none()) {
                    return Err(invalid("choose one side for each overlap first"));
                }
                (candidate.members, candidate.primary)
            }
        };
        let alternative = finish.alternative;
        if alternative && finish.combined.is_some() {
            return Err(invalid("a separate alternative keeps the work as it is"));
        }
        if alternative && attempt.artifact_id.is_none() {
            return Err(invalid(
                "a new Artifact has nothing to be an alternative of",
            ));
        }
        let title = finish
            .title
            .as_deref()
            .map(|title| one_line(title, "the title", super::TITLE_LIMIT))
            .transpose()?;
        let titled = ArtifactAttemptFinish {
            title,
            ..finish.clone()
        };
        let saved = self.save_finished(request_id, &request, &record, &held, &primary, &titled);
        match saved {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                self.save_failed(id, &error, &Pending::Finish(finish))?;
                Err(error)
            }
        }
    }

    fn attempt_primary(
        &self,
        record: &Record,
        held: &[ArtifactMember],
        chosen: Option<&String>,
    ) -> Result<String, Error> {
        let has = |name: &String| held.iter().any(|member| member.name == *name);
        if let Some(primary) = chosen.or(record.primary.as_ref()) {
            return Some(primary.clone())
                .filter(|primary| has(primary))
                .ok_or_else(|| invalid(format!("no member is named '{primary}'")));
        }
        let first_page = record
            .design
            .as_ref()
            .and_then(|design| design.screens.first())
            .map(|screen| screen.destination.file.clone())
            .filter(has);
        let base = self
            .attempt_base(&record.attempt)?
            .map(|version| version.primary)
            .filter(has);
        first_page
            .or(base)
            .or_else(|| match held {
                [only] => Some(only.name.clone()),
                _ => None,
            })
            .ok_or_else(|| invalid("several Files were handed over; finish with --primary NAME"))
    }

    /// Check every attempt member's stored bytes against its digest, preserving member order.
    fn verify_attempt_members(
        &self,
        held: &[ArtifactMember],
    ) -> Result<Vec<Result<(), Error>>, Error> {
        Ok(self.verify_attempt_members_with_attachments(held)?.0)
    }

    fn verify_attempt_members_with_attachments(
        &self,
        held: &[ArtifactMember],
    ) -> Result<VerifiedAttemptMembers, Error> {
        if held.is_empty() {
            return Ok((Vec::new(), HashMap::new()));
        }
        let file_ids: Vec<&str> = held
            .iter()
            .map(|member| member.file_id.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let by_id = super::read_attachments_by_id(&self.connection, &file_ids)?;
        let root = self.attachment_directory()?;
        let canonical_root =
            crate::attachment_previews::canonical_attachment_root(&self.connection);
        let root_ref = canonical_root.as_deref();
        let mut checks: Vec<Option<AttemptCheck>> = held
            .iter()
            .map(|member| {
                Some(match by_id.get(&member.file_id) {
                    Some(_) => AttemptCheck::Registered(super::member_snapshot_file(
                        &self.connection,
                        &by_id,
                        member,
                    )),
                    None => AttemptCheck::Unregistered,
                })
            })
            .collect();
        if held.len() < 2 {
            let outcomes = held
                .iter()
                .zip(checks)
                .filter_map(|(member, reg)| {
                    reg.map(|reg| verify_attempt_check(&root, root_ref, member, reg))
                })
                .collect();
            return Ok((outcomes, by_id));
        }
        let workers = crate::attachment_previews::io_worker_count(held.len());
        let chunk_size = held.len().div_ceil(workers);
        let mut results: Vec<Option<Result<(), Error>>> = (0..held.len()).map(|_| None).collect();
        std::thread::scope(|scope| {
            for ((member_chunk, check_chunk), out_chunk) in held
                .chunks(chunk_size)
                .zip(checks.chunks_mut(chunk_size))
                .zip(results.chunks_mut(chunk_size))
            {
                let root = &root;
                scope.spawn(move || {
                    for ((member, check_slot), out_slot) in member_chunk
                        .iter()
                        .zip(check_chunk.iter_mut())
                        .zip(out_chunk.iter_mut())
                    {
                        if let Some(reg) = check_slot.take() {
                            *out_slot = Some(verify_attempt_check(root, root_ref, member, reg));
                        }
                    }
                });
            }
        });
        Ok((results.into_iter().flatten().collect(), by_id))
    }

    fn save_finished(
        &mut self,
        request_id: &str,
        request: &str,
        record: &Record,
        held: &[ArtifactMember],
        primary: &str,
        finish: &ArtifactAttemptFinish,
    ) -> Result<ArtifactSave, Error> {
        for outcome in self.verify_attempt_members(held)? {
            outcome?;
        }
        let attempt = &record.attempt;
        let root = self.attachment_directory()?;
        let base = self.attempt_base(attempt)?;
        let expected = finish
            .expected_version_id
            .clone()
            .or_else(|| attempt.starting_version_id.clone())
            .unwrap_or_default();
        let target = attempt
            .artifact_id
            .as_deref()
            .filter(|_| !finish.alternative);
        // Saved onto a later version than it started from: that version's changes stay.
        let merged = match (target, &base) {
            (Some(artifact), Some(base)) if base.id != expected && finish.combined.is_none() => {
                let onto = self.artifact(artifact, Some(&expected))?.version;
                let written = ArtifactVersion {
                    primary: primary.to_owned(),
                    members: held.to_vec(),
                    ..base.clone()
                };
                Some(super::draft_onto(base, &written, &onto))
            }
            _ => None,
        };
        let (primary, members_to_save) = merged.as_ref().map_or_else(
            || (primary, held),
            |(primary, members)| (primary.as_str(), members.as_slice()),
        );
        let everything = all_files(&self.connection, &attempt.id)?;
        let outcome = self.publish(request_id, request, |tx, published| {
            require_open(&read_record(tx, &attempt.id)?.attempt)?;
            let current = target
                .map(|artifact| read_artifact(tx, artifact, None))
                .transpose()?;
            let outcome = |status, artifact: Artifact| ArtifactSave {
                status,
                expected_version_id: expected.clone(),
                artifact,
            };
            let asked = match &current {
                Some(current) => crate::discussions::revisions::answering(tx, &current.id)?,
                None => None,
            };
            if let Some(current) = &current {
                let unresolved = current.unresolved.is_some();
                let submitted = super::handoff_key(
                    primary,
                    members_to_save
                        .iter()
                        .map(|m| (m.name.as_str(), m.role.as_str(), m.sha256.as_str())),
                );
                if let Some(asked) = &asked {
                    if let Some((status, kept)) =
                        asked.settle(tx, current, &expected, &submitted)?
                    {
                        if status != ArtifactSaveStatus::Conflict {
                            finished(tx, &attempt.id, &kept.version)?;
                        }
                        return Ok(outcome(status, kept));
                    }
                    if unresolved || current.current_version_id != expected {
                        return Err(asked.needs_revise());
                    }
                }
                if !unresolved && version_key(&current.version) == submitted {
                    finished(tx, &attempt.id, &current.version)?;
                    crate::discussions::revisions::decided_attempt(
                        tx,
                        &attempt.id,
                        &current.id,
                        None,
                    )?;
                    return Ok(outcome(ArtifactSaveStatus::Unchanged, current.clone()));
                }
                if unresolved || current.current_version_id != expected {
                    return Ok(outcome(ArtifactSaveStatus::Conflict, current.clone()));
                }
            }
            let (artifact_id, version) = insert_attempt_version(
                tx,
                &root,
                record,
                &AttemptVersion {
                    primary,
                    members: members_to_save,
                    base: base.as_ref(),
                    current: current.as_ref(),
                    expected: &expected,
                    finish,
                },
                published,
            )?;
            crate::chats::artifacts::saved(tx, &version.id, &[])?;
            if let Some(asked) = &asked {
                asked.saved(tx, &version.id)?;
            }
            finished(tx, &attempt.id, &version)?;
            tx.execute(
                "UPDATE artifact_attempts SET artifact_id = ?2 WHERE id = ?1",
                params![attempt.id, artifact_id],
            )?;
            crate::discussions::revisions::decided_attempt(
                tx,
                &attempt.id,
                &artifact_id,
                Some(&version.id),
            )?;
            Ok(outcome(
                ArtifactSaveStatus::Saved,
                read_artifact(tx, &artifact_id, Some(&version.id))?,
            ))
        })?;
        if outcome.status != ArtifactSaveStatus::Conflict {
            self.release_held(&root, &everything);
        }
        Ok(outcome)
    }

    /// Let go of the contents a finished attempt held: they are a version's now, or
    /// nothing's.
    fn release_held(&self, root: &Path, held: &[ArtifactMember]) {
        for member in held {
            if matches!(is_registered(&self.connection, &member.file_id), Ok(true)) {
                // A leftover marker is harmless once the File is registered.
                let _ = fs::remove_file(root.join(&member.file_id).join(ATTEMPT_MARKER));
            }
        }
        self.drop_folders(root, held.iter().map(|member| member.file_id.clone()));
    }

    /// Stop the writer. The delivered parts stay, and its next call is told.
    pub fn stop_artifact_attempt(&mut self, id: &str) -> Result<ArtifactAttempt, Error> {
        write_scope::run(&self.connection, |tx| {
            let record = read_record(tx, id)?;
            require_open(&record.attempt)?;
            if record.attempt.state == ArtifactAttemptState::Writing {
                // A Chat that stops its own writing may take it up again at once.
                let by_the_person = crate::chats::writer_chat(tx)?.is_none();
                tx.execute(
                    "UPDATE artifact_attempts SET state = 'unfinished', reason = 'stopped',
                         stopped_turn = CASE WHEN ?2 THEN (SELECT id FROM chat_turns
                             WHERE chat_turns.chat_id = artifact_attempts.chat_id
                               AND chat_turns.state = 'active') END
                     WHERE id = ?1",
                    params![id, by_the_person],
                )?;
            }
            Ok(read_record(tx, id)?.attempt)
        })
    }

    /// The person stopped this turn in its Chat: what the Chat was writing is unfinished,
    /// as after Stop on the version itself, so nothing reads as still being written.
    pub fn stop_chat_attempts(&mut self, chat_id: &str, turn_id: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |tx| {
            tx.execute(
                "UPDATE artifact_attempts SET state = 'unfinished', reason = 'stopped',
                     stopped_turn = ?2
                 WHERE chat_id = ?1 AND state = 'writing'",
                params![chat_id, turn_id],
            )?;
            Ok(())
        })
    }

    /// Take up an unfinished attempt again, on purpose.
    pub fn continue_artifact_attempt(&mut self, id: &str) -> Result<ArtifactAttempt, Error> {
        write_scope::run(&self.connection, |tx| {
            require_open(&read_record(tx, id)?.attempt)?;
            let writer = crate::chats::writer_chat(tx)?;
            if writer.is_some() && crate::discussions::revisions::waits_on(tx, id)? {
                return Err(invalid(
                    "this unfinished version waits for the person's decision; leave it to them",
                ));
            }
            tx.execute(
                "UPDATE artifact_attempts SET state = 'writing', reason = NULL, error = NULL, error_code = NULL,
                     pending = NULL, stopped_turn = NULL, chat_id = COALESCE(?2, chat_id),
                     last_activity_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE id = ?1",
                params![id, writer],
            )?;
            Ok(read_record(tx, id)?.attempt)
        })
    }

    /// Save again: redo only what a failed save left out. `Conflict` means current moved
    /// on: nothing was saved and the attempt is kept.
    pub fn retry_artifact_attempt(&mut self, id: &str) -> Result<ArtifactSaveStatus, Error> {
        let _files = self.attachment_backup_lock()?;
        let pending: Option<String> = self
            .connection
            .query_row(
                "SELECT pending FROM artifact_attempts WHERE id = ?1 AND reason = 'save_failed'",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let pending = pending
            .ok_or_else(|| invalid(format!("attempt {id} has no failed save to do again")))?;
        match serde_json::from_str(&pending)? {
            Pending::Add(add) => {
                self.add_part(id, add, true)?;
                Ok(ArtifactSaveStatus::Saved)
            }
            Pending::Finish(finish) => Ok(self
                .finish(&Uuid::new_v4().to_string(), id, finish, true)?
                .status),
        }
    }

    /// Finish a save that failed and then met a newer version, as the person chose.
    pub fn save_failed_artifact_attempt_as(
        &mut self,
        request_id: &str,
        id: &str,
        finish: ArtifactAttemptFinish,
    ) -> Result<ArtifactSave, Error> {
        let _files = self.attachment_backup_lock()?;
        let record = read_record(&self.connection, id)?;
        // Once finished, the same request is answered again with its result.
        if record.attempt.reason != Some(ArtifactAttemptReason::SaveFailed)
            && record.attempt.state != ArtifactAttemptState::Finished
        {
            return Err(invalid(format!(
                "attempt {id} has no failed save to finish"
            )));
        }
        let finish = ArtifactAttemptFinish {
            agent: record.attempt.agent,
            ..finish
        };
        self.finish(request_id, id, finish, true)
    }

    /// Remove an unfinished attempt and the contents only it holds.
    pub fn discard_artifact_attempt(&mut self, id: &str) -> Result<(), Error> {
        let _files = self.attachment_backup_lock()?;
        let root = self.attachment_directory()?;
        let dropped = write_scope::run(&self.connection, |tx| {
            require_open(&read_record(tx, id)?.attempt)?;
            let held = files(tx, id)?;
            for table in ["artifact_attempt_parts", "artifact_attempt_files"] {
                tx.execute(&format!("DELETE FROM {table} WHERE attempt_id = ?1"), [id])?;
            }
            tx.execute("DELETE FROM artifact_attempts WHERE id = ?1", [id])?;
            Ok::<_, Error>(held)
        })?;
        self.drop_folders(&root, dropped.into_iter().map(|member| member.file_id));
        Ok(())
    }

    /// A Chat ended, so what it was writing is unfinished. Returns how many attempts.
    pub fn end_chat_artifact_attempts(&mut self, chat_id: &str) -> Result<usize, Error> {
        write_scope::run(&self.connection, |tx| end_for_chat(tx, chat_id))
    }

    /// The open and unfinished attempts, newest first, without their contents.
    pub fn artifact_attempts(
        &self,
        artifact_id: Option<&str>,
    ) -> Result<Vec<ArtifactAttempt>, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let mut records = tx
                .prepare(&format!(
                    "{RECORDS} WHERE a.state <> 'finished'
                         AND (?1 IS NULL OR a.artifact_id = ?1) ORDER BY a.rowid DESC"
                ))?
                .query_map([artifact_id], record_row)?
                .collect::<Result<Vec<_>, _>>()?;
            records
                .iter_mut()
                .map(|record| {
                    count(tx, record)?;
                    Ok(record.attempt.clone())
                })
                .collect()
        })
    }

    fn attempt_chat(&self, chat_id: &str) -> Result<Option<crate::ArtifactOriginChat>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT id, title FROM chats WHERE id = ?1 AND trashed = 0",
                [chat_id],
                |row| {
                    Ok(crate::ArtifactOriginChat {
                        chat_id: row.get(0)?,
                        title: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// One attempt with its screens and Files.
    pub fn artifact_attempt(&self, id: &str) -> Result<ArtifactAttemptDetail, Error> {
        let (record, held, named) = crate::read_scope::run(&self.connection, |tx| {
            let named: Vec<(String, String)> = tx
                .prepare(
                    "SELECT part, name FROM artifact_attempt_parts WHERE attempt_id=?1 ORDER BY rowid",
                )?
                .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            Ok::<_, Error>((read_record(tx, id)?, files(tx, id)?, named))
        })?;
        let parts = record
            .design
            .iter()
            .flat_map(|design| &design.screens)
            .map(|screen| {
                let files: Vec<String> = named
                    .iter()
                    .filter(|(part, _)| *part == screen.id)
                    .map(|(_, name)| name.clone())
                    .collect();
                ArtifactAttemptPart {
                    screen: screen.clone(),
                    delivered: !files.is_empty(),
                    files,
                }
            })
            .collect();
        let (outcomes, by_id) = self.verify_attempt_members_with_attachments(&held)?;
        let missing: BTreeSet<&str> = held
            .iter()
            .zip(outcomes)
            .filter_map(|(member, outcome)| outcome.is_err().then_some(member.name.as_str()))
            .collect();
        let registered_requests: Vec<(&str, &str, &str)> = held
            .iter()
            .filter(|member| by_id.contains_key(&member.file_id))
            .map(|member| {
                (
                    member.file_id.as_str(),
                    member.payload_id.as_str(),
                    member.revision_id.as_str(),
                )
            })
            .collect();
        let mut targets =
            super::view::member_targets(&self.connection, &registered_requests)?.into_iter();
        let files = held
            .iter()
            .map(|member| ArtifactViewFile {
                name: member.name.clone(),
                role: member.role.clone(),
                primary: record.primary.as_ref() == Some(&member.name),
                file_id: member.file_id.clone(),
                filename: member.filename.clone(),
                size_bytes: member.size_bytes,
                locator: locator(&member.file_id, &member.payload_id, &member.filename),
                target: if by_id.contains_key(&member.file_id) {
                    targets.next().flatten()
                } else {
                    None
                },
                missing: missing
                    .contains(member.name.as_str())
                    .then(|| "its stored bytes are unavailable".to_owned()),
                removed: false,
            })
            .collect();
        let chat = record
            .attempt
            .chat_id
            .as_deref()
            .map(|chat_id| self.attempt_chat(chat_id))
            .transpose()?
            .flatten();
        let design = record.design.map(|mut design| {
            design.missing = self.converted_lacks(&held, &design);
            design
        });
        Ok(ArtifactAttemptDetail {
            attempt: record.attempt,
            parts,
            files,
            design,
            chat,
        })
    }

    /// The Files of an attempt that is still unfinished, for its preview.
    pub(crate) fn attempt_files(
        &self,
        id: &str,
        candidate: bool,
    ) -> Result<(ArtifactDesign, Vec<ArtifactMember>), Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let record = read_record(tx, id)?;
            require_open(&record.attempt)?;
            let design = record
                .design
                .ok_or_else(|| invalid("only a Design has a preview while it is written"))?;
            let members = if candidate {
                combine::candidate_files(tx, id)?
            } else {
                files(tx, id)?
            };
            Ok((design, members))
        })
    }
}

/// Where an attempt's contents go.
struct AttemptVersion<'a> {
    primary: &'a str,
    members: &'a [ArtifactMember],
    base: Option<&'a ArtifactVersion>,
    /// The Artifact as it is now; none while the attempt creates one.
    current: Option<&'a Artifact>,
    expected: &'a str,
    finish: &'a ArtifactAttemptFinish,
}

/// Make the version an attempt becomes and point its Artifact at it, inside the caller's
/// write. Answers with the Artifact's ID and the version.
fn insert_attempt_version(
    tx: &Connection,
    root: &Path,
    record: &Record,
    into: &AttemptVersion<'_>,
    published: &mut Vec<PathBuf>,
) -> Result<(String, ArtifactVersion), Error> {
    let AttemptVersion {
        primary,
        members: members_to_save,
        base,
        current,
        expected,
        finish,
    } = *into;
    let attempt = &record.attempt;
    let time = provenance::now(tx)?;
    let origin = RecordOrigin::capture(
        tx,
        time,
        finish.agent.as_deref().or(attempt.agent.as_deref()),
        Some("Artifact"),
    )?;
    let known: Vec<&ArtifactMember> = current
        .iter()
        .map(|current| &current.version)
        .chain(base)
        .flat_map(|version| &version.members)
        .collect();
    let members = members_to_save
        .iter()
        .map(|member| {
            let kept = known.iter().find(|kept| {
                kept.file_id == member.file_id && kept.payload_id == member.payload_id
            });
            let staged = if !is_registered(tx, &member.file_id)? {
                Staged::Held(Box::new(member.clone()))
            } else if let Some(kept) = kept {
                Staged::Kept(Box::new((*kept).clone()))
            } else {
                Staged::Existing {
                    file_id: member.file_id.clone(),
                    revision_id: member.revision_id.clone(),
                    payload_id: member.payload_id.clone(),
                    sha256: member.sha256.clone(),
                }
            };
            let named = NewArtifactMember {
                name: Some(member.name.clone()),
                role: member.role.clone(),
                source: ArtifactSource::Member(member.name.clone()),
            };
            commit_member(tx, root, &named, &staged, &origin, published)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let number = match current {
        // Saving onto a later version keeps the numbers rising.
        Some(current) if current.version.number >= attempt.number => {
            next_number(tx, &current.id, current.version.number)?
        }
        Some(_) => attempt.number,
        None => 1,
    };
    let start = finish
        .alternative
        .then(|| {
            attempt
                .artifact_id
                .clone()
                .zip(attempt.starting_version_id.clone())
        })
        .flatten()
        .map(|(artifact_id, version_id)| ArtifactStart {
            artifact_id,
            version_id,
        });
    let predecessor = current.map(|_| expected.to_owned());
    let version = ArtifactVersion {
        id: Uuid::new_v4().to_string(),
        number,
        predecessor_id: predecessor.clone(),
        starting_version_id: predecessor
            .or_else(|| start.as_ref().map(|start| start.version_id.clone())),
        restored_from_id: None,
        note: record.attempt.note.clone(),
        origin: origin.clone(),
        primary: primary.to_owned(),
        members,
    };
    let artifact_id = if let Some(current) = current {
        insert_version(tx, &current.id, &version)?;
        set_current(tx, &current.id, &version.id)?;
        current.id.clone()
    } else {
        let artifact = Artifact {
            id: Uuid::new_v4().to_string(),
            title: finish
                .title
                .clone()
                .unwrap_or_else(|| attempt.title.clone()),
            summary: record.summary.clone(),
            artifact_type: attempt.artifact_type,
            origin,
            current_version_id: version.id.clone(),
            alternative_of: start.map(|start| start.artifact_id),
            tags: Vec::new(),
            archived: false,
            favorite: false,
            unresolved: None,
            version: version.clone(),
        };
        insert_artifact(tx, &artifact)?;
        insert_version(tx, &artifact.id, &artifact.version)?;
        artifact.id
    };
    Ok((artifact_id, version))
}

/// Record the version an attempt became and let go of its own list of Files.
fn finished(tx: &Connection, id: &str, version: &ArtifactVersion) -> Result<(), Error> {
    for table in ["artifact_attempt_parts", "artifact_attempt_files"] {
        tx.execute(&format!("DELETE FROM {table} WHERE attempt_id = ?1"), [id])?;
    }
    tx.execute(
        "UPDATE artifact_attempts SET state = 'finished', reason = NULL, error = NULL, error_code = NULL,
             pending = NULL, number = ?2, version_id = ?3,
             last_activity_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1",
        params![id, version.number, version.id],
    )?;
    Ok(())
}

/// The File row of contents that an attempt held, made when it is finished.
pub(super) fn register(
    tx: &Connection,
    member: &ArtifactMember,
    origin: &RecordOrigin,
) -> Result<(), Error> {
    let display_name = attachments::normalize_display_name(
        &member
            .filename
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(attachments::DISPLAY_NAME_LIMIT)
            .collect::<String>(),
    )?;
    let file = Attachment {
        added_at: None,
        locator: locator(&member.file_id, &member.payload_id, &member.filename),
        id: member.file_id.clone(),
        display_name,
        original_filename: member.filename.clone(),
        size_bytes: Some(member.size_bytes),
        kind: AttachmentKind::LocalSnapshot,
        uploaded_copy: false,
        quarantined: false,
        purge_state: AttachmentPurgeState::Retained,
    };
    super::insert_file(tx, &file, origin)
}
