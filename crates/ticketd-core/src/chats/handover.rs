//! One change of who does the work in a Chat: to another Agent or to another Harness.
//! While one is pending the Chat is held: nothing starts or feeds a Turn there. The
//! record is device-local and belongs to the Workspace generation that made it.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod release;
pub use release::ChatReleaseRecords;

use super::{
    ChatContextRecord, addressing, invalid, journal::workspace_generation, log, name, named,
    read_chat, set_queue_paused, trim,
};
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};
use crate::{Addressing, ContextSection, ContextSectionKind, Error, Workspace};

mod access;
mod account;
mod brief;
mod claim;
mod commands;
mod destination;
mod draft;
mod held;
mod kinds;
mod owner;
mod recovery;
mod review;
mod send;
mod sent;
mod settle;

pub use access::{
    HandoverAccess, HandoverAccessSnapshot, HandoverDesktopAccess, HandoverFolder, HandoverService,
    HandoverServiceState, HandoverServiceView, HandoverTerminal, HandoverWorktree,
};
pub use account::HandoverAccountBinding;
pub use account::broader_permission as handover_has_broader_permission;
pub(crate) use account::forget_account_bindings;
pub use brief::{
    BriefEdit, BriefKind, BriefOmission, BriefRoom, BriefSection, BriefSource, HandoverBrief,
    LeftOut,
};
pub(crate) use brief::{not_passed_on, pass_on, record_section, since_handover};
pub use claim::ContinueHandover;
pub use draft::OutgoingEnd;
pub use held::{HeldChatMessage, HeldMessageKind};
pub(crate) use held::{held_ids, saved_recipient};
pub use owner::{ChatResponsible, HandoverBlocker, HandoverBlockerCode, ResponsibleAgent};
pub(crate) use owner::{accepted_owner, handed_inputs, handed_over, unaddressed};
pub(crate) use recovery::{
    CLOSED_OPENING, OPENING, require_not_closed_opening, require_not_opening,
};
pub use review::{HandoverReview, HandoverSection, PartVersion};
pub use send::{HandoverPreview, HandoverWait, SendHandover, TakenBack};
pub use sent::{HandoverGroup, HandoverSent};
pub(crate) use settle::{Evidence, settle_opening};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "chats.handover",
            requires: &["chats.dismiss-turn-attention"],
            apply: |tx| {
                crate::format::add_column_if_missing(
                    tx,
                    "chats",
                    "binding",
                    "INTEGER NOT NULL DEFAULT 0",
                )?;
                tx.execute_batch(
                    "CREATE TABLE chat_handovers (
                    id TEXT NOT NULL PRIMARY KEY,
                    chat_id TEXT NOT NULL,
                    request_id TEXT NOT NULL UNIQUE,
                    generation TEXT NOT NULL,
                    phase TEXT NOT NULL,
                    timing TEXT NOT NULL,
                    from_agent_id TEXT,
                    from_agent_name TEXT,
                    from_participant TEXT,
                    from_harness TEXT NOT NULL,
                    from_account TEXT,
                    from_settings TEXT,
                    to_agent_id TEXT,
                    to_agent_name TEXT,
                    to_participant TEXT,
                    to_harness TEXT NOT NULL,
                    to_harness_picked INTEGER NOT NULL DEFAULT 0,
                    to_account TEXT,
                    to_model TEXT,
                    to_effort TEXT,
                    to_permission TEXT,
                    continue_at TEXT,
                    cancel_restart TEXT,
                    released_at TEXT,
                    draft TEXT NOT NULL DEFAULT '',
                    message_id TEXT,
                    refusal TEXT,
                    accepted_turn_id TEXT,
                    attempt_id TEXT,
                    sessions_through INTEGER,
                    position INTEGER,
                    sections TEXT,
                    claim_request_id TEXT,
                    left_out TEXT NOT NULL DEFAULT '[]',
                    told_links TEXT,
                    told_links_seq INTEGER,
                    stopped INTEGER NOT NULL DEFAULT 0,
                    -- Why it waits for the person; NULL goes on by itself.
                    waits TEXT,
                    -- The newest history position and ended Turn when it was sent.
                    written_through INTEGER NOT NULL DEFAULT 0,
                    since_turn INTEGER NOT NULL DEFAULT 0,
                    stop_at TEXT,
                    sign_in TEXT,
                    picked TEXT,
                    agreed TEXT,
                    sent TEXT,
                    -- What went along, as the person can read it again.
                    listed TEXT,
                    started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                    settled_at TEXT,
                    set_aside_at TEXT,
                    assignments TEXT NOT NULL DEFAULT '[]',
                    -- The planning Turn that the opening of this handover is.
                    planning_claim TEXT
                );
                CREATE UNIQUE INDEX chat_handovers_open ON chat_handovers(chat_id)
                    WHERE settled_at IS NULL;
                CREATE INDEX chat_handovers_message ON chat_handovers(message_id);
                CREATE TABLE chat_handover_briefs (
                    handover_id TEXT NOT NULL PRIMARY KEY,
                    chat_id TEXT NOT NULL,
                    edits TEXT NOT NULL
                );
                CREATE INDEX chat_handover_briefs_chat ON chat_handover_briefs(chat_id);
                CREATE INDEX chat_handovers_chat ON chat_handovers(chat_id);
                CREATE TABLE chat_held_messages (
                    message_id TEXT NOT NULL PRIMARY KEY,
                    chat_id TEXT NOT NULL,
                    handover_id TEXT NOT NULL,
                    agent_id TEXT,
                    agent_name TEXT,
                    harness TEXT NOT NULL
                );
                CREATE INDEX chat_held_messages_chat ON chat_held_messages(chat_id);
                CREATE TABLE chat_handover_files (
                    id TEXT NOT NULL PRIMARY KEY,
                    handover_id TEXT NOT NULL,
                    chat_id TEXT NOT NULL,
                    position INTEGER NOT NULL,
                    name TEXT NOT NULL,
                    media_type TEXT NOT NULL,
                    bytes BLOB NOT NULL
                );
                CREATE INDEX chat_handover_files_handover
                    ON chat_handover_files(handover_id, position);
                CREATE INDEX chat_handover_files_chat ON chat_handover_files(chat_id);",
                )?;
                Ok(())
            },
            tables: &[
                Table::omitted(
                    "chat_handovers",
                    "device-local authority to change who does a Chat's work",
                    Unchanged,
                ),
                Table::omitted(
                    "chat_handover_briefs",
                    "what the person changed in a pending change of who does a Chat's work",
                    Unchanged,
                ),
                Table::omitted(
                    "chat_handover_files",
                    "device-local: files of the message waiting for the next Agent",
                    Unchanged,
                ),
                Table::omitted(
                    "chat_held_messages",
                    "device-local: whom a waiting message was written for",
                    Unchanged,
                ),
                super::CHATS_WITH_BINDING_TABLE,
            ],
        },
        Migration {
            id: "chats.handover-access-history",
            requires: &["chats.handover"],
            apply: |tx| {
                crate::format::add_column_if_missing(
                    tx,
                    "chat_handovers",
                    "access_snapshot",
                    "TEXT",
                )
            },
            tables: &[],
        },
        Migration {
            id: "chats.handover-approval-notice",
            requires: &["chats.handover"],
            apply: |tx| {
                crate::format::add_column_if_missing(
                    tx,
                    "chat_handovers",
                    "noticed_agreement",
                    "TEXT",
                )
            },
            tables: &[],
        },
        Migration {
            id: "chats.handover-wait-revision",
            requires: &["chats.handover-approval-notice"],
            apply: |tx| {
                crate::format::add_column_if_missing(
                    tx,
                    "chat_handovers",
                    "wait_revision",
                    "TEXT",
                )?;
                tx.execute_batch(
                    "CREATE TRIGGER IF NOT EXISTS chat_handover_wait_revision
                     AFTER UPDATE OF waits, refusal, noticed_agreement ON chat_handovers
                     WHEN NEW.waits IS NOT OLD.waits OR NEW.refusal IS NOT OLD.refusal
                          OR NEW.noticed_agreement IS NOT OLD.noticed_agreement
                     BEGIN
                         UPDATE chat_handovers
                         SET wait_revision = CASE WHEN NEW.waits IS NOT NULL
                                                  THEN lower(hex(randomblob(16))) END
                         WHERE id = NEW.id;
                     END;
                     UPDATE chat_handovers SET wait_revision = lower(hex(randomblob(16)))
                     WHERE waits IS NOT NULL AND wait_revision IS NULL;",
                )?;
                Ok(())
            },
            tables: &[],
        },
        Migration {
            id: "chats.handover-account-binding",
            requires: &["chats.handover-wait-revision"],
            apply: |tx| {
                crate::format::add_column_if_missing(
                    tx,
                    "chat_handovers",
                    "account_binding",
                    "TEXT",
                )
            },
            tables: &[],
        },
    ],
};

