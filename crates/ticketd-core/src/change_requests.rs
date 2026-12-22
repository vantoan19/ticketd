//! A change a person asked a saved Agent to make from a discussion: an addressed request
//! plus what it is meant to alter and how that read at the time. Device-local, like the
//! request and the Chat that answers it.
//!
//! The request's state says what happened to the question. Only [`ChangeRequest::check`]
//! says what happened to the target, and it is read from the target each time.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{
    AgentRequest, ChangeBaseline, ChangeCheck, ChangeTarget, Error, NewAgentRequest, Workspace,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "change_requests.create",
        requires: &["participation.create"],
        apply: |tx| {
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS discussion_change_requests (
                   request_id TEXT NOT NULL PRIMARY KEY, baseline TEXT NOT NULL);",
            )?;
            Ok(())
        },
        tables: &[Table::omitted(
            "discussion_change_requests",
            "what this device's requests are compared with",
            Unchanged,
        )],
    }],
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeRequest {
    pub request: AgentRequest,
    pub target: ChangeTarget,
    pub check: ChangeCheck,
}

impl Workspace {
    /// [`Workspace::request_agent`] for a change to `target`, in one write with the
    /// baseline its result is compared with. Repeating the request keeps the first one.
    pub fn request_change(
        &mut self,
        request: NewAgentRequest,
        target: &ChangeTarget,
    ) -> Result<AgentRequest, Error> {
        // Reading a folder runs Git, so it happens before the write lock is taken.
        let baseline = self.capture_change_baseline(target);
        self.in_immediate_write(|workspace| {
            let asked_before: bool = workspace.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_requests WHERE id = ?1)",
                [&request.request_id],
                |row| row.get(0),
            )?;
            if asked_before {
                return match workspace.change_baseline(&request.request_id)? {
                    Some(known) if known.target == *target => workspace.request_agent_in(&request),
                    _ => Err(Error::RequestConflict(request.request_id.clone())),
                };
            }
            let baseline = serde_json::to_string(&baseline?)?;
            let saved = workspace.request_agent_in(&request)?;
            workspace.connection.execute(
                "INSERT INTO discussion_change_requests (request_id, baseline) VALUES (?1, ?2)",
                params![saved.id, baseline],
            )?;
            Ok(saved)
        })
    }

    fn change_baseline(&self, request_id: &str) -> Result<Option<ChangeBaseline>, Error> {
        let stored: Option<String> = self
            .connection
            .query_row(
                "SELECT baseline FROM discussion_change_requests WHERE request_id = ?1",
                [request_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(stored.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    /// The change requests made from a discussion on this device, oldest first, each
    /// with what its target shows now.
    pub fn change_requests(&self, discussion_id: &str) -> Result<Vec<ChangeRequest>, Error> {
        let mut changes = Vec::new();
        for request in self.agent_requests(discussion_id)? {
            if let Some(baseline) = self.change_baseline(&request.id)? {
                changes.push(ChangeRequest {
                    check: self.check_change(&baseline)?,
                    target: baseline.target,
                    request,
                });
            }
        }
        Ok(changes)
    }

    /// What the Harness is told about where a requested change belongs.
    pub(crate) fn change_instruction(&self, request_id: &str) -> Result<Option<String>, Error> {
        Ok(self.change_baseline(request_id)?.map(|baseline| {
            let place = match &baseline.target {
                ChangeTarget::Document { id } => format!(
                    "Edit the Document `{id}` with `ticketd document` commands. Read it first."
                ),
                ChangeTarget::Folder { path } => {
                    format!("Make the change in the folder {path:?}.")
                }
            };
            format!(
                "The person asks for a change.\n{place}\nticketd reads that target itself to \
                 see what changed. If you cannot make all of it, say what is left."
            )
        }))
    }
}
