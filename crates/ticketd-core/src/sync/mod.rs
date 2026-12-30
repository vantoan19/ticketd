//! Workspace sync between a person's desktops through their own file storage:
//! change capture, the merge rules, the remote file storage interface and the
//! sync run that ties them together.

pub(crate) mod artifacts;
pub(super) mod attachments;
pub(crate) mod capture;
pub(crate) mod engine;
#[cfg(feature = "fake-remote")]
mod fake_remote;
pub mod merge;
pub mod remote;
pub(crate) mod setup;
mod shared_pages;
pub(crate) mod ticket_tags;

pub use crate::sync_files::MAX_FILE_BYTES;
pub use attachments::{AttachmentAvailability, AttachmentAvailabilityState, AttachmentDownloads};
pub(crate) use capture::mark_dirty;
pub use capture::{DirtyRecord, RecordKind};
pub(crate) use capture::{
    migrate_agent_memory_capture, migrate_field_capture, migrate_field_option_capture,
    migrate_project_status_capture, migrate_record_origin_capture,
    migrate_source_observation_capture,
};
pub use engine::{
    SyncChoice, SyncConflict, SyncConflictField, SyncNotice, SyncNoticeKind, SyncResolution,
    SyncUploadProgress,
};
pub(crate) use engine::{
    cancel_waiting_project_guide, migrate_source_state_conflicts, removed_by_sync,
};
pub use setup::{
    AttachmentDownload, ExistingWorkspace, FirstSync, MIN_POLL_INTERVAL_SECS, S3Binding,
    SetupOptions, SyncBinding, SyncConnection, SyncCounts, SyncDevice, SyncDirection, SyncFolder,
    SyncItem, SyncProvider, SyncRecovery, SyncRecoveryAction, SyncSettings, SyncState, SyncStatus,
    SyncStatusFingerprint, s3_service_changed,
};
pub(crate) use setup::{
    google_sign_in_of, known_desktop_name, other_google_account, sync_folder_of,
};

pub(crate) fn migrate(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    capture::migrate(connection)?;
    engine::migrate(connection)
}

/// Capture for the tables added since capture last ran.
pub(crate) fn migrate_capture(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    capture::migrate(connection)
}

/// Format version 84: see `capture::migrate_unchanged_tickets`.
pub(crate) fn migrate_unchanged_tickets(
    connection: &rusqlite::Connection,
) -> Result<(), crate::Error> {
    capture::migrate_unchanged_tickets(connection)
}

/// Format version 99: see `setup::migrate_endpoint`.
pub(crate) fn migrate_endpoint(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate_endpoint(connection)
}

/// Format version 98: see `setup::migrate_provider`.
pub(crate) fn migrate_provider(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate_provider(connection)
}

/// The sync destination and Attachment transfer state (format version 59).
pub(crate) fn migrate_setup(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate(connection)
}

/// Leave the sync folder and drop the last-synced copies, in a Workspace that
/// was just restored from a backup of any format version that has sync.
pub(crate) fn forget_folder(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::forget_folder(connection)
}

/// After a restore: remember the folder the replaced Workspace synced with, so that Workspace
/// sync can offer to go back to it. The restored Workspace still syncs nowhere; it keeps this
/// computer's own sign-in. Nothing is remembered from a backup of another Workspace.
pub(crate) fn remember_replaced_folder(
    restored: &rusqlite::Connection,
    replaced: &rusqlite::Connection,
) -> Result<(), crate::Error> {
    setup::remember_replaced_folder(restored, replaced)
}

/// Format version 60.
pub(crate) fn migrate_recovery(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate_recovery(connection)
}

/// Format version 61.
pub(crate) fn migrate_run_token(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate_run_token(connection)
}

/// Format version 62.
pub(crate) fn migrate_download_attempts(
    connection: &rusqlite::Connection,
) -> Result<(), crate::Error> {
    setup::migrate_download_attempts(connection)
}

/// Format version 63.
pub(crate) fn migrate_file_identity(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate_file_identity(connection)
}

/// Format version 64.
pub(crate) fn migrate_file_created(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate_file_created(connection)
}

/// Format version 65.
pub(crate) fn migrate_last_folder(connection: &rusqlite::Connection) -> Result<(), crate::Error> {
    setup::migrate_last_folder(connection)
}