/// Where a handover stands. The last three are settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverPhase {
    Waiting,
    Review,
    Starting,
    Sending,
    Unknown,
    Accepted,
    Cancelled,
    SetAside,
}

/// When the source gives up the Chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverTiming {
    Now,
    AfterTurn,
    Stop,
}

/// What the person picked to take over. At least the Agent or the Harness differs from
/// the Chat's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverTo {
    pub agent_id: Option<String>,
    pub harness: Option<String>,
    pub account_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeginHandover {
    pub request_id: String,
    pub chat_id: String,
    pub to: HandoverTo,
    pub timing: HandoverTiming,
    /// The scheduled restart the person saw and agreed to cancel. One that is saved
    /// and not exactly this refuses the request.
    pub cancel_restart: Option<String>,
}

/// The Chat as it was when the handover began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverSource {
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub participant: Option<String>,
    pub harness: String,
    /// The saved account and settings, as the Chat held them.
    pub account: Option<String>,
    pub settings: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverTarget {
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub participant: Option<String>,
    pub harness: String,
    pub account_id: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
}

impl ChatHandover {
    /// What a person calls this change: switching the Harness names no Agent.
    pub(super) fn word(&self) -> &'static str {
        if self.to.agent_id.is_none() {
            "switch"
        } else {
            "handoff"
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatHandover {
    pub id: String,
    pub request_id: String,
    pub chat_id: String,
    pub generation: String,
    pub phase: HandoverPhase,
    pub timing: HandoverTiming,
    pub from: HandoverSource,
    pub to: HandoverTarget,
    /// The scheduled restart the hold keeps. A settled handover still names it.
    pub continue_at: Option<String>,
    pub released_at: Option<String>,
    /// The person's words.
    pub draft: String,
    /// `None` while it goes on by itself.
    pub waits: Option<HandoverWait>,
    /// Opaque revision of the notice that a Start may confirm.
    #[serde(default)]
    pub wait_revision: Option<String>,
    pub message_id: Option<String>,
    pub refusal: Option<String>,
    pub accepted_turn_id: Option<String>,
    /// Sections of the review the person left out of what they sent.
    pub left_out: Vec<String>,
    pub started_at: String,
    pub settled_at: Option<String>,
    /// When the person gave up on a message that may have arrived. The handover stays
    /// open until the destination's program is proven gone.
    pub set_aside_at: Option<String>,
}

/// One side of a handover, under the names it had then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverSide {
    /// `None` is the Chat's ordinary Agent.
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub harness: String,
}

/// What became of the handover a message was sent with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoverOutcome {
    /// The destination has the message and the Chat.
    Accepted,
    /// Nobody knows whether the message arrived, and the person set it aside.
    SetAside,
    /// Nobody knows, and the handover ended with the Chat in the Trash or restored.
    NotConfirmed,
}

