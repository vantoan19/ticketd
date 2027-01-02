//! Automation agents: named, reusable definitions of who an Automation step runs, and
//! the unattended limits they run under. Who the Agent is, beyond these settings, is
//! `agents`; both describe one row and one ID.

use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[Table::exported(
        "automation_agents",
        "id, name, harness, model, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes, any_command, trashed, created_at",
        Moves,
    )
    .legacy_export_order(70)],
    migrations: &[crate::agents::PROFILES, crate::agents::ADVISERS],
};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::harnesses::{
    CommandControl, HARNESS_DESCRIPTORS, HarnessDescriptor, InvalidHarnessKey, UnattendedSupport,
    find_descriptor,
};
use crate::{Error, Workspace, automations::AUTOMATION_NAME_LIMIT};

/// The harness key used by an Automation agent.
pub use crate::harnesses::HarnessKey as AgentHarness;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What an Automation agent may do. Anything not allowed here is denied; the
/// ticketd command line is always allowed and so is not a setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationAgentTools {
    pub read_files: bool,
    pub edit_files: bool,
    pub run_commands: bool,
    /// With `run_commands`, the agent may run any command. It is said outright,
    /// never read from an empty list, so that a list two desktops shortened and
    /// Workspace sync merged to nothing still allows nothing.
    #[serde(default)]
    pub any_command: bool,
    /// With `run_commands` and without `any_command`, the only commands allowed.
    /// Empty allows none.
    pub allowed_commands: Vec<String>,
    pub use_web: bool,
}

impl Default for AutomationAgentTools {
    fn default() -> Self {
        Self {
            read_files: true,
            edit_files: false,
            run_commands: false,
            any_command: false,
            allowed_commands: Vec::new(),
            use_web: false,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Everything a person sets on an Automation agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationAgentSettings {
    pub name: String,
    pub harness: AgentHarness,
    /// `None` is the harness's own default model.
    pub model: Option<String>,
    /// The first message of every run, before the ticket.
    pub instructions: String,
    pub tools: AutomationAgentTools,
    /// How many turns one step may take.
    pub turn_limit: u32,
    /// How long one step may run.
    pub time_limit_minutes: u32,
}

impl Default for AutomationAgentSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            harness: AgentHarness::default(),
            model: None,
            instructions: String::new(),
            tools: AutomationAgentTools::default(),
            turn_limit: 40,
            time_limit_minutes: 20,
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationAgent {
    pub id: String,
    #[serde(flatten)]
    pub settings: AutomationAgentSettings,
}

const COLUMNS: &str = "id, name, harness, model, instructions, read_files, edit_files, run_commands, allowed_commands, use_web, turn_limit, time_limit_minutes, any_command";

/// `trashed` is the delete: Workspace sync has no deletions, so a record that will
/// synchronize is hidden rather than removed.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS automation_agents (id TEXT PRIMARY KEY, name TEXT NOT NULL, harness TEXT NOT NULL, model TEXT, instructions TEXT NOT NULL, read_files INTEGER NOT NULL, edit_files INTEGER NOT NULL, run_commands INTEGER NOT NULL, allowed_commands TEXT NOT NULL, use_web INTEGER NOT NULL, turn_limit INTEGER NOT NULL, time_limit_minutes INTEGER NOT NULL, trashed INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));",
    )?;
    // Views refresh on the change token, so an agent changed elsewhere shows up.
    crate::change_token::track(connection, "automation_agents")?;
    Ok(())
}

/// Format version 81: "any command" becomes a setting of its own. Until now an
/// empty command list meant it, so agents saved that way keep what they were given.
pub(crate) fn migrate_any_command(connection: &Connection) -> Result<(), Error> {
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('automation_agents') WHERE name = 'any_command')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        connection.execute_batch(
            "ALTER TABLE automation_agents ADD COLUMN any_command INTEGER NOT NULL DEFAULT 0;
             UPDATE automation_agents SET any_command = 1 WHERE run_commands = 1 AND allowed_commands = '[]';",
        )?;
    }
    Ok(())
}

/// The largest turn limit an agent may have. The agent editor offers the same range.
pub const MAX_TURN_LIMIT: u32 = 500;
/// The largest time limit, in minutes, an agent may have.
pub const MAX_TIME_LIMIT_MINUTES: u32 = 240;

