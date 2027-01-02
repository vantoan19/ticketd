//! Connector command and call records. Service answers stay in the desktop.

pub(crate) mod automation;
pub(crate) mod changes;
mod history;
pub use automation::{
    AutomationConnectorChoice, AutomationConnectorEffect, AutomationConnectorRequest,
};
pub(crate) mod policy;
pub use changes::{
    AUTOMATION_TOOL_BLOCKED, ChangeEnd, ChangeOwner, ChangeRecord, ChangeSignInRefusal,
    ChangeStart, ConnectorApproval, ConnectorApprovalPreview, ConnectorChangePassage, NewChange,
    save_change_outcome,
};
pub(crate) use changes::{attach_later_notes, read_later_notes, settle_later_notes};
pub use policy::{
    ConnectorToolKey, ConnectorToolSetting, KindChoice, ReviewedConnectorTool, ToolChoice,
    ToolKindChoices,
};

pub use history::{
    ConnectorCallSummary, ConnectorChangeReceipt, ConnectorOutcome, RecentConnectorCall,
};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    app_channel::AppCommand,
    format::{ChangeToken::Unchanged, Storage, Table, named::Migration},
};

pub const PART: &str = "connector";
pub const STEP_RECORD: &str = "ticketd.connector.call";
pub const CHANGE_STEP_RECORD: &str = "ticketd.connector.change";
pub const DEVELOPMENT_CONNECTOR: &str = "development";

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "connectors.calls",
            requires: &[],
            apply: |db| {
                db.execute_batch(
                    "CREATE TABLE connector_calls (
                     id TEXT PRIMARY KEY NOT NULL,
                     connector TEXT NOT NULL, tool TEXT NOT NULL,
                     kind TEXT NOT NULL CHECK (kind IN ('read','send','change','delete')),
                     chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                     turn_id TEXT NOT NULL REFERENCES chat_turns(id) ON DELETE CASCADE,
                     participant_id TEXT, run_id TEXT, agent_id TEXT, advice_lead_chat_id TEXT,
                     state TEXT NOT NULL CHECK (state IN ('made','not_made','blocked')),
                     target TEXT NOT NULL, link TEXT, why TEXT,
                     started_at TEXT NOT NULL, ended_at TEXT NOT NULL
                 );
                 CREATE INDEX connector_calls_chat ON connector_calls(chat_id, started_at);",
                )?;
                Ok(())
            },
            tables: &[Table::omitted(
                "connector_calls",
                "connector call history is kept in Workspace backups and omitted from exports",
                Unchanged,
            )],
        },
        changes::MIGRATION,
        changes::LATER_NOTES_MIGRATION,
        policy::MIGRATION,
        history::MIGRATION,
        // The changes migration replaces the read-only table. Declare tracking
        // afterwards so existing installations also gain the activity triggers.
        Migration {
            id: "connectors.activity-refresh",
            requires: &["connectors.receipts"],
            apply: |_| Ok(()),
            tables: &[Table::omitted(
                "connector_calls",
                "connector call history is kept in Workspace backups and omitted from exports",
                crate::format::ChangeToken::Moves,
            )],
        },
        automation::MIGRATION,
        automation::REQUESTS_MIGRATION,
    ],
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConnectorAction {
    Tools {
        words: String,
    },
    Call {
        connector: String,
        tool: String,
        input: Map<String, Value>,
        set: Vec<String>,
        again: bool,
    },
    Result {
        id: Uuid,
        from: usize,
    },
}

impl ConnectorAction {
    pub fn command(&self) -> Result<AppCommand, serde_json::Error> {
        Ok(AppCommand::new(PART, vec![serde_json::to_string(self)?]))
    }