/// The handover a message was sent with, as the history shows it on that message. An
/// accepted one is a line right before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverDivider {
    pub handover_id: String,
    pub outcome: HandoverOutcome,
    pub at: String,
    pub from: HandoverSide,
    pub to: HandoverSide,
    /// How many sections went with the message.
    pub sections: usize,
}

/// Holds for message `m` while it is a handover's message that is not yet accepted: it
/// is not queued, not history and not the person's to change.
pub(crate) const PENDING_OPENING: &str =
    "EXISTS (SELECT 1 FROM chat_handovers h WHERE h.message_id = m.id AND h.settled_at IS NULL)";

/// Which of these messages are handover messages that are not yet accepted.
pub(crate) fn pending_openings(
    connection: &Connection,
    message_ids: &[&str],
) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT message_id FROM chat_handovers
         WHERE settled_at IS NULL AND message_id IN (SELECT value FROM json_each(?1))",
    )?;
    Ok(statement
        .query_map([serde_json::to_string(message_ids)?], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// The divider of each of these messages that a handover was accepted with.
pub(crate) fn dividers(
    connection: &Connection,
    message_ids: &[&str],
) -> Result<HashMap<String, Box<HandoverDivider>>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT message_id, id, settled_at, from_agent_id, from_agent_name, from_harness,
                to_agent_id, to_agent_name, to_harness,
                COALESCE(json_array_length(sections), 0), phase
         FROM chat_handovers
         WHERE phase IN ('accepted', 'set_aside', 'cancelled')
           AND message_id IN (SELECT value FROM json_each(?1))",
    )?;
    Ok(statement
        .query_map([serde_json::to_string(message_ids)?], |row| {
            Ok((
                row.get(0)?,
                Box::new(HandoverDivider {
                    handover_id: row.get(1)?,
                    outcome: match named(row, 10)? {
                        HandoverPhase::Accepted => HandoverOutcome::Accepted,
                        HandoverPhase::SetAside => HandoverOutcome::SetAside,
                        _ => HandoverOutcome::NotConfirmed,
                    },
                    at: row.get(2)?,
                    from: HandoverSide {
                        agent_id: row.get(3)?,
                        agent_name: row.get(4)?,
                        harness: row.get(5)?,
                    },
                    to: HandoverSide {
                        agent_id: row.get(6)?,
                        agent_name: row.get(7)?,
                        harness: row.get(8)?,
                    },
                    sections: row.get(9)?,
                }),
            ))
        })?
        .collect::<Result<_, _>>()?)
}

