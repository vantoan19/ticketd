//! Synced Automation connector requests and this computer's approvals.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Error, Workspace,
    backup::table_exists,
    connector_setup::ToolKind,
    format::{
        ChangeToken::{Moves, Unchanged},
        Table,
        named::Migration,
    },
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

pub(super) const REQUESTS_MIGRATION: Migration = Migration {
    id: "connectors.automation_requests",
    requires: &["agent-advisers", "connectors.automation_choices"],
    apply: |db| {
        db.execute_batch(
            "ALTER TABLE automation_agents ADD COLUMN connector_requests TEXT NOT NULL DEFAULT '[]';
             UPDATE automation_agents
             SET connector_requests = (
                 SELECT json_group_array(
                     replace(replace(connector, '%', '%25'), '/', '%2F')
                     || CASE WHEN tool = '' THEN ''
                             ELSE '/' || replace(replace(tool, '%', '%25'), '/', '%2F') END
                 )
                 FROM automation_connector_choices WHERE agent_id = automation_agents.id
             )
             WHERE EXISTS (SELECT 1 FROM automation_connector_choices WHERE agent_id = automation_agents.id);",
        )?;
        Ok(())
    },
    tables: &[Table::exported(
        "automation_agents",
        "id, name, harness, model, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes, any_command, trashed, created_at, handle, avatar, description, preferences, chat_harness, chat_model, advisers, connector_requests",
        Moves,
    )],
};

pub(crate) const REQUESTS_FIELD: &str = "connector_requests";

fn encode_id(id: &str) -> String {
    id.replace('%', "%25").replace('/', "%2F")
}

fn request_id(connector: &str, tool: &str) -> String {
    let connector = encode_id(connector);
    if tool.is_empty() {
        connector
    } else {
        format!("{connector}/{}", encode_id(tool))
    }
}

fn connector_id(request: &str) -> &str {
    request
        .split_once('/')
        .map_or(request, |(connector, _)| connector)
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.chars().any(char::is_control)
}

fn decode_id(id: &str) -> Result<String, Error> {
    let id_decoded = percent_encoding::percent_decode_str(id).decode_utf8();
    match id_decoded {
        Ok(decoded) if valid_id(&decoded) && encode_id(&decoded) == id => Ok(decoded.into_owned()),
        _ => Err(Error::Chat(
            "The Automation connector or tool ID is invalid.".into(),
        )),
    }
}

pub(crate) fn valid_requests(requests: &BTreeSet<String>) -> bool {
    requests
        .iter()
        .all(|request| match request.split_once('/') {
            None => decode_id(request).is_ok(),
            Some((connector, tool)) => decode_id(tool).is_ok() && requests.contains(connector),
        })
}

