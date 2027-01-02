//! Automations: a trigger, conditions and a tree of steps, stored as one record.
//! Whether an Automation is on, and where it has read the Workspace event log to,
//! belong to this device and live beside the record, not in it.

use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "automation_arrivals",
        "device-local: whether Workspace sync brought an Automation here switched off",
        Moves,
    ),
    Table::omitted(
        "automation_device_state",
        "device-local: whether an Automation is on here, and its place in the event log",
        Moves,
    ),
    Table::exported(
        "automations",
        "id, name, definition, trashed, created_at",
        Moves,
    )
    .legacy_export_order(69),
]);

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Status, Workspace};

/// The version of the stored definition's shape. A later shape bumps it and
/// converts older records when it reads them.
const SCHEMA_VERSION: u32 = 3;
const STATUS_SCHEMA_VERSION: u32 = 2;
/// The shape of a definition that names no Project status and no newer trigger. It is
/// still written as this one, so that an older ticketd keeps reading it.
const FIRST_SCHEMA_VERSION: u32 = 1;

/// The longest name an Automation may have, in characters. The Rename dialog
/// (`AutomationEditor.tsx`) stops at the same length.
pub const AUTOMATION_NAME_LIMIT: usize = 120;
/// The most hours an "Every N hours" schedule may wait, a week; longer schedules
/// use weekdays. The trigger panel (`TriggerPanel.tsx`) offers the same range.
pub const MOST_SCHEDULE_HOURS: u32 = 168;

/// The `step_id` of a problem with the trigger, which is a card but not a step.
pub const AUTOMATION_TRIGGER_ID: &str = "trigger";

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Everything a person sets on an Automation. It is the synchronized part.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationDefinition {
    pub name: String,
    /// `None` until the person chooses what starts it.
    pub trigger: Option<Trigger>,
    /// Narrow the trigger; every one must match.
    #[serde(default)]
    pub conditions: Vec<Condition>,
    /// The steps in the order they run.
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    TicketCreated,
    TicketUpdated,
    /// `to` is required to switch on; `from` narrows it when set.
    ///
    /// A status is a kind, or one Project's status by ID with its kind beside it. With
    /// an ID, the ID decides.
    StatusChanged {
        to: Option<Status>,
        from: Option<Status>,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_project_status: Option<String>,
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_project_status: Option<String>,
    },
    TagAdded {
        tag: String,
    },
    TagRemoved {
        tag: String,
    },
    /// An authored update is posted on a ticket.
    ActivityCreated,
    /// A person or a command on this computer assigns an Agent to a ticket.
    AgentAssigned,
    TicketTypeChanged {
        to: Option<String>,
    },
    Schedule {
        schedule: Schedule,
    },
    ByHand,
}

impl Trigger {
    /// Schedule and by-hand Automations run without a ticket.
    pub fn has_ticket(&self) -> bool {
        !matches!(self, Self::Schedule { .. } | Self::ByHand)
    }

