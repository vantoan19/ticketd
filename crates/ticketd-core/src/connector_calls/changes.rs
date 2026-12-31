//! Durable ownership of a connector change, independent of the command awaiting it.

use std::borrow::Cow;

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use super::{
    CHANGE_STEP_RECORD, CallState, CallStep, ConnectorToolKey, ReadRecovery, ToolChoice,
    automation, policy,
};
use crate::{
    ChatObservation, ChatOwner, ChatToolState, Error, Workspace,
    chats::journal::workspace_generation,
    connector_setup::{BINDING_UNAVAILABLE, ConnectorCredentialError, ConnectorCredentials},
    format::{ChangeToken::Unchanged, Table, named::Migration},
};

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

pub(super) const MIGRATION: Migration = Migration {
    id: "connectors.changes",
    requires: &["connectors.calls"],
    apply: |db| {
        db.execute_batch(
            "ALTER TABLE connector_calls RENAME TO connector_reads_before_changes;
             CREATE TABLE connector_calls (
                 id TEXT PRIMARY KEY NOT NULL,
                 connector TEXT NOT NULL, tool TEXT NOT NULL,
                 kind TEXT NOT NULL CHECK (kind IN ('read','send','change','delete')),
                 chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                 turn_id TEXT NOT NULL REFERENCES chat_turns(id) ON DELETE CASCADE,
                 participant_id TEXT, run_id TEXT, agent_id TEXT, advice_lead_chat_id TEXT,
                 state TEXT NOT NULL CHECK (state IN
                     ('waiting','sending','made','not_made','not_confirmed','blocked')),
                 target TEXT NOT NULL, link TEXT, why TEXT,
                 started_at TEXT NOT NULL, ended_at TEXT, sent_at TEXT,
                 generation TEXT, fingerprint BLOB, place TEXT,
                 next TEXT,
                 CHECK (state NOT IN ('waiting','sending') OR
                     (generation IS NOT NULL AND fingerprint IS NOT NULL AND place IS NOT NULL)),
                 CHECK (kind <> 'read' OR state IN ('made','not_made','blocked')),
                 CHECK (state <> 'sending' OR sent_at IS NOT NULL),
                 CHECK ((ended_at IS NULL) = (state IN ('waiting','sending')))
             );
             INSERT INTO connector_calls (id, connector, tool, kind, chat_id, turn_id,
                 participant_id, run_id, agent_id, advice_lead_chat_id, state, target, link,
                 why, started_at, ended_at)
             SELECT id, connector, tool, kind, chat_id, turn_id, participant_id, run_id, agent_id,
                 advice_lead_chat_id, state, target, link, why, started_at, ended_at
             FROM connector_reads_before_changes;
             DROP TABLE connector_reads_before_changes;
             CREATE INDEX connector_calls_chat ON connector_calls(chat_id, started_at);
             CREATE INDEX connector_changes_same ON connector_calls(chat_id, generation, fingerprint)
                 WHERE kind <> 'read';
             CREATE UNIQUE INDEX connector_changes_open
                 ON connector_calls(chat_id, ifnull(run_id,''), generation, fingerprint)
                 WHERE state IN ('waiting','sending');
             CREATE INDEX connector_changes_uncertain ON connector_calls(connector, place)
                 WHERE state = 'not_confirmed';
             CREATE TRIGGER connector_changes_forward BEFORE UPDATE OF state ON connector_calls
             WHEN NOT (
                 (OLD.state = 'waiting' AND NEW.state IN ('sending','not_made','not_confirmed','blocked'))
                 OR (OLD.state = 'sending' AND NEW.state IN ('made','not_made','not_confirmed'))
             )
             BEGIN SELECT RAISE(ABORT, 'a connector call only moves forward'); END;
             CREATE TABLE connector_call_aliases (
                 id TEXT PRIMARY KEY NOT NULL,
                 call_id TEXT NOT NULL REFERENCES connector_calls(id) ON DELETE CASCADE
             );
             CREATE INDEX connector_call_aliases_original ON connector_call_aliases(call_id);
             CREATE TABLE chat_later_notes (
                 call_id TEXT PRIMARY KEY NOT NULL REFERENCES connector_calls(id) ON DELETE CASCADE,
                 chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                 text TEXT NOT NULL
             );
             CREATE INDEX chat_later_notes_chat ON chat_later_notes(chat_id);",
        )?;
        Ok(())
    },
    tables: &[
        Table::omitted(
            "connector_call_aliases",
            "connector call aliases belong to local call history",
            Unchanged,
        ),
        Table::omitted(
            "chat_later_notes",
            "pending connector outcomes belong to local call history",
            Unchanged,
        ),
    ],
};

/// An adapter's offline rendering of the normalized input.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectorApprovalPreview {
    Page {
        title: String,
        markdown: String,
    },
    Comment {
        markdown: String,
    },
    Change {
        replacement: String,
    },
    Comparison {
        passages: Vec<ConnectorChangePassage>,
    },
    Delete,
}

