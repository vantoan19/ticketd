//! A change a person asked a saved Agent to make from a discussion: an addressed request
//! plus what it is meant to alter and how that read at the time. Device-local, like the
//! request and the Chat that answers it.
//!
//! The request's state says what happened to the question. Only [`ChangeRequest::check`]
//! says what happened to the target, and it is read from the target each time.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::format::{
    ChangeToken::Unchanged, Storage, Table, add_column_if_missing, named::Migration,
};
use crate::{
    AgentRequest, ChangeBaseline, ChangeCheck, ChangeTarget, DiscussionOutcome,
    DiscussionOutcomeKind, DiscussionSourceKind, Error, NewAgentRequest, Workspace,
};

/// An Artifact request whose save met a newer current version keeps that draft here
/// until the person decides.
const DRAFTS: Migration = Migration {
    id: "change_requests.artifact_drafts",
    requires: &["change_requests.create"],
    apply: |tx| add_column_if_missing(tx, "discussion_change_requests", "draft_version_id", "TEXT"),
    tables: &[],
};

/// The words a request was approved with are kept, so that new wording in an update does
/// not hold a request that waits. A Design save that met a newer version waits on its
/// unfinished version.
const DESIGNS: Migration = Migration {
    id: "change_requests.design_commands",
    requires: &["change_requests.artifact_drafts"],
    apply: |tx| {
        add_column_if_missing(tx, "discussion_change_requests", "instruction", "TEXT")?;
        add_column_if_missing(tx, "discussion_change_requests", "draft_attempt_id", "TEXT")
    },
    tables: &[],
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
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
        },
        DRAFTS,
        DESIGNS,
    ],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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
            let baseline = baseline?;
            if matches!(baseline.target, ChangeTarget::Document { .. }) {
                let source =
                    crate::discussions::source_of(&workspace.connection, &request.discussion_id)?;
                if source.kind != DiscussionSourceKind::Document {
                    return Err(Error::ChangeTargetNotAvailable);
                }
            }
            if let ChangeTarget::Artifact { id, .. } = &baseline.target {
                let source =
                    crate::discussions::source_of(&workspace.connection, &request.discussion_id)?;
                if source.kind != DiscussionSourceKind::Artifact || source.id != *id {
                    return Err(Error::ChangeTargetNotAvailable);
                }
            }
            // Saved first: the context approved with the request names the target.
            workspace.connection.execute(
                "INSERT INTO discussion_change_requests (request_id, baseline, instruction)
                 VALUES (?1, ?2, ?3)",
                params![
                    request.request_id,
                    serde_json::to_string(&baseline)?,
                    instruction(&baseline.target)
                ],
            )?;
            workspace.request_agent_in(&request)
        })
    }

    fn change_baseline(&self, request_id: &str) -> Result<Option<ChangeBaseline>, Error> {
        let stored: Option<String> = self
            .connection
            .prepare_cached(
                "SELECT baseline FROM discussion_change_requests WHERE request_id = ?1",
            )?
            .query_row([request_id], |row| row.get(0))
            .optional()?;
        Ok(stored.map(|json| serde_json::from_str(&json)).transpose()?)
    }

    /// The change requests made from a discussion on this device, oldest first, each
    /// with what its target shows now.
    pub fn change_requests(&self, discussion_id: &str) -> Result<Vec<ChangeRequest>, Error> {
        let rows = self.discussion_change_request_rows(discussion_id)?;
        let mut changes = Vec::with_capacity(rows.len());
        for (request, baseline_json) in rows {
            let baseline: ChangeBaseline = serde_json::from_str(&baseline_json)?;
            let check = match &baseline.target {
                ChangeTarget::Artifact { .. } => self.artifact_request_check(&request.id)?,
                _ => self.check_change(&baseline)?,
            };
            changes.push(ChangeRequest {
                check,
                target: baseline.target,
                request,
            });
        }
        Ok(changes)
    }

    /// Link a change to its discussion after the person confirmed it. The target is read
    /// again here: nothing is recorded unless it still shows `reviewed_revision`, the
    /// revision the person looked at. `partial` is their judgement that more is missing.
    pub fn record_change_outcome(
        &mut self,
        request_id: &str,
        reviewed_revision: &str,
        partial: bool,
    ) -> Result<DiscussionOutcome, Error> {
        let not_verified = |reason: &str| Error::ChangeNotVerified(reason.to_owned());
        let action_id = format!("{request_id}:{reviewed_revision}");
        if let Some(made) = self.discussion_outcome(&action_id)? {
            return Ok(made);
        }
        let baseline = self
            .change_baseline(request_id)?
            .ok_or_else(|| not_verified("this request asked for no change"))?;
        let discussion_id: String = self.connection.query_row(
            "SELECT discussion_id FROM agent_requests WHERE id = ?1",
            [request_id],
            |row| row.get(0),
        )?;
        let (kind, target_id, revision) = match (self.check_change(&baseline)?, &baseline.target) {
            (ChangeCheck::DocumentChanged { revision }, ChangeTarget::Document { id }) => {
                (DiscussionOutcomeKind::Document, id.clone(), revision)
            }
            (ChangeCheck::FolderChanged { revision, .. }, ChangeTarget::Folder { path }) => (
                DiscussionOutcomeKind::Implementation,
                path.to_string_lossy().into_owned(),
                revision,
            ),
            (ChangeCheck::Unverifiable { reason }, _) => return Err(not_verified(&reason)),
            _ => {
                return Err(not_verified(
                    "the target reads as it did before the request",
                ));
            }
        };
        if revision != reviewed_revision {
            return Err(not_verified(
                "the target changed since you looked at it; check it again",
            ));
        }
        self.link_change_outcome(
            &action_id,
            &discussion_id,
            kind,
            &target_id,
            &revision,
            partial,
        )
    }

    /// What the Harness is told about where a requested change belongs.
    pub(crate) fn change_instruction(&self, request_id: &str) -> Result<Option<String>, Error> {
        let stored: Option<Option<String>> = self
            .connection
            .prepare_cached(
                "SELECT instruction FROM discussion_change_requests WHERE request_id = ?1",
            )?
            .query_row([request_id], |row| row.get(0))
            .optional()?;
        Ok(match stored {
            Some(Some(words)) => Some(words),
            // Made before the words were kept.
            _ => self
                .change_baseline(request_id)?
                .map(|baseline| earlier_instruction(&baseline.target)),
        })
    }
}