    /// Whether what starts it names this Project status.
    pub fn names_status(&self, id: &str) -> bool {
        matches!(self, Self::StatusChanged { to_project_status, from_project_status, .. }
            if to_project_status.as_deref() == Some(id)
                || from_project_status.as_deref() == Some(id))
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    EveryHours {
        hours: u32,
    },
    /// `time` is a local time of day, "HH:MM".
    Weekly {
        time: String,
        weekdays: Vec<Weekday>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    /// The ticket's project is one of these project ids.
    Project {
        any_of: Vec<String>,
    },
    /// The ticket's source is one of these.
    Source {
        any_of: Vec<String>,
    },
    TicketType {
        any_of: Vec<String>,
    },
    /// The ticket has, or does not have, this tag.
    Tag {
        tag: String,
        has: bool,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Stable for the life of the step, so a run can say which step it is on.
    pub id: String,
    #[serde(flatten)]
    pub action: StepAction,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a step does. The three that can fail may carry a failure path, which runs
/// to its end in place of the rest of the flow; an If has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepAction {
    RunAgent {
        /// An Automation agent's id.
        agent_id: Option<String>,
        execution_folder: Option<String>,
        #[serde(default)]
        on_failure: Option<Vec<Step>>,
    },
    ChangeTicket {
        change: Option<StepChange>,
        #[serde(default)]
        on_failure: Option<Vec<Step>>,
    },
    /// `text` may hold field references such as `{{ticket.title}}`, kept as
    /// written and resolved when the step runs.
    Notify {
        text: String,
        opens: NotifyTarget,
        #[serde(default)]
        on_failure: Option<Vec<Step>>,
    },
    /// Every check must pass, against the ticket as it is when the step runs.
    If {
        checks: Vec<Check>,
        yes: Vec<Step>,
        no: Vec<Step>,
    },
}

impl StepAction {
    fn label(&self) -> &'static str {
        match self {
            Self::RunAgent { .. } => "Run agent",
            Self::ChangeTicket { .. } => "Change ticket",
            Self::Notify { .. } => "Notify me",
            Self::If { .. } => "If",
        }
    }

    /// The lists of steps under this one, in the order they run.
    pub(crate) fn paths(&self) -> Vec<&Vec<Step>> {
        match self {
            Self::RunAgent { on_failure, .. }
            | Self::ChangeTicket { on_failure, .. }
            | Self::Notify { on_failure, .. } => on_failure.iter().collect(),
            Self::If { yes, no, .. } => vec![yes, no],
        }
    }

    fn paths_mut(&mut self) -> Vec<&mut Vec<Step>> {
        match self {
            Self::RunAgent { on_failure, .. }
            | Self::ChangeTicket { on_failure, .. }
            | Self::Notify { on_failure, .. } => on_failure.iter_mut().collect(),
            Self::If { yes, no, .. } => vec![yes, no],
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a Change ticket step does to the ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum StepChange {
    AddTag {
        tag: String,
    },
    RemoveTag {
        tag: String,
    },
    SetStatus {
        status: Status,
        /// One Project's status, by ID. `status` is then its kind.
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_status: Option<String>,
    },
    SetTicketType {
        ticket_type: String,
    },
    PostUpdate {
        text: String,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyTarget {
    Ticket,
    Run,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Check {
    TicketType {
        ticket_type: Option<String>,
        is: bool,
    },
    Tag {
        tag: String,
        has: bool,
    },
    /// `None` until a status is chosen.
    Status {
        #[serde(default)]
        status: Option<Status>,
        /// One Project's status, by ID. `status` is then its kind.
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_status: Option<String>,
        is: bool,
    },
    /// Absent until a project is chosen; `Some(None)` is "No project".
    Project {
        #[cfg_attr(feature = "desktop-bindings", ts(optional))]
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "crate::deserialize_project_patch"
        )]
        project_id: Option<Option<String>>,
        is: bool,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Why an Automation cannot be switched on yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomationProblem {
    /// The step that is unfinished, `AUTOMATION_TRIGGER_ID` for the trigger, or
    /// `None` when the Automation as a whole is (it has no steps).
    pub step_id: Option<String>,
    /// What it needs, as shown on its card.
    pub message: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Automation {
    pub id: String,
    #[serde(flatten)]
    pub definition: AutomationDefinition,
    /// Whether it is on for this device.
    pub enabled: bool,
    /// It came from another device through Workspace sync and has not been
    /// switched on here since.
    pub arrived_off: bool,
    /// Empty when it can be switched on. In the order the steps run.
    pub problems: Vec<AutomationProblem>,
    /// Tombstones referenced by this definition, for names shown on its cards.
    #[cfg_attr(feature = "desktop-bindings", ts(optional = nullable))]
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub deleted_statuses: std::collections::BTreeMap<String, String>,
    /// Whether its runs act on a ticket. One started by a schedule or by hand has
    /// none: its conditions are kept but not asked, and it takes no ticket step.
    pub has_ticket: bool,
}

impl Automation {
    /// Whether it may be on: nothing is unfinished, and something other than the
    /// person starts it.
    fn can_be_on(&self) -> bool {
        self.problems.is_empty() && self.definition.trigger != Some(Trigger::ByHand)
    }
}

/// The definition as stored, apart from the name, which has its own column.
#[derive(Serialize, Deserialize)]
struct Stored {
    schema_version: u32,
    trigger: Option<Trigger>,
    conditions: Vec<Condition>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct StoredVersion {
    schema_version: u32,
}

/// `trashed` is the delete, as for agents: a record that will synchronize is hidden
/// rather than removed. `automation_device_state` is this device's part and will
/// not synchronize: a row means the Automation is on here, reading the Workspace
/// event log after `cursor`.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS automations (id TEXT PRIMARY KEY, name TEXT NOT NULL, definition TEXT NOT NULL, trashed INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
         CREATE TABLE IF NOT EXISTS automation_device_state (automation_id TEXT PRIMARY KEY REFERENCES automations(id), cursor INTEGER NOT NULL);",
    )?;
    // Views refresh on the change token, so a change made elsewhere shows up.
    crate::change_token::track(connection, "automations")?;
    crate::change_token::track(connection, "automation_device_state")?;
    Ok(())
}

/// Format version 76: Automations and agents synchronize. A row of
/// `automation_arrivals` marks an Automation that Workspace sync brought to this
/// device and that has not been switched on here since. Like on/off, it belongs
/// to the device and does not synchronize.
pub(crate) fn migrate_sync(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS automation_arrivals (automation_id TEXT PRIMARY KEY REFERENCES automations(id));",
    )?;
    crate::change_token::track(connection, "automation_arrivals")?;
    // Automations and agents join the tables whose changes are captured.
    crate::sync::migrate_capture(connection)?;
    Ok(())
}

/// Format version 80: where a schedule counts from on this device. `schedule_from`
/// is the local time a schedule that is on last fired, or was first looked at; it
/// is NULL until then, and again after the trigger changes.
pub(crate) fn migrate_schedule(connection: &Connection) -> Result<(), Error> {
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('automation_device_state') WHERE name = 'schedule_from')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        connection
            .execute_batch("ALTER TABLE automation_device_state ADD COLUMN schedule_from TEXT;")?;
    }
    Ok(())
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// What a definition may name, read from the Workspace.
struct Existing {
    /// The ids of the Automation agents that exist.
    agents: HashSet<String>,
    /// Every Project status by id: its name, and whether it was deleted.
    statuses: HashMap<String, (String, bool)>,
    ticket_types: HashMap<String, (String, bool)>,
}

impl Existing {
    /// What to say about a named Project status that is no longer there.
    fn gone(&self, status: Option<&String>) -> Option<String> {
        match self.statuses.get(status?) {
            Some((_, false)) => None,
            Some((name, true)) => Some(format!("The status {name} was deleted")),
            None => Some("Needs a status that is on this computer".to_owned()),
        }
    }
    fn deleted_statuses(
        &self,
        definition: &AutomationDefinition,
    ) -> std::collections::BTreeMap<String, String> {
        named_statuses(definition)
            .into_iter()
            .filter_map(|id| match self.statuses.get(id) {
                Some((name, true)) => Some((id.to_owned(), name.clone())),
                _ => None,
            })
            .collect()
    }

    fn type_gone(&self, id: &str) -> Option<String> {
        match self.ticket_types.get(id) {
            Some((_, false)) => None,
            Some((name, true)) => Some(format!("The ticket type {name} was deleted")),
            None => Some("Needs a ticket type that is on this computer".to_owned()),
        }
    }
}

/// The Project statuses a definition names, in its trigger, checks and changes.
fn named_statuses(definition: &AutomationDefinition) -> Vec<&str> {
    fn collect<'a>(steps: &'a [Step], found: &mut Vec<&'a str>) {
        for step in steps {
            match &step.action {
                StepAction::ChangeTicket {
                    change:
                        Some(StepChange::SetStatus {
                            project_status: Some(id),
                            ..
                        }),
                    ..
                } => found.push(id),
                StepAction::If { checks, .. } => {
                    found.extend(checks.iter().filter_map(|check| match check {
                        Check::Status { project_status, .. } => project_status.as_deref(),
                        Check::Tag { .. } | Check::Project { .. } | Check::TicketType { .. } => {
                            None
                        }
                    }));
                }
                StepAction::RunAgent { .. }
                | StepAction::ChangeTicket { .. }
                | StepAction::Notify { .. } => {}
            }
            for path in step.action.paths() {
                collect(path, found);
            }
        }
    }
    let mut found = Vec::new();
    if let Some(Trigger::StatusChanged {
        to_project_status,
        from_project_status,
        ..
    }) = &definition.trigger
    {
        found.extend(
            [to_project_status, from_project_status]
                .into_iter()
                .filter_map(Option::as_deref),
        );
    }
    collect(&definition.steps, &mut found);
    found
}

/// Includes incomplete type controls so their definitions still get schema 3.
fn type_uses(definition: &AutomationDefinition) -> Vec<Option<&str>> {
    fn collect<'a>(steps: &'a [Step], found: &mut Vec<Option<&'a str>>) {
        for step in steps {
            match &step.action {
                StepAction::ChangeTicket {
                    change: Some(StepChange::SetTicketType { ticket_type }),
                    ..
                } => found.push(Some(ticket_type)),
                StepAction::If { checks, .. } => {
                    for check in checks {
                        if let Check::TicketType { ticket_type, .. } = check {
                            found.push(ticket_type.as_deref());
                        }
                    }
                }
                _ => {}
            }
            for path in step.action.paths() {
                collect(path, found);
            }
        }
    }

    let mut found = Vec::new();
    if let Some(Trigger::TicketTypeChanged { to }) = &definition.trigger {
        found.push(to.as_deref());
    }
    for condition in &definition.conditions {
        if let Condition::TicketType { any_of } = condition {
            if any_of.is_empty() {
                found.push(None);
            }
            found.extend(any_of.iter().map(|id| Some(id.as_str())));
        }
    }
    collect(&definition.steps, &mut found);
    found
}

fn named_types(definition: &AutomationDefinition) -> impl Iterator<Item = &str> {
    type_uses(definition)
        .into_iter()
        .flatten()
        .filter(|id| !id.is_empty())
}

pub(crate) fn has_unavailable_type(
    connection: &Connection,
    definition: &AutomationDefinition,
) -> Result<bool, Error> {
    let mut types = named_types(definition).peekable();
    if types.peek().is_none() {
        return Ok(false);
    }
    let mut statement = connection.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM ticket_types WHERE id = ?1 AND trashed = 0)",
    )?;
    for id in types {
        if !statement.query_row([id], |row| row.get::<_, bool>(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What stops this definition from being switched on.
fn problems(definition: &AutomationDefinition, existing: &Existing) -> Vec<AutomationProblem> {
    let mut found = Vec::new();
    let trigger_needs = match &definition.trigger {
        None => Some("Choose what starts it"),
        Some(Trigger::TagAdded { tag } | Trigger::TagRemoved { tag }) if blank(tag) => {
            Some("Needs a tag")
        }
        Some(Trigger::StatusChanged { to: None, .. }) => Some("Needs a status"),
        Some(Trigger::TicketTypeChanged { to: None }) => Some("Needs a ticket type"),
        Some(Trigger::Schedule { schedule }) => match schedule {
            Schedule::EveryHours { hours: 0 } => Some("Needs a number of hours"),
            Schedule::Weekly { time, weekdays }
                if crate::automation_schedule::time_of_day(time).is_none()
                    || weekdays.is_empty() =>
            {
                Some("Needs a time and a weekday")
            }
            Schedule::EveryHours { .. } | Schedule::Weekly { .. } => None,
        },
        Some(_) => None,
    };
    // Conditions are part of the trigger's card, so the first one without a value is
    // what the trigger needs once it is itself set up.
    let condition_needs = |condition: &Condition| match condition {
        Condition::Project { any_of } if any_of.is_empty() => Some("A condition needs a project"),
        Condition::Source { any_of } if any_of.is_empty() => Some("A condition needs a source"),
        Condition::Tag { tag, .. } if blank(tag) => Some("A condition needs a tag"),
        Condition::TicketType { any_of } if any_of.is_empty() => {
            Some("A condition needs a ticket type")
        }
        Condition::Project { .. }
        | Condition::Source { .. }
        | Condition::Tag { .. }
        | Condition::TicketType { .. } => None,
    };
    let has_ticket = definition.trigger.as_ref().is_none_or(Trigger::has_ticket);
    // Conditions are about a ticket. An Automation that starts without one keeps
    // them, for when its trigger changes back, and is not held up by them.
    let trigger_needs = trigger_needs
        .map(str::to_owned)
        .or_else(|| match &definition.trigger {
            Some(Trigger::StatusChanged {
                to_project_status,
                from_project_status,
                ..
            }) => existing
                .gone(to_project_status.as_ref())
                .or_else(|| existing.gone(from_project_status.as_ref())),
            Some(Trigger::TicketTypeChanged { to: Some(id) }) => existing.type_gone(id),
            _ => None,
        });
    let trigger_needs = trigger_needs.or_else(|| {
        if !has_ticket {
            return None;
        }
        definition.conditions.iter().find_map(|condition| {
            condition_needs(condition)
                .map(str::to_owned)
                .or_else(|| match condition {
                    Condition::TicketType { any_of } => {
                        any_of.iter().find_map(|id| existing.type_gone(id))
                    }
                    _ => None,
                })
        })
    });
    if let Some(message) = trigger_needs {
        found.push(AutomationProblem {
            step_id: Some(AUTOMATION_TRIGGER_ID.to_owned()),
            message,
        });
    }
    if definition.steps.is_empty() {
        found.push(AutomationProblem {
            step_id: None,
            message: "Add a step".to_owned(),
        });
    }
    step_problems(&definition.steps, has_ticket, existing, &mut found);
    found
}

fn step_problems(
    steps: &[Step],
    has_ticket: bool,
    existing: &Existing,
    found: &mut Vec<AutomationProblem>,
) {
    for step in steps {
        let gone = || match &step.action {
            StepAction::ChangeTicket {
                change: Some(StepChange::SetStatus { project_status, .. }),
                ..
            } => existing.gone(project_status.as_ref()),
            StepAction::ChangeTicket {
                change: Some(StepChange::SetTicketType { ticket_type }),
                ..
            } => existing.type_gone(ticket_type),
            StepAction::If { checks, .. } => checks.iter().find_map(|check| match check {
                Check::Status { project_status, .. } => existing.gone(project_status.as_ref()),
                Check::TicketType { ticket_type, .. } => {
                    ticket_type.as_ref().and_then(|id| existing.type_gone(id))
                }
                Check::Tag { .. } | Check::Project { .. } => None,
            }),
            StepAction::RunAgent { .. }
            | StepAction::ChangeTicket { .. }
            | StepAction::Notify { .. } => None,
        };
        let needs = step_needs(&step.action, has_ticket, &existing.agents);
        if let Some(message) = needs.map(str::to_owned).or_else(gone) {
            found.push(AutomationProblem {
                step_id: Some(step.id.clone()),
                message,
            });
        }
        for path in step.action.paths() {
            step_problems(path, has_ticket, existing, found);
        }
    }
}

fn step_needs(
    action: &StepAction,
    has_ticket: bool,
    agents: &HashSet<String>,
) -> Option<&'static str> {
    let tag_needed = |tag: &str| blank(tag).then_some("Needs a tag");
    match action {
        StepAction::RunAgent {
            agent_id,
            execution_folder,
            ..
        } => {
            let agent = agent_id.as_ref().is_some_and(|id| agents.contains(id));
            let folder = execution_folder.as_ref().is_some_and(|path| !blank(path));
            match (agent, folder) {
                (false, false) => Some("Needs an agent and a folder"),
                (false, true) => Some("Needs an agent"),
                (true, false) => Some("Needs a folder"),
                (true, true) => None,
            }
        }
        StepAction::ChangeTicket { .. } | StepAction::If { .. } if !has_ticket => {
            Some("Needs a ticket, and this Automation does not start from one")
        }
        StepAction::ChangeTicket { change, .. } => match change {
            None => Some("Needs a change"),
            Some(StepChange::AddTag { tag } | StepChange::RemoveTag { tag }) => tag_needed(tag),
            Some(StepChange::PostUpdate { text }) => blank(text).then_some("Needs text"),
            Some(StepChange::SetTicketType { ticket_type }) => {
                blank(ticket_type).then_some("Needs a ticket type")
            }
            Some(StepChange::SetStatus { .. }) => None,
        },
        StepAction::Notify { text, .. } => blank(text).then_some("Needs a message"),
        StepAction::If { checks, .. } => {
            if checks.is_empty() {
                return Some("Needs a check");
            }
            checks.iter().find_map(|check| match check {
                Check::Tag { tag, .. } => tag_needed(tag),
                Check::Status { status: None, .. } => Some("Needs a status"),
                Check::Project {
                    project_id: None, ..
                } => Some("Needs a project"),
                Check::TicketType {
                    ticket_type: None, ..
                } => Some("Needs a ticket type"),
                Check::Status { .. } | Check::Project { .. } | Check::TicketType { .. } => None,
            })
        }
    }
}

pub(crate) fn find_step<'a>(steps: &'a [Step], id: &str) -> Option<&'a Step> {
    steps.iter().find_map(|step| {
        if step.id == id {
            return Some(step);
        }
        step.action
            .paths()
            .into_iter()
            .find_map(|path| find_step(path, id))
    })
}

/// The first problem as a sentence that names its step.
pub(crate) fn reason(definition: &AutomationDefinition, problem: &AutomationProblem) -> String {
    let label = match problem.step_id.as_deref() {
        None => return problem.message.clone(),
        Some(AUTOMATION_TRIGGER_ID) => "Trigger",
        Some(id) => find_step(&definition.steps, id).map_or("Step", |step| step.action.label()),
    };
    let mut message = problem.message.chars();
    let first = message.next().map(|c| c.to_lowercase().to_string());
    format!("{label}: {}{}", first.unwrap_or_default(), message.as_str())
}

pub(crate) fn uses_agent(steps: &[Step], agent: &str) -> bool {
    steps.iter().any(|step| {
        matches!(&step.action, StepAction::RunAgent { agent_id: Some(id), .. } if id == agent)
            || step
                .action
                .paths()
                .into_iter()
                .any(|path| uses_agent(path, agent))
    })
}

fn tidy_steps(steps: &mut [Step], seen: &mut HashSet<String>) -> Result<(), Error> {
    let tidy_tag = |tag: &mut String| *tag = tag.trim().to_lowercase();
    for step in steps {
        if step.id.trim().is_empty() {
            step.id = Uuid::new_v4().to_string();
        }
        if !seen.insert(step.id.clone()) || step.id == AUTOMATION_TRIGGER_ID {
            return Err(Error::InvalidAutomation(format!(
                "two steps share the id '{}'",
                step.id
            )));
        }
        match &mut step.action {
            StepAction::ChangeTicket {
                change: Some(StepChange::AddTag { tag } | StepChange::RemoveTag { tag }),
                ..
            } => tidy_tag(tag),
            StepAction::If { checks, .. } => {
                for check in checks {
                    if let Check::Tag { tag, .. } = check {
                        tidy_tag(tag);
                    }
                }
            }
            StepAction::RunAgent { .. }
            | StepAction::ChangeTicket { .. }
            | StepAction::Notify { .. } => {}
        }
        for path in step.action.paths_mut() {
            tidy_steps(path, seen)?;
        }
    }
    Ok(())
}

/// The definition as it is stored: the name trimmed, tags named the way tickets
/// store them, and every step with an id of its own.
pub(crate) fn tidied(mut definition: AutomationDefinition) -> Result<AutomationDefinition, Error> {
    definition.name = definition.name.trim().to_owned();
    if definition.name.chars().count() > AUTOMATION_NAME_LIMIT {
        return Err(Error::InvalidAutomation(format!(
            "a name can be at most {AUTOMATION_NAME_LIMIT} characters"
        )));
    }
    if let Some(Trigger::Schedule {
        schedule: Schedule::EveryHours { hours },
    }) = &definition.trigger
        && *hours > MOST_SCHEDULE_HOURS
    {
        return Err(Error::InvalidAutomation(format!(
            "a schedule can repeat at most every {MOST_SCHEDULE_HOURS} hours (a week)"
        )));
    }
    if let Some(Trigger::TagAdded { tag } | Trigger::TagRemoved { tag }) = &mut definition.trigger {
        *tag = tag.trim().to_lowercase();
    }
    for condition in &mut definition.conditions {
        if let Condition::Tag { tag, .. } = condition {
            *tag = tag.trim().to_lowercase();
        }
    }
    tidy_steps(&mut definition.steps, &mut HashSet::new())?;
    Ok(definition)
}

fn encode(definition: &AutomationDefinition) -> Result<String, Error> {
    let newer = definition.trigger == Some(Trigger::AgentAssigned)
        || !named_statuses(definition).is_empty();
    serde_json::to_string(&Stored {
        schema_version: if !type_uses(definition).is_empty() {
            SCHEMA_VERSION
        } else if newer {
            STATUS_SCHEMA_VERSION
        } else {
            FIRST_SCHEMA_VERSION
        },
        trigger: definition.trigger.clone(),
        conditions: definition.conditions.clone(),
        steps: definition.steps.clone(),
    })
    .map_err(|error| Error::InvalidAutomation(error.to_string()))
}

pub(crate) fn decode(name: String, stored: &str) -> Result<AutomationDefinition, Error> {
    let invalid = |error: serde_json::Error| Error::InvalidAutomation(error.to_string());
    let version: StoredVersion = serde_json::from_str(stored).map_err(invalid)?;
    if version.schema_version > SCHEMA_VERSION {
        return Err(Error::InvalidAutomation(format!(
            "'{name}' was made by a newer ticketd"
        )));
    }
    let stored: Stored = serde_json::from_str(stored).map_err(invalid)?;
    Ok(AutomationDefinition {
        name,
        trigger: stored.trigger,
        conditions: stored.conditions,
        steps: stored.steps,
    })
}

fn existing(connection: &Connection) -> Result<Existing, Error> {
    let agents = connection
        .prepare_cached("SELECT id FROM automation_agents WHERE trashed = 0")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let statuses = connection
        .prepare_cached("SELECT id, name, trashed FROM project_statuses")?
        .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
        .collect::<Result<_, _>>()?;
    let ticket_types = connection
        .prepare_cached("SELECT id, name, trashed FROM ticket_types")?
        .query_map([], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
        .collect::<Result<_, _>>()?;
    Ok(Existing {
        agents,
        statuses,
        ticket_types,
    })
}

/// Enabled definitions that will pause when any of these types is removed.
pub(crate) fn enabled_using_types(
    connection: &Connection,
    removed: &HashSet<&str>,
) -> Result<Vec<(String, AutomationDefinition)>, Error> {
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    let mut paused = load_definitions(connection, true, None)?
        .into_iter()
        .filter(|(_, definition)| named_types(definition).any(|id| removed.contains(id)))
        .collect::<Vec<_>>();
    paused.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(paused)
}

/// The ids of the Automations that are on here and name this Project status.
pub(crate) fn enabled_using_status(
    connection: &Connection,
    status: &str,
) -> Result<Vec<String>, Error> {
    Ok(load_definitions(connection, true, None)?
        .into_iter()
        .filter(|(_, definition)| named_statuses(definition).contains(&status))
        .map(|(id, _)| id)
        .collect())
}

pub(crate) fn switch_off(connection: &Connection, id: &str) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM automation_device_state WHERE automation_id = ?1",
        [id],
    )?;
    Ok(())
}

/// Switch an Automation on again that a deletion switched off, if it is still there and
/// can be on. It starts from the events logged so far, as when a person switches it on.
pub(crate) fn switch_on_again(connection: &Connection, id: &str) -> Result<(), Error> {
    if load(connection, Some(id))?
        .iter()
        .any(Automation::can_be_on)
    {
        connection.execute(
            "INSERT OR IGNORE INTO automation_device_state (automation_id, cursor) VALUES (?1, ?2)",
            params![id, crate::events::head(connection)?],
        )?;
    }
    Ok(())
}

fn fenced_definition(body: &str) -> Option<&str> {
    body.trim()
        .strip_prefix("```json")
        .and_then(|rest| rest.strip_suffix(FENCE))
}

/// Whether the text of a sync file holds a definition that an older ticketd cannot read.
pub(crate) fn has_newer_shape(body: &str) -> bool {
    fenced_definition(body)
        .and_then(|json| serde_json::from_str::<StoredVersion>(json).ok())
        .is_some_and(|stored| stored.schema_version > FIRST_SCHEMA_VERSION)
}

pub(crate) fn requires_workflow_format(body: &str) -> bool {
    fenced_definition(body)
        .and_then(|json| serde_json::from_str::<StoredVersion>(json).ok())
        .is_some_and(|stored| stored.schema_version >= 3)
}

/// Decoded definition of one non-trashed Automation without loading validation tables.
pub(crate) fn load_definition(
    connection: &Connection,
    id: &str,
) -> Result<AutomationDefinition, Error> {
    let found: Option<(String, String)> = connection
        .prepare_cached("SELECT name, definition FROM automations WHERE id = ?1 AND trashed = 0")?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let (name, stored) = found.ok_or_else(|| Error::AutomationNotFound(id.to_owned()))?;
    decode(name, &stored)
}

/// Decoded definitions of non-trashed Automations, newest first, without loading
/// validation tables (`automation_agents` / `project_statuses`) or computing `problems`.
pub(crate) fn load_definitions(
    connection: &Connection,
    only_enabled: bool,
    id: Option<&str>,
) -> Result<Vec<(String, AutomationDefinition)>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT a.id, a.name, a.definition
           FROM automations a
           LEFT JOIN automation_device_state d ON d.automation_id = a.id
          WHERE a.trashed = 0
            AND (?1 = 0 OR d.automation_id IS NOT NULL)
            AND (?2 IS NULL OR a.id = ?2)
          ORDER BY a.rowid DESC",
    )?;
    let rows = statement
        .query_map(params![only_enabled, id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, name, stored)| Ok((id, decode(name, &stored)?)))
        .collect()
}

