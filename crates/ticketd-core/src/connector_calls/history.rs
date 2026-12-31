//! Durable activity for Chat receipts and the connector's page.

use rusqlite::{OptionalExtension, Row, params};
use serde::Serialize;
use uuid::Uuid;

use super::ConnectorApproval;
use crate::{Error, Workspace, connector_setup::ToolKind, format::named::Migration};

pub(super) const MIGRATION: Migration = Migration {
    id: "connectors.receipts",
    requires: &["connectors.outcome-delivery"],
    apply: |db| {
        db.execute_batch(
            "ALTER TABLE connector_calls ADD COLUMN approved_input TEXT;
             CREATE INDEX connector_calls_recent ON connector_calls(connector, started_at)
                 WHERE ended_at IS NOT NULL;",
        )?;
        Ok(())
    },
    tables: &[],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorOutcome {
    Made,
    Declined,
    Blocked,
    NotMade,
    NotConfirmed,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConnectorCallSummary {
    pub connector: String,
    pub target: String,
    pub outcome: ConnectorOutcome,
    pub link: Option<String>,
    pub why: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecentConnectorCall {
    pub id: String,
    pub tool: String,
    pub kind: ToolKind,
    pub started_at: String,
    pub chat_id: String,
    pub chat_title: String,
    pub archived: bool,
    pub harness: String,
    pub summary: ConnectorCallSummary,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorChangeReceipt {
    pub summary: ConnectorCallSummary,
    pub approved_input: Option<ConnectorApproval>,
    pub allowed_at: Option<String>,
}

const SUMMARY: &str = "calls.connector, calls.target, calls.state, calls.link, calls.why,
    approval.response";
const APPROVAL: &str = "LEFT JOIN chat_interactions AS approval
    ON approval.id = 'connector-approval:' || calls.id
    AND approval.chat_id = calls.chat_id
    AND approval.kind = 'connector_approval' AND approval.state = 'answered'";

fn summary(row: &Row<'_>) -> rusqlite::Result<ConnectorCallSummary> {
    let state: String = row.get(2)?;
    let response: Option<String> = row.get(5)?;
    let outcome = match state.as_str() {
        "made" => ConnectorOutcome::Made,
        "not_made" if response.as_deref() == Some("deny") => ConnectorOutcome::Declined,
        "not_made" => ConnectorOutcome::NotMade,
        "blocked" => ConnectorOutcome::Blocked,
        "not_confirmed" => ConnectorOutcome::NotConfirmed,
        _ => return Err(rusqlite::Error::InvalidQuery),
    };
    Ok(ConnectorCallSummary {
        connector: row.get(0)?,
        target: row.get(1)?,
        outcome,
        link: row.get(3)?,
        why: row.get(4)?,
    })
}

impl Workspace {
    /// A transcript identifies a call by its persisted Chat, Turn and original ID.
    pub fn connector_change_receipt(
        &self,
        chat_id: &str,
        turn_id: &str,
        id: Uuid,
    ) -> Result<Option<ConnectorChangeReceipt>, Error> {
        let history = self.connection.query_row(
            &format!(
                "SELECT {SUMMARY},
                    coalesce(calls.approved_input, CASE WHEN calls.sent_at IS NOT NULL
                        AND approval.response IN ('allow', 'always_allow') THEN approval.reason END),
                    CASE WHEN approval.response IN ('allow', 'always_allow')
                        THEN approval.resolved_at END
                 FROM connector_calls AS calls {APPROVAL}
                 WHERE calls.id = ?1 AND calls.chat_id = ?2 AND calls.turn_id = ?3
                     AND calls.kind <> 'read' AND calls.ended_at IS NOT NULL"
            ),
            params![id.to_string(), chat_id, turn_id],
            |row| Ok((summary(row)?, row.get::<_, Option<String>>(6)?, row.get(7)?)),
        ).optional()?;

        history
            .map(|(summary, input, allowed_at)| {
                Ok(ConnectorChangeReceipt {
                    summary,
                    approved_input: input.as_deref().map(serde_json::from_str).transpose()?,
                    allowed_at,
                })
            })
            .transpose()
    }

    pub fn recent_connector_calls(
        &self,
        connector: &str,
    ) -> Result<Vec<RecentConnectorCall>, Error> {
        let mut query = self.connection.prepare_cached(&format!(
            "SELECT {SUMMARY}, calls.id, calls.tool, calls.started_at,
                chat.id, coalesce(chat.title, 'Untitled Chat'), chat.archived, calls.kind,
                coalesce((SELECT harness FROM chat_turns WHERE id = calls.turn_id), chat.harness)
             FROM connector_calls AS calls {APPROVAL}
             JOIN chats AS chat ON chat.id = calls.chat_id
             WHERE calls.connector = ?1 AND calls.ended_at IS NOT NULL AND NOT chat.trashed
             ORDER BY calls.started_at DESC, calls.rowid DESC LIMIT 10"
        ))?;
        Ok(query
            .query_map([connector], |row| {
                Ok(RecentConnectorCall {
                    summary: summary(row)?,
                    id: row.get(6)?,
                    tool: row.get(7)?,
                    kind: match row.get_ref(12)?.as_str()? {
                        "read" => ToolKind::Read,
                        "send" => ToolKind::Send,
                        "change" => ToolKind::Change,
                        "delete" => ToolKind::Delete,
                        _ => return Err(rusqlite::Error::InvalidQuery),
                    },
                    started_at: row.get(8)?,
                    chat_id: row.get(9)?,
                    chat_title: row.get(10)?,
                    archived: row.get(11)?,
                    harness: row.get(13)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn connector_last_used_at(&self, connector: &str) -> Result<Option<String>, Error> {
        Ok(self.connection.query_row(
            "SELECT max(started_at) FROM connector_calls
             WHERE connector = ?1 AND ended_at IS NOT NULL",
            [connector],
            |row| row.get(0),
        )?)
    }
}
