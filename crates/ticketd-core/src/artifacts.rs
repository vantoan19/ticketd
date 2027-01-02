//! Artifacts: deliverables saved as complete, immutable versions of exact managed Files.
//!
//! A version records, for every member, the File and the exact payload it must open. That
//! payload stays readable after later saves of the File: see [`protected_payloads`].

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::Seek,
    path::{Path, PathBuf},
};

mod arrivals;
pub use arrivals::DESIGN_ARRIVALS;
pub(crate) mod attempts;
pub(crate) mod grouping;
pub(crate) mod older;
mod suggest;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    ArtifactLibraryQuery, Attachment, AttachmentKind, AttachmentPurgeState, Error, RecordOrigin,
    Workspace, artifact_heads, attachment_revisions, attachments, backup, backup_archive, chats,
    discussions,
    format::{ChangeToken::Moves, Storage, Table, named::Migration},
    provenance::{self, Kind},
    tags, write_scope,
};

pub(crate) mod design;
pub(crate) mod release;
mod review;
pub(crate) mod view;
mod view_history;
pub(crate) use attempts::DESIGN_TOOL_HINT;
pub(crate) use attempts::replaced_zip;
pub use attempts::{
    ArtifactAttempt, ArtifactAttemptAdd, ArtifactAttemptDetail, ArtifactAttemptFinish,
    ArtifactAttemptPart, ArtifactAttemptReason, ArtifactAttemptState, ArtifactAttemptTarget,
    ArtifactCombined, ArtifactCombinedSave, DESIGN_TOOL, DesignAnswer, DesignAsked, DesignCommand,
    DesignComment, DesignCopy, DesignCopySkip, DesignFault, DesignFaultKind, DesignLook,
    DesignLookPages, DesignLookScreen, DesignLooked, DesignNew, DesignOpened, DesignOutcome,
    DesignPartFound, DesignPartPage, DesignQuestionExchange, DesignReplied, DesignSaved,
    DesignScreenFile, DesignSeen, DesignVersion, DrawnPage, NewArtifactAttempt, design_faults,
    design_part, has_design_copy,
};
pub use design::{
    ARTIFACT_DESIGN_MEMBER, ArtifactDesign, ArtifactDesignStatus, CombineChoice, CombineSide,
    DesignControl, DesignControlChoice, DesignControlKind, DesignControlValue, DesignDestination,
    DesignEdit, DesignFlow, DesignGoneScreen, DesignHand, DesignHandSave, DesignList,
    DesignMissing, DesignNote, DesignOmission, DesignPage, DesignPosition, DesignScreen,
    DesignSection, DesignState, DesignThing, DesignVersionChanges, DesignWords, WordsRefused,
};
pub use release::{
    ArtifactCleanup, ArtifactCleanupStatus, ArtifactKeptMember, ArtifactProtection,
    ArtifactProtectionCode, ArtifactRelease, ArtifactReleaseOutcome, ArtifactReleaseStatus,
    ArtifactVersionCleanup,
};
pub use review::{ArtifactAcceptance, ArtifactAvailability, ArtifactReview, MissingArtifactMember};
pub use view::{
    ArtifactContinuation, ArtifactSaveLink, ArtifactSaveOptions, ArtifactView,
    ArtifactViewApproval, ArtifactViewFile, ArtifactViewLink, ArtifactViewPin,
};
pub use view_history::{ArtifactViewAcceptance, ArtifactViewVersion};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "artifacts.versions",
            requires: &[],
            apply: |tx| {
                tx.execute_batch(
                "CREATE TABLE artifacts (
                    id TEXT NOT NULL PRIMARY KEY,
                    title TEXT NOT NULL,
                    summary TEXT,
                    type TEXT NOT NULL,
                    origin TEXT NOT NULL,
                    current_version_id TEXT NOT NULL
                );
                -- `number` is a display label, so it is not unique: offline saves can share it.
                CREATE TABLE artifact_versions (
                    id TEXT NOT NULL PRIMARY KEY,
                    artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
                    number INTEGER NOT NULL,
                    predecessor_id TEXT REFERENCES artifact_versions(id),
                    primary_member TEXT NOT NULL,
                    origin TEXT NOT NULL
                );
                CREATE TABLE artifact_members (
                    version_id TEXT NOT NULL REFERENCES artifact_versions(id) ON DELETE CASCADE,
                    position INTEGER NOT NULL,
                    name TEXT NOT NULL,
                    role TEXT NOT NULL,
                    attachment_id TEXT NOT NULL REFERENCES attachments(id),
                    revision_id TEXT NOT NULL,
                    payload_id TEXT NOT NULL,
                    filename TEXT NOT NULL,
                    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
                    sha256 TEXT NOT NULL,
                    PRIMARY KEY (version_id, name)
                );
                CREATE INDEX artifact_versions_by_artifact ON artifact_versions(artifact_id);
                CREATE INDEX artifact_members_by_file ON artifact_members(attachment_id, payload_id);",
            )?;
                Ok(())
            },
            tables: &[
                Table::exported(
                    "artifacts",
                    "id, title, summary, type, origin, current_version_id",
                    Moves,
                ),
                Table::exported(
                    "artifact_versions",
                    "id, artifact_id, number, predecessor_id, primary_member, origin",
                    Moves,
                ),
                Table::exported(
                    "artifact_members",
                    "version_id, position, name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256",
                    Moves,
                ),
            ],
        },
        Migration {
            id: "artifacts.revisions",
            requires: &["artifacts.versions"],
            apply: |tx| {
                tx.execute_batch(
                    "ALTER TABLE artifacts ADD COLUMN alternative_of_id TEXT;
                    ALTER TABLE artifact_versions ADD COLUMN starting_version_id TEXT;
                    ALTER TABLE artifact_versions ADD COLUMN restored_from_id TEXT;
                    CREATE TABLE artifact_tags (
                        artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
                        tag_name TEXT NOT NULL REFERENCES tags(name),
                        PRIMARY KEY (artifact_id, tag_name)
                    );",
                )?;
                Ok(())
            },
            tables: &[
                Table::exported(
                    "artifacts",
                    "id, title, summary, type, origin, current_version_id, alternative_of_id",
                    Moves,
                ),
                Table::exported(
                    "artifact_versions",
                    "id, artifact_id, number, predecessor_id, primary_member, origin, starting_version_id, restored_from_id",
                    Moves,
                ),
                Table::exported("artifact_tags", "artifact_id, tag_name", Moves),
            ],
        },
        review::ACCEPTANCES,
        release::RELEASES,
        attempts::ATTEMPTS,
        attempts::ATTEMPT_STOPS,
    ],
};

/// What the whole deliverable is. A member's own format selects its viewer.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactType {
    Design,
    Image,
    Video,
    Audio,
    Presentation,
    Spreadsheet,
    /// The fallback for anything else.
    #[default]
    File,
}

impl ArtifactType {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Design => "design",
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Presentation => "presentation",
            Self::Spreadsheet => "spreadsheet",
            Self::File => "file",
        }
    }
}

/// Where a member's contents come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtifactSource {
    /// A file on disk, stored as a new managed File.
    Path(PathBuf),
    /// A managed File already in the Workspace: its current contents, or one revision.
    File {
        id: String,
        revision: Option<String>,
    },
    /// The member with this name in the starting version, with its exact contents.
    Member(String),
    /// A copy of a private Chat file, made by `Workspace::chat_file_copy`.
    ChatCopy {
        chat_id: String,
        /// Names the file for retries; the copy's own path differs every time.
        from: String,
        path: PathBuf,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewArtifactMember {
    /// Unique within the version; the source filename when omitted.
    pub name: Option<String>,
    pub role: String,
    pub source: ArtifactSource,
}

#[derive(Debug, Clone)]
pub struct NewArtifact {
    pub title: String,
    pub summary: Option<String>,
    pub artifact_type: ArtifactType,
    pub members: Vec<NewArtifactMember>,
    /// The member name that opens first. Optional when there is one member.
    pub primary: Option<String>,
    pub agent: Option<String>,
    /// Make this a separate alternative that started from another Artifact's version.
    pub alternative_of: Option<ArtifactStart>,
    /// One line about the first version. It never changes.
    pub note: Option<String>,
}

/// One version of one Artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactStart {
    pub artifact_id: String,
    pub version_id: String,
}

/// The complete new member set of an existing Artifact.
#[derive(Debug, Clone)]
pub struct ArtifactRevision {
    /// The version the change started from. It must still be current to become current.
    pub expected_version_id: String,
    pub members: Vec<NewArtifactMember>,
    /// When omitted, the starting version's primary if it is still a member.
    pub primary: Option<String>,
    pub agent: Option<String>,
    /// One line about the change. It never changes, and it alone adds no version.
    pub note: Option<String>,
}

/// A change to the Artifact itself. It never adds a version.
#[derive(Debug, Clone, Default)]
pub struct ArtifactEdit {
    pub title: Option<String>,
    /// An empty summary clears it.
    pub summary: Option<String>,
    pub add_tags: Vec<String>,
    pub remove_tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactSaveStatus {
    /// A new version is current.
    Saved,
    /// Nothing was added: current already is this.
    Unchanged,
    /// The starting version is no longer current. The submitted set is kept as
    /// `version`, and current stays `current_version_id`.
    Conflict,
}

/// The outcome of a revision or restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactSave {
    pub status: ArtifactSaveStatus,
    pub expected_version_id: String,
    #[serde(flatten)]
    pub artifact: Artifact,
}

/// One version in an Artifact's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactHistoryEntry {
    pub id: String,
    pub number: u32,
    pub predecessor_id: Option<String>,
    pub starting_version_id: Option<String>,
    pub restored_from_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub origin: RecordOrigin,
    pub current: bool,
    /// False for a submission that current does not descend from.
    pub in_current_history: bool,
    /// Who accepted exactly this version, oldest first.
    pub acceptances: Vec<ArtifactAcceptance>,
    /// The version of the Artifact's most recent acceptance.
    pub latest_accepted: bool,
    /// Present once cleanup released this version's contents.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released: Option<ArtifactRelease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactMember {
    pub name: String,
    pub role: String,
    pub file_id: String,
    pub revision_id: String,
    /// Names the exact stored bytes. Later saves of the File cannot change them.
    pub payload_id: String,
    pub filename: String,
    pub size_bytes: u64,
    pub sha256: String,
}