pub(super) const LATER_NOTES_MIGRATION: Migration = Migration {
    id: "connectors.outcome-delivery",
    requires: &["connectors.changes"],
    apply: |db| {
        db.execute_batch(
            "CREATE TABLE chat_later_note_deliveries (
                attempt_id TEXT NOT NULL REFERENCES chat_submission_attempts(id) ON DELETE CASCADE,
                call_id TEXT NOT NULL REFERENCES chat_later_notes(call_id) ON DELETE CASCADE,
                PRIMARY KEY (attempt_id, call_id)
             );
             CREATE INDEX chat_later_note_deliveries_call ON chat_later_note_deliveries(call_id);",
        )?;
        Ok(())
    },
    tables: &[Table::omitted(
        "chat_later_note_deliveries",
        "connector outcome deliveries belong to local call history",
        Unchanged,
    )],
};

/// An affected value in an edit, read from the same target that will be changed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConnectorChangePassage {
    /// The field, or the heading above a passage of a page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub before: String,
    pub after: String,
}

/// What the person reviews for one exact invocation. The JSON is the normalized
/// tool input after defaults, not an abbreviated preview or the original command.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConnectorApproval {
    pub call_id: Uuid,
    pub asker: String,
    pub service: String,
    pub action: String,
    /// Display name from the reviewed inventory, when ticketd defines one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_label: Option<String>,
    /// The signed-in account the call uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The exact item or destination. `place_title` only helps to recognize it.
    pub place: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_title: Option<String>,
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<ConnectorApprovalPreview>,
    pub exact: String,
    pub prior_uncertain: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_uncertain_call: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_review: Option<ConnectorToolKey>,
    #[serde(default)]
    pub always_allow: bool,
}

impl ConnectorApproval {
    pub fn interaction_id(&self) -> String {
        approval_id(&self.call_id.to_string())
    }

    pub fn stored(interaction: &crate::ChatInteraction) -> Option<Self> {
        if interaction.kind != crate::ChatInteractionKind::ConnectorApproval {
            return None;
        }
        serde_json::from_str(interaction.reason.as_deref()?).ok()
    }
}

fn approval_id(call_id: &str) -> String {
    format!("connector-approval:{call_id}")
}

#[derive(Clone, PartialEq, Eq)]
pub struct ChangeOwner {
    pub chat_id: String,
    pub run_id: Option<String>,
    pub generation: String,
}

pub struct NewChange {
    pub id: Uuid,
    pub owner: ChangeOwner,
    pub turn_id: String,
    pub participant_id: Option<String>,
    pub agent_id: Option<String>,
    pub advice_lead_chat_id: Option<String>,
    pub connector: String,
    pub tool: String,
    pub review: ConnectorToolKey,
    pub fingerprint: [u8; 32],
    pub place: String,
    pub target: String,
    pub again: bool,
}

pub enum ChangeStart {
    Opened {
        prior_uncertain: Option<Uuid>,
        choice: ToolChoice,
    },
    Reused,
    Refused,
    Blocked {
        why: &'static str,
    },
    Unavailable,
}

/// A known service could not use its saved sign-in when admitting a change.
pub struct ChangeSignInRefusal {
    pub why: Cow<'static, str>,
    pub next: &'static str,
    pub recovery: Option<ReadRecovery>,
}

#[derive(Clone)]
pub enum ChangeEnd {
    Made {
        link: Option<String>,
    },
    MadeWithheld {
        why: Cow<'static, str>,
    },
    MadeUnattached {
        link: Option<String>,
        why: Cow<'static, str>,
        next: &'static str,
    },
    Blocked {
        why: Cow<'static, str>,
        next: &'static str,
    },
    NotMade {
        why: Cow<'static, str>,
        next: &'static str,
    },
    NotConfirmed {
        why: Cow<'static, str>,
    },
    SignInRequired {
        why: Cow<'static, str>,
        next: &'static str,
        recovery: ReadRecovery,
    },
    UnconfirmedWithGuidance {
        why: Cow<'static, str>,
        next: &'static str,
        recovery: Option<ReadRecovery>,
    },
}

pub struct ChangeRecord {
    pub id: Uuid,
    pub state: CallState,
    pub link: Option<String>,
    pub why: Option<String>,
    pub next: Option<String>,
}

const UNKNOWN_NEXT: &str =
    "Check the item in the service or use a read tool before making another change.";
const APPROVAL_WHY: &str =
    "An earlier change at this place was not confirmed. A new change needs approval.";

impl Workspace {
    /// Use the command ID before checking same-turn intent. Even --again cannot reuse an ID.
    pub fn open_connector_change(
        &mut self,
        call: &NewChange,
        shape_changed: bool,
        still_current: impl FnOnce() -> bool,
    ) -> Result<ChangeStart, Error> {
        self.open_connector_change_with_refusal(call, shape_changed, None, still_current)
    }