pub(crate) fn drop_tools_without_connector(requests: &mut BTreeSet<String>) {
    let connectors: BTreeSet<_> = requests
        .iter()
        .filter(|request| !request.contains('/'))
        .cloned()
        .collect();
    requests.retain(|request| connectors.contains(connector_id(request)));
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationConnectorRequest {
    pub connector: String,
    /// Empty for connector-wide reading.
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AutomationConnectorChoice {
    pub connector: String,
    /// Empty for connector-wide reading, which turns on when the connector is added.
    pub tool: String,
    pub revision: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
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

    pub fn automation_connector_requests(
        &self,
        agent: &str,
    ) -> Result<Vec<AutomationConnectorRequest>, Error> {
        requests(&self.connection, agent)?
            .into_iter()
            .map(|request| {
                let (connector, tool) = match request.split_once('/') {
                    Some((connector, tool)) => (decode_id(connector)?, decode_id(tool)?),
                    None => (decode_id(&request)?, String::new()),
                };
                Ok(AutomationConnectorRequest { connector, tool })
            })
            .collect()
    }

    /// Window workflow: add a connector for reading, or remove it and all its tools.
    pub fn set_automation_connector(
        &mut self,
        agent: &str,
        connector: &str,
        enabled: bool,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            let mut requested = requests(db, agent)?;
            let requested_connector = encode_id(connector);
            if enabled {
                if requested.insert(requested_connector) {
                    store_requests(db, agent, &requested)?;
                }
                approve_connector(db, agent, connector)?;
            } else {
                requested.retain(|request| connector_id(request) != requested_connector);
                store_requests(db, agent, &requested)?;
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
        if !enabled {
            return self.remove_automation_connector_tool(agent, &key.connector, &key.tool);
        }
        if !valid_id(&key.tool) {
            return Err(Error::Chat("The Automation tool ID is invalid.".into()));
        }
        self.chat_write(|db| {
            let mut requested = requests(db, agent)?;
            let id = request_id(&key.connector, &key.tool);
            if requested.insert(id) {
                store_requests(db, agent, &requested)?;
            }
            approve_tool(db, agent, key)?;
            Ok(())
        })
    }

    /// Remove a saved mutation request even if its tool is missing on this device.
    pub fn remove_automation_connector_tool(
        &mut self,
        agent: &str,
        connector: &str,
        tool: &str,
    ) -> Result<(), Error> {
        if !valid_id(tool) {
            return Err(Error::Chat("The Automation tool ID is invalid.".into()));
        }
        self.chat_write(|db| {
            let mut requested = requests(db, agent)?;
            requested.remove(&request_id(connector, tool));
            store_requests(db, agent, &requested)
        })
    }

    /// Allow only reading for a connector still requested by the Agent.
    pub fn allow_automation_connector_here(
        &mut self,
        agent: &str,
        connector: &str,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            check_requested(db, agent, &encode_id(connector))?;
            approve_connector(db, agent, connector)
        })
    }

    /// Allow a requested mutation for the tool revision reviewed on this computer.
    pub fn allow_automation_connector_tool_here(
        &mut self,
        agent: &str,
        key: &ConnectorToolKey,
    ) -> Result<(), Error> {
        self.chat_write(|db| {
            check_requested(db, agent, &request_id(&key.connector, &key.tool))?;
            approve_tool(db, agent, key)
        })
    }

    pub fn automation_connector_allowed(
        &self,
        chat: &str,
        run: &str,
        agent: &str,
        key: &ConnectorToolKey,
    ) -> Result<bool, Error> {
        crate::read_scope::run(&self.connection, |db| allowed(db, chat, run, agent, key))
    }
    pub fn dispatch_automation_connector_read<T>(
        &mut self,
        chat: &str,
        run: &str,
        agent: &str,
        key: &ConnectorToolKey,
        effect: impl FnOnce() -> T,
    ) -> Result<Option<T>, Error> {
        crate::dispatch::with_current(
            &self.connection,
            |db| allowed(db, chat, run, agent, key),
            effect,
        )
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

fn requests(db: &Connection, agent: &str) -> Result<BTreeSet<String>, Error> {
    let stored: String = db
        .query_row(
            "SELECT connector_requests FROM automation_agents WHERE id = ?1 AND NOT trashed",
            [agent],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| Error::AutomationAgentNotFound(agent.to_owned()))?;
    Ok(serde_json::from_str(&stored)?)
}

pub(crate) fn store_requests(
    db: &Connection,
    agent: &str,
    requested: &BTreeSet<String>,
) -> Result<(), Error> {
    if !valid_requests(requested) {
        return Err(Error::Chat(
            "The Automation connector or tool ID is invalid.".into(),
        ));
    }
    let changed = db.execute(
        "UPDATE automation_agents SET connector_requests = ?2 WHERE id = ?1 AND connector_requests <> ?2",
        params![agent, serde_json::to_string(requested)?],
    )?;
    let pruned = prune_approvals(db, Some(agent))?;
    if changed > 0 || pruned > 0 {
        crate::dispatch::before_authority_change(db)?;
    }
    Ok(())
}

fn prune_approvals(db: &Connection, agent: Option<&str>) -> Result<usize, Error> {
    Ok(db.execute(
        "DELETE FROM automation_connector_choices AS choice
         WHERE (?1 IS NULL OR choice.agent_id = ?1)
           AND NOT EXISTS (
               SELECT 1 FROM automation_agents AS agent, json_each(agent.connector_requests) AS request
               WHERE agent.id = choice.agent_id AND NOT agent.trashed
                 AND request.value = replace(replace(choice.connector, '%', '%25'), '/', '%2F')
                     || CASE WHEN choice.tool = '' THEN ''
                             ELSE '/' || replace(replace(choice.tool, '%', '%25'), '/', '%2F') END
           )",
        [agent],
    )?)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AffectedAutomationAgent {
    pub id: String,
    pub name: String,
}

struct PluginAgent {
    agent: AffectedAutomationAgent,
    trashed: bool,
    requests: BTreeSet<String>,
}

fn plugin_agents(db: &Connection, prefix: &str) -> Result<Vec<PluginAgent>, Error> {
    let mut query = db.prepare(
        "SELECT id, name, trashed, connector_requests FROM automation_agents
         WHERE EXISTS (
             SELECT 1 FROM json_each(connector_requests)
             WHERE instr(value, ?1) = 1
         ) ORDER BY name, id",
    )?;
    let rows = query.query_map([&encode_id(prefix)], |row| {
        Ok((
            AffectedAutomationAgent {
                id: row.get(0)?,
                name: row.get(1)?,
            },
            row.get::<_, bool>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    rows.map(|row| {
        let (agent, trashed, requests) = row?;
        Ok(PluginAgent {
            agent,
            trashed,
            requests: serde_json::from_str(&requests)?,
        })
    })
    .collect()
}

pub(crate) fn plugin_affected_agents(
    db: &Connection,
    prefix: &str,
) -> Result<Vec<AffectedAutomationAgent>, Error> {
    Ok(plugin_agents(db, prefix)?
        .into_iter()
        .filter(|entry| !entry.trashed)
        .map(|entry| entry.agent)
        .collect())
}

pub(crate) fn forget_plugin(db: &Connection, prefix: &str) -> Result<(), Error> {
    let encoded = encode_id(prefix);
    for mut entry in plugin_agents(db, prefix)? {
        entry
            .requests
            .retain(|request| !connector_id(request).starts_with(&encoded));
        store_requests(db, &entry.agent.id, &entry.requests)?;
    }
    crate::dispatch::before_authority_change(db)?;
    db.execute(
        "DELETE FROM automation_connector_choices WHERE instr(connector, ?1) = 1",
        [prefix],
    )?;
    Ok(())
}

fn check_requested(db: &Connection, agent: &str, id: &str) -> Result<(), Error> {
    if !requests(db, agent)?.contains(id) {
        return Err(Error::Chat(
            "The agent's connector choices changed. Review them again.".into(),
        ));
    }
    Ok(())
}

fn approve_connector(db: &Connection, agent: &str, connector: &str) -> Result<(), Error> {
    if !crate::connector_setup::storage::has_plugin_binding(db, connector)? {
        return Err(Error::Chat(
            "Connect this service in Settings → Plugins first.".into(),
        ));
    }
    db.execute(
        "INSERT INTO automation_connector_choices VALUES (?1, ?2, '', '')
         ON CONFLICT DO NOTHING",
        params![agent, connector],
    )?;
    Ok(())
}

fn approve_tool(db: &Connection, agent: &str, key: &ConnectorToolKey) -> Result<(), Error> {
    if key.kind == ToolKind::Read
        || !connector_added(db, agent, &key.connector)?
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
    Ok(())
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

pub(crate) fn allowed(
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
    if table_exists(restored, "automation_connector_choices")?
        && !restored.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('automation_agents') WHERE name = 'connector_requests')",
            [],
            |row| row.get::<_, bool>(0),
        )?
    {
        let version = restored.pragma_query_value(None, "user_version", |row| row.get(0))?;
        crate::workspace_storage::SCHEMA.migrate(restored, version)?;
    }
    forget(restored)?;
    if !table_exists(restored, "automation_connector_choices")?
        || !table_exists(current, "automation_connector_choices")?
    {
        return Ok(());
    }
    let mut query = current
        .prepare("SELECT agent_id, connector, tool, revision FROM automation_connector_choices")?;
    let mut rows = query.query([])?;
    if let Some(first) = rows.next()? {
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
        prune_approvals(restored, None)?;
    }
    Ok(())
}
