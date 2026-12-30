//! Composition of record storage with the Workspace persistence kernel.

use rusqlite::Connection;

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

pub(crate) static SCHEMA: Schema = Schema::new(
    &legacy::LADDER,
    RECORDS,
    crate::document_links::register_heading_function,
);

pub(crate) fn clone_empty_workspace(
    path: &std::path::Path,
    flags: rusqlite::OpenFlags,
) -> Result<Option<Connection>, Error> {
    match SCHEMA.clone_empty_workspace(path)? {
        crate::format::EmptyWorkspaceInit::Fresh => Ok(None),
        crate::format::EmptyWorkspaceInit::Cloned => Ok(Some(
            refresh_cloned_workspace_identity_connection(path, flags)?,
        )),
    }
}

#[cfg(unix)]
pub(crate) fn clone_and_open_empty_workspace(
    path: &std::path::Path,
    flags: rusqlite::OpenFlags,
) -> Result<Connection, Error> {
    match clone_empty_workspace(path, flags)? {
        Some(connection) => Ok(connection),
        None => {
            let connection = Connection::open_with_flags(path, flags)?;
            configure(&connection)?;
            connection.pragma_update(None, "foreign_keys", "ON")?;
            Ok(connection)
        }
    }
}

#[cfg(feature = "test-schema")]
pub fn create_workspace_at_format_version(
    path: impl AsRef<std::path::Path>,
    version: i64,
) -> Result<(), Error> {
    SCHEMA.create_workspace_at_format_version(path, version)
}

#[cfg(test)]
pub(crate) fn refresh_cloned_workspace_identity(
    path: &std::path::Path,
    flags: rusqlite::OpenFlags,
) -> Result<(), Error> {
    refresh_cloned_workspace_identity_connection(path, flags).map(|_| ())
}

fn refresh_cloned_workspace_identity_connection(
    path: &std::path::Path,
    flags: rusqlite::OpenFlags,
) -> Result<Connection, Error> {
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
    Ok(connection)
}