impl ArtifactMember {
    /// What a person calls this member in an error. A ZIP keeps the name it was first
    /// saved under after another File replaces it, so it goes by its File.
    pub(crate) fn known_as(&self) -> &str {
        if crate::attachment_previews::is_zip_name(&self.filename) {
            &self.filename
        } else {
            &self.name
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactVersion {
    pub id: String,
    /// A display label. Links use `id`.
    pub number: u32,
    /// The version this one follows in history.
    pub predecessor_id: Option<String>,
    /// The version the submitter started from. It can belong to another Artifact, for
    /// the first version of an alternative.
    pub starting_version_id: Option<String>,
    pub restored_from_id: Option<String>,
    /// The short change note saved with the version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub origin: RecordOrigin,
    pub primary: String,
    pub members: Vec<ArtifactMember>,
}

/// An Artifact together with one of its versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub id: String,
    pub title: String,
    pub summary: Option<String>,
    #[serde(rename = "type")]
    pub artifact_type: ArtifactType,
    pub origin: RecordOrigin,
    pub current_version_id: String,
    /// The Artifact this one is a separate alternative of.
    pub alternative_of: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Out of the library's ordinary views. Links to it still open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// The person's own mark.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    /// Present while offline saves compete. `current_version_id` and, when no version
    /// was asked for, `version` then hold the base the contenders share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<ArtifactConflict>,
    pub version: ArtifactVersion,
}

/// Versions saved apart that wait for a person to choose one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactConflict {
    pub base_version_id: String,
    /// In a stable order that says nothing about which to pick.
    pub contenders: Vec<ArtifactVersion>,
}

/// One row of the Artifact list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtifactListing {
    pub id: String,
    pub title: String,
    pub summary: Option<String>,
    #[serde(rename = "type")]
    pub artifact_type: ArtifactType,
    pub current_version_id: String,
    pub number: u32,
    pub primary: String,
    pub member_count: u32,
    /// Offline saves compete; the fields above describe their shared base.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unresolved: bool,
}

const TITLE_LIMIT: usize = 1000;
const SUMMARY_LIMIT: usize = 4000;
const ROLE_LIMIT: usize = 100;
const NOTE_LIMIT: usize = 200;
/// Marks a File folder published by a save that has not committed yet.
const PENDING_MARKER: &str = ".ticketd-artifact-pending";

/// The request text that decides whether a retry carries the same input.
#[derive(Serialize, Deserialize)]
struct SaveRequest {
    operation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    artifact_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    starting_version_id: Option<String>,
    title: String,
    summary: Option<String>,
    artifact_type: ArtifactType,
    primary: String,
    agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    members: Vec<RequestMember>,
}

#[derive(Serialize, Deserialize)]
struct RequestMember {
    name: String,
    role: String,
    source: String,
    /// Digest of a path's contents. A File reference names its contents itself.
    sha256: Option<String>,
}

/// A member whose bytes are ready but not yet part of any version.
enum Staged {
    New {
        folder: tempfile::TempDir,
        file: Box<Attachment>,
        sha256: String,
    },
    Existing {
        file_id: String,
        revision_id: String,
        payload_id: String,
        sha256: String,
    },
    /// A member of the starting version, reused as it is.
    Kept(Box<ArtifactMember>),
    /// Contents an attempt stored that have no File row yet.
    Held(Box<ArtifactMember>),
}

impl Staged {
    fn sha256(&self) -> &str {
        match self {
            Self::New { sha256, .. } | Self::Existing { sha256, .. } => sha256,
            Self::Kept(member) | Self::Held(member) => &member.sha256,
        }
    }
}

/// [`protected_payloads`] where all its tables exist. A sync run asks for them several times
/// for every File, and `table_exists` searches the whole schema each time.
pub(crate) const PROTECTED_PAYLOADS: &str = concat!(
    "SELECT payload_id FROM artifact_members WHERE attachment_id=?1 AND version_id NOT IN (",
    release::released_versions!(),
    ") UNION ALL SELECT payload_id FROM artifact_attempt_files WHERE attachment_id=?1"
);

