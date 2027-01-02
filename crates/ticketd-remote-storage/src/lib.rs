//! Remote file storage interface for Workspace sync.
//!
//! The remote only stores bytes. Merging, Markdown conversion and scheduling
//! belong to the sync engine. Every file is identified by record kind + GUID,
//! never by its readable name.
use std::io::{Read, Seek, SeekFrom, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteKind {
    TicketTagLayout,
    TicketTagAppearance,
    AttachmentTags,
    Artifact,
    Ticket,
    Document,
    Board,
    Note,
    WorkspaceInstructions,
    Plan,
    Project,
    Automation,
    AutomationAgent,
    AgentMemory,
    ProjectStatus,
    Workflow,
    TicketType,
    TicketField,
    TicketFieldOption,
    ProjectField,
    RecordOrigin,
    Discussion,
    TodayTodo,
    TodayTick,
    ReviewDecision,
    PlanReview,
    /// Raw managed Attachment bytes, stored under `attachments/`.
    Attachment,
    /// The small device-registry file.
    Devices,
}

impl RemoteKind {
    pub const ALL: [Self; 28] = [
        Self::TicketTagLayout,
        Self::TicketTagAppearance,
        Self::AttachmentTags,
        Self::Artifact,
        Self::Ticket,
        Self::Document,
        Self::Board,
        Self::Note,
        Self::WorkspaceInstructions,
        Self::Plan,
        Self::Project,
        Self::Automation,
        Self::AutomationAgent,
        Self::AgentMemory,
        Self::Workflow,
        Self::ProjectStatus,
        Self::TicketType,
        Self::TicketField,
        Self::TicketFieldOption,
        Self::ProjectField,
        Self::RecordOrigin,
        Self::Discussion,
        Self::TodayTodo,
        Self::TodayTick,
        Self::ReviewDecision,
        Self::PlanReview,
        Self::Attachment,
        Self::Devices,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ticket => "ticket",
            Self::TicketTagLayout => "ticket_tag_layout",
            Self::TicketTagAppearance => "ticket_tag_appearance",
            Self::AttachmentTags => "attachment_tags",
            Self::Artifact => "artifact",
            Self::Document => "document",
            Self::Board => "board",
            Self::Note => "note",
            Self::WorkspaceInstructions => "workspace_instructions",
            Self::Plan => "plan",
            Self::Project => "project",
            Self::Automation => "automation",
            Self::AutomationAgent => "automation_agent",
            Self::AgentMemory => "agent_memory",
            Self::ProjectStatus => "project_status",
            Self::TicketType => "ticket_type",
            Self::Workflow => "workflow",
            Self::TicketField => "ticket_field",
            Self::TicketFieldOption => "ticket_field_option",
            Self::ProjectField => "project_field",
            Self::RecordOrigin => "record_origin",
            Self::Discussion => "discussion",
            Self::TodayTodo => "today_todo",
            Self::TodayTick => "today_tick",
            Self::ReviewDecision => "review_decision",
            Self::PlanReview => "plan_review",
            Self::Attachment => "attachment",
            Self::Devices => "devices",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

/// The identity of a remote file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RemoteKey {
    pub kind: RemoteKind,
    /// The record GUID. Letters, digits, `-` and `_` only, at most 64 bytes.
    pub id: String,
}

impl RemoteKey {
    pub fn new(kind: RemoteKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFile {
    pub key: RemoteKey,
    /// Readable name for browsing the storage. Not an identity; may repeat.
    pub name: String,
    /// Opaque. Changes whenever the stored bytes change; compare for equality only.
    pub version: String,
    pub size: u64,
    /// The storage's own identity of the stored file. A key can come to name
    /// another file (one removed and written again, or the first one restored);
    /// its content then shares no history with the file last synced. Compare
    /// for equality only.
    pub file_id: String,
    /// RFC 3339 time at which the storage made that file. Of two files that a
    /// key named, the one made earlier holds the older history.
    pub created: String,
}

/// One stored version of a file, oldest first in listings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRevision {
    pub version: String,
    /// RFC 3339 time at which the storage received this version.
    pub modified: String,
    pub size: u64,
}

/// A Workspace folder this app created in the storage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFolder {
    /// The identifier passed to [`RemoteStorage::ensure_folder`].
    pub id: String,
    pub name: String,
}

/// The recovery states of the sync engine. None of them is a reason to delete local content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteError {
    #[error("storage authorization expired or was withdrawn; reconnect")]
    Unauthorized,
    #[error("the Workspace folder is missing from the storage")]
    FolderMissing,
    #[error("the storage is full")]
    StorageFull,
    #[error("the storage cannot be reached")]
    Offline,
    #[error("the storage is rate limited")]
    RateLimited { retry_after: Option<Duration> },
    /// The file does not hold this write: it was not at the expected version, or another
    /// device wrote it again before the storage could confirm the write. `current` is the
    /// file as stored now, or `None` when it is missing.
    #[error("the remote file changed since it was last synced")]
    PreconditionFailed { current: Option<Box<RemoteFile>> },
    /// The requested file or version is not in the storage.
    #[error("the remote file or version was not found")]
    NotFound,
    /// The bucket (or its equivalent) the person chose is not there or not visible to them.
    /// The text names the bucket and what to check, written for people.
    #[error("{0}")]
    BucketMissing(String),
    /// The profile now reaches another S3 service than the one the Workspace's bucket was
    /// connected through. The text says which, and the way out, written for people.
    #[error("{0}")]
    ServiceChanged(String),
    /// The `aws` program is missing or too old. The text says which, and that the person can
    /// choose where it is, written for people.
    #[error("{0}")]
    CliUnavailable(String),
    #[error("storage: {0}")]
    Other(String),
}

/// What a storage guarantees beyond the calls of [`RemoteStorage`], so the
/// sync engine does only the work the storage needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteCapabilities {
    /// A [`RemoteStorage::write`] with `expected` is refused, atomically, when
    /// the file is no longer at that version. When false the storage checks
    /// the version just before it writes, so another device's write can land
    /// in between and be replaced as the current version.
    pub conditional_writes: bool,
    /// [`RemoteStorage::revisions`] lists past versions and
    /// [`RemoteStorage::download`] returns them, so a replaced write can be read.
    pub keeps_revisions: bool,
}