    /// An unavailable sign-in can end an otherwise valid request at admission.
    /// The pending row, Step and later note are written in the same transaction.
    pub fn open_connector_change_with_refusal(
        &mut self,
        call: &NewChange,
        shape_changed: bool,
        refusal: Option<ChangeSignInRefusal>,
        still_current: impl FnOnce() -> bool,
    ) -> Result<ChangeStart, Error> {
        self.chat_write(|db| {
            ensure_generation(db, &call.owner)?;
            if !still_current() {
                return Ok(ChangeStart::Unavailable);
            }
            let id = call.id.to_string();
            if super::call_id_exists(db, call.id)? {
                let matches: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM connector_calls
                     WHERE id = COALESCE((SELECT call_id FROM connector_call_aliases WHERE id = ?1), ?1)
                       AND chat_id = ?2 AND run_id IS ?3 AND generation = ?4 AND fingerprint = ?5)",
                    params![id, call.owner.chat_id, call.owner.run_id, call.owner.generation, call.fingerprint],
                    |row| row.get(0),
                )?;
                return Ok(if matches { ChangeStart::Reused } else { ChangeStart::Unavailable });
            }

            let active_turn: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_turns AS turn JOIN chats AS chat ON chat.id = turn.chat_id
                    WHERE turn.id = ?1 AND turn.chat_id = ?2 AND turn.state = 'active' AND NOT chat.trashed)",
                params![call.turn_id, call.owner.chat_id],
                |row| row.get(0),
            )?;
            let previous: Option<(String, String)> = db.query_row(
                "SELECT id, state FROM connector_calls
                 WHERE kind <> 'read' AND chat_id = ?1 AND run_id IS ?2
                   AND generation = ?3 AND fingerprint = ?4
                   AND ((state IN ('waiting','sending') AND (?7 OR turn_id = ?6))
                        OR (NOT ?5 AND turn_id = ?6))
                 ORDER BY state IN ('waiting','sending') DESC, rowid DESC LIMIT 1",
                params![call.owner.chat_id, call.owner.run_id, call.owner.generation,
                        call.fingerprint, call.again, call.turn_id, active_turn],
                |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;
            if let Some((previous, state)) = previous
                && matches!(state.as_str(), "waiting" | "sending" | "made" | "not_confirmed")
            {
                db.execute("INSERT INTO connector_call_aliases VALUES (?1, ?2)", params![id, previous])?;
                return Ok(ChangeStart::Reused);
            }

            if !active_turn {
                return Ok(ChangeStart::Unavailable);
            }

            db.execute(
                &format!("INSERT INTO connector_calls
                    (id, connector, tool, kind, chat_id, turn_id, participant_id, run_id, agent_id,
                     advice_lead_chat_id, state, target, started_at, generation, fingerprint, place)
                    VALUES (?1, ?2, ?3, ?14, ?4, ?5, ?6, ?7, ?8, ?9, 'waiting', ?10, {NOW}, ?11, ?12, ?13)"),
                params![id, call.connector, call.tool, call.owner.chat_id, call.turn_id,
                        call.participant_id, call.owner.run_id, call.agent_id, call.advice_lead_chat_id,
                        call.target, call.owner.generation, call.fingerprint, call.place, call.review.kind.name()],
            )?;
            if call.review.revision.is_empty() && let Some(refusal) = &refusal {
                finish(db, &id, &Terminal::sign_in_refusal(refusal))?;
                return Ok(ChangeStart::Refused);
            }
            let choice = policy::current_choice(db, &call.review)?;
            let prior_uncertain = latest_uncertain(db, call)?;
            let automation = call.owner.run_id.is_some();
            let why = if shape_changed {
                Some("This tool is new or its reviewed shape changed.")
            } else if choice == ToolChoice::Block {
                Some("This tool is blocked in Settings → Plugins.")
            } else if automation && !automation_allowed(db, call, &call.review)? {
                Some(AUTOMATION_TOOL_BLOCKED)
            } else if automation && prior_uncertain.is_some() {
                Some(AUTOMATION_UNCERTAIN)
            } else {
                None
            };
            if let Some(why) = why {
                finish(db, &id, &Terminal::from(ChangeEnd::Blocked {
                    why: why.into(),
                    next: if automation { "Review the earlier call or the Automation agent’s connector choices." }
                          else { "The person can review its tool settings." },
                }))?;
                return Ok(ChangeStart::Blocked { why });
            }
            if let Some(refusal) = &refusal {
                finish(db, &id, &Terminal::sign_in_refusal(refusal))?;
                return Ok(ChangeStart::Refused);
            }
            let choice = if automation { ToolChoice::Allow } else { choice };
            Ok(ChangeStart::Opened { prior_uncertain, choice })
        })
    }

    /// The title an earlier read in this Chat gave the item behind a link.
    pub fn connector_item_title(
        &self,
        chat_id: &str,
        connector: &str,
        link: &str,
    ) -> Result<Option<String>, Error> {
        let target: Option<String> = self
            .connection
            .query_row(
                "SELECT target FROM connector_calls
                 WHERE chat_id = ?1 AND connector = ?2 AND link = ?3 AND kind = 'read'
                   AND state = 'made' AND target LIKE '“%”'
                 ORDER BY rowid DESC LIMIT 1",
                params![chat_id, connector, link],
                |row| row.get(0),
            )
            .optional()?;
        Ok(target.and_then(|target| {
            let title = target.strip_prefix('“')?.strip_suffix('”')?;
            Some(title.to_owned())
        }))
    }

    /// Say what an open change affects, once a fresh read has named it.
    pub fn name_connector_change(
        &mut self,
        owner: &ChangeOwner,
        id: Uuid,
        target: &str,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            ensure_generation(db, owner)?;
            db.execute(
                "UPDATE connector_calls SET target = ?3
                 WHERE id = ?1 AND chat_id = ?2 AND state = 'waiting' AND kind <> 'read'",
                params![id.to_string(), owner.chat_id, target],
            )?;
            Ok(())
        })
    }

    /// A successful transition is the only authorization to attempt transport.
    pub fn claim_connector_change(
        &mut self,
        call: &NewChange,
        approval: &ConnectorApproval,
        asked_person: bool,
        still_current: impl FnOnce() -> bool,
    ) -> Result<bool, Error> {
        if !still_current() {
            return Ok(false);
        }
        self.chat_write(|db| {
            ensure_generation(db, &call.owner)?;
            let id = call.id.to_string();
            let selected = policy::current_choice(db, &call.review)?;
            if selected == ToolChoice::Block {
                finish(db, &id, &Terminal::from(ChangeEnd::Blocked {
                    why: "This tool was blocked before dispatch.".into(),
                    next: "The person can review its tool settings.",
                }))?;
                return Ok(false);
            }
            let sending: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM connector_calls
                 WHERE connector = ?1 AND id <> ?2 AND state = 'sending')",
                params![call.connector, id],
                |row| row.get(0),
            )?;
            if sending {
                finish(db, &id, &Terminal::from(ChangeEnd::Blocked {
                    why: "Another change is being sent to this connector.".into(),
                    next: "Wait for it to finish before making a new change.",
                }))?;
                return Ok(false);
            }
            let prior = latest_uncertain(db, call)?;
            if approval.call_id != call.id || approval.tool_review.as_ref() != Some(&call.review) {
                return Ok(false);
            }
            let approved = if call.owner.run_id.is_some() {
                let why = if !automation_allowed(db, call, &call.review)? {
                    Some("This tool is no longer allowed for this Automation agent.")
                } else if prior.is_some() {
                    Some(AUTOMATION_UNCERTAIN)
                } else {
                    None
                };
                if let Some(why) = why {
                    finish(db, &id, &Terminal::from(ChangeEnd::Blocked {
                        why: why.into(),
                        next: "Review the earlier call or the Automation agent’s connector choices.",
                    }))?;
                }
                !asked_person && why.is_none()
            } else {
                if prior != approval.prior_uncertain_call {
                    finish(db, &id, &Terminal::blocked())?;
                    return Ok(false);
                }
                if asked_person {
                    approval_is_current(db, &call.owner.chat_id, approval, selected)?
                } else {
                    selected == ToolChoice::Allow && prior.is_none()
                }
            };
            if !approved {
                return Ok(false);
            }
            // The requested input is diagnostic history. Service replies stay in memory.
            let approved_input = serde_json::to_string(approval)?;
            Ok(db.execute(
                &format!("UPDATE connector_calls SET state = 'sending', sent_at = {NOW}, approved_input = ?8
                          WHERE id = ?1 AND generation = ?2 AND fingerprint = ?3 AND state = 'waiting'
                            AND chat_id = ?4 AND run_id IS ?5 AND connector = ?6 AND place = ?7
                            AND EXISTS(SELECT 1 FROM chats WHERE id = ?4 AND NOT trashed)"),
                params![id, call.owner.generation, call.fingerprint, call.owner.chat_id,
                    call.owner.run_id, call.connector, call.place, approved_input],
            )? == 1)
        })
    }

    /// The claim is already durable. Fence permission changes during the first
    /// request effect without letting transport hold the Workspace open.
    pub fn dispatch_connector_change<T>(
        &mut self,
        call: &NewChange,
        approval: Option<&ConnectorApproval>,
        comparison: Option<&ConnectorToolKey>,
        effect: impl FnOnce() -> T,
    ) -> Result<Option<T>, Error> {
        crate::dispatch::with_current(
            &self.connection,
            |db| change_dispatch_allowed(db, call, approval, comparison),
            effect,
        )
    }

    /// Keep the tested connection current through the first synchronous HTTP effect.
    pub fn dispatch_connected_change<T>(
        &mut self,
        call: &NewChange,
        approval: Option<&ConnectorApproval>,
        comparison: Option<&ConnectorToolKey>,
        binding: &ConnectorCredentials,
        effect: impl FnOnce() -> T,
    ) -> Result<Option<T>, ConnectorCredentialError> {
        let mut bound = Ok(());
        let dispatched = crate::dispatch::with_current(
            &self.connection,
            |db| {
                let allowed = change_dispatch_allowed(db, call, approval, comparison)?;
                bound = if binding.connector().as_str() == call.connector {
                    binding.check_on(db)
                } else {
                    Err(ConnectorCredentialError::SignInAgain)
                };
                Ok(allowed && bound.is_ok())
            },
            effect,
        );
        bound?;
        dispatched.map_err(|_| BINDING_UNAVAILABLE)
    }

    pub fn finish_connector_change(
        &mut self,
        id: Uuid,
        owner: &ChangeOwner,
        end: ChangeEnd,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            ensure_generation(db, owner)?;
            let id = id.to_string();
            let owns: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM connector_calls WHERE id = ?1
                    AND generation = ?2 AND chat_id = ?3 AND run_id IS ?4)",
                params![id, owner.generation, owner.chat_id, owner.run_id],
                |row| row.get(0),
            )?;
            if owns {
                finish(db, &id, &end.into())?;
            }
            Ok(())
        })
    }

    pub fn connector_change_result(
        &self,
        owner: &ChangeOwner,
        id: Uuid,
    ) -> Result<Option<ChangeRecord>, Error> {
        crate::read_scope::run(&self.connection, |db| {
            ensure_generation(db, owner)?;
            let result = db
                .query_row(
                    "SELECT id, state, link, why, next
             FROM connector_calls
             WHERE id = COALESCE((SELECT call_id FROM connector_call_aliases WHERE id = ?1), ?1)
               AND kind <> 'read' AND chat_id = ?2 AND run_id IS ?3 AND generation = ?4",
                    params![
                        id.to_string(),
                        owner.chat_id,
                        owner.run_id,
                        owner.generation
                    ],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .optional()?;
            result
                .map(|(id, state, link, why, next)| {
                    let state = match state.as_str() {
                        "waiting" | "sending" => CallState::Waiting,
                        "made" => CallState::Made,
                        "not_made" => CallState::NotMade,
                        "not_confirmed" => CallState::NotConfirmed,
                        "blocked" => CallState::Blocked,
                        _ => return Err(Error::Chat("Unexpected connector change state.".into())),
                    };
                    Ok(ChangeRecord {
                        id: Uuid::parse_str(&id)
                            .map_err(|_| Error::Chat("Invalid connector change ID.".into()))?,
                        state,
                        link,
                        why,
                        next,
                    })
                })
                .transpose()
        })
    }

    /// Pending summaries, for delivery with a later message in the same Chat.
    pub fn pending_connector_change_notes(
        &self,
        chat_id: &str,
    ) -> Result<Vec<(String, String)>, Error> {
        let mut query = self.connection.prepare_cached(
            "SELECT call_id, text FROM chat_later_notes WHERE chat_id = ?1 ORDER BY rowid",
        )?;
        Ok(query
            .query_map([chat_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// A printed, explicit result lookup consumes only the note for its recipient.
    pub fn acknowledge_connector_change_result(
        &mut self,
        owner: &ChangeOwner,
        participant: Option<&str>,
        id: Uuid,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            ensure_generation(db, owner)?;
            db.execute(
                "DELETE FROM chat_later_notes WHERE call_id IN (
                    SELECT id FROM connector_calls
                    WHERE id = ?1 AND chat_id = ?2 AND run_id IS ?3
                      AND participant_id IS ?4 AND generation = ?5
                )",
                params![
                    id.to_string(),
                    owner.chat_id,
                    owner.run_id,
                    participant,
                    owner.generation
                ],
            )?;
            Ok(())
        })
    }

    /// Settle unfinished changes at startup or after the shutdown grace period.
    pub fn recover_connector_changes(&mut self) -> Result<(), Error> {
        self.chat_write(|db| recover(db, false))
    }
}

/// Keep the selection and the submission in one transaction. A rejected or
/// interrupted submission leaves the note available to the next person's input.
pub(crate) fn attach_later_notes(
    db: &Connection,
    chat_id: &str,
    participant: Option<&str>,
    attempt: &str,
) -> Result<Vec<(String, String)>, Error> {
    db.execute(
        "INSERT OR IGNORE INTO chat_later_note_deliveries (attempt_id, call_id)
         SELECT ?3, notes.call_id FROM chat_later_notes AS notes
         JOIN connector_calls AS calls ON calls.id = notes.call_id
         WHERE notes.chat_id = ?1 AND calls.participant_id IS ?2 AND calls.run_id IS NULL",
        params![chat_id, participant, attempt],
    )?;
    read_later_notes(db, attempt)
}

pub(crate) fn read_later_notes(
    db: &Connection,
    attempt: &str,
) -> Result<Vec<(String, String)>, Error> {
    let mut query = db.prepare_cached(
        "SELECT notes.call_id, notes.text FROM chat_later_notes AS notes
         JOIN chat_later_note_deliveries AS delivery ON delivery.call_id = notes.call_id
         WHERE delivery.attempt_id = ?1 ORDER BY notes.rowid",
    )?;
    Ok(query
        .query_map([attempt], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn settle_later_notes(
    db: &Connection,
    chat_id: &str,
    attempt: &str,
    received: bool,
) -> Result<(), Error> {
    if received {
        db.execute(
            "DELETE FROM chat_later_notes WHERE chat_id = ?1 AND call_id IN (
                SELECT call_id FROM chat_later_note_deliveries WHERE attempt_id = ?2
            )",
            params![chat_id, attempt],
        )?;
    } else {
        db.execute(
            "DELETE FROM chat_later_note_deliveries WHERE attempt_id = ?1",
            [attempt],
        )?;
    }
    Ok(())
}

fn ensure_generation(db: &Connection, owner: &ChangeOwner) -> Result<(), Error> {
    if workspace_generation(db)? != owner.generation {
        return Err(Error::Chat(
            "The Workspace changed after this connector call started.".into(),
        ));
    }
    Ok(())
}

/// Why an Automation agent's call stopped at its own connector choices.
pub const AUTOMATION_TOOL_BLOCKED: &str =
    "This tool is not allowed for this Automation agent on this computer.";
const AUTOMATION_UNCERTAIN: &str =
    "An earlier change at this place was not confirmed. This Automation cannot change it again.";

fn automation_allowed(
    db: &Connection,
    call: &NewChange,
    key: &ConnectorToolKey,
) -> Result<bool, Error> {
    let Some((run, agent)) = call.owner.run_id.as_deref().zip(call.agent_id.as_deref()) else {
        return Ok(false);
    };
    automation::allowed(db, &call.owner.chat_id, run, agent, key)
}

/// A folder server's place is a display label, which may change across an
/// approved update. Its connector and tool identify the history even for older
/// calls. Linear can distinguish places when both inputs are stable UUIDs, and
/// one of its actions keeps its history when the service renames the tool.
fn latest_uncertain(db: &Connection, call: &NewChange) -> Result<Option<Uuid>, Error> {
    use crate::connector_setup::{PluginConnectorId, linear_change_tool};
    let linear = (call.connector == PluginConnectorId::Linear.as_str())
        .then(|| linear_change_tool(&call.tool))
        .flatten();
    let linear_aliased = linear.is_some();
    let folder = call.connector.starts_with("plugin:");
    let mut query = db.prepare_cached(
        "SELECT id, place FROM connector_calls
         WHERE connector = ?1 AND tool IN (?5, ?6) AND (place = ?2 OR ?4) AND id <> ?3
           AND state = 'not_confirmed'
         ORDER BY ended_at DESC, rowid DESC",
    )?;
    let mut rows = query.query(params![
        call.connector,
        call.place,
        call.id.to_string(),
        folder || linear_aliased,
        call.tool,
        linear.and_then(|tool| tool.other_name())
    ])?;
    while let Some(row) = rows.next()? {
        // UUIDs distinguish known places. Human-readable aliases and old
        // connector-wide place names may still refer to the same issue or team.
        if linear_aliased
            && let Some(previous) = row.get::<_, Option<String>>(1)?
            && previous != call.place
            && let (Ok(left), Ok(right)) =
                (Uuid::parse_str(&previous), Uuid::parse_str(&call.place))
            && left != right
            && !left.is_nil()
            && !right.is_nil()
        {
            continue;
        }
        let id: String = row.get(0)?;
        return Uuid::parse_str(&id)
            .map(Some)
            .map_err(|error| Error::Chat(error.to_string()));
    }
    Ok(None)
}

/// Retry only the terminal transaction after delivery. A fresh guard lets a
/// restore proceed between tries. Each try checks the original generation.
pub fn save_change_outcome<W: std::borrow::BorrowMut<Workspace>>(
    mut open: impl FnMut() -> Result<W, Error>,
    stopping: impl Fn() -> bool,
    id: Uuid,
    owner: &ChangeOwner,
    end: ChangeEnd,
) -> Result<(), Error> {
    use std::time::{Duration, Instant};
    loop {
        let result = open().and_then(|mut guard| {
            let wait = Duration::from_millis(100);
            guard
                .borrow_mut()
                .try_chat_write_before(wait, Instant::now() + wait, |workspace| {
                    workspace.finish_connector_change(id, owner, end.clone())
                })
        });
        if !matches!(&result, Err(error @ Error::Database(_))
            if error.kind() == crate::FailureKind::WorkspaceLocked)
            || stopping()
        {
            return result;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn change_dispatch_allowed(
    db: &Connection,
    call: &NewChange,
    approval: Option<&ConnectorApproval>,
    comparison: Option<&ConnectorToolKey>,
) -> Result<bool, Error> {
    let allowed = dispatch_allowed(db, call, approval)?;
    let comparison_allowed = match comparison {
        Some(key) if call.owner.run_id.is_some() => automation_allowed(db, call, key)?,
        Some(key) => policy::current_choice(db, key)? == ToolChoice::Allow,
        None => true,
    };
    Ok(allowed && comparison_allowed)
}

/// The final check is shared with publication. Recheck the exact earlier
/// outcome that the person saw, under the lock held through the first write.
pub(crate) fn dispatch_allowed(
    db: &Connection,
    call: &NewChange,
    approval: Option<&ConnectorApproval>,
) -> Result<bool, Error> {
    ensure_generation(db, &call.owner)?;
    let sending: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM connector_calls WHERE id = ?1
         AND generation = ?2 AND state = 'sending')",
        params![call.id.to_string(), call.owner.generation],
        |row| row.get(0),
    )?;
    if !sending || latest_uncertain(db, call)? != approval.and_then(|a| a.prior_uncertain_call) {
        return Ok(false);
    }
    if call.owner.run_id.is_some() {
        return Ok(approval.is_none() && automation_allowed(db, call, &call.review)?);
    }
    read_allowed(db, &call.review, &call.owner.chat_id, approval)
}

fn approval_is_current(
    db: &Connection,
    chat: &str,
    approval: &ConnectorApproval,
    selected: ToolChoice,
) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM chat_interactions WHERE id = ?1 AND chat_id = ?2
           AND kind = 'connector_approval' AND state = 'answered' AND reason = ?3
           AND (response = 'allow' OR (?4 AND response = 'always_allow')))",
        params![
            approval.interaction_id(),
            chat,
            serde_json::to_string(approval)?,
            approval.always_allow && selected == ToolChoice::Allow
        ],
        |row| row.get(0),
    )?)
}