/// The tags a definition names, in its trigger, conditions, checks and changes.
fn named_tags(definition: &AutomationDefinition) -> Vec<&str> {
    fn collect<'a>(steps: &'a [Step], found: &mut Vec<&'a str>) {
        for step in steps {
            match &step.action {
                StepAction::ChangeTicket {
                    change: Some(StepChange::AddTag { tag } | StepChange::RemoveTag { tag }),
                    ..
                } => found.push(tag),
                StepAction::If { checks, .. } => {
                    found.extend(checks.iter().filter_map(|check| match check {
                        Check::Tag { tag, .. } => Some(tag.as_str()),
                        Check::Status { .. } | Check::Project { .. } | Check::TicketType { .. } => {
                            None
                        }
                    }));
                }
                StepAction::RunAgent { .. }
                | StepAction::ChangeTicket { .. }
                | StepAction::Notify { .. } => {}
            }
            for path in step.action.paths() {
                collect(path, found);
            }
        }
    }
    let mut found = Vec::new();
    if let Some(Trigger::TagAdded { tag } | Trigger::TagRemoved { tag }) = &definition.trigger {
        found.push(tag.as_str());
    }
    found.extend(
        definition
            .conditions
            .iter()
            .filter_map(|condition| match condition {
                Condition::Tag { tag, .. } => Some(tag.as_str()),
                Condition::Project { .. }
                | Condition::Source { .. }
                | Condition::TicketType { .. } => None,
            }),
    );
    collect(&definition.steps, &mut found);
    found
}

