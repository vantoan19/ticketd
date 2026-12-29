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
    requires: &["connectors.changes"],
    apply: |db| {
        db.execute_batch(
            "CREATE TABLE connector_tool_settings (
                 connector TEXT NOT NULL, tool TEXT NOT NULL, kind TEXT NOT NULL,
                 shape TEXT NOT NULL, revision TEXT NOT NULL,
                 choice TEXT CHECK (choice IN ('allow','ask','block')),
                 review TEXT CHECK (review IN ('new','changed')),
                 always_at TEXT,
                 PRIMARY KEY (connector, tool),
                 CHECK (kind <> 'delete' OR choice IS NOT 'allow')
             );",
        )?;
        Ok(())
    },
    tables: &[Table::omitted(
        "connector_tool_settings",
        "connector tool choices belong to this computer",
        Unchanged,
    )],
};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedConnectorTool {
    pub connector: &'static str,
    pub tool: &'static str,
    pub description: &'static str,
    pub kind: ToolKind,
    shape: String,
}

impl ReviewedConnectorTool {
    pub fn new(
        connector: &'static str,
        tool: &'static str,
        description: &'static str,
        kind: ToolKind,
        input: &serde_json::Value,
    ) -> Self {
        let mut input = input.clone();
        input.sort_all_objects();
        let shape = format!("{:x}", Sha256::digest(input.to_string()));
        Self {
            connector,
            tool,
            description,
            kind,
            shape,
        }
    }
}

/// The local revision distinguishes a tool from its replacement or a new connection.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct ConnectorToolKey {
    pub connector: String,
    pub tool: String,
    pub kind: ToolKind,
    pub revision: String,
}

#[derive(Clone, Serialize)]
pub struct ConnectorToolSetting {
    #[serde(flatten)]
    pub key: ConnectorToolKey,
    pub description: &'static str,
    pub choice: ToolChoice,
    pub review: Option<String>,
    pub always_at: Option<String>,
}

type Stored = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn stored(db: &Connection, connector: &str, tool: &str) -> Result<Option<Stored>, Error> {
    Ok(db
        .query_row(
            "SELECT kind, shape, revision, choice, review, always_at FROM connector_tool_settings
         WHERE connector = ?1 AND tool = ?2",
            params![connector, tool],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()?)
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
        .filter(|(kind, _, revision, _, _, _)| kind == key.kind.name() && revision == &key.revision)
        .map_or(ToolChoice::Block, |(_, _, _, selected, review, _)| {
            choice(key.kind, selected.as_deref(), review.as_deref())
        }))
}

pub(crate) fn forget(db: &Connection, connector: &str) -> Result<(), Error> {
    db.execute(
        "DELETE FROM connector_tool_settings WHERE connector = ?1",
        [connector],
    )?;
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

impl Workspace {
    pub fn review_connector_tools(
        &mut self,
        connector: &str,
        tools: &[ReviewedConnectorTool],
    ) -> Result<Vec<ConnectorToolSetting>, Error> {
        self.chat_write(|db| {
            let known: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM connector_tool_settings WHERE connector = ?1)",
                [connector],
                |row| row.get(0),
            )?;
            tools
                .iter()
                .map(|tool| {
                    debug_assert_eq!(connector, tool.connector);
                    let old = stored(db, connector, tool.tool)?;
                    let (revision, selected, review, always_at) = match old {
                        Some((kind, shape, revision, selected, review, always_at))
                            if kind == tool.kind.name() && shape == tool.shape =>
                        {
                            (revision, selected, review, always_at)
                        }
                        old => {
                            let review = if old.is_some() {
                                Some("changed")
                            } else if known {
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
                             shape = excluded.shape, revision = excluded.revision,
                             choice = NULL, review = excluded.review, always_at = NULL",
                                params![
                                    connector,
                                    tool.tool,
                                    tool.kind.name(),
                                    tool.shape,
                                    revision,
                                    review
                                ],
                            )?;
                            (revision, None, review.map(str::to_owned), None)
                        }
                    };
                    Ok(ConnectorToolSetting {
                        key: ConnectorToolKey {
                            connector: connector.into(),
                            tool: tool.tool.into(),
                            kind: tool.kind,
                            revision,
                        },
                        description: tool.description,
                        choice: choice(tool.kind, selected.as_deref(), review.as_deref()),
                        review,
                        always_at,
                    })
                })
                .collect()
        })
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
            for key in keys {
                if key.kind == ToolKind::Delete && selected == ToolChoice::Allow {
                    return Err(crate::Error::Chat("Delete tools must ask before running".into()));
                }
                db.execute(
                    "UPDATE connector_tool_settings SET choice = ?1, review = NULL, always_at = NULL
                     WHERE connector = ?2 AND tool = ?3 AND revision = ?4
                       AND kind = ?5 AND (?6 OR review IS NULL)",
                    params![selected.name(), key.connector, key.tool, key.revision, key.kind.name(), single],
                )?;
            }
            Ok(())
        })
    }
}