/// The history position where the program the Chat has now began: the message of its
/// last handover that was not given back, or 0. A program's own reports can come before
/// its message is accepted. What was recorded earlier belongs to a program that is gone,
/// whose IDs this one may use again.
pub(super) fn program_position(connection: &Connection, chat_id: &str) -> Result<i64, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COALESCE(MAX(m.position), 0) FROM chat_handovers h
             JOIN chat_messages m ON m.id = h.message_id
             WHERE h.chat_id = ?1 AND h.phase NOT IN ('cancelled', 'set_aside')",
        )?
        .query_row([chat_id], |row| row.get(0))?)
}

/// Whether the Chat's handover message is on its way: claimed and not yet settled.
pub(crate) fn opening_under_way(connection: &Connection, chat_id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_handovers
             WHERE chat_id = ?1 AND settled_at IS NULL
               AND phase IN ('starting', 'sending', 'unknown'))",
        )?
        .query_row([chat_id], |row| row.get(0))?)
}

impl Workspace {
    /// How a handover's own message is addressed: to the destination, with exactly
    /// the sections that were reviewed. `None` for every other message.
    pub(crate) fn handover_addressing(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<Option<Addressing>, Error> {
        let Some(handover) = read_one(
            &self.connection,
            "chat_id = ?1 AND message_id = ?2
             AND phase IN ('starting', 'sending', 'unknown', 'accepted')",
            params![chat_id, message_id],
        )?
        else {
            return Ok(None);
        };
        let sections = settle::frozen(&self.connection, &handover.id)?;
        if handover.phase == HandoverPhase::Starting
            && let Err(error) = self.validate_handover_context(&handover, &sections)
        {
            return match error {
                Error::HandoverWaits { message, .. } => {
                    Ok(Some(Addressing::Held { reason: message }))
                }
                error => Err(error),
            };
        }
        Ok(Some(Addressing::Addressed(crate::AddressedInput {
            participant: handover.to.participant,
            sections,
            retire_session: false,
            model: crate::SessionModel::Own(handover.to.model),
        })))
    }
    /// The actual opening submission may only use the still-current context of
    /// this attempt. A saved review is a receipt for what was selected, not a grant.
    pub fn require_chat_handover_context(
        &self,
        chat_id: &str,
        message_id: &str,
    ) -> Result<(), Error> {
        self.read(|workspace| {
            let handover = read_one(
                &workspace.connection,
                "chat_id = ?1 AND message_id = ?2 AND generation = ?3
                 AND phase IN ('starting', 'sending') AND settled_at IS NULL AND set_aside_at IS NULL",
                params![chat_id, message_id, workspace_generation(&workspace.connection)?],
            )?.ok_or_else(|| Error::HandoverWaits {
                why: HandoverWait::Gone,
                message: "This handoff is no longer waiting to be sent.".into(),
            })?;
            let sections = settle::frozen(&workspace.connection, &handover.id)?;
            workspace.validate_handover_context(&handover, &sections)
        })
    }

    fn validate_handover_context(
        &self,
        handover: &ChatHandover,
        sections: &[ContextSection],
    ) -> Result<(), Error> {
        let agent = match self.destination_agent(handover) {
            Ok(agent) => agent,
            Err(Error::Chat(message)) => {
                return Err(Error::HandoverWaits {
                    why: HandoverWait::Gone,
                    message,
                });
            }
            Err(error) => return Err(error),
        };
        let live = kinds::live_at_begin(&self.connection, &handover.id)?;
        let taker = kinds::Taker::of(handover);
        let rule = self.kind_rule(&handover.chat_id, Some(&taker), Some(&live))?;
        if let Some(blocker) = rule.blocker(&live) {
            return Err(Error::HandoverWaits {
                why: HandoverWait::Gone,
                message: blocker.message,
            });
        }
        let chat = read_chat(&self.connection, &handover.chat_id)?;
        if !self.chat_execution_folder_available(&chat)? {
            return Err(Error::HandoverWaits {
                why: HandoverWait::Folder,
                message: "This Chat's folder is not available.".into(),
            });
        }
        if let Some(agreed) = send::read_agreement(&self.connection, &handover.id)?
            && let Some((why, message)) = send::difference(&agreed, &self.agreed_parts(handover)?)
        {
            return Err(Error::HandoverWaits { why, message });
        }
        let Some(agent) = agent else {
            return Ok(());
        };
        let defaults = review::destination_defaults(&agent);
        if sections
            .iter()
            .any(|section| section.id == defaults.id && section.version != defaults.version)
        {
            return Err(Error::HandoverWaits {
                why: HandoverWait::Changed,
                message: "The Agent's instructions changed before this handoff could be sent."
                    .into(),
            });
        }
        let memories = sections
            .iter()
            .filter(|section| {
                section.kind == ContextSectionKind::Memory && !section.body.is_empty()
            })
            .filter_map(|section| {
                Some((
                    section.id.strip_prefix("memory:")?,
                    section.version.as_str(),
                ))
            })
            .collect::<Vec<_>>();
        if !memories.is_empty() {
            let (_, project) = self.guest_scope(&handover.chat_id, &agent, &[])?;
            if self.any_memory_withdrawn(&memories, project.as_deref())? {
                return Err(Error::HandoverWaits {
                    why: HandoverWait::Changed,
                    message: "A saved memory changed before this handoff could be sent.".into(),
                });
            }
        }
        Ok(())
    }
}

const COLUMNS: &str = "id, request_id, chat_id, generation, phase, timing, from_agent_id, from_agent_name, from_participant, from_harness, from_account, from_settings, to_agent_id, to_agent_name, to_participant, to_harness, to_account, to_model, to_effort, to_permission, continue_at, released_at, draft, message_id, refusal, accepted_turn_id, started_at, settled_at, left_out, set_aside_at, waits, wait_revision";

fn from_row(row: &Row<'_>) -> rusqlite::Result<ChatHandover> {
    Ok(ChatHandover {
        id: row.get(0)?,
        request_id: row.get(1)?,
        chat_id: row.get(2)?,
        generation: row.get(3)?,
        phase: named(row, 4)?,
        timing: named(row, 5)?,
        from: HandoverSource {
            agent_id: row.get(6)?,
            agent_name: row.get(7)?,
            participant: row.get(8)?,
            harness: row.get(9)?,
            account: row.get(10)?,
            settings: row.get(11)?,
        },
        to: HandoverTarget {
            agent_id: row.get(12)?,
            agent_name: row.get(13)?,
            participant: row.get(14)?,
            harness: row.get(15)?,
            account_id: row.get(16)?,
            model: row.get(17)?,
            effort: row.get(18)?,
            permission: row.get(19)?,
        },
        continue_at: row.get(20)?,
        released_at: row.get(21)?,
        draft: row.get(22)?,
        message_id: row.get(23)?,
        refusal: row.get(24)?,
        accepted_turn_id: row.get(25)?,
        started_at: row.get(26)?,
        settled_at: row.get(27)?,
        left_out: serde_json::from_str(&row.get::<_, String>(28)?).unwrap_or_default(),
        set_aside_at: row.get(29)?,
        waits: match row.get::<_, Option<String>>(30)? {
            Some(_) => Some(named(row, 30)?),
            None => None,
        },
        wait_revision: row.get(31)?,
    })
}

fn read_one(
    connection: &Connection,
    condition: &str,
    values: impl rusqlite::Params,
) -> Result<Option<ChatHandover>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM chat_handovers WHERE {condition}"
        ))?
        .query_row(values, from_row)
        .optional()?)
}

