//! Local choices for the reviewed inventory. A new shape has to be chosen individually.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Error, Workspace,
    connector_setup::ToolKind,
    format::{ChangeToken::Unchanged, Table, named::Migration},
};

pub(super) const MIGRATION: Migration = Migration {
    id: "connectors.tool_policy",
    requires: &["connectors.changes", "keys.connector-sign-ins"],
    apply: |db| {
        db.execute_batch(
            "CREATE TABLE connector_tool_settings (
                 connector TEXT NOT NULL, tool TEXT NOT NULL, kind TEXT NOT NULL,
                 shape TEXT NOT NULL, revision TEXT NOT NULL,
                 choice TEXT CHECK (choice IN ('allow','ask','block')),
                 review TEXT CHECK (review IN ('new','changed')),
                 always_at TEXT,
                 active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
                 PRIMARY KEY (connector, tool),
                 CHECK (kind <> 'delete' OR choice IS NOT 'allow')
             );
             DROP TRIGGER connector_changes_forward;
             CREATE TRIGGER connector_changes_forward BEFORE UPDATE OF state ON connector_calls
             WHEN NOT (
                 (OLD.state = 'waiting' AND NEW.state IN ('sending','not_made','not_confirmed','blocked'))
                 OR (OLD.state = 'sending' AND NEW.state IN ('made','not_made','not_confirmed','blocked'))
             )
             BEGIN SELECT RAISE(ABORT, 'a connector call only moves forward'); END;",
        )?;
        crate::connector_setup::seed_saved_linear_tools(db)?;
        Ok(())
    },
    tables: &[Table::omitted(
        "connector_tool_settings",
        "connector tool choices belong to this computer",
        Unchanged,
    )],
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolChoice {
    Allow,
    Ask,
    Block,
}

impl ToolChoice {
    fn name(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Block => "block",
        }
    }
}

impl ToolKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Send => "send",
            Self::Change => "change",
            Self::Delete => "delete",
        }
    }

    fn default_choice(self) -> ToolChoice {
        match self {
            Self::Read => ToolChoice::Allow,
            Self::Send | Self::Change | Self::Delete => ToolChoice::Ask,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ReviewedConnectorTool {
    pub connector: String,
    pub tool: String,
    pub description: String,
    pub kind: ToolKind,
    shape: String,
}

impl PartialEq for ReviewedConnectorTool {
    fn eq(&self, other: &Self) -> bool {
        self.connector == other.connector
            && self.tool == other.tool
            && self.kind == other.kind
            && self.shape == other.shape
    }
}

impl Eq for ReviewedConnectorTool {}

impl ReviewedConnectorTool {
    pub fn new(
        connector: &str,
        tool: &str,
        description: &str,
        kind: ToolKind,
        input: &serde_json::Value,
    ) -> Self {
        let mut input = input.clone();
        input.sort_all_objects();
        let shape = format!("{:x}", Sha256::digest(input.to_string()));
        Self {
            connector: connector.into(),
            tool: tool.into(),
            description: description.into(),
            kind,
            shape,
        }
    }
}

/// What holds for every tool of one kind in a service.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindChoice {
    Allow,
    Ask,
    Block,
    // The tools of this kind differ.
    Mixed,
}

/// The choice for each kind of tool. A kind the service has no tool of is empty.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolKindChoices {
    pub read: Option<KindChoice>,
    pub send: Option<KindChoice>,
    pub change: Option<KindChoice>,
    pub delete: Option<KindChoice>,
}

impl ToolKindChoices {
    pub fn of(tools: impl IntoIterator<Item = (ToolKind, ToolChoice)>) -> Self {
        let mut choices = Self::default();
        for (kind, choice) in tools {
            let choice = match choice {
                ToolChoice::Allow => KindChoice::Allow,
                ToolChoice::Ask => KindChoice::Ask,
                ToolChoice::Block => KindChoice::Block,
            };
            let slot = match kind {
                ToolKind::Read => &mut choices.read,
                ToolKind::Send => &mut choices.send,
                ToolKind::Change => &mut choices.change,
                ToolKind::Delete => &mut choices.delete,
            };
            *slot = Some(match *slot {
                Some(other) if other != choice => KindChoice::Mixed,
                _ => choice,
            });
        }
        choices
    }
}

