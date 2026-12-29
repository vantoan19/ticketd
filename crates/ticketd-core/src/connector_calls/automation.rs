//! Connector choices on this computer, independent of an Agent's Chat permissions.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Workspace,
    backup::table_exists,
    connector_setup::ToolKind,
    format::{ChangeToken::Unchanged, Table, named::Migration},
};

use super::{ConnectorToolKey, ToolChoice, policy};

pub(super) const MIGRATION: Migration = Migration {
    id: "connectors.automation_choices",
    requires: &["connectors.tool_policy"],
    apply: |db| {
        db.execute_batch(
            "CREATE TABLE automation_connector_choices (
                agent_id TEXT NOT NULL REFERENCES automation_agents(id) ON DELETE CASCADE,
                connector TEXT NOT NULL, tool TEXT NOT NULL, revision TEXT NOT NULL,
                PRIMARY KEY (agent_id, connector, tool)
             );
             CREATE INDEX connector_calls_run ON connector_calls(run_id) WHERE run_id IS NOT NULL;",
        )?;
        Ok(())
    },
    tables: &[Table::omitted(
        "automation_connector_choices",
        "Automation connector choices belong to this computer",
        Unchanged,
    )],
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutomationConnectorChoice {
    pub connector: String,
    /// Empty for connector-wide reading, which turns on when the connector is added.
    pub tool: String,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AutomationConnectorEffect {
    pub id: String,
    pub connector: String,
    pub tool: String,
    pub target: String,
    pub link: Option<String>,
    /// Includes sending calls whose reply has yet to arrive.
    pub confirmed: bool,
}

impl Workspace {
    pub fn automation_connector_choices(
        &self,
        agent: &str,
    ) -> Result<Vec<AutomationConnectorChoice>, Error> {
        let mut query = self.connection.prepare_cached(
            "SELECT connector, tool, revision FROM automation_connector_choices AS choice
             JOIN automation_agents AS agent ON agent.id = choice.agent_id
             WHERE agent.id = ?1 AND NOT agent.trashed ORDER BY connector, tool",
        )?;
        Ok(query
            .query_map([agent], |row| {
                Ok(AutomationConnectorChoice {
                    connector: row.get(0)?,
                    tool: row.get(1)?,
                    revision: row.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Window workflow: add a connector for reading, or remove it and all its tools.
    pub fn set_automation_connector(
        &mut self,
        agent: &str,
        connector: &str,
        enabled: bool,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            check_agent(db, agent)?;
            if enabled {
                db.execute(
                    "INSERT INTO automation_connector_choices VALUES (?1, ?2, '', '')
                     ON CONFLICT DO NOTHING",
                    params![agent, connector],
                )?;
            } else {
                db.execute(
                    "DELETE FROM automation_connector_choices WHERE agent_id = ?1 AND connector = ?2",
                    params![agent, connector],
                )?;
            }
            Ok(())
        })
    }

    /// Window workflow: change one mutation switch against the reviewed tool revision.
    pub fn set_automation_connector_tool(
        &mut self,
        agent: &str,
        key: &ConnectorToolKey,
        enabled: bool,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            check_agent(db, agent)?;
            if enabled {
                if key.kind == ToolKind::Read || !connector_added(db, agent, &key.connector)?
                    || policy::current_choice(db, key)? == ToolChoice::Block
                {
                    return Err(Error::Chat(
                        "This tool is unavailable. Review the connector and its tools before allowing it."
                            .into(),
                    ));
                }
                db.execute(
                    "INSERT INTO automation_connector_choices VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(agent_id, connector, tool) DO UPDATE SET revision = excluded.revision",
                    params![agent, key.connector, key.tool, key.revision],
                )?;
            } else {
                db.execute(
                    "DELETE FROM automation_connector_choices
                     WHERE agent_id = ?1 AND connector = ?2 AND tool = ?3 AND revision = ?4",
                    params![agent, key.connector, key.tool, key.revision],
                )?;
            }
            Ok(())
        })
    }

    pub fn automation_connector_allowed(
        &self,
        chat: &str,
        run: &str,
        agent: &str,
        key: &ConnectorToolKey,
    ) -> Result<bool, Error> {
        allowed(&self.connection, chat, run, agent, key)
    }
    pub fn dispatch_automation_connector_read<T>(
        &mut self,
        chat: &str,
        run: &str,
        agent: &str,
        key: &ConnectorToolKey,
        effect: impl FnOnce() -> T,
    ) -> Result<Option<T>, Error> {
        let mut dispatched = None;
        let checked = self.chat_write(|db| {
            if allowed(db, chat, run, agent, key)? {
                dispatched = Some(effect());
            }
            Ok(())
        });
        dispatched.map_or_else(|| checked.map(|()| None), |reply| Ok(Some(reply)))
    }
}

pub(crate) fn effects(db: &Connection, run: &str) -> Result<Vec<AutomationConnectorEffect>, Error> {
    let mut query = db.prepare_cached(
        "SELECT id, connector, tool, target, link, state = 'made' FROM connector_calls
         WHERE run_id = ?1 AND kind <> 'read' AND state IN ('made','sending','not_confirmed')
         ORDER BY started_at, id",
    )?;
    Ok(query
        .query_map([run], |row| {
            Ok(AutomationConnectorEffect {
                id: row.get(0)?,
                connector: row.get(1)?,
                tool: row.get(2)?,
                target: row.get(3)?,
                link: row.get(4)?,
                confirmed: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn check_agent(db: &Connection, agent: &str) -> Result<(), Error> {
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM automation_agents WHERE id = ?1 AND NOT trashed)",
        [agent],
        |row| row.get::<_, bool>(0),
    )? {
        Ok(())
    } else {
        Err(Error::AutomationAgentNotFound(agent.to_owned()))
    }
}

fn connector_added(db: &Connection, agent: &str, connector: &str) -> Result<bool, Error> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM automation_connector_choices AS choice
         JOIN automation_agents AS agent ON agent.id = choice.agent_id
         WHERE agent.id = ?1 AND NOT agent.trashed AND connector = ?2 AND tool = '')",
        params![agent, connector],
        |row| row.get(0),
    )?)
}

pub(super) fn allowed(
    db: &Connection,
    chat: &str,
    run: &str,
    agent: &str,
    key: &ConnectorToolKey,
) -> Result<bool, Error> {
    if policy::current_choice(db, key)? == ToolChoice::Block
        || !connector_added(db, agent, &key.connector)?
    {
        return Ok(false);
    }
    let running: Option<(String, String)> = db
        .query_row(
            "SELECT step.step_id, run.definition FROM chats AS chat
         JOIN automation_run_steps AS step ON step.chat_id = chat.id
         JOIN automation_runs AS run ON run.id = step.run_id
         WHERE chat.id = ?1 AND NOT chat.trashed AND chat.automation_run_id = ?2
           AND run.id = ?2 AND run.status = 'running' AND step.status = 'running'",
            params![chat, run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((step, definition)) = running else {
        return Ok(false);
    };
    let definition: crate::AutomationDefinition = serde_json::from_str(&definition)?;
    let matches_agent = crate::automations::find_step(&definition.steps, &step).is_some_and(|step| {
        matches!(&step.action, crate::StepAction::RunAgent { agent_id: Some(expected), .. } if expected == agent)
    });
    if !matches_agent || key.kind == ToolKind::Read {
        return Ok(matches_agent);
    }
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM automation_connector_choices
         WHERE agent_id = ?1 AND connector = ?2 AND tool = ?3 AND revision = ?4)",
        params![agent, key.connector, key.tool, key.revision],
        |row| row.get(0),
    )?)
}

pub(crate) fn forget(db: &Connection) -> Result<(), Error> {
    if table_exists(db, "automation_connector_choices")? {
        db.execute("DELETE FROM automation_connector_choices", [])?;
    }
    Ok(())
}

pub(crate) fn retain(restored: &mut Connection, current: &Connection) -> Result<(), Error> {
    forget(restored)?;
    if !table_exists(current, "automation_connector_choices")? {
        return Ok(());
    }
    let mut query = current
        .prepare("SELECT agent_id, connector, tool, revision FROM automation_connector_choices")?;
    let mut rows = query.query([])?;
    if let Some(first) = rows.next()? {
        if !table_exists(restored, "automation_connector_choices")? {
            let version = restored.pragma_query_value(None, "user_version", |row| row.get(0))?;
            crate::workspace_storage::SCHEMA.migrate(restored, version)?;
        }
        let mut row = Some(first);
        while let Some(choice) = row {
            restored.execute(
                "INSERT INTO automation_connector_choices
                 SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (
                     SELECT 1 FROM automation_agents WHERE id = ?1 AND NOT trashed)",
                params![
                    choice.get::<_, String>(0)?,
                    choice.get::<_, String>(1)?,
                    choice.get::<_, String>(2)?,
                    choice.get::<_, String>(3)?
                ],
            )?;
            row = rows.next()?;
        }
    }
    Ok(())
}