/// Rewindable bytes, so a write can hash its content and retry a transfer.
pub trait RemoteContent: Read + Seek {}
impl<T: Read + Seek> RemoteContent for T {}

/// File storage for one account. `folder` is the Workspace folder identifier
/// chosen by the caller (letters, digits, `-`, `_`; at most 64 bytes).
/// Implementations are shared between threads and hold no Workspace state.
pub trait RemoteStorage: Send + Sync {
    /// What this storage guarantees. It does not change for the life of the value.
    fn capabilities(&self) -> RemoteCapabilities;

    /// Whether the storage can safely hold a synced Workspace, asked before the first
    /// upload, download or reconnect. A storage with nothing to check keeps this default. The
    /// error says what to fix. A storage may write a small object of its own to find out,
    /// but never a Workspace file.
    fn check_usable(&self) -> Result<(), RemoteError> {
        Ok(())
    }

    /// Workspace folders this app created in the account.
    fn folders(&self) -> Result<Vec<RemoteFolder>, RemoteError>;

    /// Create the Workspace folder unless it exists. Repeating it is harmless.
    fn ensure_folder(&self, folder: &str, name: &str) -> Result<(), RemoteError>;

    /// Every file in the folder, in no particular order. Compare each
    /// `version` with the last synced one to discover changes. A file may be
    /// absent from one listing and present in the next.
    fn list(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError>;

    /// The files a sync run compares: like [`RemoteStorage::list`], but a storage that
    /// can leave out the raw bytes of Attachments does. The Attachment manifest names
    /// those, and there can be more of them than of everything else. So a raw file missing
    /// here may still be stored; only [`RemoteStorage::list`] tells.
    fn list_records(&self, folder: &str) -> Result<Vec<RemoteFile>, RemoteError> {
        self.list(folder)
    }

    /// Write the bytes of one version, current or past, to `output`.
    fn download(
        &self,
        folder: &str,
        key: &RemoteKey,
        version: &str,
        output: &mut dyn Write,
    ) -> Result<(), RemoteError>;

    /// Store `content` as the file's new version.
    ///
    /// `expected` is the version last synced, or `None` to create the file.
    /// When the stored bytes already equal `content` the call succeeds without
    /// a new version, so a repeated write never duplicates. Otherwise a file
    /// that is not at `expected` fails with [`RemoteError::PreconditionFailed`].
    fn write(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn RemoteContent,
    ) -> Result<RemoteFile, RemoteError>;

    /// Like [`RemoteStorage::write`], optionally reusing a caller-provided
    /// `(sha256_hex, size)` digest or reporting the local digest computed while
    /// reading `content` so callers do not read and hash large files twice.
    ///
    /// Populates `computed` before returning `Ok` or
    /// [`RemoteError::PreconditionFailed`].
    // Mirrors RemoteStorage::write's five parameters plus optional precomputed/output digest hooks.
    #[allow(clippy::too_many_arguments)]
    fn write_with_digest(
        &self,
        folder: &str,
        key: &RemoteKey,
        name: &str,
        expected: Option<&str>,
        content: &mut dyn RemoteContent,
        precomputed: Option<(&str, u64)>,
        computed: &mut Option<(String, u64)>,
    ) -> Result<RemoteFile, RemoteError> {
        *computed = Some(match precomputed {
            Some((hash, size)) => (hash.to_owned(), size),
            None => digest(content)?,
        });
        self.write(folder, key, name, expected, content)
    }

    /// The versions the storage still keeps, oldest first, ending with the current one.
    fn revisions(&self, folder: &str, key: &RemoteKey) -> Result<Vec<RemoteRevision>, RemoteError>;
}

pub fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn invalid_identifier() -> RemoteError {
    RemoteError::Other("invalid folder or record identifier".into())
}

/// Reads `content` from its start: SHA-256 as lowercase hex, and the length.
pub fn digest(content: &mut dyn RemoteContent) -> Result<(String, u64), RemoteError> {
    let unreadable = |_| RemoteError::Other("cannot read the content to upload".into());
    content.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    let mut hasher = Sha256::new();
    let size = std::io::copy(content, &mut hasher).map_err(unreadable)?;
    content.seek(SeekFrom::Start(0)).map_err(unreadable)?;
    let hash = hasher.finalize();
    Ok((
        hash.iter().map(|byte| format!("{byte:02x}")).collect(),
        size,
    ))
}
