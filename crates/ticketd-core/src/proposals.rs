//! Proposed changes to an Agent or an Automation, kept until the person accepts or declines them.
//! Proposing changes nothing. Accepting goes through the same operations as an edit
//! the person makes, so their rules hold.
//!
//! Proposals are device-local: they wait on the computer whose Chat suggested them.

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::change_history::{RevisionCause, profile};
use crate::format::{ChangeToken::Moves, Storage, Table, named::Migration};
use crate::{Agent, AgentChanges, AutomationDefinition, Error, Workspace};

const NOTE_LIMIT: usize = 2_000;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "agent-proposals",
        requires: &["agent-profiles"],
        apply: migrate,
        tables: &[
            Table::omitted(
                "agent_proposals",
                "changes suggested on this device that wait for the person's decision",
                Moves,
            ),
            Table::omitted(
                "configuration_revisions",
                "what Agents and Automations were set to on this device before a change",
                Moves,
            ),
        ],
    }],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_proposals (id TEXT PRIMARY KEY, change TEXT NOT NULL, base TEXT NOT NULL, note TEXT NOT NULL, proposed_by TEXT, state TEXT NOT NULL DEFAULT 'pending', created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), decided_at TEXT);
         CREATE TABLE IF NOT EXISTS configuration_revisions (id TEXT PRIMARY KEY, target_id TEXT NOT NULL, configuration TEXT NOT NULL, cause TEXT NOT NULL, replaced_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
         CREATE INDEX IF NOT EXISTS configuration_revisions_target ON configuration_revisions(target_id);",
    )?;
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProposedChange {
    /// `agent_id` `None` is a new Agent.
    Agent {
        agent_id: Option<String>,
        changes: AgentChanges,
    },
    /// The whole definition; `automation_id` `None` is a new Automation, which is
    /// off until the person switches it on.
    Automation {
        automation_id: Option<String>,
        definition: AutomationDefinition,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Pending,
    Accepted,
    Declined,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub change: ProposedChange,
    /// Why it was suggested, for the person to read.
    pub note: String,
    /// The Harness or tool that suggested it; a label with no authority.
    pub proposed_by: Option<String>,
    pub state: ProposalState,
    pub created_at: String,
    pub decided_at: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProposalReview {
    pub proposal: Proposal,
    /// Today's values of what the proposal would set, in the same shape; `None`
    /// for something new.
    pub current: Option<ProposedChange>,
    /// The Automations that take this change on their next run.
    pub automations: Vec<AffectedAutomation>,
    /// Accepting switches the Automation off here until the person switches it on.
    pub switches_off: bool,
    /// Those values are not what they were when the change was proposed.
    pub changed_since: bool,
    /// Names what was reviewed. `accept_proposal` refuses once it no longer holds.
    pub seen: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AffectedAutomation {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedChange {
    /// The Agent or Automation that now holds the change.
    pub target_id: String,
    /// See `AgentSaved::unattended_kept`.
    pub unattended_kept: Option<String>,
}

fn json(value: &impl Serialize) -> Result<String, Error> {
    serde_json::to_string(value).map_err(|error| Error::InvalidProposal(error.to_string()))
}

fn read_row(row: &Row<'_>) -> rusqlite::Result<(Proposal, String, String)> {
    Ok((
        Proposal {
            id: row.get(0)?,
            // Both filled in by `decode`, which can report a stored value it cannot read.
            change: ProposedChange::Agent {
                agent_id: None,
                changes: AgentChanges::default(),
            },
            state: ProposalState::Pending,
            note: row.get(3)?,
            proposed_by: row.get(4)?,
            created_at: row.get(5)?,
            decided_at: row.get(6)?,
        },
        row.get(1)?,
        row.get(2)?,
    ))
}

fn decode((mut proposal, change, state): (Proposal, String, String)) -> Result<Proposal, Error> {
    proposal.change =
        serde_json::from_str(&change).map_err(|error| Error::InvalidProposal(error.to_string()))?;
    proposal.state = match state.as_str() {
        "pending" => ProposalState::Pending,
        "accepted" => ProposalState::Accepted,
        "declined" => ProposalState::Declined,
        other => {
            return Err(Error::InvalidProposal(format!(
                "unknown proposal state {other:?}"
            )));
        }
    };
    Ok(proposal)
}

const COLUMNS: &str = "id, change, state, note, proposed_by, created_at, decided_at";

fn read_one(connection: &Connection, id: &str) -> Result<Proposal, Error> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM agent_proposals WHERE id = ?1"),
            [id],
            read_row,
        )
        .optional()?
        .ok_or_else(|| Error::ProposalNotFound(id.to_owned()))
        .and_then(decode)
}

/// Today's values of the fields `changes` sets.
fn masked(agent: &Agent, changes: &AgentChanges) -> AgentChanges {
    let text = |set: &Option<String>, value: &str| set.as_ref().map(|_| value.to_owned());
    AgentChanges {
        name: text(&changes.name, &agent.name),
        handle: text(&changes.handle, &agent.handle),
        avatar: text(&changes.avatar, &agent.avatar),
        description: text(&changes.description, &agent.description),
        instructions: text(&changes.instructions, &agent.instructions),
        preferences: text(&changes.preferences, &agent.preferences),
        runs_with: changes.runs_with.as_ref().map(|_| agent.runs_with.clone()),
        advisers: changes.advisers.as_ref().map(|_| agent.advisers.clone()),
    }
}

fn current(
    connection: &Connection,
    change: &ProposedChange,
) -> Result<Option<ProposedChange>, Error> {
    match change {
        ProposedChange::Agent {
            agent_id: Some(id),
            changes,
        } => {
            let agent = crate::agents::read_agent(connection, id)?;
            Ok(Some(ProposedChange::Agent {
                agent_id: Some(id.clone()),
                changes: masked(&agent, changes),
            }))
        }
        ProposedChange::Agent { agent_id: None, .. } => Ok(None),
        ProposedChange::Automation {
            automation_id: Some(id),
            ..
        } => Ok(Some(ProposedChange::Automation {
            automation_id: Some(id.clone()),
            definition: crate::automations::load_definition(connection, id)?,
        })),
        ProposedChange::Automation {
            automation_id: None,
            ..
        } => Ok(None),
    }
}

/// The Automations `change` reaches, and whether it switches one off.
fn reach(
    connection: &Connection,
    change: &ProposedChange,
) -> Result<(Vec<AffectedAutomation>, bool), Error> {
    Ok(match change {
        ProposedChange::Agent {
            agent_id: Some(id),
            changes,
        } if changes.name.is_some()
            || changes.instructions.is_some()
            || changes.runs_with.is_some() =>
        {
            let mut statement = connection.prepare_cached(
                "SELECT a.id, a.name, a.definition, d.automation_id IS NOT NULL
                 FROM automations a
                 LEFT JOIN automation_device_state d ON d.automation_id = a.id
                 WHERE a.trashed = 0
                 ORDER BY a.rowid DESC",
            )?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, bool>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut automations = Vec::new();
            for (automation_id, name, stored, enabled) in rows {
                let definition = crate::automations::decode(name, &stored)?;
                if crate::automations::uses_agent(&definition.steps, id) {
                    automations.push(AffectedAutomation {
                        id: automation_id,
                        name: definition.name,
                        enabled,
                    });
                }
            }
            (automations, false)
        }
        ProposedChange::Automation {
            automation_id: Some(id),
            definition,
        } => {
            let found: Option<(String, String, bool)> = connection
                .prepare_cached(
                    "SELECT a.name, a.definition, d.automation_id IS NOT NULL
                     FROM automations a
                     LEFT JOIN automation_device_state d ON d.automation_id = a.id
                     WHERE a.id = ?1 AND a.trashed = 0",
                )?
                .query_row([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .optional()?;
            let (name, stored, enabled) =
                found.ok_or_else(|| Error::AutomationNotFound(id.clone()))?;
            let current_definition = crate::automations::decode(name, &stored)?;
            // A new start is new background work, which the person switches on.
            let switches_off = enabled && current_definition.trigger != definition.trigger;
            (
                vec![AffectedAutomation {
                    id: id.clone(),
                    name: current_definition.name,
                    enabled,
                }],
                switches_off,
            )
        }
        ProposedChange::Agent { .. } | ProposedChange::Automation { .. } => (Vec::new(), false),
    })
}

fn review(connection: &Connection, id: &str) -> Result<ProposalReview, Error> {
    let proposal = read_one(connection, id)?;
    let base: String = connection.query_row(
        "SELECT base FROM agent_proposals WHERE id = ?1",
        [id],
        |row| row.get(0),
    )?;
    // Only a pending proposal has to apply to today.
    let (current, (automations, switches_off)) = if proposal.state == ProposalState::Pending {
        (
            current(connection, &proposal.change)?,
            reach(connection, &proposal.change)?,
        )
    } else {
        (None, (Vec::new(), false))
    };
    let now = json(&current)?;
    let seen = json(&(&current, &automations))?;
    Ok(ProposalReview {
        changed_since: proposal.state == ProposalState::Pending && now != base,
        seen: format!("{:x}", Sha256::digest(seen.as_bytes())),
        current,
        automations,
        switches_off,
        proposal,
    })
}

impl Workspace {
    /// Records a suggestion for the person to decide on. It is refused when it could
    /// not apply as things are.
    pub fn propose_change(
        &mut self,
        change: ProposedChange,
        note: &str,
        proposed_by: Option<&str>,
    ) -> Result<Proposal, Error> {
        // Stored as an edit would store it, so the person reviews what would be saved.
        let change = match change {
            ProposedChange::Automation {
                automation_id,
                definition,
            } => ProposedChange::Automation {
                automation_id,
                definition: crate::automations::tidied(definition)?,
            },
            agent @ ProposedChange::Agent { .. } => agent,
        };
        let note = note.trim();
        if note.chars().count() > NOTE_LIMIT {
            return Err(Error::InvalidProposal(format!(
                "a note can be at most {NOTE_LIMIT} characters"
            )));
        }
        self.try_change(&change)?;
        let id = Uuid::new_v4().to_string();
        crate::write_scope::run(&self.connection, |tx| {
            let base = json(&current(tx, &change)?)?;
            tx.execute(
                "INSERT INTO agent_proposals (id, change, base, note, proposed_by) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, json(&change)?, base, note, proposed_by],
            )?;
            read_one(tx, &id)
        })
    }

    /// The proposals waiting for a decision, newest first; with `include_decided`, all.
    pub fn proposals(&self, include_decided: bool) -> Result<Vec<Proposal>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut statement = connection.prepare(&format!(
                "SELECT {COLUMNS} FROM agent_proposals WHERE ?1 OR state = 'pending' ORDER BY rowid DESC"
            ))?;
            let rows = statement
                .query_map([include_decided], read_row)?
                .collect::<Result<Vec<_>, _>>()?;
            rows.into_iter().map(decode).collect()
        })
    }

    pub fn proposal(&self, id: &str) -> Result<Proposal, Error> {
        crate::read_scope::run(&self.connection, |connection| read_one(connection, id))
    }

    /// The proposal beside what it would replace.
    pub fn review_proposal(&self, id: &str) -> Result<ProposalReview, Error> {
        crate::read_scope::run(&self.connection, |connection| review(connection, id))
    }

    /// Applies a pending proposal to future work, if `seen` is still what was reviewed.
    pub fn accept_proposal(&mut self, id: &str, seen: &str) -> Result<AppliedChange, Error> {
        self.in_write_scope(|workspace| {
            crate::write_scope::lock(&workspace.connection)?;
            let review = review(&workspace.connection, id)?;
            if review.proposal.state != ProposalState::Pending {
                return Err(Error::ProposalDecided);
            }
            if review.seen != seen {
                return Err(Error::ProposalChanged);
            }
            let applied =
                workspace.apply_proposed(&review.proposal.change, RevisionCause::Proposal)?;
            decide(&workspace.connection, id, "accepted")?;
            Ok(applied)
        })
    }

    /// Declines a pending proposal. Nothing else changes.
    pub fn decline_proposal(&mut self, id: &str) -> Result<Proposal, Error> {
        crate::write_scope::run(&self.connection, |tx| {
            if read_one(tx, id)?.state != ProposalState::Pending {
                return Err(Error::ProposalDecided);
            }
            decide(tx, id, "declined")?;
            read_one(tx, id)
        })
    }

    /// Sets an Agent or Automation back to what `revision` holds, under the same ID.
    pub fn restore_revision(&mut self, revision_id: &str) -> Result<AppliedChange, Error> {
        self.in_write_scope(|workspace| {
            crate::write_scope::lock(&workspace.connection)?;
            let mut change =
                crate::change_history::read_revision(&workspace.connection, revision_id)?
                    .configuration;
            // Only what differs, so an untouched field is not judged again.
            if let ProposedChange::Agent {
                agent_id: Some(id),
                changes,
            } = &mut change
            {
                let agents = workspace.agents()?;
                let agent = workspace.agent(id)?;
                // A handle another Agent has since taken stays with them.
                if agents
                    .iter()
                    .any(|other| other.id != *id && Some(&other.handle) == changes.handle.as_ref())
                {
                    changes.handle = None;
                }
                // An adviser deleted since cannot come back with it.
                if let Some(advisers) = &mut changes.advisers {
                    advisers.retain(|id| agents.iter().any(|agent| agent.id == *id));
                }
                *changes = differing(changes, &profile(&agent));
                if *changes == AgentChanges::default() {
                    return Ok(AppliedChange {
                        target_id: agent.id,
                        unattended_kept: None,
                    });
                }
            }
            workspace.apply_proposed(&change, RevisionCause::Restore)
        })
    }

    fn apply_proposed(
        &mut self,
        change: &ProposedChange,
        cause: RevisionCause,
    ) -> Result<AppliedChange, Error> {
        let applied = |target_id, unattended_kept| AppliedChange {
            target_id,
            unattended_kept,
        };
        match change {
            ProposedChange::Agent { agent_id, changes } => {
                let changes = changes.clone();
                let saved = match agent_id {
                    Some(_) if changes == AgentChanges::default() => {
                        return Err(Error::InvalidProposal("it changes nothing".into()));
                    }
                    Some(id) => self.update_agent_because(id, changes, cause)?,
                    None => self.create_agent(changes)?,
                };
                Ok(applied(saved.agent.id, saved.unattended_kept))
            }
            ProposedChange::Automation {
                automation_id: None,
                definition,
            } => Ok(applied(
                self.create_automation(definition.clone())?.id,
                None,
            )),
            ProposedChange::Automation {
                automation_id: Some(id),
                definition,
            } => {
                let before = self.automation(id)?;
                if before.definition == *definition {
                    return Ok(applied(id.clone(), None));
                }
                let new_start = before.definition.trigger != definition.trigger;
                self.update_automation(id, definition.clone())?;
                if new_start {
                    self.set_automation_enabled(id, false)?;
                }
                crate::change_history::remember(
                    &self.connection,
                    id,
                    &ProposedChange::Automation {
                        automation_id: Some(id.clone()),
                        definition: before.definition,
                    },
                    cause,
                )?;
                Ok(applied(id.clone(), None))
            }
        }
    }

    /// Whether `change` would apply, found by applying it and rolling that back.
    fn try_change(&mut self, change: &ProposedChange) -> Result<(), Error> {
        let mut outcome = Ok(());
        let rolled_back = self.in_savepoint(|workspace| {
            outcome = workspace
                .apply_proposed(change, RevisionCause::Proposal)
                .map(drop);
            // Any error rolls the savepoint back.
            Err::<(), _>(Error::ProposalChanged)
        });
        match rolled_back {
            Ok(()) | Err(Error::ProposalChanged) => outcome,
            Err(error) => Err(error),
        }
    }
}

/// The fields of `wanted` that are not already so.
fn differing(wanted: &AgentChanges, current: &AgentChanges) -> AgentChanges {
    fn keep<T: Clone + PartialEq>(wanted: &Option<T>, current: &Option<T>) -> Option<T> {
        wanted
            .clone()
            .filter(|value| Some(value) != current.as_ref())
    }
    AgentChanges {
        name: keep(&wanted.name, &current.name),
        handle: keep(&wanted.handle, &current.handle),
        avatar: keep(&wanted.avatar, &current.avatar),
        description: keep(&wanted.description, &current.description),
        instructions: keep(&wanted.instructions, &current.instructions),
        preferences: keep(&wanted.preferences, &current.preferences),
        runs_with: keep(&wanted.runs_with, &current.runs_with),
        advisers: keep(&wanted.advisers, &current.advisers),
    }
}

fn decide(connection: &Connection, id: &str, state: &str) -> Result<(), Error> {
    connection.execute(
        "UPDATE agent_proposals SET state = ?2, decided_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1",
        params![id, state],
    )?;
    Ok(())
}
