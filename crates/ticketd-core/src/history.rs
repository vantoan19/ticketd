use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::exported(
    "ticket_history",
    "number, ticket_id, kind, from_value, to_value, timestamp, editing_agent, origin_id, sync_snapshot",
    Moves,
).legacy_export_order(31)]);

use std::{fmt, str::FromStr};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::Error;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Todo,
    #[serde(rename = "In progress")]
    InProgress,
    #[serde(rename = "In review")]
    InReview,
    Done,
    Canceled,
    /// Work that another ticket already covers; always paired with a canonical ticket.
    Duplicate,
}

impl Status {
    pub(crate) const ALL: [Self; 6] = [
        Self::Todo,
        Self::InProgress,
        Self::InReview,
        Self::Done,
        Self::Canceled,
        Self::Duplicate,
    ];

    /// Only Done satisfies a dependency on a ticket; In review, Canceled and Duplicate still block.
    pub fn satisfies_dependency(self) -> bool {
        self == Self::Done
    }

    /// Todo, In progress and In review are the statuses a person may set while an
    /// issue is open at its source, and the only ones that can be published.
    /// Written as an exhaustive match so a new status cannot fall into either side.
    pub fn is_local_progress(self) -> bool {
        match self {
            Self::Todo | Self::InProgress | Self::InReview => true,
            Self::Done | Self::Canceled | Self::Duplicate => false,
        }
    }

    /// Done and Canceled end work on a ticket. The local choices a person has
    /// when the source closed an issue with a reason ticketd does not recognize.
    pub fn ends_work(self) -> bool {
        match self {
            Self::Done | Self::Canceled => true,
            Self::Todo | Self::InProgress | Self::InReview | Self::Duplicate => false,
        }
    }

    /// Position in workflow order: the order work is listed in.
    pub(crate) fn workflow_rank(self) -> u8 {
        match self {
            Self::InProgress => 0,
            Self::InReview => 1,
            Self::Todo => 2,
            Self::Done => 3,
            Self::Canceled => 4,
            Self::Duplicate => 5,
        }
    }

    pub(crate) const WORKFLOW_ORDER: [Self; 6] = [
        Self::InProgress,
        Self::InReview,
        Self::Todo,
        Self::Done,
        Self::Canceled,
        Self::Duplicate,
    ];

    /// SQL `CASE` ordering a `status` column by [`Self::workflow_rank`].
    pub(crate) fn workflow_order_sql(column: &str) -> String {
        let arms: String = Self::WORKFLOW_ORDER
            .into_iter()
            .map(|status| format!(" WHEN '{status}' THEN {}", status.workflow_rank()))
            .collect();
        format!("CASE {column}{arms} END")
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Todo => "Todo",
            Self::InProgress => "In progress",
            Self::InReview => "In review",
            Self::Done => "Done",
            Self::Canceled => "Canceled",
            Self::Duplicate => "Duplicate",
        })
    }
}

impl FromStr for Status {
    type Err = std::io::Error;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "Todo" => Ok(Self::Todo),
            "In progress" => Ok(Self::InProgress),
            "In review" => Ok(Self::InReview),
            "Done" => Ok(Self::Done),
            "Canceled" => Ok(Self::Canceled),
            "Duplicate" => Ok(Self::Duplicate),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid status: {value}"),
            )),
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::RecordOrigin>,
    pub kind: String,
    pub from_value: String,
    pub to_value: String,
    pub timestamp: String,
    pub editing_agent: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_project_status: Option<crate::ProjectStatusRef>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_project_status: Option<crate::ProjectStatusRef>,
    /// The Agents' names, on an `assigned_agent` change. The values are their ids.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_agent: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_agent: Option<String>,
    /// Names of the ticket types on each side of a `type` change. The values are their IDs.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_type: Option<Box<str>>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_type: Option<Box<str>>,
    /// The field of a `field:<id>` change.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<crate::TicketFieldRef>,
}

impl Status {
    /// A kind as people type it: any capital letters, and dashes or underscores for spaces.
    pub(crate) fn parse_loose(text: &str) -> Option<Self> {
        let normalized = text.trim().replace(['-', '_'], " ").to_lowercase();
        Self::ALL
            .into_iter()
            .find(|status| status.to_string().to_lowercase() == normalized)
    }
}