/// What the request that began this handover agreed to cancel.
fn agreed_restart(connection: &Connection, id: &str) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT cancel_restart FROM chat_handovers WHERE id = ?1")?
        .query_row([id], |row| row.get(0))?)
}

/// The Chat's pending handover. One from before a restore has no authority.
fn open(connection: &Connection, chat_id: &str) -> Result<Option<ChatHandover>, Error> {
    read_one(
        connection,
        "chat_id = ?1 AND settled_at IS NULL AND generation = ?2",
        params![chat_id, workspace_generation(connection)?],
    )
}

/// While a handover is pending, a message written before it that is edited stays on
/// that side of it: fixing it is no new message for the destination. Answers the place
/// the first of the originals had.
pub(super) fn kept_place(
    connection: &Connection,
    chat_id: &str,
    replaces: &[String],
) -> Result<Option<i64>, Error> {
    if replaces.is_empty() {
        return Ok(None);
    }
    Ok(connection
        .prepare_cached(
            "SELECT MIN(m.position) FROM chat_handovers h
             JOIN chat_messages m ON m.chat_id = h.chat_id AND m.position <= h.written_through
             WHERE h.chat_id = ?1 AND h.settled_at IS NULL
                 AND m.id IN (SELECT value FROM json_each(?2))",
        )?
        .query_row(params![chat_id, serde_json::to_string(replaces)?], |row| {
            row.get(0)
        })?)
}

/// Refuses whatever would start or feed a Turn in a held Chat.
pub(crate) fn require_unheld(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    match open(connection, chat_id)? {
        Some(pending) => Err(Error::ChatHandoverPending(pending.id)),
        None => Ok(()),
    }
}

