//! Fixtures for older Workspace formats. Prefer the real migration ladder and seed with
//! SQL that is valid at the chosen format version.
// Each test file includes this module and uses some of its helpers, so the rest look
// unused in that file.
#![allow(dead_code)]

use std::path::Path;

use rusqlite::{Connection, params};

/// Strip tag group schema from a populated fixture representing a format before 112.
pub fn remove_ticket_tag_group_schema(fixture: &Connection) -> rusqlite::Result<()> {
    fixture.execute_batch(
        "DROP TRIGGER IF EXISTS sync_capture_ticket_tags_scope;
         DROP TRIGGER IF EXISTS sync_capture_document_tags_scope;
         DROP TRIGGER IF EXISTS sync_capture_attachment_tags_scope;
         DROP TRIGGER IF EXISTS sync_capture_document_tags_membership;
         DROP TRIGGER IF EXISTS sync_capture_attachment_tags_membership;
         DROP TRIGGER IF EXISTS ticket_scoped_tag_format_insert;
         DROP TRIGGER IF EXISTS ticket_scoped_tag_format_membership;
         DROP TRIGGER IF EXISTS ticket_tag_sync_known_group_insert;
         DROP TRIGGER IF EXISTS ticket_tag_sync_known_group_scope;
         DROP TRIGGER IF EXISTS document_tag_sync_format_insert;
         DROP TABLE IF EXISTS document_tag_sync_format;
         ALTER TABLE sync_capture DROP COLUMN scoped_tag_layout;
         ALTER TABLE sync_files DROP COLUMN displaced_tag_assignments;
         DROP TRIGGER IF EXISTS ticket_tag_sync_format_insert;
         DROP TRIGGER IF EXISTS ticket_tag_sync_known_group;
         DROP TRIGGER IF EXISTS ticket_tag_sync_known_membership;
         DROP TABLE IF EXISTS ticket_tag_sync_format;
         DROP TABLE IF EXISTS ticket_tag_sync_known_groups;
         DROP TABLE IF EXISTS ticket_tag_sync_known_memberships;
         DROP TABLE IF EXISTS ticket_tag_group_removals;
         DROP INDEX IF EXISTS ticket_tag_move_undo_receipts;
         DROP TRIGGER IF EXISTS ticket_tag_move_guard_membership;
         DROP TRIGGER IF EXISTS ticket_tag_move_guard_sync;
         DROP TRIGGER IF EXISTS ticket_tag_move_guard_insert;
         DROP TRIGGER IF EXISTS ticket_tag_move_guard_delete;
         DROP TABLE IF EXISTS ticket_tag_move_guards;
         DROP TRIGGER ticket_tag_one_value;
         DROP TRIGGER IF EXISTS document_tag_one_value;
         DROP TRIGGER IF EXISTS attachment_tag_one_value;
         DROP TRIGGER IF EXISTS scoped_tag_move_guard_ticket_tags_insert;
         DROP TRIGGER IF EXISTS scoped_tag_move_guard_ticket_tags_delete;
         DROP TRIGGER IF EXISTS scoped_tag_move_guard_document_tags_insert;
         DROP TRIGGER IF EXISTS scoped_tag_move_guard_document_tags_delete;
         DROP TABLE IF EXISTS attachment_tags;
         DROP TABLE IF EXISTS scoped_tag_move_guards;
         DROP INDEX ticket_tags_by_name;
         DROP TABLE ticket_tag_appearance;
         DROP TABLE ticket_tag_definitions;
         DROP TABLE ticket_tag_groups;",
    )
}

/// A new Workspace file at `version` (47 or later, when Attachments exist) holding one
/// local snapshot named `name`, with its bytes in the managed attachment storage beside
/// the file. Returns the Attachment's id.
#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
pub fn workspace_with_attachment(path: &Path, version: i64, name: &str, bytes: &[u8]) -> String {
    ticketd_core::create_workspace_at_format_version(path, version).unwrap();
    let id = format!("00000000-0000-4000-8000-{:012x}", name.len() * 7919);
    let locator = format!("{id}/bytes/{name}");
    Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO attachments (id, display_name, original_filename, size_bytes, kind, locator) \
             VALUES (?1, ?2, ?2, ?3, 'local_snapshot', ?4)",
            params![id, name, bytes.len() as i64, locator],
        )
        .unwrap();
    let mut root = path.as_os_str().to_os_string();
    root.push(".attachments");
    let file = Path::new(&root).join(&locator);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
    id
}

/// A ticket as a Workspace before format version 56 stores one: it has no reference yet.
#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
pub fn add_ticket(path: &Path, id: &str, title: &str) {
    Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO tickets (id, title, status) VALUES (?1, ?2, 'Todo')",
            params![id, title],
        )
        .unwrap();
}

/// Remove the custom title flag when reconstructing a fixture from before format 111.
pub fn remove_chat_custom_title(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch("ALTER TABLE chats DROP COLUMN title_is_custom;")
}

/// Removes the format-110 tables when a test needs to reconstruct an older
/// fixture from live-generated Chat or sync state.
#[allow(clippy::unwrap_used)]
pub fn remove_github_integration(connection: &Connection) {
    connection
        .execute_batch(
            "DROP TABLE github_ticket_bindings;
         DROP TABLE github_tracked_status;
         DROP TABLE github_publication_context;
         DROP TABLE github_legacy_ticket_bindings;
         DROP TABLE github_legacy_status;
         DROP TABLE github_legacy_repository_rules;
         DROP TABLE github_legacy_accounts;
         DROP TABLE github_project_logins;
         DROP TABLE github_repository_status;
         DROP TABLE github_repository_rules;",
        )
        .unwrap();
}

/// Remove the Instructions schema from a current test fixture being shaped
/// into a backup or sync Workspace from before format 109.
pub fn remove_workspace_instructions(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(
        "DROP TRIGGER documents_clear_unavailable_project_guide;
         DROP TRIGGER documents_project_instructions_valid_insert;
         DROP TRIGGER documents_project_instructions_valid_update;
         DROP TRIGGER projects_workflow_guide_valid_insert;
         DROP TRIGGER projects_workflow_guide_valid_update;
         DROP INDEX documents_one_per_project_topic;
         DROP TRIGGER documents_clear_unavailable_guide;
         DROP INDEX documents_role;
         DROP INDEX documents_one_per_topic;
         DROP TABLE workspace_instructions;
         ALTER TABLE documents DROP COLUMN instruction_mode;
         ALTER TABLE documents DROP COLUMN project_id;
         ALTER TABLE documents DROP COLUMN role;
         ALTER TABLE projects DROP COLUMN trashed_workflow_guide_id;
         ALTER TABLE projects DROP COLUMN workflow_guide_id;
         ALTER TABLE projects DROP COLUMN workflow_guide_mode;
         ALTER TABLE chats DROP COLUMN workflow_guide;",
    )
}