pub(crate) fn count_using_ticket_tag(connection: &Connection, wanted: &str) -> Result<u32, Error> {
    let count = load_definitions(connection, false, None)?
        .into_iter()
        .filter(|(_, definition)| named_tags(definition).contains(&wanted))
        .count();
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

/// What the Automations that are not deleted refer to: ticket types and Project
/// statuses by ID, tags by name. Words that only read like one are not references.
#[derive(Default)]
pub(crate) struct References {
    pub(crate) types: HashSet<String>,
    pub(crate) statuses: HashSet<String>,
    pub(crate) tags: HashSet<String>,
}

pub(crate) fn references(connection: &Connection) -> Result<References, Error> {
    let mut found = References::default();
    for (_, definition) in load_definitions(connection, false, None)? {
        found
            .types
            .extend(named_types(&definition).map(str::to_owned));
        found
            .statuses
            .extend(named_statuses(&definition).into_iter().map(str::to_owned));
        found
            .tags
            .extend(named_tags(&definition).into_iter().map(str::to_owned));
    }
    Ok(found)
}

/// The Automations that are not deleted, newest first, or only the one with `id`.
pub(crate) fn load(connection: &Connection, id: Option<&str>) -> Result<Vec<Automation>, Error> {
    let existing = existing(connection)?;
    let mut statement = connection.prepare(
        "SELECT a.id, a.name, a.definition, d.automation_id IS NOT NULL, EXISTS(SELECT 1 FROM automation_arrivals WHERE automation_id = a.id) FROM automations a LEFT JOIN automation_device_state d ON d.automation_id = a.id WHERE a.trashed = 0 AND (?1 IS NULL OR a.id = ?1) ORDER BY a.rowid DESC",
    )?;
    let rows = statement
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, name, stored, enabled, arrived)| {
            let definition = decode(name, &stored)?;
            Ok(Automation {
                id,
                problems: problems(&definition, &existing),
                deleted_statuses: existing.deleted_statuses(&definition),
                has_ticket: definition.trigger.as_ref().is_none_or(Trigger::has_ticket),
                enabled,
                // A by-hand Automation is never on, here or anywhere.
                arrived_off: arrived && !enabled && definition.trigger != Some(Trigger::ByHand),
                definition,
            })
        })
        .collect()
}