/// Whether this dispatch is the one write that sends the handover's own message: the
/// only thing let past the hold, and only while nothing has been attempted.
pub(super) fn is_unsent_opening(
    connection: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM chat_handovers
             WHERE chat_id = ?1 AND message_id = ?2 AND settled_at IS NULL
               AND phase = 'starting' AND attempt_id IS NULL AND refusal IS NULL
               AND generation = ?3)",
        )?
        .query_row(
            params![chat_id, message_id, workspace_generation(connection)?],
            |row| row.get(0),
        )?)
}

/// From here the message may have arrived, and only this attempt can say.
pub(super) fn record_attempt(
    connection: &Connection,
    chat_id: &str,
    attempt_id: &str,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE chat_handovers SET phase = ?3, attempt_id = ?2
         WHERE chat_id = ?1 AND settled_at IS NULL",
        params![chat_id, attempt_id, name(HandoverPhase::Sending)?],
    )?;
    Ok(())
}

/// A Stop, a newer message or the person cancelling the restart takes the kept one too.
/// Not once the handover's message is on its way: saving it, or losing the program it
/// went to, is not the person giving up the restart, and it may yet come back unsent.
pub(super) fn drop_restart(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    connection.execute(
        "UPDATE chat_handovers SET continue_at = NULL
         WHERE chat_id = ?1 AND settled_at IS NULL AND phase IN ('waiting', 'review')",
        [chat_id],
    )?;
    Ok(())
}

/// A pause after Continue is a Stop: the Queue then stays paused when the handover is
/// accepted.
pub(super) fn record_pause(
    connection: &Connection,
    chat_id: &str,
    paused: bool,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE chat_handovers SET stopped = ?2
         WHERE chat_id = ?1 AND settled_at IS NULL
           AND phase IN ('starting', 'sending', 'unknown')",
        params![chat_id, paused],
    )?;
    Ok(())
}

/// Settles the Chat's pending handover as cancelled. The source has the Chat again,
/// also when the message was already claimed.
pub(super) fn cancel_for_chat(connection: &Connection, chat_id: &str) -> Result<(), Error> {
    if let Some(pending) = open(connection, chat_id)? {
        claim::give_back(connection, &pending)?;
        // What was written since is for the destination, never for the source.
        held::hold(connection, &pending, held::Holding::ForDestination)?;
        draft::discard_files(connection, &pending.id)?;
    }
    // One the person had already set aside keeps that as its end.
    connection.execute(
        "UPDATE chat_handovers
         SET phase = CASE WHEN set_aside_at IS NULL THEN ?2 ELSE ?3 END,
             settled_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
         WHERE chat_id = ?1 AND settled_at IS NULL",
        params![
            chat_id,
            name(HandoverPhase::Cancelled)?,
            name(HandoverPhase::SetAside)?
        ],
    )?;
    Ok(())
}

/// A restored backup carries no authority to move a Chat. A staged file may be older
/// than the table.
pub(crate) fn end_restored(staged: &Connection) -> Result<(), Error> {
    if crate::backup::table_exists(staged, "chat_handovers")? {
        let open = {
            let mut statement = staged.prepare(&format!(
                "SELECT {COLUMNS} FROM chat_handovers WHERE settled_at IS NULL"
            ))?;
            statement
                .query_map([], from_row)?
                .collect::<Result<Vec<_>, _>>()?
        };
        for pending in &open {
            claim::give_back(staged, pending)?;
            held::hold(staged, pending, held::Holding::ForDestination)?;
        }
        staged.execute(
            "UPDATE chat_handovers
             SET phase = CASE WHEN set_aside_at IS NULL THEN ?1 ELSE ?2 END,
                 continue_at = NULL, settled_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
             WHERE settled_at IS NULL",
            [
                name(HandoverPhase::Cancelled)?,
                name(HandoverPhase::SetAside)?,
            ],
        )?;
    }
    Ok(())
}

impl Workspace {
    /// The Chat's linked records as they stood when the destination opened. What the
    /// person left out of its message is among them, so they are not sent again until
    /// they change.
    pub fn record_chat_handover_links(
        &mut self,
        id: &str,
        links: &str,
        silent_link_seq: Option<i64>,
    ) -> Result<(), Error> {
        self.chat_write(|connection| {
            connection.execute(
                "UPDATE chat_handovers SET told_links = ?2, told_links_seq = ?3
                 WHERE id = ?1 AND settled_at IS NULL",
                params![id, links, silent_link_seq],
            )?;
            Ok(())
        })
    }