/// The local revision distinguishes a tool from its replacement or a new connection.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct ConnectorToolKey {
    pub connector: String,
    pub tool: String,
    pub kind: ToolKind,
    pub revision: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct ConnectorToolSetting {
    #[serde(flatten)]
    pub key: ConnectorToolKey,
    pub description: String,
    pub choice: ToolChoice,
    pub review: Option<String>,
    pub always_at: Option<String>,
    /// The service changed this tool since the person connected, so agents
    /// can't use it until they connect again. Known only to the process that
    /// lists the service's tools, so storage never sets it.
    pub service_changed: bool,
}

struct Stored {
    kind: String,
    shape: String,
    revision: String,
    choice: Option<String>,
    review: Option<String>,
    always_at: Option<String>,
    active: bool,
}

fn stored(db: &Connection, connector: &str, tool: &str) -> Result<Option<Stored>, Error> {
    Ok(db.query_row(
        "SELECT kind, shape, revision, choice, review, always_at, active FROM connector_tool_settings
         WHERE connector = ?1 AND tool = ?2",
        params![connector, tool],
        |row| Ok(Stored {
            kind: row.get(0)?, shape: row.get(1)?, revision: row.get(2)?, choice: row.get(3)?,
            review: row.get(4)?, always_at: row.get(5)?, active: row.get(6)?,
        }),
    ).optional()?)
}

fn choice(kind: ToolKind, selected: Option<&str>, review: Option<&str>) -> ToolChoice {
    match (selected, review) {
        (_, Some(_)) | (Some("block"), _) => ToolChoice::Block,
        (Some("ask"), _) => ToolChoice::Ask,
        (_, _) if kind == ToolKind::Delete => ToolChoice::Ask,
        (Some("allow"), _) => ToolChoice::Allow,
        _ => kind.default_choice(),
    }
}

pub(super) fn current_choice(db: &Connection, key: &ConnectorToolKey) -> Result<ToolChoice, Error> {
    Ok(stored(db, &key.connector, &key.tool)?
        .filter(|row| row.active && row.kind == key.kind.name() && row.revision == key.revision)
        .map_or(ToolChoice::Block, |row| {
            choice(key.kind, row.choice.as_deref(), row.review.as_deref())
        }))
}

/// Every tool in use on this computer with the choice that applies to it now, in order
/// of service and tool name.
pub(crate) fn active_choices(
    db: &Connection,
) -> Result<Vec<(ConnectorToolKey, ToolChoice)>, Error> {
    let mut query = db.prepare(
        "SELECT connector, tool, kind, revision, choice, review FROM connector_tool_settings
         WHERE active ORDER BY connector, tool",
    )?;
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(connector, tool, kind, revision, selected, review)| {
            let kind: ToolKind = serde_json::from_value(kind.into())?;
            let choice = choice(kind, selected.as_deref(), review.as_deref());
            let key = ConnectorToolKey {
                connector,
                tool,
                kind,
                revision,
            };
            Ok((key, choice))
        })
        .collect()
}

pub(crate) fn setting_for_review(
    db: &Connection,
    reviewed: &ReviewedConnectorTool,
) -> Result<Option<ConnectorToolSetting>, Error> {
    Ok(stored(db, &reviewed.connector, &reviewed.tool)?
        .filter(|row| row.active && row.kind == reviewed.kind.name() && row.shape == reviewed.shape)
        .map(|row| ConnectorToolSetting {
            key: ConnectorToolKey {
                connector: reviewed.connector.clone(),
                tool: reviewed.tool.clone(),
                kind: reviewed.kind,
                revision: row.revision,
            },
            description: reviewed.description.clone(),
            choice: choice(reviewed.kind, row.choice.as_deref(), row.review.as_deref()),
            review: row.review,
            always_at: row.always_at,
            service_changed: false,
        }))
}

pub(crate) fn forget(db: &Connection, connector: &str) -> Result<(), Error> {
    crate::dispatch::before_authority_change(db)?;
    db.execute(
        "DELETE FROM connector_tool_settings WHERE connector = ?1",
        [connector],
    )?;
    db.execute(
        "DELETE FROM automation_connector_choices WHERE connector = ?1",
        [connector],
    )?;
    Ok(())
}

/// A fresh hosted browser grant proves access to the server, but provides no
/// account identity that can carry explicit allows or device-local Automation approvals.
pub(crate) fn forget_account_grants(db: &Connection, connector: &str) -> Result<(), Error> {
    clear_account_grants(db, connector, false)
}