impl Workspace {
    pub fn connector_read_allowed(
        &self,
        key: &ConnectorToolKey,
        chat: &str,
        approval: Option<&ConnectorApproval>,
    ) -> Result<bool, Error> {
        crate::read_scope::run(&self.connection, |db| read_allowed(db, key, chat, approval))
    }

    pub fn dispatch_connected_read<T>(
        &self,
        authority: &super::ConnectorReadAuthority<'_>,
        binding: &ConnectorCredentials,
        effect: impl FnOnce() -> T,
    ) -> Result<Option<T>, ConnectorCredentialError> {
        let mut bound = Ok(());
        let dispatched = crate::dispatch::with_current(
            &self.connection,
            |db| {
                if workspace_generation(db)? != authority.generation {
                    return Ok(false);
                }
                let allowed = match authority.automation {
                    Some((run, agent)) => {
                        automation::allowed(db, authority.chat, run, agent, authority.key)?
                    }
                    None => read_allowed(db, authority.key, authority.chat, authority.approval)?,
                };
                bound = if binding.connector().as_str() == authority.key.connector {
                    binding.check_on(db)
                } else {
                    Err(ConnectorCredentialError::SignInAgain)
                };
                Ok(allowed && bound.is_ok())
            },
            effect,
        );
        bound?;
        dispatched.map_err(|_| BINDING_UNAVAILABLE)
    }

