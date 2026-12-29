//! Composition of record storage with the Workspace persistence kernel.

use std::{fs::File, io, path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags};

use crate::{
    Error, chats, device, embedded_attachments,
    format::{ChangeToken, Schema, Storage, Table},
    session,
};

mod legacy;

/// Configure SQLite and register the functions used by record SQL.
pub(crate) fn configure(connection: &Connection) -> Result<(), Error> {
    crate::document_links::register_heading_function(connection)?;
    crate::attachment_browse::register_attachment_type(connection)?;
    crate::chats::register_receipt_timestamp(connection)?;
    crate::field_views::register_fold(connection)?;
    session::configure(connection)
}

/// Check the file before trusting any application rows, using the same format
/// checks for ordinary opens and short-lived connector authorization checks.
pub(crate) fn format_state(connection: &Connection) -> Result<(i64, bool), Error> {
    if crate::backup::table_exists(connection, "ticketd_backup_container")?
        || crate::backup::table_exists(connection, "ticketd_backup_files")?
    {
        return Err(Error::Backup("this is an attachment backup container; restore it with `ticketd restore-workspace <backup>` or Settings › Backups & export".into()));
    }
    let version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let legacy = crate::backup::table_exists(connection, "efforts")?;
    if legacy {
        return Err(Error::LegacyEffortWorkspace);
    }
    Ok((version, SCHEMA.needs_upgrade(connection, version)?))
}

/// A short-lived connection for checking saved authority. Keeps the Workspace
/// lock until SQLite closes and leaves maintenance to the ordinary open path.
pub(crate) struct CurrentConnection {
    db: Connection,
    _lock: File,
}

impl CurrentConnection {
    pub(crate) fn connection(&self) -> &Connection {
        &self.db
    }
}

pub(crate) fn try_open_current(
    path: &Path,
    flags: OpenFlags,
    busy_timeout: Duration,
) -> Result<CurrentConnection, Error> {
    let path = crate::workspace_lock::resolve(path)?;
    let maintenance_pending = || {
        io::Error::new(
            io::ErrorKind::WouldBlock,
            "Workspace maintenance is pending",
        )
    };
    if session::release_requested(&path) {
        return Err(maintenance_pending().into());
    }
    let lock = crate::workspace_lock::lock_file(&path)?;
    fs2::FileExt::try_lock_shared(&lock)?;
    if session::release_requested(&path) || crate::restore::pending(&path) {
        return Err(maintenance_pending().into());
    }

    let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    configure(&db)?;
    db.busy_timeout(busy_timeout)?;
    let (_, needs_upgrade) = format_state(&db)?;
    if needs_upgrade {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Workspace format needs upgrading",
        )
        .into());
    }
    db.pragma_update(None, "foreign_keys", "ON")?;
    Ok(CurrentConnection { db, _lock: lock })
}