/// Recovery cannot confirm the old account. Keep restrictions and pending reviews.
pub(crate) fn require_account_review(db: &Connection, connector: &str) -> Result<(), Error> {
    clear_account_grants(db, connector, true)
}

fn clear_account_grants(
    db: &Connection,
    connector: &str,
    require_review: bool,
) -> Result<(), Error> {
    crate::dispatch::before_authority_change(db)?;
    db.execute(
        "UPDATE connector_tool_settings
         SET choice = NULL, always_at = NULL,
             review = CASE WHEN ?2 THEN COALESCE(review, 'changed') ELSE review END
         WHERE connector = ?1 AND (choice = 'allow'
             OR (?2 AND kind = 'read' AND choice IS NULL AND review IS NULL))",
        params![connector, require_review],
    )?;
    db.execute(
        "DELETE FROM automation_connector_choices WHERE connector = ?1",
        [connector],
    )?;
    Ok(())
}

pub(crate) fn forget_backup(db: &Connection) -> Result<(), Error> {
    if crate::backup::table_exists(db, "connector_tool_settings")? {
        db.execute("DELETE FROM connector_tool_settings", [])?;
    }
    Ok(())
}

pub(crate) fn retain_local(restored: &mut Connection, current: &Connection) -> Result<(), Error> {
    if !crate::backup::table_exists(current, "connector_tool_settings")? {
        return forget_backup(restored);
    }
    if !crate::backup::table_exists(restored, "connector_tool_settings")? {
        let version = restored.pragma_query_value(None, "user_version", |row| row.get(0))?;
        crate::workspace_storage::SCHEMA.migrate(restored, version)?;
    }
    forget_backup(restored)?;
    let mut select = current.prepare(
        "SELECT connector, tool, kind, shape, revision, choice, review, always_at, active
         FROM connector_tool_settings",
    )?;
    let mut insert = restored.prepare(
        "INSERT INTO connector_tool_settings
         (connector, tool, kind, shape, revision, choice, review, always_at, active)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    let mut rows = select.query([])?;
    while let Some(row) = rows.next()? {
        insert.execute(params![
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
            row.get::<_, bool>(8)?,
        ])?;
    }
    Ok(())
}

pub(super) fn remember_chat_allow(db: &Connection, key: &ConnectorToolKey) -> Result<bool, Error> {
    if key.kind == ToolKind::Delete || current_choice(db, key)? != ToolChoice::Ask {
        return Ok(false);
    }
    Ok(db.execute(
        "UPDATE connector_tool_settings SET choice = 'allow',
         always_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE connector = ?1 AND tool = ?2 AND revision = ?3",
        params![key.connector, key.tool, key.revision],
    )? == 1)
}

pub(crate) fn review(
    db: &Connection,
    connector: &str,
    tools: &[ReviewedConnectorTool],
    rotate_revision: bool,
) -> Result<Vec<ConnectorToolSetting>, Error> {
    review_plugin(db, connector, tools, rotate_revision, |_| false)
}

pub(crate) fn mark_plugin_changes(
    db: &Connection,
    connector: &str,
    connection_retired: bool,
    changed_tools: &[String],
) -> Result<(), Error> {
    if connection_retired {
        crate::dispatch::before_authority_change(db)?;
        db.execute(
            "UPDATE connector_tool_settings SET active = 0 WHERE connector = ?1",
            [connector],
        )?;
        db.execute(
            "DELETE FROM automation_connector_choices WHERE connector = ?1",
            [connector],
        )?;
        return Ok(());
    }
    if !changed_tools.is_empty() {
        crate::dispatch::before_authority_change(db)?;
    }
    for tool in changed_tools {
        db.execute(
            "UPDATE connector_tool_settings SET active = 0 WHERE connector = ?1 AND tool = ?2",
            params![connector, tool],
        )?;
    }
    Ok(())
}

pub(crate) fn review_plugin(
    db: &Connection,
    connector: &str,
    tools: &[ReviewedConnectorTool],
    rotate_revision: bool,
    review_unseen: impl Fn(&str) -> bool,
) -> Result<Vec<ConnectorToolSetting>, Error> {
    let mut query =
        db.prepare("SELECT tool FROM connector_tool_settings WHERE connector = ?1 AND active")?;
    let previous = query
        .query_map([connector], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let known: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM connector_tool_settings WHERE connector = ?1)",
        [connector],
        |row| row.get(0),
    )?;
    let mut fenced = false;
    let mut fence = || {
        if !fenced {
            crate::dispatch::before_authority_change(db)?;
            fenced = true;
        }
        Ok::<_, Error>(())
    };
    for removed in previous
        .iter()
        .filter(|name| !tools.iter().any(|tool| &tool.tool == *name))
    {
        fence()?;
        db.execute(
            "UPDATE connector_tool_settings SET active = 0 WHERE connector = ?1 AND tool = ?2",
            params![connector, removed],
        )?;
    }
    tools.iter().map(|tool| {
        debug_assert_eq!(connector, tool.connector);
        let old = stored(db, connector, &tool.tool)?;
        let (revision, selected, review, always_at) = match old {
            Some(mut row) if row.active && row.kind == tool.kind.name() && row.shape == tool.shape => {
                if rotate_revision {
                    fence()?;
                    row.revision = Uuid::new_v4().to_string();
                    db.execute(
                        "UPDATE connector_tool_settings SET revision = ?1 WHERE connector = ?2 AND tool = ?3",
                        params![row.revision, connector, tool.tool],
                    )?;
                }
                (row.revision, row.choice, row.review, row.always_at)
            }
            old => {
                fence()?;
                let review = if old.is_some() {
                    Some("changed")
                } else if known || review_unseen(&tool.tool) {
                    Some("new")
                } else {
                    None
                };
                let revision = Uuid::new_v4().to_string();
                db.execute(
                    "INSERT INTO connector_tool_settings
                     (connector, tool, kind, shape, revision, review)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(connector, tool) DO UPDATE SET kind = excluded.kind,
                     shape = excluded.shape, revision = excluded.revision, active = 1,
                     choice = NULL, review = excluded.review, always_at = NULL",
                    params![connector, tool.tool, tool.kind.name(), tool.shape, revision, review],
                )?;
                (revision, None, review.map(str::to_owned), None)
            }
        };
        Ok(ConnectorToolSetting {
            key: ConnectorToolKey { connector: connector.into(), tool: tool.tool.clone(), kind: tool.kind, revision },
            description: tool.description.clone(),
            choice: choice(tool.kind, selected.as_deref(), review.as_deref()),
            review,
            always_at,
            service_changed: false,
        })
    }).collect()
}