pub(crate) fn migrate(transaction: &Transaction<'_>) -> Result<(), Error> {
    transaction.execute_batch("CREATE TABLE ticket_history (number INTEGER PRIMARY KEY AUTOINCREMENT, ticket_id TEXT NOT NULL REFERENCES tickets(id), kind TEXT NOT NULL, from_value TEXT NOT NULL, to_value TEXT NOT NULL, timestamp TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')), editing_agent TEXT);")?;
    Ok(())
}

pub(crate) fn migrate_synced_status_history(connection: &Connection) -> Result<(), Error> {
    crate::format::add_column_if_missing(
        connection,
        "ticket_history",
        "sync_snapshot",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    // A received status records history independently of whether its ticket is here
    // yet. The snapshot row continues to anchor current status and review guards.
    connection.execute_batch(
        "CREATE INDEX record_status_origins ON record_origins(ticket_id)
             WHERE kind = 'status';
         CREATE INDEX history_by_origin ON ticket_history(origin_id) WHERE origin_id IS NOT NULL;
         CREATE VIEW visible_ticket_history AS
         SELECT h.number, h.ticket_id, h.kind, h.from_value, h.to_value, h.timestamp,
                h.editing_agent, CASE WHEN h.sync_snapshot = 0 THEN h.origin_id END AS origin_id
           FROM ticket_history h
          WHERE h.sync_snapshot = 0 OR NOT EXISTS (
                SELECT 1 FROM record_origins o WHERE o.id = h.origin_id AND o.kind = 'status'
                 AND o.ticket_id = h.ticket_id AND o.to_status = h.to_value)
         UNION ALL
         SELECT -o.rowid, o.ticket_id, 'status', o.from_status, o.to_status, o.created_at,
                NULL, o.id
           FROM record_origins o WHERE o.kind = 'status'
            AND NOT EXISTS (SELECT 1 FROM ticket_history h WHERE h.origin_id = o.id AND h.sync_snapshot = 0);",
    )?;
    Ok(())
}

/// The editing agent as stored: trimmed, and absent when blank, so a missing attribution
/// never looks like an attribution (an empty name would also notify the local person of
/// their own change in the Inbox).
pub(crate) fn clean_agent(agent: Option<&str>) -> Option<&str> {
    agent.map(str::trim).filter(|name| !name.is_empty())
}

pub(crate) fn record(
    transaction: &Connection,
    ticket_id: &str,
    kind: &str,
    from: &str,
    to: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    record_at(transaction, ticket_id, kind, from, to, agent, None)
}

pub(crate) fn record_at(
    transaction: &Connection,
    ticket_id: &str,
    kind: &str,
    from: &str,
    to: &str,
    agent: Option<&str>,
    timestamp: Option<&str>,
) -> Result<(), Error> {
    let agent = clean_agent(agent);
    // A move within a kind keeps the two kinds equal. It is history, and syncs like
    // any status change, but the Inbox is not told.
    let moved_within = kind == "status" && from == to;
    if kind == "status"
        && !matches!(
            crate::events::actor(transaction)?,
            Some(crate::events::Acting::Sync | crate::events::Acting::Silent)
        )
    {
        let time = match timestamp {
            Some(timestamp) => timestamp.to_owned(),
            None => crate::provenance::now(transaction)?,
        };
        let origin = crate::RecordOrigin::capture(transaction, time, agent, None)?;
        transaction
            .prepare_cached(
                "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, timestamp, editing_agent, origin_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![
                ticket_id,
                kind,
                from,
                to,
                origin.created_at,
                agent,
                origin.id
            ])?;
        crate::provenance::save(
            transaction,
            crate::provenance::Kind::Status,
            &origin.id,
            Some(ticket_id),
            &origin,
            Some((from, to)),
        )?;
    } else {
        insert(transaction, ticket_id, kind, from, to, agent)?;
    }
    if !moved_within && matches!(kind, "status" | "parent" | "dependency")
        || kind.starts_with("relationship:")
    {
        crate::inbox::record(transaction, ticket_id, kind, from, to, agent)?;
    }
    Ok(())
}