const FENCE: &str = "```";

/// A stored definition as the text of its sync file: indented JSON in a fenced
/// block, so the file reads as Markdown and the steps can be followed by eye.
pub(crate) fn file_body(stored: &str) -> Result<String, Error> {
    let invalid = |error: serde_json::Error| Error::InvalidAutomation(error.to_string());
    let stored: Stored = serde_json::from_str(stored).map_err(invalid)?;
    let json = serde_json::to_string_pretty(&stored).map_err(invalid)?;
    Ok(format!("{FENCE}json\n{json}\n{FENCE}"))
}

/// The definition to store from the text of a sync file. The text must hold a
/// definition as ticketd stores one: an id made up on arrival for a step
/// without one would differ on every device.
pub(crate) fn from_file_body(body: &str) -> Result<String, Error> {
    let bad = |reason: String| Error::SyncFile(format!("the steps of an automation: {reason}"));
    let json =
        fenced_definition(body).ok_or_else(|| bad("they must be one ```json block".into()))?;
    // Read the version before decoding a trigger, condition or step that did not
    // exist in this build. The sync engine protects a newer definition from uploads.
    let version: StoredVersion =
        serde_json::from_str(json).map_err(|error| bad(error.to_string()))?;
    if version.schema_version > SCHEMA_VERSION {
        return Err(Error::SyncFileFromNewer(
            "a newer ticketd wrote the steps of this Automation".into(),
        ));
    }
    let stored: Stored = serde_json::from_str(json).map_err(|error| bad(error.to_string()))?;
    let definition = AutomationDefinition {
        name: String::new(),
        trigger: stored.trigger,
        conditions: stored.conditions,
        steps: stored.steps,
    };
    let tidy = tidied(definition.clone()).map_err(|error| bad(error.to_string()))?;
    if tidy != definition {
        return Err(bad(
            "every step needs an id, and tags are written in lowercase without spaces around them"
                .into(),
        ));
    }
    encode(&definition)
}