// Register each storage owner once. Later changes to a registered record stay with it.
const RECORDS: &[Storage] = &[
    Storage::baseline(&[Table::omitted(
        "workspace_migrations",
        "the compatibility ledger used to validate Workspaces and backups",
        ChangeToken::Unchanged,
    )]),
    crate::activities::STORAGE,
    crate::artifact_links::STORAGE,
    crate::artifacts::STORAGE,
    crate::artifacts::grouping::STORAGE,
    crate::artifacts::grouping::sync::STORAGE,
    crate::artifact_heads::STORAGE,
    crate::artifact_library::STORAGE,
    crate::advice::STORAGE,
    crate::agent_memory::STORAGE,
    crate::fields::STORAGE,
    crate::agent_home::STORAGE,
    crate::attachment_current_work::STORAGE,
    crate::attachment_retention::STORAGE,
    crate::attachment_revisions::STORAGE,
    crate::attachment_revisions::merge::STORAGE,
    crate::attachments::STORAGE,
    crate::automation_agents::STORAGE,
    crate::automation_background::STORAGE,
    crate::automation_runs::STORAGE,
    crate::proposals::STORAGE,
    crate::automations::STORAGE,
    crate::backlinks::STORAGE,
    crate::backup::STORAGE,
    crate::change_token::STORAGE,
    crate::chats::STORAGE,
    crate::chats::addressing::STORAGE,
    crate::chats::artifacts::STORAGE,
    crate::chats::attachments::STORAGE,
    crate::chats::background_tasks::STORAGE,
    crate::chats::credit::STORAGE,
    crate::chats::journal::STORAGE,
    crate::chats::sub_agents::STORAGE,
    crate::chats::ticket_work::STORAGE,
    crate::device::STORAGE,
    crate::discussions::STORAGE,
    crate::discussions::OUTCOME_STORAGE,
    crate::participation::STORAGE,
    crate::participation::chat::STORAGE,
    crate::participation::follow_up::STORAGE,
    crate::participation::ticket_start::STORAGE,
    crate::change_requests::STORAGE,
    crate::document_links::STORAGE,
    crate::documents::STORAGE,
    crate::whiteboards::STORAGE,
    crate::note_tags::STORAGE,
    crate::whiteboard_chat::STORAGE,
    crate::drive::STORAGE,
    crate::drive::uploads::STORAGE,
    crate::duplicates::STORAGE,
    crate::embedded_attachments::STORAGE,
    crate::events::STORAGE,
    crate::evidence::STORAGE,
    crate::format::STORAGE,
    crate::hierarchy::STORAGE,
    crate::history::STORAGE,
    crate::inbox::STORAGE,
    crate::instructions::STORAGE,
    crate::managed_worktrees::STORAGE,
    crate::plan_records::STORAGE,
    crate::plans::STORAGE,
    crate::projects::STORAGE,
    crate::provenance::STORAGE,
    crate::relationships::STORAGE,
    crate::retry::STORAGE,
    crate::scoped_tags::STORAGE,
    crate::search::STORAGE,
    crate::statuses::STORAGE,
    crate::assigned_agent::STORAGE,
    crate::source::conversation::STORAGE,
    crate::source::credentials::STORAGE,
    crate::keys::STORAGE,
    crate::connector_calls::STORAGE,
    crate::source::freshness::STORAGE,
    crate::source::github_integration::STORAGE,
    crate::source::STORAGE,
    crate::source::publication::STORAGE,
    crate::source::tracking::STORAGE,
    crate::sync::capture::STORAGE,
    crate::sync::engine::STORAGE,
    crate::sync::setup::STORAGE,
    crate::sync::ticket_tags::STORAGE,
    crate::tags::STORAGE,
    crate::ticket_documents::STORAGE,
    crate::ticket_tag_group_organizing::STORAGE,
    crate::ticket_tag_groups::STORAGE,
    crate::ticket_tag_moves::undo_guards::STORAGE,
    crate::upload_destination::STORAGE,
    crate::versions::STORAGE,
];

pub(crate) static SCHEMA: Schema = Schema {
    steps: &legacy::LADDER,
    storage: RECORDS,
    register_migration_functions: crate::document_links::register_heading_function,
};

pub(crate) fn clone_empty_workspace(
    path: &std::path::Path,
    flags: rusqlite::OpenFlags,
) -> Result<(), Error> {
    SCHEMA.clone_empty_workspace(path)?;
    refresh_cloned_workspace_identity(path, flags)
}

#[cfg(feature = "test-schema")]
pub fn create_workspace_at_format_version(
    path: impl AsRef<std::path::Path>,
    version: i64,
) -> Result<(), Error> {
    SCHEMA.create_workspace_at_format_version(path, version)
}

pub(crate) fn refresh_cloned_workspace_identity(
    path: &std::path::Path,
    flags: rusqlite::OpenFlags,
) -> Result<(), Error> {
    let connection = Connection::open_with_flags(path, flags)?;
    configure(&connection)?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    let tx = crate::write_scope::begin_immediate(&connection)?;
    device::reset_initial_code(&tx)?;
    embedded_attachments::renew_workspace_id(&tx)?;
    chats::journal::renew_generation(&tx)?;
    // Refreshing per-workspace identity rows fires change-token triggers; a brand-new
    // Workspace starts at token 0, matching a fresh ladder migration.
    tx.execute("UPDATE workspace_changes SET token = 0 WHERE id = 1", [])?;
    tx.commit()?;
    Ok(())
}