/// What a request for a change tells the Harness about its target.
pub(crate) fn instruction(target: &ChangeTarget) -> String {
    let place = match target {
        ChangeTarget::Document { id } => {
            format!("Edit the Document `{id}` with `ticketd document` commands. Read it first.")
        }
        ChangeTarget::Folder { path } => format!("Make the change in the folder {path:?}."),
        ChangeTarget::Artifact { id, version_id } => {
            return format!(
                "The person asks for one revision of the Artifact `{id}`, starting from version \
                 `{version_id}`. It is saved once, in this turn.\nFor a Design: run `ticketd \
                 design open {id}`, change the files in the folder it names, then save with \
                 `ticketd design save {id}`. {hint} Only if that says ticketd cannot be reached, use \
                 `ticketd artifact attempt start --artifact {id} --expect {version_id}` and \
                 `ticketd artifact attempt finish`.\nFor any other type: read it with `ticketd \
                 artifact show {id} --version {version_id}`, then save the complete result with \
                 `ticketd artifact revise {id} --expect {version_id}`. Keep `--expect \
                 {version_id}` even if a newer version is current: your save is then kept aside \
                 for the person to decide.\nIf the saved Files already contain the change, save \
                 without changing them; no version is added. If you cannot make the change, say \
                 why and save nothing.",
                hint = crate::artifacts::DESIGN_TOOL_HINT
            );
        }
    };
    format!(
        "The person asks for a change.\n{place}\nticketd reads that target itself to see what \
         changed. If you cannot make all of it, say what is left."
    )
}

/// [`instruction`] as it was for requests that did not keep their words. Never change it:
/// such a request is compared with it word for word when it is delivered.
fn earlier_instruction(target: &ChangeTarget) -> String {
    let ChangeTarget::Artifact { id, version_id } = target else {
        return instruction(target);
    };
    format!(
        "The person asks for one revision of the Artifact `{id}`, starting from version \
         `{version_id}`. Read it with `ticketd artifact show {id} --version {version_id}`, \
         then save the complete result in this turn with `ticketd artifact revise {id} \
         --expect {version_id}`. Only that save answers the request, and it answers it \
         once. Keep `--expect {version_id}` even if a newer version is current: your \
         save is then kept aside for the person to decide. If the saved Files already \
         contain the change, run the same command without changing them; no version is \
         added. If you cannot make the change, say why and save nothing."
    )
}