pub(crate) fn validated(
    mut settings: AutomationAgentSettings,
    harnesses: &[&HarnessDescriptor],
) -> Result<AutomationAgentSettings, Error> {
    let key = settings.harness.as_str();
    let descriptor = find_descriptor(harnesses, key)
        .ok_or_else(|| Error::InvalidAutomationAgent(format!("unknown harness '{key}'")))?;
    if let UnattendedSupport::Unsupported { reason } = descriptor.unattended {
        return Err(Error::InvalidAutomationAgent(format!(
            "{} does not support Automations. {reason}",
            descriptor.name
        )));
    }
    validate_command_policy(
        descriptor,
        settings.tools.run_commands,
        settings.tools.any_command,
    )
    .map_err(Error::InvalidAutomationAgent)?;
    if !(1..=MAX_TURN_LIMIT).contains(&settings.turn_limit) {
        return Err(Error::InvalidAutomationAgent(format!(
            "the turn limit must be a whole number from 1 to {MAX_TURN_LIMIT}"
        )));
    }
    if !(1..=MAX_TIME_LIMIT_MINUTES).contains(&settings.time_limit_minutes) {
        return Err(Error::InvalidAutomationAgent(format!(
            "the time limit must be a whole number of minutes from 1 to {MAX_TIME_LIMIT_MINUTES}"
        )));
    }
    settings.name = settings.name.trim().to_owned();
    if settings.name.chars().count() > AUTOMATION_NAME_LIMIT {
        return Err(Error::InvalidAutomationAgent(format!(
            "a name can be at most {AUTOMATION_NAME_LIMIT} characters"
        )));
    }
    settings.model = settings
        .model
        .map(|model| model.trim().to_owned())
        .filter(|model| !model.is_empty());
    settings.tools.allowed_commands = settings
        .tools
        .allowed_commands
        .iter()
        .map(|command| command.trim().to_owned())
        .filter(|command| !command.is_empty())
        .collect();
    Ok(settings)
}

pub(crate) fn validate_command_policy(
    descriptor: &HarnessDescriptor,
    runs_commands: bool,
    allows_any: bool,
) -> Result<(), String> {
    if runs_commands
        && !allows_any
        && let UnattendedSupport::Supported(reach) = descriptor.unattended
        && reach.commands == CommandControl::OffOrAny
    {
        return Err(format!(
            "{} requires an explicit grant to run any command. Turn commands off or allow any command.",
            descriptor.name
        ));
    }
    Ok(())
}

fn read(row: &Row<'_>) -> rusqlite::Result<(AutomationAgent, String, String)> {
    Ok((
        AutomationAgent {
            id: row.get(0)?,
            settings: AutomationAgentSettings {
                name: row.get(1)?,
                harness: AgentHarness::default(),
                model: row.get(3)?,
                instructions: row.get(4)?,
                tools: AutomationAgentTools {
                    read_files: row.get(5)?,
                    edit_files: row.get(6)?,
                    run_commands: row.get(7)?,
                    any_command: row.get(12)?,
                    allowed_commands: Vec::new(),
                    use_web: row.get(9)?,
                },
                turn_limit: row.get(10)?,
                time_limit_minutes: row.get(11)?,
            },
        },
        row.get(2)?,
        row.get(8)?,
    ))
}

/// Fills in the two columns stored as text: the harness key and the command list.
fn decode(
    (mut agent, harness, commands): (AutomationAgent, String, String),
) -> Result<AutomationAgent, Error> {
    agent.settings.harness = harness
        .try_into()
        .map_err(|error: InvalidHarnessKey| Error::InvalidAutomationAgent(error.to_string()))?;
    agent.settings.tools.allowed_commands = serde_json::from_str(&commands)
        .map_err(|error| Error::InvalidAutomationAgent(error.to_string()))?;
    Ok(agent)
}

fn commands_json(settings: &AutomationAgentSettings) -> Result<String, Error> {
    serde_json::to_string(&settings.tools.allowed_commands)
        .map_err(|error| Error::InvalidAutomationAgent(error.to_string()))
}

pub(crate) fn read_one(connection: &Connection, id: &str) -> Result<AutomationAgent, Error> {
    connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM automation_agents WHERE id = ?1 AND trashed = 0"),
            [id],
            read,
        )
        .optional()?
        .ok_or_else(|| Error::AutomationAgentNotFound(id.to_owned()))
        .and_then(decode)
}