/// A type-aware Automation arriving before its definitions waits like a typed ticket.
pub(crate) fn missing_type_definition(
    connection: &Connection,
    body: &str,
) -> Result<Option<String>, Error> {
    if !requires_workflow_format(body) {
        return Ok(None);
    }
    let stored = from_file_body(body)?;
    let definition = decode(String::new(), &stored)?;
    let mut exists =
        connection.prepare_cached("SELECT EXISTS(SELECT 1 FROM ticket_types WHERE id = ?1)")?;
    for id in named_types(&definition) {
        if !exists.query_row([id], |row| row.get::<_, bool>(0))? {
            return Ok(Some(id.to_owned()));
        }
    }
    Ok(None)
}

/// Before Workspace sync replaces an Automation's definition with `stored`: a
/// schedule counts again from a change to what starts the Automation, as it does
/// after such an edit on this device, so an old count never fires the new
/// schedule at once. A definition that cannot be read counts as changed.
pub(crate) fn restart_schedule_if_trigger_changes(
    connection: &Connection,
    id: &str,
    stored: &str,
) -> Result<(), Error> {
    let trigger = |stored: &str| {
        serde_json::from_str::<Stored>(stored)
            .ok()
            .map(|stored| stored.trigger)
    };
    let before: Option<String> = connection
        .query_row(
            "SELECT definition FROM automations WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    let kept = match (before.as_deref().and_then(trigger), trigger(stored)) {
        (Some(before), Some(after)) => before == after,
        (None, _) | (_, None) => false,
    };
    if !kept {
        connection.execute(
            "UPDATE automation_device_state SET schedule_from = NULL WHERE automation_id = ?1",
            [id],
        )?;
    }
    Ok(())
}

/// A record that Workspace sync brought to this device for the first time, before
/// its fields are written: it is off here until the person switches it on.
pub(crate) fn create_arrived(connection: &Connection, id: &str) -> Result<(), Error> {
    connection.execute(
        "INSERT INTO automations (id, name, definition) VALUES (?1, '', ?2)",
        params![id, encode(&AutomationDefinition::default())?],
    )?;
    connection.execute(
        "INSERT INTO automation_arrivals (automation_id) VALUES (?1)",
        [id],
    )?;
    Ok(())
}