/// Payloads of this File that some Artifact version opens. Saving, expiry and reclaim
/// must keep them.
pub(crate) fn protected_payloads(
    connection: &Connection,
    attachment_id: &str,
) -> Result<BTreeSet<String>, Error> {
    if let Ok(mut statement) = connection.prepare_cached(PROTECTED_PAYLOADS) {
        return Ok(statement
            .query_map([attachment_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?);
    }
    // Numbered migrations read File history before this module's table exists.
    if !backup::table_exists(connection, "artifact_members")? {
        return Ok(BTreeSet::new());
    }
    // A released version holds nothing.
    let mut sql = String::from("SELECT payload_id FROM artifact_members WHERE attachment_id=?1");
    if let Some(released) = release::released_versions_in(connection)? {
        sql.push_str(&format!(" AND version_id NOT IN ({released})"));
    }
    let mut statement = connection.prepare_cached(&sql)?;
    let mut pinned: BTreeSet<String> = statement
        .query_map([attachment_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    if backup::table_exists(connection, "artifact_attempt_files")? {
        let mut statement = connection.prepare_cached(
            "SELECT payload_id FROM artifact_attempt_files WHERE attachment_id=?1",
        )?;
        for payload in statement.query_map([attachment_id], |row| row.get(0))? {
            pinned.insert(payload?);
        }
    }
    Ok(pinned)
}

/// The locator and size of every payload a version needs, for backup validation.
/// Contents that sync named and this desktop never stored are not among them.
pub(crate) fn retained_locators(connection: &Connection) -> Result<Vec<(String, u64)>, Error> {
    if !backup::table_exists(connection, "artifact_members")? {
        return Ok(Vec::new());
    }
    let mut sql = String::from(
        "SELECT DISTINCT attachment_id, payload_id, filename, size_bytes
         FROM artifact_members WHERE 1",
    );
    if let Some(released) = release::released_versions_in(connection)? {
        sql.push_str(&format!(" AND version_id NOT IN ({released})"));
    }
    if backup::table_exists(connection, "artifact_awaited_payloads")? {
        sql.push_str(" AND payload_id NOT IN (SELECT payload_id FROM artifact_awaited_payloads)");
    }
    if backup::table_exists(connection, "artifact_attempt_files")? {
        sql.push_str(
            " UNION SELECT attachment_id, payload_id, filename, size_bytes FROM artifact_attempt_files",
        );
    }
    let mut statement = connection.prepare(&sql)?;
    Ok(statement
        .query_map([], |row| {
            Ok((
                locator(
                    &row.get::<_, String>(0)?,
                    &row.get::<_, String>(1)?,
                    &row.get::<_, String>(2)?,
                ),
                row.get(3)?,
            ))
        })?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn locator(file_id: &str, payload_id: &str, filename: &str) -> String {
    format!(
        "{}/bytes/{filename}",
        attachment_revisions::payload_directory(file_id, payload_id)
    )
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Artifact(message.into())
}

fn one_line(value: &str, what: &str, limit: usize) -> Result<String, Error> {
    let value = value.trim();
    if value.is_empty() || value.chars().any(char::is_control) || value.chars().count() > limit {
        return Err(invalid(format!(
            "{what} must be one non-empty line of at most {limit} characters"
        )));
    }
    Ok(value.to_owned())
}

/// An empty note is no note.
fn normalize_note(note: Option<String>) -> Result<Option<String>, Error> {
    note.filter(|note| !note.trim().is_empty())
        .map(|note| one_line(&note, "the note", NOTE_LIMIT))
        .transpose()
}

fn normalize_summary(summary: Option<String>) -> Result<Option<String>, Error> {
    let summary = summary
        .map(|summary| summary.trim().to_owned())
        .filter(|summary| !summary.is_empty());
    if summary
        .as_ref()
        .is_some_and(|summary| summary.chars().count() > SUMMARY_LIMIT)
    {
        return Err(invalid(format!(
            "the summary can be at most {SUMMARY_LIMIT} characters"
        )));
    }
    Ok(summary)
}

/// Name and check every member, and resolve which one opens first. `base_primary` is the
/// starting version's primary, used when none is named.
fn normalize_members(
    connection: &Connection,
    members: &mut [NewArtifactMember],
    primary: Option<&str>,
    base_primary: Option<&str>,
) -> Result<String, Error> {
    name_members(connection, members)?;
    let named = |wanted: &str| {
        members
            .iter()
            .filter_map(|member| member.name.as_ref())
            .find(|name| *name == wanted)
            .cloned()
    };
    match primary {
        Some(primary) => {
            named(primary).ok_or_else(|| invalid(format!("no member is named '{primary}'")))
        }
        None => base_primary
            .and_then(named)
            .or_else(|| match members {
                [only] => only.name.clone(),
                _ => None,
            })
            .ok_or_else(|| invalid("name the primary member that opens first")),
    }
}

/// Name and check every member; one without a name takes its file's. Names are unique,
/// whatever their case.
fn name_members(connection: &Connection, members: &mut [NewArtifactMember]) -> Result<(), Error> {
    if members.is_empty() {
        return Err(invalid("add at least one member"));
    }
    let mut names = HashSet::new();
    for member in &mut *members {
        member.role = one_line(&member.role, "a member role", ROLE_LIMIT)?;
        if let Some(name) = &member.name
            && (!attachments::valid_filename(name) || name.chars().any(char::is_control))
        {
            return Err(invalid(format!(
                "member name '{name}' must be a plain filename"
            )));
        }
    }
    let unnamed_file_ids: Vec<&str> = members
        .iter()
        .filter(|member| member.name.is_none())
        .filter_map(|member| match &member.source {
            ArtifactSource::File { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let batched_file_names = unnamed_file_ids.len() > 1;
    let filenames_by_id: HashMap<String, String> = if batched_file_names {
        let ids_json = serde_json::to_string(&unnamed_file_ids)?;
        let mut stmt = connection.prepare_cached(
            "SELECT a.id, a.original_filename
             FROM json_each(?1) j
             JOIN attachments a ON a.id = j.value",
        )?;
        stmt.query_map([&ids_json], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?
    } else {
        HashMap::new()
    };
    for member in &mut *members {
        if member.name.is_none() {
            member.name = Some(match &member.source {
                ArtifactSource::Path(path) | ArtifactSource::ChatCopy { path, .. } => path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| invalid("a member path must name a file"))?
                    .to_owned(),
                ArtifactSource::Member(name) => name.clone(),
                ArtifactSource::File { id, .. } => {
                    if batched_file_names {
                        filenames_by_id
                            .get(id)
                            .cloned()
                            .ok_or_else(|| invalid(format!("there is no File {id}")))?
                    } else {
                        connection
                            .prepare_cached(
                                "SELECT original_filename FROM attachments WHERE id = ?1",
                            )?
                            .query_row([id], |row| row.get(0))
                            .optional()?
                            .ok_or_else(|| invalid(format!("there is no File {id}")))?
                    }
                }
            });
        }
        let name = member.name.as_deref().unwrap_or_default();
        // Export writes members side by side, and some filesystems ignore case.
        if !names.insert(name.to_lowercase()) {
            return Err(invalid(format!(
                "two members are named '{name}'; give each its own name"
            )));
        }
    }
    Ok(())
}

fn source_text(source: &ArtifactSource) -> Result<String, Error> {
    Ok(match source {
        ArtifactSource::Path(path) => path
            .to_str()
            .ok_or_else(|| invalid("file path must be valid Unicode"))?
            .to_owned(),
        ArtifactSource::File { id, revision } => match revision {
            Some(revision) => format!("file:{id}~{revision}"),
            None => format!("file:{id}"),
        },
        ArtifactSource::Member(name) => format!("member:{name}"),
        ArtifactSource::ChatCopy { from, .. } => from.clone(),
    })
}

fn request_members(members: &[NewArtifactMember]) -> Result<Vec<RequestMember>, Error> {
    members
        .iter()
        .map(|member| {
            Ok(RequestMember {
                name: member.name.clone().unwrap_or_default(),
                role: member.role.clone(),
                source: source_text(&member.source)?,
                sha256: None,
            })
        })
        .collect()
}

/// What makes two versions the same handoff: the primary, and each member's name, role
/// and contents. Order and File identity do not.
pub(crate) type VersionKey<'a> = (&'a str, BTreeSet<(&'a str, &'a str, &'a str)>);

fn handoff_key<'a>(
    primary: &'a str,
    members: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> (&'a str, BTreeSet<(&'a str, &'a str, &'a str)>) {
    (primary, members.collect())
}

pub(crate) fn version_key(version: &ArtifactVersion) -> VersionKey<'_> {
    handoff_key(
        &version.primary,
        version
            .members
            .iter()
            .map(|m| (m.name.as_str(), m.role.as_str(), m.sha256.as_str())),
    )
}

/// `onto` with what `draft` changed from `base`: its primary's name and its Files, matched
/// by name whatever its case. Where both changed a File the draft's is taken; one that
/// only `onto` changed stays, even when the draft removed it.
fn draft_onto(
    base: &ArtifactVersion,
    draft: &ArtifactVersion,
    onto: &ArtifactVersion,
) -> (String, Vec<ArtifactMember>) {
    let find = |version: &ArtifactVersion, name: &str| {
        version
            .members
            .iter()
            .find(|member| member.name.eq_ignore_ascii_case(name))
            .cloned()
    };
    let same = |a: &ArtifactMember, b: &ArtifactMember| a.role == b.role && a.sha256 == b.sha256;
    let changed = |name: &str| match (find(base, name), find(draft, name)) {
        (Some(was), Some(drafted)) => was.sha256 != drafted.sha256,
        (was, drafted) => was.is_some() != drafted.is_some(),
    };
    // The draft's list of screens needs the pages the draft held.
    let relisted = find(draft, ARTIFACT_DESIGN_MEMBER).is_some() && changed(ARTIFACT_DESIGN_MEMBER);
    let added = draft
        .members
        .iter()
        .filter(|member| find(onto, &member.name).is_none());
    let mut members: Vec<ArtifactMember> = onto
        .members
        .iter()
        .chain(added)
        .filter_map(|member| {
            let name = &member.name;
            match (find(base, name), find(draft, name), find(onto, name)) {
                (Some(was), Some(drafted), Some(current)) => {
                    let role = if was.role == drafted.role {
                        current.role.clone()
                    } else {
                        drafted.role.clone()
                    };
                    let file = if was.sha256 == drafted.sha256 {
                        current
                    } else {
                        drafted
                    };
                    Some(ArtifactMember { role, ..file })
                }
                (Some(was), Some(drafted), None) => {
                    (relisted || !same(&was, &drafted)).then_some(drafted)
                }
                (Some(was), None, Some(current)) => (!same(&was, &current)).then_some(current),
                (None, drafted, current) => drafted.or(current),
                (Some(_), None, None) => None,
            }
        })
        .collect();
    // What the draft shows first comes first when it chose or changed that File.
    let chosen = !base.primary.eq_ignore_ascii_case(&draft.primary) || changed(&draft.primary);
    let first = if chosen { draft } else { onto };
    let held = members
        .iter()
        .find(|member| member.name.eq_ignore_ascii_case(&first.primary))
        .map(|member| member.name.clone());
    let primary = held.unwrap_or_else(|| {
        members.extend(find(first, &first.primary));
        first.primary.clone()
    });
    (primary, members)
}

fn path_digest(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    file.metadata().ok()?.is_file().then_some(())?;
    backup_archive::digest(&mut file).ok()
}

impl Workspace {
    /// Save one new Artifact with its first version, all members or nothing. Retrying the
    /// same request ID with the same input returns the first result.
    pub fn save_artifact(
        &mut self,
        request_id: &str,
        mut new: NewArtifact,
    ) -> Result<Artifact, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        new.title = one_line(&new.title, "the title", TITLE_LIMIT)?;
        new.summary = normalize_summary(new.summary)?;
        new.note = normalize_note(new.note)?;
        let primary = normalize_members(
            &self.connection,
            &mut new.members,
            new.primary.as_deref(),
            None,
        )?;
        let start = new.alternative_of.as_ref();
        let mut request = SaveRequest {
            operation: "save_artifact".into(),
            artifact_id: start.map(|start| start.artifact_id.clone()),
            starting_version_id: start.map(|start| start.version_id.clone()),
            title: new.title.clone(),
            summary: new.summary.clone(),
            artifact_type: new.artifact_type,
            primary: primary.clone(),
            agent: new.agent.clone(),
            note: new.note.clone(),
            members: request_members(&new.members)?,
        };
        // Held through commit: File contents cannot be replaced or purged while members
        // are read, and an uncommitted folder is never mistaken for an abandoned one.
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = self.replay_save(request_id, &new.members, &mut request)? {
            return Ok(outcome);
        }
        let base = start
            .map(|start| {
                self.artifact(&start.artifact_id, Some(&start.version_id))
                    .map(|artifact| artifact.version)
            })
            .transpose()?;
        let root = self.attachment_directory()?;
        let staged = self.stage(&root, &new.members, base.as_ref(), &mut request)?;
        let request = serde_json::to_string(&request)?;
        self.publish(request_id, &request, |tx, published| {
            let time = provenance::now(tx)?;
            let origin = RecordOrigin::capture(tx, time, new.agent.as_deref(), Some("Artifact"))?;
            let members = commit_members(tx, &root, &new.members, &staged, &origin, published)?;
            let version = ArtifactVersion {
                id: Uuid::new_v4().to_string(),
                number: 1,
                predecessor_id: None,
                starting_version_id: start.map(|start| start.version_id.clone()),
                restored_from_id: None,
                note: new.note.clone(),
                origin: origin.clone(),
                primary: primary.clone(),
                members,
            };
            let artifact = Artifact {
                id: Uuid::new_v4().to_string(),
                title: new.title.clone(),
                summary: new.summary.clone(),
                artifact_type: new.artifact_type,
                origin,
                current_version_id: version.id.clone(),
                alternative_of: start.map(|start| start.artifact_id.clone()),
                tags: Vec::new(),
                archived: false,
                favorite: false,
                unresolved: None,
                version,
            };
            insert_artifact(tx, &artifact)?;
            insert_version(tx, &artifact.id, &artifact.version)?;
            chats::artifacts::saved(tx, &artifact.version.id, &new.members)?;
            if let Some(start) = &new.alternative_of {
                discussions::revisions::decided(
                    tx,
                    &start.version_id,
                    &artifact.id,
                    &artifact.version.id,
                )?;
            }
            Ok(artifact)
        })
    }

    /// Save the complete new member set of an Artifact. It becomes current only when the
    /// expected version still is; otherwise it is kept beside current as a conflict.
    pub fn revise_artifact(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        revision: ArtifactRevision,
    ) -> Result<ArtifactSave, Error> {
        self.revise(request_id, artifact_id, revision, false)
    }

    /// As [`Self::revise_artifact`], but when the expected version is not current nothing
    /// is kept: the answer is a conflict with the current version.
    pub(crate) fn revise_artifact_if_current(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        revision: ArtifactRevision,
    ) -> Result<ArtifactSave, Error> {
        self.revise(request_id, artifact_id, revision, true)
    }

    fn revise(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        mut revision: ArtifactRevision,
        only_current: bool,
    ) -> Result<ArtifactSave, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        revision.note = normalize_note(revision.note)?;
        let _files = self.attachment_backup_lock()?;
        // Versions never change, so the starting set can be read before the write.
        let expected = revision.expected_version_id.clone();
        let base = self.artifact(artifact_id, Some(&expected))?.version;
        let primary = normalize_members(
            &self.connection,
            &mut revision.members,
            revision.primary.as_deref(),
            Some(&base.primary),
        )?;
        let mut request = SaveRequest {
            operation: "revise_artifact".into(),
            artifact_id: Some(artifact_id.to_owned()),
            starting_version_id: Some(expected.clone()),
            title: String::new(),
            summary: None,
            artifact_type: ArtifactType::default(),
            primary: primary.clone(),
            agent: revision.agent.clone(),
            note: revision.note.clone(),
            members: request_members(&revision.members)?,
        };
        if let Some(outcome) = self.replay_save(request_id, &revision.members, &mut request)? {
            return Ok(outcome);
        }
        let root = self.attachment_directory()?;
        let staged = self.stage(&root, &revision.members, Some(&base), &mut request)?;
        let request = serde_json::to_string(&request)?;
        let submitted = handoff_key(
            &primary,
            revision
                .members
                .iter()
                .zip(&staged)
                .map(|(member, staged)| {
                    (
                        member.name.as_deref().unwrap_or_default(),
                        member.role.as_str(),
                        staged.sha256(),
                    )
                }),
        );
        self.publish(request_id, &request, |tx, published| {
            // Read under the write lock: nothing can move current before the commit.
            let current = read_artifact(tx, artifact_id, None)?;
            let outcome = |status, artifact| ArtifactSave {
                status,
                expected_version_id: expected.clone(),
                artifact,
            };
            let asked = discussions::revisions::answering(tx, artifact_id)?;
            if let Some(asked) = &asked
                && let Some((status, kept)) = asked.settle(tx, &current, &expected, &submitted)?
            {
                return Ok(outcome(status, kept));
            }
            let unresolved = current.unresolved.is_some();
            if !unresolved && version_key(&current.version) == submitted {
                return Ok(outcome(ArtifactSaveStatus::Unchanged, current));
            }
            // While saves compete nothing else can take current: choose first.
            let stale = unresolved || current.current_version_id != expected;
            if stale && only_current {
                return Ok(outcome(ArtifactSaveStatus::Conflict, current));
            }
            if stale {
                for id in submissions_from(tx, artifact_id, &expected)? {
                    let kept = read_artifact(tx, artifact_id, Some(&id))?;
                    if version_key(&kept.version) == submitted {
                        if let Some(asked) = &asked {
                            asked.kept_aside(tx, &kept.version.id)?;
                        }
                        return Ok(outcome(ArtifactSaveStatus::Conflict, kept));
                    }
                }
            }
            let time = provenance::now(tx)?;
            let origin =
                RecordOrigin::capture(tx, time, revision.agent.as_deref(), Some("Artifact"))?;
            let members =
                commit_members(tx, &root, &revision.members, &staged, &origin, published)?;
            let version = ArtifactVersion {
                id: Uuid::new_v4().to_string(),
                number: next_number(
                    tx,
                    artifact_id,
                    if stale {
                        base.number
                    } else {
                        current.version.number
                    },
                )?,
                predecessor_id: Some(expected.clone()),
                starting_version_id: Some(expected.clone()),
                restored_from_id: None,
                note: revision.note.clone(),
                origin,
                primary: primary.clone(),
                members,
            };
            insert_version(tx, artifact_id, &version)?;
            chats::artifacts::saved(tx, &version.id, &revision.members)?;
            if stale {
                tx.execute(
                    "INSERT INTO artifact_kept_aside(version_id, artifact_id) VALUES (?1, ?2)",
                    params![version.id, artifact_id],
                )?;
            } else {
                set_current(tx, artifact_id, &version.id)?;
            }
            if let Some(asked) = &asked {
                if stale {
                    asked.kept_aside(tx, &version.id)?;
                } else {
                    asked.saved(tx, &version.id)?;
                }
            }
            let status = if stale {
                ArtifactSaveStatus::Conflict
            } else {
                ArtifactSaveStatus::Saved
            };
            Ok(outcome(
                status,
                read_artifact(tx, artifact_id, Some(&version.id))?,
            ))
        })
    }

    /// Add a new current version with exactly the members of an earlier one. Nothing is
    /// restored when current is no longer the expected version.
    pub fn restore_artifact(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        version_id: &str,
        expected_version_id: &str,
        agent: Option<&str>,
    ) -> Result<ArtifactSave, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let request = serde_json::to_string(&(
            "restore_artifact",
            artifact_id,
            version_id,
            expected_version_id,
            agent,
        ))?;
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        let source = self.artifact(artifact_id, Some(version_id))?.version;
        self.require_complete(&source)?;
        self.publish(request_id, &request, |tx, _| {
            let current = read_artifact(tx, artifact_id, None)?;
            let outcome = |status, artifact| ArtifactSave {
                status,
                expected_version_id: expected_version_id.to_owned(),
                artifact,
            };
            if current.unresolved.is_some() {
                return Err(invalid(
                    "conflict: current is unresolved; choose a version first. Nothing was restored",
                ));
            }
            if current.current_version_id != expected_version_id {
                // The same restore, already applied by an independent repeat.
                if current.version.restored_from_id.as_deref() == Some(version_id)
                    && current.version.predecessor_id.as_deref() == Some(expected_version_id)
                {
                    return Ok(outcome(ArtifactSaveStatus::Unchanged, current));
                }
                return Err(invalid(format!(
                    "conflict: current is version {}, not the expected {expected_version_id}; nothing was restored",
                    current.current_version_id
                )));
            }
            let asked = discussions::revisions::answering(tx, artifact_id)?;
            if let Some(asked) = &asked {
                asked.may_restore(tx, expected_version_id)?;
            }
            let time = provenance::now(tx)?;
            let version = ArtifactVersion {
                id: Uuid::new_v4().to_string(),
                number: next_number(tx, artifact_id, current.version.number)?,
                predecessor_id: Some(expected_version_id.to_owned()),
                starting_version_id: Some(expected_version_id.to_owned()),
                note: None,
                restored_from_id: Some(version_id.to_owned()),
                origin: RecordOrigin::capture(tx, time, agent, Some("Artifact"))?,
                primary: source.primary.clone(),
                members: source.members.clone(),
            };
            insert_version(tx, artifact_id, &version)?;
            chats::artifacts::saved(tx, &version.id, &[])?;
            set_current(tx, artifact_id, &version.id)?;
            if let Some(asked) = &asked {
                asked.saved(tx, &version.id)?;
            }
            discussions::revisions::decided(tx, version_id, artifact_id, &version.id)?;
            Ok(outcome(
                ArtifactSaveStatus::Saved,
                read_artifact(tx, artifact_id, None)?,
            ))
        })
    }

    /// Save current with only what a draft changed from the version it started from: the
    /// Files it added, changed or removed, and its primary when it chose another. A File
    /// both changed takes the draft's; one the draft removed but current changed stays.
    ///
    /// The new version names the draft in `restored_from_id`, which is how a kept-aside
    /// save counts as applied; it is not a restore of the draft's set. It is saved even when
    /// current already holds every change, or the draft would never stop waiting.
    pub fn apply_artifact_draft(
        &mut self,
        request_id: &str,
        artifact_id: &str,
        draft_id: &str,
        expected_version_id: &str,
        agent: Option<&str>,
    ) -> Result<ArtifactSave, Error> {
        if request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let request = serde_json::to_string(&(
            "apply_artifact_draft",
            artifact_id,
            draft_id,
            expected_version_id,
            agent,
        ))?;
        let _files = self.attachment_backup_lock()?;
        if let Some(outcome) = write_scope::replay_outcome(&self.connection, request_id, &request)?
        {
            return Ok(outcome);
        }
        // Versions never change, so all three can be read before the write.
        let draft = self.artifact(artifact_id, Some(draft_id))?.version;
        let kept_aside: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM artifact_kept_aside WHERE version_id=?1)",
            [draft_id],
            |row| row.get(0),
        )?;
        let base = draft
            .starting_version_id
            .as_deref()
            .filter(|_| kept_aside)
            .ok_or_else(|| invalid(format!("version {draft_id} is not a saved draft")))?;
        let base = self.artifact(artifact_id, Some(base))?.version;
        self.require_complete(&draft)?;
        let onto = self
            .artifact(artifact_id, Some(expected_version_id))?
            .version;
        let (primary, members) = draft_onto(&base, &draft, &onto);
        self.publish(request_id, &request, |tx, _| {
            let current = read_artifact(tx, artifact_id, None)?;
            let outcome = |status, artifact| ArtifactSave {
                status,
                expected_version_id: expected_version_id.to_owned(),
                artifact,
            };
            if current.unresolved.is_some() {
                return Err(invalid(
                    "conflict: current is unresolved; choose a version first. Nothing was applied",
                ));
            }
            if current.current_version_id != expected_version_id {
                // The same draft, already applied by an independent repeat.
                if current.version.restored_from_id.as_deref() == Some(draft_id)
                    && current.version.predecessor_id.as_deref() == Some(expected_version_id)
                {
                    return Ok(outcome(ArtifactSaveStatus::Unchanged, current));
                }
                return Err(invalid(format!(
                    "conflict: current is version {}, not the expected {expected_version_id}; nothing was applied",
                    current.current_version_id
                )));
            }
            let time = provenance::now(tx)?;
            let version = ArtifactVersion {
                id: Uuid::new_v4().to_string(),
                number: next_number(tx, artifact_id, current.version.number)?,
                predecessor_id: Some(expected_version_id.to_owned()),
                starting_version_id: Some(expected_version_id.to_owned()),
                note: draft.note.clone(),
                restored_from_id: Some(draft_id.to_owned()),
                origin: RecordOrigin::capture(tx, time, agent, Some("Artifact"))?,
                primary: primary.clone(),
                members: members.clone(),
            };
            insert_version(tx, artifact_id, &version)?;
            chats::artifacts::saved(tx, &version.id, &[])?;
            set_current(tx, artifact_id, &version.id)?;
            discussions::revisions::decided(tx, draft_id, artifact_id, &version.id)?;
            Ok(outcome(
                ArtifactSaveStatus::Saved,
                read_artifact(tx, artifact_id, None)?,
            ))
        })
    }

    /// Change the title, summary or tags. No version is added.
    pub fn edit_artifact(&mut self, id: &str, edit: ArtifactEdit) -> Result<Artifact, Error> {
        let title = edit
            .title
            .map(|title| one_line(&title, "the title", TITLE_LIMIT))
            .transpose()?;
        let summary = edit
            .summary
            .map(|summary| normalize_summary(Some(summary)))
            .transpose()?;
        let added = edit
            .add_tags
            .iter()
            .map(|tag| tags::normalize_new(tag))
            .collect::<Result<Vec<_>, _>>()?;
        let removed = edit
            .remove_tags
            .iter()
            .map(|tag| tags::normalize(tag))
            .collect::<Result<Vec<_>, _>>()?;
        write_scope::run(&self.connection, |tx| {
            let exists = tx
                .prepare_cached("SELECT 1 FROM artifacts WHERE id=?1")?
                .query_row([id], |_| Ok(()))
                .optional()?
                .is_some();
            if !exists {
                return Err(attempts::refusal(tx, id)?.unwrap_or_else(|| {
                    invalid(format!(
                        "'{id}' was not found; use artifact list to find an Artifact ID"
                    ))
                }));
            }
            if let Some(title) = &title {
                tx.prepare_cached("UPDATE artifacts SET title=?2 WHERE id=?1 AND title<>?2")?
                    .execute(params![id, title])?;
            }
            if let Some(summary) = &summary {
                tx.prepare_cached(
                    "UPDATE artifacts SET summary=?2 WHERE id=?1 AND summary IS NOT ?2",
                )?
                .execute(params![id, summary])?;
            }
            for tag in &added {
                tags::ensure_name(tx, tag)?;
                tx.prepare_cached(
                    "INSERT OR IGNORE INTO artifact_tags(artifact_id, tag_name) VALUES (?1, ?2)",
                )?
                .execute(params![id, tag])?;
            }
            for tag in &removed {
                tx.prepare_cached(
                    "DELETE FROM artifact_tags WHERE artifact_id=?1 AND tag_name=?2",
                )?
                .execute(params![id, tag])?;
            }
            read_artifact(tx, id, None)
        })
    }

    /// Every version, oldest first.
    pub fn artifact_history(&self, id: &str) -> Result<Vec<ArtifactHistoryEntry>, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let found: Option<String> = tx
                .prepare_cached("SELECT current_version_id FROM artifacts WHERE id=?1")?
                .query_row([id], |row| row.get(0))
                .optional()?;
            let Some(current) = found else {
                return Err(attempts::refusal(tx, id)?.unwrap_or_else(|| {
                    invalid(format!(
                        "'{id}' was not found; use artifact list to find an Artifact ID"
                    ))
                }));
            };
            let unresolved = !artifact_heads::heads(tx, id)?.contenders.is_empty();
            let mut statement = tx.prepare_cached(
                "SELECT id, number, predecessor_id, starting_version_id, restored_from_id, origin, note
                 FROM artifact_versions WHERE artifact_id=?1 ORDER BY rowid",
            )?;
            let mut entries = statement
                .query_map([id], |row| {
                    let id: String = row.get(0)?;
                    Ok(ArtifactHistoryEntry {
                        current: !unresolved && id == current,
                        id,
                        number: row.get(1)?,
                        predecessor_id: row.get(2)?,
                        starting_version_id: row.get(3)?,
                        restored_from_id: row.get(4)?,
                        origin: json_column(row, 5)?,
                        note: row.get(6)?,
                        in_current_history: false,
                        acceptances: Vec::new(),
                        latest_accepted: false,
                        released: None,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let predecessors: HashMap<_, _> = entries
                .iter()
                .map(|entry| (entry.id.clone(), entry.predecessor_id.clone()))
                .collect();
            let mut line = HashSet::new();
            let mut next = Some(current);
            while let Some(id) = next {
                next = predecessors.get(&id).cloned().flatten();
                if !line.insert(id) {
                    break;
                }
            }
            let accepted = review::acceptances(tx, id)?;
            let latest = accepted.last().map(|accepted| accepted.version_id.clone());
            let mut accepted_by_version: HashMap<String, Vec<ArtifactAcceptance>> = HashMap::new();
            for item in accepted {
                accepted_by_version
                    .entry(item.version_id.clone())
                    .or_default()
                    .push(item);
            }
            let mut released = release::releases(tx, id)?;
            for entry in &mut entries {
                entry.in_current_history = line.contains(&entry.id);
                entry.released = released.remove(&entry.id);
                entry.latest_accepted = latest.as_ref() == Some(&entry.id);
                entry.acceptances = accepted_by_version.remove(&entry.id).unwrap_or_default();
            }
            Ok(entries)
        })
    }

    /// Run one save under the write lock, store its outcome for retries, and remove the
    /// File folders it published if it does not commit.
    fn publish<T: Serialize + serde::de::DeserializeOwned>(
        &self,
        request_id: &str,
        request: &str,
        save: impl FnOnce(&Connection, &mut Vec<PathBuf>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut published = Vec::new();
        let result = write_scope::run(&self.connection, |tx| {
            if let Some(outcome) = write_scope::replay_outcome(tx, request_id, request)? {
                return Ok(outcome);
            }
            crate::upload_destination::reject_reserved_request(tx, request_id)?;
            let outcome = save(tx, &mut published)?;
            write_scope::save_outcome(tx, request_id, request, &outcome)?;
            Ok(outcome)
        });
        match &result {
            Ok(_) => {
                for folder in &published {
                    // A leftover marker is harmless once the File is registered.
                    let _ = fs::remove_file(folder.join(PENDING_MARKER));
                }
            }
            Err(_) => {
                for folder in &published {
                    if let Err(error) = fs::remove_dir_all(folder) {
                        tracing::warn!(%error, "Could not remove an unpublished Artifact file");
                    }
                }
            }
        }
        result
    }

    /// The stored outcome of an earlier save with this ID, when the input is the same.
    /// A source that has since disappeared cannot be different input.
    fn replay_save<T: serde::de::DeserializeOwned>(
        &self,
        request_id: &str,
        members: &[NewArtifactMember],
        request: &mut SaveRequest,
    ) -> Result<Option<T>, Error> {
        let Some((previous, _)) = write_scope::request_outcome(&self.connection, request_id)?
        else {
            return Ok(None);
        };
        let conflict = || Error::RequestConflict(request_id.to_owned());
        let stored: SaveRequest = serde_json::from_str(&previous).map_err(|_| conflict())?;
        for (index, (member, requested)) in members.iter().zip(&mut request.members).enumerate() {
            if let ArtifactSource::Path(path) | ArtifactSource::ChatCopy { path, .. } =
                &member.source
            {
                requested.sha256 = path_digest(path).or_else(|| {
                    stored
                        .members
                        .get(index)
                        .and_then(|member| member.sha256.clone())
                });
            }
        }
        write_scope::replay_outcome(
            &self.connection,
            request_id,
            &serde_json::to_string(request)?,
        )
    }

    /// Ready every member's bytes. A member that matches the starting version's name and
    /// contents reuses it, so unchanged contents are never stored twice.
    fn stage(
        &self,
        root: &Path,
        members: &[NewArtifactMember],
        base: Option<&ArtifactVersion>,
        request: &mut SaveRequest,
    ) -> Result<Vec<Staged>, Error> {
        let base_member = |name: &str| {
            base.and_then(|version| version.members.iter().find(|member| member.name == name))
        };
        let limit = self.attachment_upload_limit()?;
        let base_attachments = match base {
            Some(version) => {
                let ids: Vec<&str> = version
                    .members
                    .iter()
                    .map(|member| member.file_id.as_str())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                read_attachments_by_id(&self.connection, &ids)?
            }
            None => HashMap::new(),
        };
        let base_retained = match base {
            Some(version)
                if members
                    .iter()
                    .any(|member| matches!(member.source, ArtifactSource::Member(_))) =>
            {
                Some(release::ensure_retained(&self.connection, &version.id))
            }
            _ => None,
        };
        let mut jobs: Vec<Option<StageJob<'_>>> = Vec::with_capacity(members.len());
        for member in members {
            let name = member.name.as_deref().unwrap_or_default();
            let job = match &member.source {
                ArtifactSource::Path(path) | ArtifactSource::ChatCopy { path, .. } => {
                    let kept = base_member(name).map(|kept| {
                        let snapshot =
                            member_snapshot_file(&self.connection, &base_attachments, kept);
                        (kept, Some(snapshot))
                    });
                    StageJob::Path { path, kept }
                }
                ArtifactSource::File { id, revision } => StageJob::Existing {
                    id: id.as_str(),
                    prepared: Box::new(attachment_revisions::pinnable_revision(
                        &self.connection,
                        id,
                        revision.as_deref(),
                    )),
                },
                ArtifactSource::Member(source) => {
                    let kept = match &base_retained {
                        Some(Err(error)) => Err(invalid(match error {
                            Error::Artifact(message) => message.clone(),
                            other => other.to_string(),
                        })),
                        _ => match base_member(source) {
                            Some(kept) => Ok((
                                kept,
                                member_snapshot_file(&self.connection, &base_attachments, kept),
                            )),
                            None => Err(invalid(format!(
                                "the starting version has no member '{source}'"
                            ))),
                        },
                    };
                    StageJob::Member { kept }
                }
            };
            jobs.push(Some(job));
        }
        let canonical_root =
            crate::attachment_previews::canonical_attachment_root(&self.connection);
        let root_ref = canonical_root.as_deref();
        let outcomes: Vec<StageOutcome> = if jobs.len() < 2 {
            jobs.into_iter()
                .flatten()
                .map(|job| run_stage_job(root, root_ref, limit, job))
                .collect()
        } else {
            let workers = crate::attachment_previews::io_worker_count(jobs.len());
            let chunk_size = jobs.len().div_ceil(workers);
            let mut results: Vec<Option<StageOutcome>> = (0..jobs.len()).map(|_| None).collect();
            std::thread::scope(|scope| {
                for (chunk, out) in jobs
                    .chunks_mut(chunk_size)
                    .zip(results.chunks_mut(chunk_size))
                {
                    scope.spawn(move || {
                        for (job_slot, out_slot) in chunk.iter_mut().zip(out.iter_mut()) {
                            if let Some(job) = job_slot.take() {
                                *out_slot = Some(run_stage_job(root, root_ref, limit, job));
                            }
                        }
                    });
                }
            });
            results.into_iter().flatten().collect()
        };
        let mut staged = Vec::with_capacity(members.len());
        for (outcome, requested) in outcomes.into_iter().zip(&mut request.members) {
            let (prepared, sha256) = outcome?;
            if let Some(sha256) = sha256 {
                requested.sha256 = Some(sha256);
            }
            staged.push(prepared);
        }
        Ok(staged)
    }

    /// The exact stored bytes of a member, checked against its digest.
    pub(crate) fn open_member(&self, member: &ArtifactMember) -> Result<File, Error> {
        self.open_member_at(member).map(|(_, bytes)| bytes)
    }

    /// [`Self::open_member`], with where the checked bytes are.
    pub(crate) fn open_member_at(
        &self,
        member: &ArtifactMember,
    ) -> Result<(std::path::PathBuf, File), Error> {
        let missing = |reason: String| {
            invalid(format!(
                "member '{}' is unavailable: {reason}",
                member.known_as()
            ))
        };
        let mut file = attachments::read_attachment(&self.connection, &member.file_id)?;
        file.locator = locator(&member.file_id, &member.payload_id, &member.filename);
        file.original_filename.clone_from(&member.filename);
        file.size_bytes = Some(member.size_bytes);
        let (path, mut bytes) = crate::attachment_previews::open_snapshot(&self.connection, &file)
            .map_err(|error| missing(error.message))?;
        if backup_archive::digest(&mut bytes)? != member.sha256 {
            return Err(missing("its stored bytes changed".into()));
        }
        bytes.rewind()?;
        Ok((path, bytes))
    }

    pub(super) fn verify_members(&self, members: &[ArtifactMember]) -> Vec<Result<(), Error>> {
        if members.is_empty() {
            return Vec::new();
        }
        let file_ids: Vec<&str> = members
            .iter()
            .map(|member| member.file_id.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let by_id = match read_attachments_by_id(&self.connection, &file_ids) {
            Ok(by_id) => by_id,
            Err(error) => {
                let message = error.to_string();
                return members
                    .iter()
                    .map(|_| Err(invalid(message.clone())))
                    .collect();
            }
        };
        let mut snapshots: Vec<Option<Result<Attachment, Error>>> = members
            .iter()
            .map(|member| Some(member_snapshot_file(&self.connection, &by_id, member)))
            .collect();
        let canonical_root =
            crate::attachment_previews::canonical_attachment_root(&self.connection);
        let root_ref = canonical_root.as_deref();
        if members.len() < 2 {
            return members
                .iter()
                .zip(snapshots)
                .filter_map(|(member, snapshot)| {
                    snapshot.map(|snap| verify_member_under(root_ref, snap, member))
                })
                .collect();
        }
        let workers = crate::attachment_previews::io_worker_count(members.len());
        let chunk_size = members.len().div_ceil(workers);
        let mut results: Vec<Option<Result<(), Error>>> =
            (0..members.len()).map(|_| None).collect();
        std::thread::scope(|scope| {
            for ((member_chunk, snap_chunk), out_chunk) in members
                .chunks(chunk_size)
                .zip(snapshots.chunks_mut(chunk_size))
                .zip(results.chunks_mut(chunk_size))
            {
                scope.spawn(move || {
                    for ((member, snap_slot), out_slot) in member_chunk
                        .iter()
                        .zip(snap_chunk.iter_mut())
                        .zip(out_chunk.iter_mut())
                    {
                        if let Some(snap) = snap_slot.take() {
                            *out_slot = Some(verify_member_under(root_ref, snap, member));
                        }
                    }
                });
            }
        });
        results.into_iter().flatten().collect()
    }

    fn stage_member(&self, root: &Path, source: &Path) -> Result<Staged, Error> {
        let limit = self.attachment_upload_limit()?;
        stage_member_with_limit(root, source, limit)
    }

    fn existing_member(&self, id: &str, revision: Option<&str>) -> Result<Staged, Error> {
        let (file, revision) =
            attachment_revisions::pinnable_revision(&self.connection, id, revision)?;
        let payload_id = revision.payload_id.clone();
        let revision_id = revision.entry.id.clone();
        let (_, mut bytes) =
            crate::attachment_previews::open_snapshot(&self.connection, &revision.snapshot(file))
                .map_err(|error| invalid(format!("File {id}: {}", error.message)))?;
        Ok(Staged::Existing {
            file_id: id.to_owned(),
            revision_id,
            payload_id,
            sha256: backup_archive::digest(&mut bytes)?,
        })
    }

    /// An Artifact with its current version, or with the version named.
    pub fn artifact(&self, id: &str, version: Option<&str>) -> Result<Artifact, Error> {
        crate::read_scope::run(&self.connection, |tx| read_artifact(tx, id, version))
    }

    /// The library without archived Artifacts, newest change first.
    pub fn artifacts(&self, limit: u32, offset: u32) -> Result<Vec<ArtifactListing>, Error> {
        let page = self.artifact_library(&ArtifactLibraryQuery {
            limit,
            offset,
            ..ArtifactLibraryQuery::default()
        })?;
        Ok(page
            .entries
            .into_iter()
            .map(|entry| ArtifactListing {
                id: entry.id,
                title: entry.title,
                summary: entry.summary,
                artifact_type: entry.artifact_type,
                current_version_id: entry.current_version_id,
                number: entry.number,
                primary: entry.primary,
                member_count: entry.member_count,
                unresolved: entry.unresolved,
            })
            .collect())
    }

    /// Write every member of a version into a new folder, named by member name. Nothing is
    /// written when any member is unavailable or the folder already exists.
    pub fn export_artifact(
        &self,
        id: &str,
        version: Option<&str>,
        destination: impl AsRef<Path>,
    ) -> Result<Artifact, Error> {
        self.export_artifact_members(id, version, &[], destination)
    }

    /// Export only the named members, or every member when none is named. The rest of an
    /// incomplete version does not stop an available member.
    pub fn export_artifact_members(
        &self,
        id: &str,
        version: Option<&str>,
        names: &[String],
        destination: impl AsRef<Path>,
    ) -> Result<Artifact, Error> {
        let destination = destination.as_ref();
        if fs::symlink_metadata(destination).is_ok() {
            return Err(Error::FileExists(destination.into()));
        }
        let artifact = self.artifact(id, version)?;
        if version.is_none() && artifact.unresolved.is_some() {
            return Err(invalid(format!(
                "current is unresolved; export one version by ID, or choose first (artifact contenders {id})"
            )));
        }
        release::ensure_retained(&self.connection, &artifact.version.id)?;
        let members = &artifact.version.members;
        if let Some(name) = names
            .iter()
            .find(|name| !members.iter().any(|member| member.name == **name))
        {
            return Err(invalid(format!("the version has no member '{name}'")));
        }
        let selected: Vec<&ArtifactMember> = members
            .iter()
            .filter(|member| names.is_empty() || names.contains(&member.name))
            .collect();
        let file_ids: Vec<&str> = selected
            .iter()
            .map(|member| member.file_id.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let by_id = read_attachments_by_id(&self.connection, &file_ids)?;
        let mut snapshots: Vec<Option<Result<Attachment, Error>>> = selected
            .iter()
            .map(|member| Some(member_snapshot_file(&self.connection, &by_id, member)))
            .collect();
        let canonical_root =
            crate::attachment_previews::canonical_attachment_root(&self.connection);
        let root_ref = canonical_root.as_deref();
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let staged = tempfile::Builder::new()
            .prefix(".ticketd-export-")
            .tempdir_in(parent)
            .map_err(|error| crate::path_error("destination folder", parent, error))?;
        let staged_path = staged.path();
        let export_one =
            |member: &ArtifactMember, snapshot: Result<Attachment, Error>| -> Result<(), Error> {
                let snapshot = snapshot?;
                let missing = |reason: String| {
                    invalid(format!(
                        "member '{}' is unavailable: {reason}",
                        member.known_as()
                    ))
                };
                let root = root_ref.map_err(|failure| missing(failure.message.clone()))?;
                let (_, mut source) =
                    crate::attachment_previews::open_retained_snapshot_under(root, &snapshot)
                        .map_err(|failure| missing(failure.message))?;
                let mut writer = attachment_revisions::HashingWriter::new(File::create_new(
                    staged_path.join(&member.name),
                )?);
                std::io::copy(&mut source, &mut writer)?;
                let sha256 = writer.finish()?;
                if sha256 != member.sha256 {
                    return Err(missing("its stored bytes changed".into()));
                }
                Ok(())
            };
        let outcomes: Vec<Result<(), Error>> = if selected.len() < 2 {
            selected
                .iter()
                .zip(snapshots)
                .filter_map(|(member, snap)| snap.map(|snap| export_one(member, snap)))
                .collect()
        } else {
            let workers = crate::attachment_previews::io_worker_count(selected.len());
            let chunk_size = selected.len().div_ceil(workers);
            let mut results: Vec<Option<Result<(), Error>>> =
                (0..selected.len()).map(|_| None).collect();
            std::thread::scope(|scope| {
                for ((member_chunk, snap_chunk), out_chunk) in selected
                    .chunks(chunk_size)
                    .zip(snapshots.chunks_mut(chunk_size))
                    .zip(results.chunks_mut(chunk_size))
                {
                    let export_one = &export_one;
                    scope.spawn(move || {
                        for ((member, snap_slot), out_slot) in member_chunk
                            .iter()
                            .zip(snap_chunk.iter_mut())
                            .zip(out_chunk.iter_mut())
                        {
                            if let Some(snap) = snap_slot.take() {
                                *out_slot = Some(export_one(member, snap));
                            }
                        }
                    });
                }
            });
            results.into_iter().flatten().collect()
        };
        if names.is_empty() {
            let missing: Vec<_> = selected
                .iter()
                .zip(outcomes)
                .filter_map(|(member, outcome)| {
                    outcome
                        .err()
                        .map(|error| review::missing_member(member, error))
                })
                .collect();
            if !missing.is_empty() {
                let labels: Vec<_> = missing
                    .iter()
                    .map(|missing| review::missing_label(&artifact.version.members, missing))
                    .collect();
                return Err(invalid(format!(
                    "version {} is incomplete; unavailable: {}",
                    artifact.version.id,
                    labels.join(", ")
                )));
            }
        } else {
            for outcome in outcomes {
                outcome?;
            }
        }
        attachments::sync_directory(staged.path())?;
        fs::rename(staged.path(), destination)
            .map_err(|error| crate::path_error("destination folder", destination, error))?;
        attachments::sync_directory(parent)?;
        Ok(artifact)
    }
}

type SnapshotCheck = Result<Attachment, Error>;
type StageOutcome = Result<(Staged, Option<String>), Error>;

enum StageJob<'a> {
    Path {
        path: &'a Path,
        kept: Option<(&'a ArtifactMember, Option<SnapshotCheck>)>,
    },
    Existing {
        id: &'a str,
        prepared: Box<Result<(Attachment, attachment_revisions::Revision), Error>>,
    },
    Member {
        kept: Result<(&'a ArtifactMember, SnapshotCheck), Error>,
    },
}

fn run_stage_job(
    root: &Path,
    canonical_root: Result<&Path, &crate::attachment_previews::SnapshotFailure>,
    limit: u64,
    job: StageJob<'_>,
) -> StageOutcome {
    match job {
        StageJob::Path { path, mut kept } => {
            if let Some((kept_member, kept_snapshot)) = &mut kept
                && let Ok(metadata) = fs::metadata(path)
                && metadata.is_file()
                && metadata.len() == kept_member.size_bytes
                && let Ok(mut input) = File::open(path)
                && let Ok(sha256) = backup_archive::digest(&mut input)
                && sha256 == kept_member.sha256
                && kept_snapshot.take().is_some_and(|snap| {
                    verify_member_under(canonical_root, snap, kept_member).is_ok()
                })
            {
                return Ok((Staged::Kept(Box::new((*kept_member).clone())), Some(sha256)));
            }
            let new = stage_member_with_limit(root, path, limit)?;
            let sha256 = new.sha256().to_owned();
            let staged = match kept {
                Some((kept_member, Some(snap))) if kept_member.sha256 == sha256 => {
                    if verify_member_under(canonical_root, snap, kept_member).is_ok() {
                        Staged::Kept(Box::new(kept_member.clone()))
                    } else {
                        new
                    }
                }
                _ => new,
            };
            Ok((staged, Some(sha256)))
        }
        StageJob::Existing { id, prepared } => {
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
            Ok((
                Staged::Existing {
                    file_id: id.to_owned(),
                    revision_id,
                    payload_id,
                    sha256: backup_archive::digest(&mut bytes)?,
                },
                None,
            ))
        }
        StageJob::Member { kept } => {
            let (kept_member, snapshot) = kept?;
            verify_member_under(canonical_root, snapshot, kept_member)?;
            Ok((Staged::Kept(Box::new(kept_member.clone())), None))
        }
    }
}

fn stage_member_with_limit(root: &Path, source: &Path, limit: u64) -> Result<Staged, Error> {
    let filename = source
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| attachments::valid_filename(name))
        .ok_or_else(|| invalid("a member path must name a file"))?;
    // Check the kind before opening: opening a pipe would wait for a writer.
    let metadata =
        fs::metadata(source).map_err(|error| crate::path_error("file", source, error))?;
    if !metadata.is_file() {
        return Err(invalid(format!(
            "'{}' is not a regular file",
            source.display()
        )));
    }
    if metadata.len() > limit {
        return Err(attachments::upload_limit_error(limit));
    }
    let mut input = File::open(source).map_err(|error| crate::path_error("file", source, error))?;
    let folder = tempfile::Builder::new()
        .prefix(".upload-")
        .tempdir_in(root)?;
    let bytes = folder.path().join("bytes");
    fs::create_dir(&bytes)?;
    let stored = bytes.join(filename);
    let mut output = attachment_revisions::HashingWriter::new(File::create(&stored)?);
    let size = attachments::copy_upload(
        &mut input,
        &mut output,
        limit,
        metadata.len(),
        &mut |_, _| true,
    )?;
    let sha256 = output.finish()?;
    let marker = File::create(folder.path().join(PENDING_MARKER))?;
    backup_archive::sync_file(&marker)?;
    attachments::sync_directory(&bytes)?;
    attachments::sync_directory(folder.path())?;
    let id = Uuid::new_v4().to_string();
    let display_name = attachments::normalize_display_name(
        &filename
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(attachments::DISPLAY_NAME_LIMIT)
            .collect::<String>(),
    )?;
    Ok(Staged::New {
        folder,
        file: Box::new(Attachment {
            added_at: None,
            locator: locator(&id, &id, filename),
            id,
            display_name,
            original_filename: filename.to_owned(),
            size_bytes: Some(size),
            kind: AttachmentKind::LocalSnapshot,
            uploaded_copy: false,
            quarantined: false,
            purge_state: AttachmentPurgeState::Retained,
        }),
        sha256,
    })
}

pub(super) fn read_attachments_by_id(
    tx: &Connection,
    ids: &[&str],
) -> Result<HashMap<String, Attachment>, Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids_json = serde_json::to_string(ids)?;
    let mut statement = tx.prepare_cached(&format!(
        "SELECT {} FROM attachments a WHERE a.id IN (SELECT DISTINCT value FROM json_each(?1))",
        attachments::ATTACHMENT_COLUMNS
    ))?;
    let mut found = HashMap::with_capacity(ids.len());
    let mut rows = statement.query([&ids_json])?;
    while let Some(row) = rows.next()? {
        let attachment = attachments::attachment_row(row)?;
        found.insert(attachment.id.clone(), attachment);
    }
    Ok(found)
}

pub(super) fn member_snapshot_file(
    tx: &Connection,
    by_id: &HashMap<String, Attachment>,
    member: &ArtifactMember,
) -> Result<Attachment, Error> {
    let missing = |reason: String| {
        invalid(format!(
            "member '{}' is unavailable: {reason}",
            member.known_as()
        ))
    };
    let current = match by_id.get(&member.file_id) {
        Some(attachment) => attachment.clone(),
        None => attachments::read_attachment(tx, &member.file_id)?,
    };
    if current.purge_state != AttachmentPurgeState::Retained {
        return Err(missing(crate::attachment_cleanup::purge_unavailable(
            &current,
        )));
    }
    if current.kind != AttachmentKind::LocalSnapshot {
        return Err(missing(
            "Current source content · No local snapshot. Open this external reference in Drive."
                .into(),
        ));
    }
    let mut file = current;
    file.locator = locator(&member.file_id, &member.payload_id, &member.filename);
    file.original_filename.clone_from(&member.filename);
    file.size_bytes = Some(member.size_bytes);
    Ok(file)
}

pub(super) fn verify_member_under(
    canonical_root: Result<&Path, &crate::attachment_previews::SnapshotFailure>,
    snapshot: Result<Attachment, Error>,
    member: &ArtifactMember,
) -> Result<(), Error> {
    let snapshot = snapshot?;
    let missing = |reason: String| {
        invalid(format!(
            "member '{}' is unavailable: {reason}",
            member.known_as()
        ))
    };
    let root = canonical_root.map_err(|failure| missing(failure.message.clone()))?;
    let (_, mut bytes) = crate::attachment_previews::open_retained_snapshot_under(root, &snapshot)
        .map_err(|failure| missing(failure.message))?;
    if backup_archive::digest(&mut bytes)? != member.sha256 {
        return Err(missing("its stored bytes changed".into()));
    }
    Ok(())
}

fn commit_members(
    tx: &Connection,
    root: &Path,
    members: &[NewArtifactMember],
    staged: &[Staged],
    origin: &RecordOrigin,
    published: &mut Vec<PathBuf>,
) -> Result<Vec<ArtifactMember>, Error> {
    let mut renamed = false;
    let committed = members
        .iter()
        .zip(staged)
        .map(|(member, staged)| {
            commit_member_inner(tx, root, member, staged, origin, published, &mut renamed)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if renamed {
        attachments::sync_directory(root)?;
    }
    Ok(committed)
}

fn set_current(tx: &Connection, artifact_id: &str, version_id: &str) -> Result<(), Error> {
    tx.execute(
        "UPDATE artifacts SET current_version_id=?2 WHERE id=?1",
        params![artifact_id, version_id],
    )?;
    Ok(())
}

/// The version itself and every version submitted from it.
fn submissions_from(
    tx: &Connection,
    artifact_id: &str,
    version_id: &str,
) -> Result<Vec<String>, Error> {
    let mut statement = tx.prepare(
        "SELECT id FROM artifact_versions
         WHERE artifact_id=?1 AND (id=?2 OR predecessor_id=?2) ORDER BY rowid",
    )?;
    Ok(statement
        .query_map([artifact_id, version_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn commit_member(
    tx: &Connection,
    root: &Path,
    member: &NewArtifactMember,
    staged: &Staged,
    origin: &RecordOrigin,
    published: &mut Vec<PathBuf>,
) -> Result<ArtifactMember, Error> {
    let mut renamed = false;
    let committed = commit_member_inner(tx, root, member, staged, origin, published, &mut renamed)?;
    if renamed {
        attachments::sync_directory(root)?;
    }
    Ok(committed)
}

fn commit_member_inner(
    tx: &Connection,
    root: &Path,
    member: &NewArtifactMember,
    staged: &Staged,
    origin: &RecordOrigin,
    published: &mut Vec<PathBuf>,
    renamed: &mut bool,
) -> Result<ArtifactMember, Error> {
    let name = member.name.clone().unwrap_or_default();
    let role = member.role.clone();
    match staged {
        Staged::Kept(kept) => Ok(ArtifactMember {
            name,
            role,
            ..(**kept).clone()
        }),
        Staged::Held(held) => {
            attempts::register(tx, held, origin)?;
            Ok(ArtifactMember {
                name,
                role,
                ..(**held).clone()
            })
        }
        Staged::New {
            folder,
            file,
            sha256,
        } => {
            let destination = root.join(&file.id);
            fs::rename(folder.path(), &destination)?;
            published.push(destination);
            *renamed = true;
            insert_file(tx, file, origin)?;
            Ok(ArtifactMember {
                name,
                role,
                file_id: file.id.clone(),
                revision_id: file.id.clone(),
                payload_id: file.id.clone(),
                filename: file.original_filename.clone(),
                size_bytes: file.size_bytes.unwrap_or_default(),
                sha256: sha256.clone(),
            })
        }
        Staged::Existing {
            file_id,
            revision_id,
            payload_id,
            sha256,
        } => {
            let (_, revision) =
                attachment_revisions::pinnable_revision(tx, file_id, Some(revision_id))?;
            if revision.payload_id != *payload_id {
                return Err(invalid(format!(
                    "File {file_id} changed while it was being saved; try again"
                )));
            }
            // A File that was never replaced has no history row yet.
            revision.store(tx, file_id)?;
            Ok(ArtifactMember {
                name,
                role,
                file_id: file_id.clone(),
                revision_id: revision_id.clone(),
                payload_id: payload_id.clone(),
                filename: revision.entry.filename.clone(),
                size_bytes: revision.entry.size_bytes,
                sha256: sha256.clone(),
            })
        }
    }
}

fn insert_artifact(tx: &Connection, artifact: &Artifact) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO artifacts(id, title, summary, type, origin, current_version_id, alternative_of_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            artifact.id,
            artifact.title,
            artifact.summary,
            artifact.artifact_type.as_str(),
            serde_json::to_string(&artifact.origin)?,
            artifact.current_version_id,
            artifact.alternative_of
        ],
    )?;
    Ok(())
}

/// The File row of contents that a save stored.
fn insert_file(tx: &Connection, file: &Attachment, origin: &RecordOrigin) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO attachments(id, display_name, original_filename, size_bytes, kind, locator, added_at)
         VALUES (?1, ?2, ?3, ?4, 'local_snapshot', ?5, ?6)",
        params![file.id, file.display_name, file.original_filename, file.size_bytes, file.locator, origin.created_at],
    )?;
    provenance::save(tx, Kind::Attachment, &file.id, None, origin, None)
}

/// The number after `latest` that no attempt holds. Numbers are labels only.
fn next_number(tx: &Connection, artifact_id: &str, latest: u32) -> Result<u32, Error> {
    Ok(attempts::reserved_number(tx, artifact_id)?.max(latest) + 1)
}

pub(crate) fn insert_version(
    tx: &Connection,
    artifact_id: &str,
    version: &ArtifactVersion,
) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO artifact_versions(id, artifact_id, number, predecessor_id, primary_member, origin, starting_version_id, restored_from_id, note)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            version.id,
            artifact_id,
            version.number,
            version.predecessor_id,
            version.primary,
            serde_json::to_string(&version.origin)?,
            version.starting_version_id,
            version.restored_from_id,
            version.note
        ],
    )?;
    let mut insert_member = tx.prepare_cached(
        "INSERT INTO artifact_members(version_id, position, name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for (position, member) in version.members.iter().enumerate() {
        insert_member.execute(params![
            version.id,
            position,
            member.name,
            member.role,
            member.file_id,
            member.revision_id,
            member.payload_id,
            member.filename,
            member.size_bytes,
            member.sha256
        ])?;
    }
    Ok(())
}

fn json_column<T: serde::de::DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

pub(crate) fn artifact_type(row: &Row<'_>, index: usize) -> rusqlite::Result<ArtifactType> {
    let text: String = row.get(index)?;
    serde_json::from_value(serde_json::Value::String(text)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, error.into())
    })
}

pub(crate) fn read_artifact(
    tx: &Connection,
    id: &str,
    version: Option<&str>,
) -> Result<Artifact, Error> {
    let found = tx
        .prepare_cached(
            "SELECT title, summary, type, origin, current_version_id, alternative_of_id,
                    archived, EXISTS(SELECT 1 FROM artifact_favorites WHERE artifact_id=?1)
             FROM artifacts WHERE id=?1",
        )?
        .query_row([id], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                artifact_type(row, 2)?,
                json_column(row, 3)?,
                row.get::<_, String>(4)?,
                row.get(5)?,
                (row.get(6)?, row.get(7)?),
            ))
        })
        .optional()?;
    let Some((title, summary, artifact_type, origin, current_version_id, alternative_of, marks)) =
        found
    else {
        return Err(attempts::refusal(tx, id)?.unwrap_or_else(|| {
            invalid(format!(
                "'{id}' was not found; use artifact list to find an Artifact ID"
            ))
        }));
    };
    let version = read_version(tx, id, version.unwrap_or(&current_version_id))?;
    let heads = artifact_heads::heads(tx, id)?;
    let unresolved = if heads.contenders.is_empty() {
        None
    } else {
        let contenders = if heads.contenders.len() == 1 {
            let contender = &heads.contenders[0];
            if contender == &version.id {
                vec![version.clone()]
            } else {
                vec![read_version(tx, id, contender)?]
            }
        } else {
            read_versions_batch(tx, id, &heads.contenders, Some(&version))?
        };
        Some(ArtifactConflict {
            base_version_id: heads.resting,
            contenders,
        })
    };
    let tags = tx
        .prepare_cached(
            "SELECT tag_name FROM artifact_tags WHERE artifact_id=?1 ORDER BY tag_name",
        )?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(Artifact {
        id: id.to_owned(),
        title,
        summary,
        artifact_type,
        origin,
        current_version_id,
        alternative_of,
        tags,
        archived: marks.0,
        favorite: marks.1,
        unresolved,
        version,
    })
}