/// Record a `'status'` history entry with its Project status IDs written directly
/// in the initial `ticket_history` and `record_origins` inserts, returning the new
/// `ticket_history.number`.
pub(crate) fn record_status_at(
    transaction: &Connection,
    ticket_id: &str,
    from: &str,
    to: &str,
    agent: Option<&str>,
    timestamp: Option<&str>,
    status_ids: (Option<&str>, Option<&str>),
) -> Result<i64, Error> {
    let is_sync_or_silent = matches!(
        crate::events::actor(transaction)?,
        Some(crate::events::Acting::Sync | crate::events::Acting::Silent)
    );
    record_status_with_context(
        transaction,
        ticket_id,
        (from, to),
        (agent, timestamp),
        status_ids,
        is_sync_or_silent,
        true,
    )
}

/// Like [`record_status_at`], reusing pre-probed actor and inbox-follower flags for bulk
/// status transitions.
pub(crate) fn record_status_with_context(
    transaction: &Connection,
    ticket_id: &str,
    (from, to): (&str, &str),
    (agent, timestamp): (Option<&str>, Option<&str>),
    status_ids: (Option<&str>, Option<&str>),
    is_sync_or_silent: bool,
    record_inbox: bool,
) -> Result<i64, Error> {
    let agent = clean_agent(agent);
    let (from_status_id, to_status_id) = status_ids;
    // A move within a kind keeps the two kinds equal. It is history, and syncs like
    // any status change, but the Inbox is not told.
    let moved_within = from == to;
    let number = if !is_sync_or_silent {
        let time = match timestamp {
            Some(timestamp) => timestamp.to_owned(),
            None => crate::provenance::now(transaction)?,
        };
        let origin = crate::RecordOrigin::capture(transaction, time, agent, None)?;
        transaction
            .prepare_cached(
                "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, timestamp, editing_agent, origin_id, from_status_id, to_status_id)
                 VALUES (?1, 'status', ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                ticket_id,
                from,
                to,
                origin.created_at,
                agent,
                origin.id,
                from_status_id,
                to_status_id,
            ])?;
        let number = transaction.last_insert_rowid();
        let channel = origin.channel.map(|channel| match channel {
            crate::OriginChannel::CommandLine => "command_line",
            crate::OriginChannel::Desktop => "desktop",
            crate::OriginChannel::Automation => "automation",
        });
        transaction
            .prepare_cached(
                "INSERT OR IGNORE INTO record_origins(
                    id, kind, record_id, ticket_id, created_at, actor, device_label,
                    checkout_label, channel, source_label, from_status, to_status, work_action,
                    from_status_id, to_status_id
                 ) VALUES (?1, 'status', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, NULL, ?12, ?13)",
            )?
            .execute(params![
                origin.id,
                origin.id,
                ticket_id,
                origin.created_at,
                origin.actor,
                origin.device_label,
                origin.checkout_label,
                channel,
                origin.source_label,
                from,
                to,
                from_status_id,
                to_status_id,
            ])?;
        number
    } else {
        transaction
            .prepare_cached(
                "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, editing_agent, from_status_id, to_status_id)
                 VALUES (?1, 'status', ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                ticket_id,
                from,
                to,
                agent,
                from_status_id,
                to_status_id,
            ])?;
        transaction.last_insert_rowid()
    };
    if record_inbox && !moved_within {
        crate::inbox::record(transaction, ticket_id, "status", from, to, agent)?;
    }
    Ok(number)
}

