//! The Chat that builds a draft. It can read the Workspace and save its own draft, and
//! nothing else, for as long as it lives (ADR 0119).

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction,
    hooks::{AuthAction, AuthContext, Authorization},
    params,
};

use crate::format::named::Migration;
use crate::format::{ChangeToken::Moves, Table};
use crate::{Error, Workspace};

use super::refusal;

pub(super) const MIGRATION: Migration = Migration {
    id: "templates.builder-chats",
    requires: &["templates.saved"],
    apply: migrate,
    tables: &[Table::omitted(
        "template_builder_chats",
        "the Chat that builds a draft is on this computer, as the draft is",
        Moves,
    )],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE saved_templates ADD COLUMN before_chat TEXT;
         CREATE TABLE template_builder_chats (
             chat_id TEXT NOT NULL PRIMARY KEY, draft_id TEXT NOT NULL);",
    )?;
    Ok(())
}

/// The apps whose session ticketd can limit to these two things. Antigravity keeps the
/// person's own tools and rules, so it cannot build.
const BUILDER_HARNESSES: [&str; 2] = ["claude-code", "codex"];

/// Refused in words a person or an Agent can act on.
const ONLY_ITS_DRAFT: &str =
    "This Chat builds one template draft. It can save that draft and change nothing else.";

fn is_builder(connection: &Connection, chat: &str) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM template_builder_chats WHERE chat_id = ?1)",
        [chat],
        |row| row.get(0),
    )?)
}

/// What the Chat `chat` may write once this connection acts for it. Every table but the
/// drafts is closed, so a new write is refused until somebody allows it here.
fn draft_only(context: AuthContext<'_>) -> Authorization {
    use AuthAction::*;
    let allowed = match context.action {
        Select
        | Read { .. }
        | Function { .. }
        | Pragma { .. }
        | Transaction { .. }
        | Savepoint { .. }
        | Recursive => true,
        Insert { table_name } | Delete { table_name } | Update { table_name, .. } => {
            context.database_name == Some("temp")
                // `workspace_changes` tells open windows to read again.
                || matches!(table_name, "saved_templates" | "workspace_changes")
        }
        CreateTempTable { .. } | CreateTempTrigger { .. } => true,
        _ => false,
    };
    if allowed {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}

/// Closes this connection to every write a builder's Chat may not make. Other Chats
/// are untouched.
pub(crate) fn limit_builder_chat(connection: &Connection, chat: &str) -> Result<(), Error> {
    if !is_builder(connection, chat)? {
        return Ok(());
    }
    connection.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS builder_chat (id TEXT NOT NULL); DELETE FROM builder_chat;",
    )?;
    connection.execute("INSERT INTO temp.builder_chat (id) VALUES (?1)", [chat])?;
    connection.authorizer(Some(draft_only));
    Ok(())
}

/// The builder's Chat this connection acts for, if it acts for one.
pub(super) fn acting_builder(connection: &Connection) -> Result<Option<String>, Error> {
    let limited: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE name = 'builder_chat')",
        [],
        |row| row.get(0),
    )?;
    if !limited {
        return Ok(None);
    }
    Ok(connection
        .query_row("SELECT id FROM temp.builder_chat", [], |row| row.get(0))
        .optional()?)
}

/// For what only the person does with drafts, such as deleting one.
pub(super) fn refuse_builder(connection: &Connection) -> Result<(), Error> {
    match acting_builder(connection)? {
        Some(_) => Err(refusal(ONLY_ITS_DRAFT)),
        None => Ok(()),
    }
}

/// The draft a save by `chat` may go over: its own, for a builder's Chat.
pub(super) fn check_save(
    connection: &Connection,
    chat: Option<&str>,
    draft: Option<&str>,
) -> Result<(), Error> {
    let Some(chat) = chat else {
        return Ok(());
    };
    if !is_builder(connection, chat)? {
        return Ok(());
    }
    let own: Option<String> = connection
        .query_row(
            "SELECT draft_id FROM template_builder_chats WHERE chat_id = ?1",
            [chat],
            |row| row.get(0),
        )
        .optional()?;
    if draft.is_none() || own.as_deref() != draft {
        return Err(refusal(ONLY_ITS_DRAFT));
    }
    Ok(())
}

impl Workspace {
    /// Makes `chat` the Chat that builds `draft`, before its first message. From then
    /// on it can change that draft and nothing else, also when the draft is gone.
    pub fn open_template_builder_chat(&mut self, draft: &str, chat: &str) -> Result<(), Error> {
        self.in_immediate_write(|workspace| {
            let harness = workspace.chat(chat)?.harness;
            if !BUILDER_HARNESSES.contains(&harness.as_str()) {
                return Err(refusal(
                    "Claude Code and Codex can build a template. This app cannot be limited to the draft.",
                ));
            }
            let saved = workspace.connection.execute(
                "UPDATE saved_templates SET chat_id = ?2 WHERE id = ?1 AND draft",
                params![draft, chat],
            )?;
            if saved == 0 {
                return Err(refusal("That draft is not on this computer."));
            }
            workspace.connection.execute(
                "INSERT INTO template_builder_chats (chat_id, draft_id) VALUES (?1, ?2)
                 ON CONFLICT(chat_id) DO UPDATE SET draft_id = excluded.draft_id",
                params![chat, draft],
            )?;
            Ok(())
        })
    }

    /// Whether this Chat builds, or built, a template draft.
    pub fn is_template_builder_chat(&self, chat: &str) -> Result<bool, Error> {
        is_builder(&self.connection, chat)
    }

    /// Like [`Self::is_template_builder_chat`], read without upgrading a Workspace, for
    /// the command line to check its caller before it does anything.
    pub fn is_template_builder_chat_in_file(
        path: &std::path::Path,
        chat: &str,
    ) -> Result<bool, Error> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Ok(
            crate::backup::table_exists(&connection, "template_builder_chats")?
                && is_builder(&connection, chat)?,
        )
    }
}