pub(crate) fn read_version(
    tx: &Connection,
    id: &str,
    version_id: &str,
) -> Result<ArtifactVersion, Error> {
    let version = tx
        .prepare_cached(
            "SELECT id, number, predecessor_id, origin, primary_member, starting_version_id,
                    restored_from_id, note
             FROM artifact_versions WHERE artifact_id=?1 AND id=?2",
        )?
        .query_row([id, version_id], |row| {
            Ok(ArtifactVersion {
                id: row.get(0)?,
                number: row.get(1)?,
                predecessor_id: row.get(2)?,
                origin: json_column(row, 3)?,
                primary: row.get(4)?,
                starting_version_id: row.get(5)?,
                restored_from_id: row.get(6)?,
                note: row.get(7)?,
                members: Vec::new(),
            })
        })
        .optional()?;
    let Some(mut version) = version else {
        return Err(attempts::refusal(tx, version_id)?
            .unwrap_or_else(|| invalid(format!("Artifact {id} has no version '{version_id}'"))));
    };
    let mut statement = tx.prepare_cached(
        "SELECT name, role, attachment_id, revision_id, payload_id, filename, size_bytes, sha256
         FROM artifact_members WHERE version_id=?1 ORDER BY position",
    )?;
    version.members = statement
        .query_map([&version.id], |row| {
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
        .collect::<Result<_, _>>()?;
    Ok(version)
}

fn read_versions_batch(
    tx: &Connection,
    id: &str,
    version_ids: &[String],
    already_loaded: Option<&ArtifactVersion>,
) -> Result<Vec<ArtifactVersion>, Error> {
    let missing_ids: Vec<&str> = version_ids
        .iter()
        .map(String::as_str)
        .filter(|version_id| already_loaded.is_none_or(|loaded| loaded.id != *version_id))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut by_id: HashMap<String, ArtifactVersion> = HashMap::with_capacity(missing_ids.len());
    if !missing_ids.is_empty() {
        let ids_json = serde_json::to_string(&missing_ids)?;
        let mut versions_stmt = tx.prepare_cached(
            "SELECT v.id, v.number, v.predecessor_id, v.origin, v.primary_member,
                    v.starting_version_id, v.restored_from_id, v.note
             FROM json_each(?2) j
             JOIN artifact_versions v ON v.artifact_id = ?1 AND v.id = j.value",
        )?;
        let mut rows = versions_stmt.query(params![id, &ids_json])?;
        while let Some(row) = rows.next()? {
            let version = ArtifactVersion {
                id: row.get(0)?,
                number: row.get(1)?,
                predecessor_id: row.get(2)?,
                origin: json_column(row, 3)?,
                primary: row.get(4)?,
                starting_version_id: row.get(5)?,
                restored_from_id: row.get(6)?,
                note: row.get(7)?,
                members: Vec::new(),
            };
            by_id.insert(version.id.clone(), version);
        }
        drop(rows);
        drop(versions_stmt);
        if !by_id.is_empty() {
            let mut members_stmt = tx.prepare_cached(
                "SELECT m.version_id, m.name, m.role, m.attachment_id, m.revision_id,
                        m.payload_id, m.filename, m.size_bytes, m.sha256
                 FROM json_each(?1) j
                 JOIN artifact_members m ON m.version_id = j.value
                 ORDER BY m.version_id, m.position",
            )?;
            let mut rows = members_stmt.query([&ids_json])?;
            while let Some(row) = rows.next()? {
                let version_id: String = row.get(0)?;
                if let Some(version) = by_id.get_mut(&version_id) {
                    version.members.push(ArtifactMember {
                        name: row.get(1)?,
                        role: row.get(2)?,
                        file_id: row.get(3)?,
                        revision_id: row.get(4)?,
                        payload_id: row.get(5)?,
                        filename: row.get(6)?,
                        size_bytes: row.get(7)?,
                        sha256: row.get(8)?,
                    });
                }
            }
        }
    }
    let mut versions = Vec::with_capacity(version_ids.len());
    for version_id in version_ids {
        if let Some(loaded) = already_loaded.filter(|loaded| &loaded.id == version_id) {
            versions.push(loaded.clone());
        } else if let Some(version) = by_id.remove(version_id) {
            versions.push(version);
        } else {
            return Err(attempts::refusal(tx, version_id)?.unwrap_or_else(|| {
                invalid(format!("Artifact {id} has no version '{version_id}'"))
            }));
        }
    }
    Ok(versions)
}

pub(crate) fn read_all_versions(tx: &Connection, id: &str) -> Result<Vec<ArtifactVersion>, Error> {
    let mut versions_stmt = tx.prepare_cached(
        "SELECT id, number, predecessor_id, origin, primary_member, starting_version_id,
                restored_from_id, note
         FROM artifact_versions WHERE artifact_id = ?1 ORDER BY rowid",
    )?;
    let mut versions = versions_stmt
        .query_map([id], |row| {
            Ok(ArtifactVersion {
                id: row.get(0)?,
                number: row.get(1)?,
                predecessor_id: row.get(2)?,
                origin: json_column(row, 3)?,
                primary: row.get(4)?,
                starting_version_id: row.get(5)?,
                restored_from_id: row.get(6)?,
                note: row.get(7)?,
                members: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if versions.is_empty() {
        return Ok(versions);
    }
    let by_version: std::collections::HashMap<String, usize> = versions
        .iter()
        .enumerate()
        .map(|(index, version)| (version.id.clone(), index))
        .collect();
    let mut members_stmt = tx.prepare_cached(
        "SELECT m.version_id, m.name, m.role, m.attachment_id, m.revision_id, m.payload_id,
                m.filename, m.size_bytes, m.sha256
         FROM artifact_members m
         JOIN artifact_versions v ON v.id = m.version_id
         WHERE v.artifact_id = ?1
         ORDER BY m.version_id, m.position",
    )?;
    let mut rows = members_stmt.query([id])?;
    while let Some(row) = rows.next()? {
        let version_id: String = row.get(0)?;
        if let Some(&index) = by_version.get(&version_id) {
            versions[index].members.push(ArtifactMember {
                name: row.get(1)?,
                role: row.get(2)?,
                file_id: row.get(3)?,
                revision_id: row.get(4)?,
                payload_id: row.get(5)?,
                filename: row.get(6)?,
                size_bytes: row.get(7)?,
                sha256: row.get(8)?,
            });
        }
    }
    Ok(versions)
}

/// Remove a folder that a save published and never committed. The caller holds the upload
/// lock, which the saver holds until its commit, so no live save owns the folder.
pub(crate) fn remove_abandoned_publication(folder: &Path) -> Result<bool, Error> {
    if !folder.join(PENDING_MARKER).is_file() {
        return Ok(false);
    }
    fs::remove_dir_all(folder)?;
    Ok(true)
}