    /// What a resumed session of `participant` was last told of the Chat's records:
    /// what a handover to it left as told, or for the ordinary Agent the later saved
    /// context record.
    pub fn chat_session_context_record(
        &self,
        chat_id: &str,
        participant: Option<&str>,
        record_name: &str,
    ) -> Result<Option<ChatContextRecord>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let saved = match participant {
                None => self.chat_latest_context_record(chat_id, record_name)?,
                Some(_) => None,
            };
            let told = connection
                .query_row(
                    "SELECT told_links, position, told_links_seq FROM chat_handovers
                     WHERE chat_id = ?1 AND phase = 'accepted' AND told_links IS NOT NULL
                       AND to_participant IS ?2
                     ORDER BY position DESC LIMIT 1",
                    params![chat_id, participant],
                    |row| {
                        Ok(ChatContextRecord {
                            input: row.get(0)?,
                            position: row.get(1)?,
                            silent_link_seq: row.get(2)?,
                        })
                    },
                )
                .optional()?;
            Ok([saved, told]
                .into_iter()
                .flatten()
                .max_by_key(|record| record.position))
        })
    }

    /// Holds the Chat for a change of who does its work: the Queue pauses and the
    /// scheduled restart moves into the record. Repeating the request returns it.
    pub fn begin_chat_handover(&mut self, request: &BeginHandover) -> Result<ChatHandover, Error> {
        self.in_immediate_write(|workspace| workspace.hold_chat(request, None, false))
    }

    /// The hold itself, inside the caller's write. A preview names the row and lets a
    /// kind of Chat that is refused show in its review.
    pub(super) fn hold_chat(
        &mut self,
        request: &BeginHandover,
        row_id: Option<&str>,
        preview: bool,
    ) -> Result<ChatHandover, Error> {
        if request.request_id.trim().is_empty() {
            return Err(Error::EmptyRequestId);
        }
        let workspace = self;
        let connection = &workspace.connection;
        let chat_id = request.chat_id.as_str();
        let to = &request.to;
        if let Some(saved) = read_one(connection, "request_id = ?1", [&request.request_id])? {
            let picked: Option<String> = connection.query_row(
                "SELECT picked FROM chat_handovers WHERE id = ?1",
                [&saved.id],
                |row| row.get(0),
            )?;
            let picked: Option<HandoverTo> = picked
                .map(|picked| serde_json::from_str(&picked))
                .transpose()?;
            let same = saved.chat_id == request.chat_id
                && saved.timing == request.timing
                && picked.as_ref().is_some_and(|picked| picked == to)
                && agreed_restart(connection, &saved.id)? == request.cancel_restart;
            return if same {
                Ok(saved)
            } else {
                Err(Error::RequestConflict(request.request_id.clone()))
            };
        }
        let chat = read_chat(connection, chat_id)?;
        if chat.trashed {
            return Err(Error::ChatTrashed(chat_id.to_owned()));
        }
        let (name_of_taker, taker_harness) = workspace.taker_of(&chat, to)?;
        let taker = kinds::Taker {
            agent_id: to.agent_id.as_deref(),
            agent_name: name_of_taker.as_deref(),
            harness: &taker_harness,
            permission: to.permission.as_deref(),
        };
        let rule = workspace.kind_rule(chat_id, Some(&taker), None)?;
        if let Some(refusal) = &rule.refusal
            && !preview
        {
            return Err(invalid(&refusal.message));
        }
        require_unheld(connection, chat_id)?;
        // One that ran or was cancelled meanwhile needs no agreement any more.
        if let Some(restart_at) = &chat.continue_at
            && request.cancel_restart.as_ref() != Some(restart_at)
        {
            return Err(Error::RestartScheduled {
                restart_at: restart_at.clone(),
            });
        }
        match request.timing {
            HandoverTiming::Now if owner::running(connection, chat_id)? => {
                return Err(invalid(
                    "Something is still running in this Chat. Hand off after this Turn.",
                ));
            }
            // The Chat host stops the work once this hold is saved.
            HandoverTiming::Now | HandoverTiming::AfterTurn | HandoverTiming::Stop => {}
        }

        let participant = addressing::participant(connection, chat_id)?;
        let destination::Destination {
            from_agent,
            agent_name: to_name,
            harness,
        } = workspace.handover_destination(&chat, to)?;
        // A deleted Agent has no name left to keep.
        let from_name = from_agent
            .as_deref()
            .and_then(|id| crate::agents::read_agent(connection, id).ok())
            .map(|agent| agent.name);
        let account: Option<String> = connection.query_row(
            "SELECT codex_account FROM chats WHERE id = ?1",
            [chat_id],
            |row| row.get(0),
        )?;
        // Pausing clears the restart, so it is read first.
        let continue_at = chat.continue_at;
        set_queue_paused(connection, chat_id, true)?;
        let id = row_id.map_or_else(|| Uuid::new_v4().to_string(), str::to_owned);
        let written_through: i64 = connection.query_row(
            "SELECT COALESCE(MAX(position), 0) FROM chat_messages WHERE chat_id = ?1",
            [chat_id],
            |row| row.get(0),
        )?;
        connection.execute(
            "INSERT INTO chat_handovers (
                    id, chat_id, request_id, generation, phase, timing,
                    from_agent_id, from_agent_name, from_participant, from_harness, from_account,
                    from_settings, to_agent_id, to_agent_name, to_harness, to_account, to_model,
                    to_effort, to_permission, continue_at, to_harness_picked, cancel_restart,
                    assignments, written_through, since_turn, picked)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                    ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26)",
            params![
                id,
                chat_id,
                request.request_id,
                workspace_generation(connection)?,
                name(HandoverPhase::Waiting)?,
                name(request.timing)?,
                from_agent,
                from_name,
                participant,
                chat.harness,
                account,
                chat.effective_settings,
                to.agent_id,
                to_name,
                harness,
                to.account_id,
                to.model,
                to.effort,
                to.permission,
                continue_at,
                to.harness.is_some(),
                request.cancel_restart,
                serde_json::to_string(&rule.live())?,
                written_through,
                send::ended_turn(connection, chat_id)?,
                serde_json::to_string(to)?,
            ],
        )?;
        if request.timing == HandoverTiming::Stop {
            connection.execute(
                "UPDATE chat_handovers SET stop_at = started_at WHERE id = ?1",
                [&id],
            )?;
        }
        log(connection, chat_id, "chat", chat_id)?;
        trim(connection, chat_id)?;
        read_one(connection, "id = ?1", [&id])?.ok_or_else(|| invalid("the handoff was not saved"))
    }

    /// Where the program the Chat has now began in its history. A Turn before this
    /// belongs to one the Chat no longer has: nothing of it is continued or resent.
    pub fn chat_program_position(&self, chat_id: &str) -> Result<i64, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            program_position(connection, chat_id)
        })
    }

    pub fn chat_handover(&self, id: &str) -> Result<ChatHandover, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            read_one(connection, "id = ?1", [id])?
                .ok_or_else(|| invalid("that handoff was not found"))
        })
    }

    pub fn open_chat_handover(&self, chat_id: &str) -> Result<Option<ChatHandover>, Error> {
        crate::read_scope::run(&self.connection, |connection| open(connection, chat_id))
    }

    /// Every pending handover, for the hold to be in place before anything runs.
    pub fn open_chat_handovers(&self) -> Result<Vec<ChatHandover>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let generation = workspace_generation(connection)?;
            let mut statement = connection.prepare(&format!(
                "SELECT {COLUMNS} FROM chat_handovers
                 WHERE settled_at IS NULL AND generation = ?1 ORDER BY rowid"
            ))?;
            Ok(statement
                .query_map([generation], from_row)?
                .collect::<Result<_, _>>()?)
        })
    }

    /// Releases the hold. The Queue stays paused, and the scheduled restart comes back
    /// only while its time is still ahead: cancelling never starts work.
    pub fn cancel_chat_handover(&mut self, id: &str) -> Result<ChatHandover, Error> {
        self.in_immediate_write(|workspace| workspace.cancel_held(id))
    }

    pub(super) fn cancel_held(&mut self, id: &str) -> Result<ChatHandover, Error> {
        let workspace = self;
        let connection = &workspace.connection;
        let missing = || invalid("that handoff was not found");
        let handover = read_one(connection, "id = ?1", [id])?.ok_or_else(missing)?;
        match handover.phase {
            HandoverPhase::Waiting | HandoverPhase::Review => {}
            HandoverPhase::Cancelled => return Ok(handover),
            HandoverPhase::Starting | HandoverPhase::Sending | HandoverPhase::Unknown => {
                return Err(invalid(format!(
                    "The {} may already have been sent and cannot be cancelled.",
                    handover.word()
                )));
            }
            HandoverPhase::Accepted | HandoverPhase::SetAside => {
                return Err(invalid(format!(
                    "This {} has already finished.",
                    handover.word()
                )));
            }
        }
        let chat_id = handover.chat_id.as_str();
        cancel_for_chat(connection, chat_id)?;
        let ahead = handover.continue_at.as_deref().filter(|at| {
            chrono::DateTime::parse_from_rfc3339(at).is_ok_and(|at| at > chrono::Utc::now())
        });
        connection.execute(
            "UPDATE chats SET queue_paused = 1, continue_at = COALESCE(?2, continue_at)
                 WHERE id = ?1",
            params![chat_id, ahead],
        )?;
        log(connection, chat_id, "chat", chat_id)?;
        trim(connection, chat_id)?;
        kinds::cancelled(workspace, chat_id)?;
        read_one(&workspace.connection, "id = ?1", [id])?.ok_or_else(missing)
    }
}