    pub fn dispatch_connector_read<T>(
        &mut self,
        key: &ConnectorToolKey,
        chat: &str,
        approval: Option<&ConnectorApproval>,
        effect: impl FnOnce() -> T,
    ) -> Result<Option<T>, Error> {
        crate::dispatch::with_current(
            &self.connection,
            |db| read_allowed(db, key, chat, approval),
            effect,
        )
    }
}

pub(crate) fn read_allowed(
    db: &Connection,
    key: &ConnectorToolKey,
    chat: &str,
    approval: Option<&ConnectorApproval>,
) -> Result<bool, Error> {
    let selected = policy::current_choice(db, key)?;
    match (selected, approval) {
        (ToolChoice::Block, _) => Ok(false),
        (ToolChoice::Allow, None) => Ok(true),
        (ToolChoice::Allow | ToolChoice::Ask, Some(approval))
            if approval.tool_review.as_ref() == Some(key) =>
        {
            approval_is_current(db, chat, approval, selected)
        }
        (ToolChoice::Allow, Some(_)) | (ToolChoice::Ask, _) => Ok(false),
    }
}

pub(crate) fn remember_approval(
    db: &Connection,
    chat: &str,
    interaction: &str,
) -> Result<bool, Error> {
    let payload = db
        .query_row(
            "SELECT reason FROM chat_interactions WHERE id = ?1 AND chat_id = ?2
          AND kind = 'connector_approval' AND state = 'pending'",
            params![interaction, chat],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let Some(approval) = payload
        .map(|payload| serde_json::from_str::<ConnectorApproval>(&payload))
        .transpose()?
        .filter(|approval| approval.always_allow && !approval.prior_uncertain)
    else {
        return Ok(false);
    };
    match approval.tool_review {
        Some(key) => policy::remember_chat_allow(db, &key),
        None => Ok(false),
    }
}

struct Terminal {
    state: CallState,
    link: Option<String>,
    why: Option<Cow<'static, str>>,
    next: Option<&'static str>,
    recovery: Option<ReadRecovery>,
}

impl Terminal {
    fn sign_in_refusal(refusal: &ChangeSignInRefusal) -> Self {
        Self {
            state: CallState::NotMade,
            link: None,
            why: Some(refusal.why.clone()),
            next: Some(refusal.next),
            recovery: refusal.recovery,
        }
    }

    fn blocked() -> Self {
        Self {
            state: CallState::Blocked,
            link: None,
            why: Some(APPROVAL_WHY.into()),
            next: Some(UNKNOWN_NEXT),
            recovery: None,
        }
    }
}

impl From<ChangeEnd> for Terminal {
    fn from(end: ChangeEnd) -> Self {
        match end {
            ChangeEnd::Made { link } => Self {
                state: CallState::Made,
                link,
                why: None,
                next: None,
                recovery: None,
            },
            ChangeEnd::MadeWithheld { why } => Self {
                state: CallState::Made,
                link: None,
                why: Some(why),
                next: None,
                recovery: None,
            },
            ChangeEnd::SignInRequired {
                why,
                next,
                recovery,
            } => Self {
                state: CallState::NotMade,
                link: None,
                why: Some(why),
                next: Some(next),
                recovery: Some(recovery),
            },
            ChangeEnd::UnconfirmedWithGuidance {
                why,
                next,
                recovery,
            } => Self {
                state: CallState::NotConfirmed,
                link: None,
                why: Some(why),
                next: Some(next),
                recovery,
            },
            ChangeEnd::MadeUnattached { link, why, next } => Self {
                state: CallState::Made,
                link,
                why: Some(why),
                next: Some(next),
                recovery: None,
            },
            ChangeEnd::Blocked { why, next } => Self {
                state: CallState::Blocked,
                link: None,
                why: Some(why),
                next: Some(next),
                recovery: None,
            },
            ChangeEnd::NotMade { why, next } => Self {
                state: CallState::NotMade,
                link: None,
                why: Some(why),
                next: Some(next),
                recovery: None,
            },
            ChangeEnd::NotConfirmed { why } => Self {
                state: CallState::NotConfirmed,
                link: None,
                why: Some(why),
                next: Some(UNKNOWN_NEXT),
                recovery: None,
            },
        }
    }
}

/// Closes the changes of a Chat that still wait for approval as not sent: whoever would
/// have sent them is gone.
pub(crate) fn close_waiting(db: &Connection, chat_id: &str) -> Result<(), Error> {
    let waiting = db
        .prepare("SELECT id FROM connector_calls WHERE chat_id = ?1 AND state = 'waiting'")?
        .query_map([chat_id], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in waiting {
        let end = ChangeEnd::NotMade {
            why: "The Chat was handed off before this change was approved.".into(),
            next: "Ask for it again if it is still needed.",
        };
        finish(db, &id, &end.into())?;
    }
    Ok(())
}

fn finish(db: &Connection, id: &str, end: &Terminal) -> Result<(), Error> {
    let state = end.state.name();
    let outcome = db
        .query_row(
            &format!(
                "UPDATE connector_calls SET state = ?2, ended_at = {NOW}, link = ?3, why = ?4,
                 next = ?5
                 WHERE id = ?1 AND state IN ('waiting','sending') AND kind <> 'read'
                 RETURNING chat_id, turn_id, connector, tool, target"
            ),
            params![id, state, end.link, end.why, end.next],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((chat_id, turn_id, connector, tool, target)) = outcome else {
        return Ok(());
    };
    crate::dispatch::before_authority_change(db)?;
    let step = CallStep {
        blocked: end.state == CallState::Blocked,
        connector,
        tool,
        target,
        why: end.why.as_ref().map(ToString::to_string),
        recovery: end.recovery,
        limit: None,
    };
    crate::chats::observe(
        db,
        &chat_id,
        &ChatObservation::Tool {
            tool_id: format!("ticketd:connector:{id}"),
            turn_id: Some(turn_id.clone()),
            owner: ChatOwner::Main,
            name: CHANGE_STEP_RECORD.into(),
            input: serde_json::to_string(&step)?,
            state: match end.state {
                CallState::Made => ChatToolState::Completed,
                CallState::NotConfirmed => ChatToolState::Unknown,
                CallState::NotMade | CallState::Blocked | CallState::Waiting => {
                    ChatToolState::Failed
                }
            },
            output: None,
        },
        None,
    )?;
    let label = state.replace('_', " ");
    let text = format!(
        "Connector change ({}) at {}: {label}. {}",
        step.connector,
        step.target,
        end.why.as_deref().unwrap_or_default()
    );
    // A change of an Agent that has since handed the Chat over is only history: its
    // result is never added to the next Agent's messages.
    let handed_over: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_handovers h JOIN chat_turns t ON t.id = ?2
         WHERE h.chat_id = ?1 AND t.chat_id = h.chat_id AND h.phase = 'accepted'
           AND h.position > t.position)",
        params![chat_id, turn_id],
        |row| row.get(0),
    )?;
    if !handed_over {
        db.execute(
            "INSERT INTO chat_later_notes VALUES (?1, ?2, ?3)",
            params![id, chat_id, text.trim()],
        )?;
    }
    Ok(())
}

fn recover(db: &Connection, restored: bool) -> Result<(), Error> {
    let mut query = db.prepare(
        "SELECT id, state, chat_id FROM connector_calls WHERE state IN ('waiting','sending')",
    )?;
    let open = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, state, chat_id) in open {
        let interaction_id = approval_id(&id);
        let pending: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM chat_interactions WHERE id = ?1 AND chat_id = ?2
                 AND kind = 'connector_approval' AND state = 'pending')",
            params![interaction_id, chat_id],
            |row| row.get(0),
        )?;
        if pending {
            crate::chats::observe(
                db,
                &chat_id,
                &ChatObservation::InteractionResolved {
                    interaction_id,
                    state: crate::ChatInteractionState::Expired,
                    response: None,
                },
                None,
            )?;
        }
        let end = if restored {
            ChangeEnd::NotConfirmed {
                why: "The backup was saved before this change finished.".into(),
            }
        } else if state == "sending" {
            ChangeEnd::NotConfirmed {
                why: "ticketd closed before this change was confirmed.".into(),
            }
        } else {
            ChangeEnd::NotMade {
                why: "ticketd closed before sending this change.".into(),
                next: "Open the Workspace and make a new call if needed.",
            }
        };
        finish(db, &id, &end.into())?;
    }
    Ok(())
}

pub(crate) fn end_restored(db: &Connection) -> Result<(), Error> {
    // Earlier backups may have the read ledger but no durable changes.
    if !crate::backup::table_exists(db, "chat_later_notes")? {
        return Ok(());
    }
    let tx = crate::write_scope::begin_immediate(db)?;
    recover(&tx, true)?;
    tx.commit()?;
    Ok(())
}
