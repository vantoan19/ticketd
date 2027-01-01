//! An opaque comparison scoped to one pending handoff and its Workspace generation.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{ChatHandover, HandoverPhase, log, trim};
use crate::chats::journal::workspace_generation;
use crate::{Error, Workspace};

#[derive(Clone, Serialize, Deserialize)]
pub struct HandoverAccountBinding {
    pub nonce: Uuid,
    pub proof: String,
}

pub(super) fn save_binding(
    connection: &Connection,
    id: &str,
    binding: &HandoverAccountBinding,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE chat_handovers SET account_binding = ?2
         WHERE id = ?1 AND settled_at IS NULL AND generation = ?3",
        params![
            id,
            serde_json::to_string(binding)?,
            workspace_generation(connection)?
        ],
    )?;
    Ok(())
}

impl Workspace {
    pub fn chat_handover_account_binding(
        &self,
        id: &str,
    ) -> Result<Option<HandoverAccountBinding>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let binding: Option<String> = connection
                .query_row(
                    "SELECT account_binding FROM chat_handovers
                     WHERE id = ?1 AND settled_at IS NULL AND generation = ?2",
                    params![id, workspace_generation(connection)?],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            // Missing or unrecognized proof can never approve a destination.
            Ok(binding.and_then(|encoded| serde_json::from_str(&encoded).ok()))
        })
    }

    /// Replaces an older wait once the account has been checked. This remedy is
    /// editing the draft, so a Start must never clear it.
    pub fn require_chat_handover_account_review(
        &mut self,
        previous: &ChatHandover,
        sentence: &str,
    ) -> Result<(), Error> {
        if !matches!(
            previous.phase,
            HandoverPhase::Waiting | HandoverPhase::Review
        ) {
            return Ok(());
        }
        self.chat_write(|connection| {
            let changed = connection.execute(
                "UPDATE chat_handovers SET waits = 'account_review', refusal = ?2
                 WHERE id = ?1 AND phase IN ('waiting', 'review') AND settled_at IS NULL
                     AND wait_revision IS ?3 AND generation = ?4",
                params![
                    previous.id,
                    sentence,
                    previous.wait_revision,
                    workspace_generation(connection)?,
                ],
            )?;
            if changed != 0 {
                log(connection, &previous.chat_id, "chat", &previous.chat_id)?;
                trim(connection, &previous.chat_id)?;
            }
            Ok(())
        })
    }
}

pub(crate) fn forget_account_bindings(connection: &Connection) -> Result<(), Error> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('chat_handovers')
                        WHERE name = 'account_binding')",
        [],
        |row| row.get(0),
    )?;
    if exists {
        connection.execute_batch(
            "PRAGMA secure_delete = ON;
             UPDATE chat_handovers SET account_binding = NULL WHERE account_binding IS NOT NULL;",
        )?;
    }
    Ok(())
}

pub fn broader_permission(to: &super::HandoverTarget) -> bool {
    use crate::harnesses::{PermissionSemantics, descriptor};
    descriptor(&to.harness)
        .and_then(|harness| {
            harness
                .permissions
                .iter()
                .find(|choice| Some(choice.id) == to.permission.as_deref())
        })
        .is_some_and(|choice| {
            matches!(
                choice.semantics,
                PermissionSemantics::AcceptEdits | PermissionSemantics::FullAccess
            )
        })
}