/// Name the Project statuses on the ticket's latest status change, and on the record
/// of its origin that other desktops receive.
pub(crate) fn set_status_ids(
    connection: &Connection,
    ticket_id: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<(), Error> {
    if from.is_some() || to.is_some() {
        connection
            .prepare_cached(
                "UPDATE ticket_history SET from_status_id = ?2, to_status_id = ?3
                  WHERE number = (SELECT MAX(number) FROM ticket_history
                    WHERE ticket_id = ?1 AND kind = 'status')",
            )?
            .execute(params![ticket_id, from, to])?;
        connection
            .prepare_cached(
                "UPDATE record_origins SET from_status_id = ?2, to_status_id = ?3
                  WHERE id = (SELECT CASE WHEN sync_snapshot = 0 THEN origin_id END
                    FROM ticket_history WHERE ticket_id = ?1 AND kind = 'status'
                    ORDER BY number DESC LIMIT 1)",
            )?
            .execute(params![ticket_id, from, to])?;
    }
    Ok(())
}

/// A source's own transition can be observed locally without being authored here.
pub(crate) fn record_source_status(
    connection: &Connection,
    ticket_id: &str,
    from: &str,
    to: &str,
    provider: &str,
) -> Result<(), Error> {
    insert(connection, ticket_id, "status", from, to, Some(provider))?;
    crate::inbox::record(connection, ticket_id, "status", from, to, Some(provider))
}

/// Writes the history row. Use [`record`] when the change also reaches the Inbox.
pub(crate) fn insert(
    transaction: &Connection,
    ticket_id: &str,
    kind: &str,
    from: &str,
    to: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    transaction
        .prepare_cached(
            "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, editing_agent) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![ticket_id, kind, from, to, agent])?;
    Ok(())
}

pub(crate) fn insert_sync_snapshot(
    connection: &Connection,
    ticket_id: &str,
    from: &str,
    to: &str,
    origin_id: Option<&str>,
) -> Result<(), Error> {
    connection
        .prepare_cached(
            "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, sync_snapshot, origin_id)
             VALUES (?1, 'status', ?2, ?3, 1, ?4)",
        )?
        .execute(params![ticket_id, from, to, origin_id])?;
    Ok(())
}

/// Record a new review or completion cycle even when an intervening status stayed
/// on the other desktop. The origin supplies the exact history once it arrives.
pub(crate) fn observe_synced_status(
    connection: &Connection,
    ticket_id: &str,
    kind: &str,
    origin: &str,
) -> Result<(), Error> {
    if current_status_origin(connection, ticket_id, kind)?.as_deref() == Some(origin) {
        return Ok(());
    }
    connection.execute(
        "INSERT INTO ticket_history (ticket_id, kind, from_value, to_value, sync_snapshot, origin_id)
         SELECT t.id, 'status', COALESCE(
           (SELECT o.from_status FROM record_origins o WHERE o.id = ?2),
           (SELECT h.from_value FROM ticket_history h WHERE h.ticket_id = t.id
              AND h.kind = 'status' AND h.to_value = t.status AND h.from_value <> h.to_value
              ORDER BY h.number DESC LIMIT 1),
           'Todo'), t.status, 1, ?2
         FROM tickets t WHERE t.id = ?1 AND t.status = ?3
           AND NOT EXISTS (SELECT 1 FROM record_origins o WHERE o.id = ?2 AND
             (o.kind <> 'status' OR o.ticket_id IS NOT t.id OR o.to_status IS NOT t.status
              OR o.from_status IS t.status))",
        params![ticket_id, origin, kind],
    )?;
    Ok(())
}

pub(crate) fn current_status_origin(
    connection: &Connection,
    ticket_id: &str,
    status: &str,
) -> Result<Option<String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT CASE WHEN h.to_value = ?2 AND NOT EXISTS (
                 SELECT 1 FROM record_origins o WHERE o.id = COALESCE(r.origin_id, h.origin_id)
                  AND (o.kind != 'status' OR o.ticket_id IS NOT h.ticket_id OR o.to_status IS NOT h.to_value)
             ) THEN COALESCE(r.origin_id, h.origin_id) END
             FROM ticket_history h LEFT JOIN inbox_review_resumptions r ON r.number = h.number
             WHERE h.ticket_id = ?1 AND h.kind = 'status'
               AND h.from_value <> h.to_value
             ORDER BY h.number DESC LIMIT 1",
        )?
        .query_row(params![ticket_id, status], |row| row.get(0))
        .optional()?
        .flatten())
}

pub(crate) fn type_names_sql(row: &str) -> String {
    format!(
        "CASE WHEN {row}.kind = 'type' THEN
             (SELECT name FROM ticket_types WHERE id = {row}.from_value) END,
         CASE WHEN {row}.kind = 'type' THEN
             (SELECT name FROM ticket_types WHERE id = {row}.to_value) END"
    )
}