/// After Workspace sync changed an Automation or an agent: an Automation that is
/// on here and was deleted, or can no longer run as it now is, goes off here, as
/// it does after such an edit on this device.
pub(crate) fn switch_off_unfinished(connection: &Connection) -> Result<(), Error> {
    connection
        .prepare_cached(
            "DELETE FROM automation_device_state WHERE automation_id IN (SELECT id FROM automations WHERE trashed = 1)",
        )?
        .execute([])?;
    let enabled: Vec<(String, String, String)> = connection
        .prepare_cached(
            "SELECT a.id, a.name, a.definition
               FROM automation_device_state d
               JOIN automations a ON a.id = d.automation_id
              WHERE a.trashed = 0",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    if enabled.is_empty() {
        return Ok(());
    }
    let existing = existing(connection)?;
    let mut delete_state = connection
        .prepare_cached("DELETE FROM automation_device_state WHERE automation_id = ?1")?;
    for (id, name, stored) in enabled {
        let definition = decode(name, &stored)?;
        let can_be_on = definition.trigger != Some(Trigger::ByHand)
            && problems(&definition, &existing).is_empty();
        if !can_be_on {
            delete_state.execute([&id])?;
        }
    }
    Ok(())
}

pub(crate) fn one(connection: &Connection, id: &str) -> Result<Automation, Error> {
    load(connection, Some(id))?
        .pop()
        .ok_or_else(|| Error::AutomationNotFound(id.to_owned()))
}

/// The names of the Automations with a step that runs this agent, newest first.
pub(crate) fn using_agent(connection: &Connection, agent: &str) -> Result<Vec<String>, Error> {
    Ok(load_definitions(connection, false, None)?
        .into_iter()
        .filter(|(_, definition)| uses_agent(&definition.steps, agent))
        .map(|(_, definition)| definition.name)
        .collect())
}

fn collect_step_agents(steps: &[Step], agents: &mut HashSet<String>) {
    for step in steps {
        if let StepAction::RunAgent {
            agent_id: Some(id), ..
        } = &step.action
        {
            agents.insert(id.clone());
        }
        for path in step.action.paths() {
            collect_step_agents(path, agents);
        }
    }
}

/// The Agents run by an Automation that works on the tickets of `project_id`: one
/// with no Project condition, or one that names this Project.
pub(crate) fn agents_for_project(
    connection: &Connection,
    project_id: Option<&str>,
) -> Result<HashSet<String>, Error> {
    let mut agents = HashSet::new();
    for (_, definition) in load_definitions(connection, false, None)? {
        let applies = definition.conditions.iter().all(|condition| {
            !matches!(condition, Condition::Project { any_of }
                if !any_of.iter().any(|id| Some(id.as_str()) == project_id))
        });
        if applies {
            collect_step_agents(&definition.steps, &mut agents);
        }
    }
    Ok(agents)
}