    pub fn from_command(command: &AppCommand) -> Option<Self> {
        let [word] = command.words.as_slice() else {
            return None;
        };
        serde_json::from_str(word).ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    Made,
    NotMade,
    Blocked,
    Waiting,
    NotConfirmed,
}

impl CallState {
    fn name(self) -> &'static str {
        match self {
            Self::Made => "made",
            Self::NotMade => "not_made",
            Self::Blocked => "blocked",
            Self::Waiting => "waiting",
            Self::NotConfirmed => "not_confirmed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadRecovery {
    Connect,
    SignInAgain,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallStep {
    #[serde(default)]
    pub blocked: bool,
    pub connector: String,
    pub tool: String,
    pub target: String,
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<ReadRecovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<CallLimit>,
}

/// The service refused more calls for now.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLimit {
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<String>,
}

pub struct FinishedRead {
    pub id: Uuid,
    pub chat_id: String,
    pub turn_id: String,
    pub generation: String,
    pub participant_id: Option<String>,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
    pub advice_lead_chat_id: Option<String>,
    pub link: Option<String>,
    pub state: CallState,
    pub started_at: String,
    pub step: CallStep,
}

#[derive(Serialize, Deserialize)]
pub struct CallPage {
    pub id: Uuid,
    pub state: CallState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reused: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_notice: Option<String>,
    // Keep the answer last so harness output caps preserve metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

impl CallPage {
    pub fn waiting(id: Uuid) -> Self {
        Self {
            id,
            state: CallState::Waiting,
            link: None,
            more: None,
            truncated: None,
            why: None,
            next: Some(format!("ticketd connector result {id}")),
            reused: None,
            answer_notice: None,
            answer: None,
        }
    }
}

impl Workspace {
    /// Resolve a Step hint within the authenticated Chat for display only.
    pub fn connector_asker(
        &self,
        caller: &crate::app_channel::AppCaller,
        step_hint: Option<&str>,
    ) -> Result<String, Error> {
        let generic = || "An agent in this Chat".to_owned();
        if let Some(step) = step_hint.map(str::trim).filter(|step| !step.is_empty()) {
            let mut query = self.connection.prepare(
                "SELECT tool.sub_agent_id, agent.payload
                 FROM chat_tools tool LEFT JOIN chat_sub_agents agent
                   ON agent.chat_id = tool.chat_id AND agent.native_id = tool.sub_agent_id
                 WHERE tool.chat_id = ?1 AND tool.state = 'running'
                   AND (tool.turn_id = ?2 OR tool.turn_id IS NULL)
                   AND (tool.id = ?3 OR substr(tool.id, -length(?3) - 1) = ':' || ?3)
                 LIMIT 2",
            )?;
            let mut matches = query.query(params![caller.chat_id, caller.turn_id, step])?;
            let Some(found) = matches.next()? else {
                return Ok(generic());
            };
            let sub_agent: Option<String> = found.get(0)?;
            let payload: Option<String> = found.get(1)?;
            if matches.next()?.is_some() {
                return Ok(generic());
            }
            if sub_agent.is_some() {
                return Ok(payload
                    .as_deref()
                    .and_then(|payload| serde_json::from_str(payload).ok())
                    .as_ref()
                    .and_then(crate::chats::sub_agents::sub_agent_title)
                    .unwrap_or_else(generic));
            }
        } else if self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_sub_agent_runs
                WHERE chat_id = ?1 AND state = 'running' AND terminal_only = 0)",
            [&caller.chat_id],
            |row| row.get::<_, bool>(0),
        )? {
            return Ok(generic());
        }
        Ok(caller
            .agent_id
            .as_deref()
            .and_then(|id| self.agent(id).ok())
            .map_or_else(generic, |agent| agent.name))
    }

    pub fn connector_call_exists(&self, id: Uuid) -> Result<bool, Error> {
        call_id_exists(&self.connection, id)
    }

    pub fn has_connector_call(
        &self,
        chat_id: &str,
        run_id: Option<&str>,
        id: Uuid,
    ) -> Result<bool, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT 1 FROM connector_calls WHERE id = ?1 AND chat_id = ?2 AND run_id IS ?3 AND kind = 'read'",
                params![id.to_string(), chat_id, run_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Atomically save the completion and its transcript projection.
    pub fn finish_connector_read(&mut self, call: FinishedRead) -> Result<(), Error> {
        self.chat_write(|db| {
            if crate::chats::journal::workspace_generation(db)? != call.generation {
                return Err(Error::Chat(
                    "The Workspace changed after this connector read started.".into(),
                ));
            }
            if call_id_exists(db, call.id)? {
                return Err(Error::Chat(
                    "The connector command ID is already in use.".into(),
                ));
            }
            let id = call.id.to_string();
            db.execute(
                "INSERT INTO connector_calls
                 (id, connector, tool, kind, chat_id, turn_id, participant_id, run_id, agent_id,
                  advice_lead_chat_id, state, target, link, why, started_at, ended_at)
                 VALUES (?1, ?2, ?3, 'read', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                         strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                params![
                    id,
                    call.step.connector,
                    call.step.tool,
                    call.chat_id,
                    call.turn_id,
                    call.participant_id,
                    call.run_id,
                    call.agent_id,
                    call.advice_lead_chat_id,
                    call.state.name(),
                    call.step.target,
                    call.link,
                    call.step.why,
                    call.started_at,
                ],
            )?;
            crate::chats::observe(
                db,
                &call.chat_id,
                &crate::ChatObservation::Tool {
                    tool_id: format!("ticketd:connector:{id}"),
                    turn_id: Some(call.turn_id),
                    owner: crate::ChatOwner::Main,
                    name: STEP_RECORD.into(),
                    input: serde_json::to_string(&call.step)?,
                    state: if call.state == CallState::Made {
                        crate::ChatToolState::Completed
                    } else {
                        crate::ChatToolState::Failed
                    },
                    output: None,
                },
                None,
            )
        })
    }
}

/// Saved inputs to the final dispatch check for an authenticated read.
pub struct ConnectorReadAuthority<'a> {
    pub key: &'a ConnectorToolKey,
    pub chat: &'a str,
    pub generation: &'a str,
    pub approval: Option<&'a ConnectorApproval>,
    pub automation: Option<(&'a str, &'a str)>,
}

fn call_id_exists(db: &rusqlite::Connection, id: Uuid) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM connector_calls WHERE id = ?1
            UNION ALL SELECT 1 FROM connector_call_aliases WHERE id = ?1)",
        [id.to_string()],
        |row| row.get(0),
    )?)
}

pub(crate) use changes::end_restored;