impl Workspace {
    pub fn review_connector_tools(
        &mut self,
        connector: &str,
        tools: &[ReviewedConnectorTool],
    ) -> Result<Vec<ConnectorToolSetting>, Error> {
        if tools.is_empty() {
            return Ok(Vec::new());
        }
        self.chat_write(|db| review(db, connector, tools, false))
    }

    /// Inspect an existing review without changing the tool directory.
    pub fn connector_tool_setting(
        &self,
        tool: &ReviewedConnectorTool,
    ) -> Result<Option<ConnectorToolSetting>, Error> {
        setting_for_review(&self.connection, tool)
    }

    pub fn connector_tool_choice(&self, key: &ConnectorToolKey) -> Result<ToolChoice, Error> {
        current_choice(&self.connection, key)
    }

    /// Bulk choices leave tools awaiting inspection blocked. A single choice reviews its shape.
    pub fn choose_connector_tools(
        &mut self,
        keys: &[ConnectorToolKey],
        single: bool,
        selected: ToolChoice,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            if !keys.is_empty() {
                crate::dispatch::before_authority_change(db)?;
            }
            for key in keys {
                if key.kind == ToolKind::Delete && selected == ToolChoice::Allow {
                    return Err(crate::Error::Chat("Delete tools must ask before running".into()));
                }
                let updated = db.execute(
                    "UPDATE connector_tool_settings SET choice = ?1, review = NULL, always_at = NULL
                     WHERE connector = ?2 AND tool = ?3 AND revision = ?4
                       AND kind = ?5 AND active AND (?6 OR review IS NULL)",
                    params![selected.name(), key.connector, key.tool, key.revision, key.kind.name(), single],
                )?;
                if single && updated == 0 {
                    return Err(crate::Error::Chat(
                        "This tool changed. Reopen its settings and choose again.".into(),
                    ));
                }
            }
            Ok(())
        })
    }
}