pub(crate) fn read(connection: &Connection, ticket_id: &str) -> Result<Vec<HistoryEntry>, Error> {
    let origin = crate::provenance::projection(
        crate::provenance::Kind::Status,
        "h.origin_id",
        "h.ticket_id",
    );
    let field = crate::fields::history_sql("h");
    let type_names = type_names_sql("h");
    let mut statement = connection.prepare_cached(&format!(
        "SELECT h.kind, h.from_value, h.to_value, h.timestamp, h.editing_agent,
                CASE WHEN h.origin_id IS NOT NULL THEN {origin} END,
                CASE WHEN h.from_status_id IS NOT NULL THEN
                    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.from_status_id)
                END,
                CASE WHEN h.to_status_id IS NOT NULL THEN
                    (SELECT json_object('id', s.id, 'name', s.name, 'color', s.color) FROM project_statuses s WHERE s.id = h.to_status_id)
                END,
                CASE WHEN h.kind = 'assigned_agent' THEN
                    (SELECT name FROM automation_agents a WHERE a.id = h.from_value)
                END,
                CASE WHEN h.kind = 'assigned_agent' THEN
                    (SELECT name FROM automation_agents a WHERE a.id = h.to_value)
                END,
                {field}, {type_names}
           FROM (
                SELECT h.number, h.ticket_id, h.kind, h.from_value, h.to_value, h.timestamp,
                       h.editing_agent, CASE WHEN h.sync_snapshot = 0 THEN h.origin_id END AS origin_id,
                       h.from_status_id, h.to_status_id
                  FROM ticket_history h
                 WHERE h.ticket_id = ?1
                   AND (h.sync_snapshot = 0 OR NOT EXISTS (
                         SELECT 1 FROM record_origins o WHERE o.id = h.origin_id AND o.kind = 'status'
                          AND o.ticket_id = h.ticket_id AND o.to_status = h.to_value))
                UNION ALL
                SELECT -o.rowid, o.ticket_id, 'status', o.from_status, o.to_status, o.created_at,
                       NULL, o.id, o.from_status_id, o.to_status_id
                  FROM record_origins o
                 WHERE o.ticket_id = ?1 AND o.kind = 'status'
                   AND NOT EXISTS (
                         SELECT 1 FROM ticket_history h
                          WHERE h.origin_id = o.id AND h.origin_id IS NOT NULL AND h.sync_snapshot = 0)
           ) h
          ORDER BY h.timestamp, h.number"
    ))?;
    let entries = statement
        .query_map([ticket_id], |row| {
            Ok(HistoryEntry {
                kind: row.get(0)?,
                from_value: row.get(1)?,
                to_value: row.get(2)?,
                timestamp: row.get(3)?,
                editing_agent: row.get(4)?,
                origin: crate::provenance::projected(row, 5)?,
                from_project_status: row.get(6)?,
                to_project_status: row.get(7)?,
                from_agent: row.get(8)?,
                to_agent: row.get(9)?,
                field: row.get(10)?,
                from_type: row.get(11)?,
                to_type: row.get(12)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(entries)
}

/// The ticket's history numbers, in the order [`read`] lists its entries.
pub(crate) fn numbers(connection: &Connection, ticket_id: &str) -> Result<Vec<i64>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT number FROM (
             SELECT h.number, h.timestamp
               FROM ticket_history h
              WHERE h.ticket_id = ?1
                AND (h.sync_snapshot = 0 OR NOT EXISTS (
                      SELECT 1 FROM record_origins o WHERE o.id = h.origin_id AND o.kind = 'status'
                       AND o.ticket_id = h.ticket_id AND o.to_status = h.to_value))
             UNION ALL
             SELECT -o.rowid AS number, o.created_at AS timestamp
               FROM record_origins o
              WHERE o.ticket_id = ?1 AND o.kind = 'status'
                AND NOT EXISTS (
                      SELECT 1 FROM ticket_history h
                       WHERE h.origin_id = o.id AND h.origin_id IS NOT NULL AND h.sync_snapshot = 0)
         )
         ORDER BY timestamp, number",
    )?;
    let numbers = statement
        .query_map([ticket_id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(numbers)
}