/// The name for a copy of `name`: its own " copy" or " copy N" ending dropped, then
/// the first of " copy", " copy 2", … that no Automation in `taken` has, shortened
/// to fit the name limit.
fn copy_name(name: &str, taken: &HashSet<String>) -> String {
    let base = match name.rsplit_once(" copy") {
        Some((base, "")) => base,
        Some((base, number))
            if number
                .strip_prefix(' ')
                .is_some_and(|n| n.parse::<u32>().is_ok()) =>
        {
            base
        }
        _ => name,
    };
    let mut n = 1;
    loop {
        let ending = if n == 1 {
            " copy".to_owned()
        } else {
            format!(" copy {n}")
        };
        let room = AUTOMATION_NAME_LIMIT.saturating_sub(ending.chars().count());
        let candidate = format!(
            "{}{ending}",
            base.chars().take(room).collect::<String>().trim_end()
        );
        if !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

impl Workspace {
    /// A new Automation is off on every device until it is switched on there.
    pub fn create_automation(
        &mut self,
        definition: AutomationDefinition,
    ) -> Result<Automation, Error> {
        let definition = tidied(definition)?;
        let id = Uuid::new_v4().to_string();
        self.connection.execute(
            "INSERT INTO automations (id, name, definition) VALUES (?1, ?2, ?3)",
            params![id, definition.name, encode(&definition)?],
        )?;
        one(&self.connection, &id)
    }

    /// A new Automation with the same trigger, conditions and steps, named as a
    /// copy: "Triage copy", then "Triage copy 2", also when a copy is copied. Like
    /// any new Automation it is off, whatever the original is.
    /// Names of non-trashed Automations using each agent ID, newest first.
    pub fn automation_agent_usage(
        &self,
    ) -> Result<std::collections::HashMap<String, Vec<String>>, Error> {
        let mut usage: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for (_, definition) in load_definitions(&self.connection, false, None)? {
            let mut agents = HashSet::new();
            collect_step_agents(&definition.steps, &mut agents);
            for agent_id in agents {
                usage
                    .entry(agent_id)
                    .or_default()
                    .push(definition.name.clone());
            }
        }
        Ok(usage)
    }

    pub fn duplicate_automation(&mut self, id: &str) -> Result<Automation, Error> {
        let mut definition = load_definition(&self.connection, id)?;
        if !definition.name.is_empty() {
            let taken: HashSet<String> = self
                .connection
                .prepare_cached("SELECT name FROM automations WHERE trashed = 0")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            definition.name = copy_name(&definition.name, &taken);
        }
        // Step ids only have to be unique within one Automation, so the copy keeps them.
        self.create_automation(definition)
    }

    /// Replaces the whole definition. An edit that leaves something unfinished, or
    /// makes the Automation one that is run by hand, switches it off here, so one
    /// that is on can always run.
    pub fn update_automation(
        &mut self,
        id: &str,
        definition: AutomationDefinition,
    ) -> Result<Automation, Error> {
        self.store_automation(id, definition, true)
    }

    /// Saves an edit the person is still making, such as a field being typed in.
    /// It is stored like any edit unless that would switch the Automation off
    /// here: a field emptied on the way to another value must not stop an
    /// Automation that is on. Then nothing is stored and the Automation is
    /// returned as it is; `update_automation` stores the edit, and switches the
    /// Automation off if it is still unfinished, once the person has made it.
    pub fn draft_automation(
        &mut self,
        id: &str,
        definition: AutomationDefinition,
    ) -> Result<Automation, Error> {
        self.store_automation(id, definition, false)
    }

    fn store_automation(
        &mut self,
        id: &str,
        definition: AutomationDefinition,
        may_switch_off: bool,
    ) -> Result<Automation, Error> {
        let definition = tidied(definition)?;
        // Uses an explicit savepoint: a draft that would switch
        // the Automation off rolls its edit back and still succeeds, which a scope
        // (committed on `Ok`) cannot express. It logs no Workspace event to fold.
        let transaction = crate::write_scope::begin_savepoint(&mut self.connection)?;
        crate::write_scope::lock(&transaction)?;
        let Some((before_name, before_stored, enabled, arrived)) = transaction
            .prepare_cached(
                "SELECT a.name, a.definition, d.automation_id IS NOT NULL,
                        EXISTS(SELECT 1 FROM automation_arrivals WHERE automation_id = a.id)
                   FROM automations a
                   LEFT JOIN automation_device_state d ON d.automation_id = a.id
                  WHERE a.id = ?1 AND a.trashed = 0",
            )?
            .query_row([id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            })
            .optional()?
        else {
            return Err(Error::AutomationNotFound(id.to_owned()));
        };
        let existing = existing(&transaction)?;
        let new_problems = problems(&definition, &existing);
        let can_be_on = new_problems.is_empty() && definition.trigger != Some(Trigger::ByHand);
        if !may_switch_off && enabled && !can_be_on {
            // Draft would switch a live Automation off: perform zero writes and
            // assemble the current stored Automation directly in memory.
            let before_definition = decode(before_name, &before_stored)?;
            let before_problems = problems(&before_definition, &existing);
            let has_ticket = before_definition
                .trigger
                .as_ref()
                .is_none_or(Trigger::has_ticket);
            let arrived_off =
                arrived && !enabled && before_definition.trigger != Some(Trigger::ByHand);
            drop(transaction);
            return Ok(Automation {
                id: id.to_owned(),
                problems: before_problems,
                deleted_statuses: existing.deleted_statuses(&before_definition),
                has_ticket,
                enabled,
                arrived_off,
                definition: before_definition,
            });
        }
        // A schedule counts again from a change to what starts the Automation, so
        // an old count never fires the new schedule at once. One that could not be
        // read before counts as changed.
        if enabled && can_be_on {
            let trigger_kept = decode(before_name, &before_stored)
                .is_ok_and(|before| before.trigger == definition.trigger);
            if !trigger_kept {
                transaction
                    .prepare_cached(
                        "UPDATE automation_device_state SET schedule_from = NULL WHERE automation_id = ?1",
                    )?
                    .execute([id])?;
            }
        }
        let encoded = encode(&definition)?;
        transaction
            .prepare_cached(
                "UPDATE automations SET name = ?2, definition = ?3 WHERE id = ?1 AND trashed = 0",
            )?
            .execute(params![id, definition.name, encoded])?;
        let final_enabled = if enabled && !can_be_on {
            transaction
                .prepare_cached("DELETE FROM automation_device_state WHERE automation_id = ?1")?
                .execute([id])?;
            false
        } else {
            enabled
        };
        transaction.commit()?;
        let has_ticket = definition.trigger.as_ref().is_none_or(Trigger::has_ticket);
        let arrived_off = arrived && !enabled && definition.trigger != Some(Trigger::ByHand);
        Ok(Automation {
            id: id.to_owned(),
            problems: new_problems,
            deleted_statuses: existing.deleted_statuses(&definition),
            has_ticket,
            enabled: final_enabled,
            arrived_off,
            definition,
        })
    }

    /// A deleted Automation is also off, and its Queued and Running runs end: it
    /// "will no longer run". They end as Needs attention with the reason, already
    /// answered, since the person asked for this and has nothing left to do.
    /// Returns the Chats of the agents that were working, for the host to interrupt.
    pub fn delete_automation(&mut self, id: &str) -> Result<Vec<String>, Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            let changed = transaction.execute(
                "UPDATE automations SET trashed = 1 WHERE id = ?1 AND trashed = 0",
                [id],
            )?;
            if changed == 0 {
                return Err(Error::AutomationNotFound(id.to_owned()));
            }
            transaction.execute(
                "DELETE FROM automation_device_state WHERE automation_id = ?1",
                [id],
            )?;
            let chats = crate::automation_background::end_active_runs(
                transaction,
                id,
                crate::automation_endings::Cause::Deleted,
            )?;
            Ok(chats)
        })
    }

    pub fn automation(&self, id: &str) -> Result<Automation, Error> {
        self.read(|_| one(&self.connection, id))
    }

    /// The Automations that are not deleted, newest first.
    pub fn automations(&self) -> Result<Vec<Automation>, Error> {
        self.read(|_| load(&self.connection, None))
    }

    /// Switches an Automation on or off for this device. Switching on is refused
    /// while anything is unfinished and for one that is run by hand, and starts from the Workspace events logged so
    /// far: what happened while it was off never starts a run.
    pub fn set_automation_enabled(&mut self, id: &str, enabled: bool) -> Result<Automation, Error> {
        crate::write_scope::run(&self.connection, |transaction| {
            let mut automation = one(transaction, id)?;
            if enabled {
                if let Some(problem) = automation.problems.first() {
                    return Err(Error::AutomationUnfinished(reason(
                        &automation.definition,
                        problem,
                    )));
                }
                if automation.definition.trigger == Some(Trigger::ByHand) {
                    return Err(Error::InvalidAutomation(
                        "an Automation you run by hand is not switched on; use Run now".into(),
                    ));
                }
                // Already on keeps its place in the log.
                transaction.execute(
                "INSERT OR IGNORE INTO automation_device_state (automation_id, cursor) VALUES (?1, ?2)",
                params![id, crate::events::head(transaction)?],
            )?;
                transaction.execute(
                    "DELETE FROM automation_arrivals WHERE automation_id = ?1",
                    [id],
                )?;
                automation.arrived_off = false;
            } else {
                transaction.execute(
                    "DELETE FROM automation_device_state WHERE automation_id = ?1",
                    [id],
                )?;
            }
            automation.enabled = enabled;
            Ok(automation)
        })
    }

    /// The id of the last Workspace event this Automation has read on this device,
    /// or `None` while it is off here.
    pub fn automation_cursor(&self, id: &str) -> Result<Option<i64>, Error> {
        Ok(self
            .connection
            .query_row(
                "SELECT cursor FROM automation_device_state WHERE automation_id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The names of the Automations with a step that runs this agent, newest first.
    pub fn automations_using_agent(&self, agent_id: &str) -> Result<Vec<String>, Error> {
        using_agent(&self.connection, agent_id)
    }
}