pub(crate) fn insert(
    connection: &Connection,
    id: &str,
    s: &AutomationAgentSettings,
) -> Result<(), Error> {
    connection.execute(
        &format!("INSERT INTO automation_agents ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
        params![
            id,
            s.name,
            s.harness.as_str(),
            s.model,
            s.instructions,
            s.tools.read_files,
            s.tools.edit_files,
            s.tools.run_commands,
            commands_json(s)?,
            s.tools.use_web,
            s.turn_limit,
            s.time_limit_minutes,
            s.tools.any_command
        ],
    )?;
    Ok(())
}

/// An Agent's saved tools and limits are what it is allowed to do.
fn require_the_app(connection: &Connection) -> Result<(), Error> {
    if crate::workflows::outcomes::by_the_app(connection)? {
        return Ok(());
    }
    Err(Error::AutomationRun(
        "only a person changes what an Agent may do, in the ticketd app".into(),
    ))
}

impl Workspace {
    /// A new agent with the default settings, named "New agent", or "New agent 2"
    /// and on when that is taken, so two fresh agents can be told apart. Names
    /// need not be unique: an agent is found by its id.
    pub fn create_new_automation_agent(&mut self) -> Result<AutomationAgent, Error> {
        let taken: Vec<String> = self
            .automation_agents()?
            .into_iter()
            .map(|agent| agent.settings.name)
            .collect();
        // One more number than there are agents is always free.
        let name = (1..=taken.len() + 1)
            .map(|number| match number {
                1 => "New agent".to_owned(),
                _ => format!("New agent {number}"),
            })
            .find(|name| !taken.contains(name))
            .unwrap_or_default();
        self.create_automation_agent(AutomationAgentSettings {
            name,
            ..AutomationAgentSettings::default()
        })
    }

    pub fn create_automation_agent(
        &mut self,
        settings: AutomationAgentSettings,
    ) -> Result<AutomationAgent, Error> {
        require_the_app(&self.connection)?;
        let agent = AutomationAgent {
            id: Uuid::new_v4().to_string(),
            settings: validated(settings, HARNESS_DESCRIPTORS)?,
        };
        insert(&self.connection, &agent.id, &agent.settings)?;
        Ok(agent)
    }

    /// Replaces every setting of an agent.
    pub fn update_automation_agent(
        &mut self,
        id: &str,
        settings: AutomationAgentSettings,
    ) -> Result<AutomationAgent, Error> {
        require_the_app(&self.connection)?;
        let s = validated(settings, HARNESS_DESCRIPTORS)?;
        let update = |connection: &Connection| {
            let changed = connection.execute(
            "UPDATE automation_agents SET name = ?2, harness = ?3, model = ?4, instructions = ?5, read_files = ?6, edit_files = ?7, run_commands = ?8, allowed_commands = ?9, use_web = ?10, turn_limit = ?11, time_limit_minutes = ?12, any_command = ?13 WHERE id = ?1 AND trashed = 0",
            params![
                id,
                s.name,
                s.harness.as_str(),
                s.model,
                s.instructions,
                s.tools.read_files,
                s.tools.edit_files,
                s.tools.run_commands,
                commands_json(&s)?,
                s.tools.use_web,
                s.turn_limit,
                s.time_limit_minutes,
                s.tools.any_command
            ],
        )?;
            if changed == 0 {
                return Err(Error::AutomationAgentNotFound(id.to_owned()));
            }
            Ok(())
        };
        crate::write_scope::run(&self.connection, |tx| {
            crate::change_history::keeping_profile(
                tx,
                id,
                crate::RevisionCause::AutomationEditor,
                || update(tx),
            )
        })?;
        Ok(AutomationAgent {
            id: id.to_owned(),
            settings: s,
        })
    }

    /// Deletes the agent and everything it remembers. Refused while a step of any
    /// Automation runs it.
    pub fn delete_automation_agent(&mut self, id: &str) -> Result<(), Error> {
        require_the_app(&self.connection)?;
        self.in_write_scope(|workspace| {
            let connection = &workspace.connection;
            if let Some(name) = crate::automations::using_agent(connection, id)?.first() {
                return Err(Error::AutomationAgentInUse(if name.is_empty() {
                    "an Automation without a name".to_owned()
                } else {
                    name.clone()
                }));
            }
            crate::dispatch::before_authority_change(connection)?;
            let changed = connection.execute(
                "UPDATE automation_agents SET trashed = 1 WHERE id = ?1 AND trashed = 0",
                [id],
            )?;
            if changed == 0 {
                return Err(Error::AutomationAgentNotFound(id.to_owned()));
            }
            crate::agent_memory::forget_deleted_agents(connection)
        })
    }

    pub fn automation_agent(&self, id: &str) -> Result<AutomationAgent, Error> {
        read_one(&self.connection, id)
    }

    /// The agents that are not deleted, newest first.
    pub fn automation_agents(&self) -> Result<Vec<AutomationAgent>, Error> {
        let mut statement = self.connection.prepare(&format!(
            "SELECT {COLUMNS} FROM automation_agents WHERE trashed = 0 ORDER BY rowid DESC"
        ))?;
        let rows = statement
            .query_map([], read)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(decode).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harnesses::CLAUDE_CODE;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn automation_validation_accepts_another_unattended_harness() {
        let harness = "sample-agent".parse().unwrap();
        let descriptor = HarnessDescriptor {
            key: harness,
            name: "Sample agent",
            ..CLAUDE_CODE.clone()
        };
        let mut saved = serde_json::to_value(AutomationAgentSettings::default()).unwrap();
        saved["harness"] = serde_json::json!("sample-agent");
        let settings: AutomationAgentSettings = serde_json::from_value(saved).unwrap();

        let accepted = validated(settings.clone(), &[&CLAUDE_CODE, &descriptor]).unwrap();
        assert_eq!(
            serde_json::to_value(accepted).unwrap()["harness"],
            "sample-agent"
        );
        assert!(matches!(
            validated(settings.clone(), &[&CLAUDE_CODE]),
            Err(Error::InvalidAutomationAgent(message)) if message.contains("sample-agent")
        ));

        let interactive = HarnessDescriptor {
            unattended: UnattendedSupport::Unsupported {
                reason: "Interactive Chats only.",
            },
            ..descriptor
        };
        assert!(matches!(
            validated(settings, &[&CLAUDE_CODE, &interactive]),
            Err(Error::InvalidAutomationAgent(message)) if message.contains("Interactive Chats only.")
        ));
    }
}
