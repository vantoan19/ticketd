//! Workspace ticket types and atomic changes to their setup.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::format::named::Migration;
use crate::format::{
    ChangeToken::{Moves, Unchanged},
    Storage, Table,
};
pub(crate) mod check_counts;
pub(crate) mod definitions;
mod move_notes;
pub(crate) mod outcomes;
mod placement;
mod project;
pub(crate) mod step_about;
use definitions::{EVERYDAY, WorkflowWrite};
pub(crate) use definitions::{EVERYDAY as EVERYDAY_ID, copy_step_id};
pub use definitions::{
    MappingGroup, StatusChoice, StepAccess, StepEntries, StepStarts, StepWho, Workflow,
    WorkflowStep,
};
pub use outcomes::{
    DecisionKind, OutcomeWay, ResolvedWorkflowOutcome, TakeWorkflowOutcome, VisitChange, WaitedFor,
    WorkflowDecision, WorkflowDuplicateDecision, WorkflowOutcome, WorkflowOutcomeTarget,
    WorkflowResultOrigin, WorkflowVisit, WorkflowWay,
};
pub(crate) use project::first_copy_record;
pub use project::{ProjectTypeChoice, ProjectWorkflowEdit, WorkflowFollow};

pub(crate) use outcomes::visit as ticket_visit;

use crate::sync::SyncDevice;

pub(crate) mod tag_conversion;
use crate::{
    Error, Ticket, TicketPatch, TicketTagColor, Workspace, events, history, read_scope,
    ticket_change, write_scope,
};
pub use tag_conversion::{
    TagConversionChoice, TagConversionDecision, TagConversionOffer, TagConversionPreview,
    TagConversionRow,
};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "ticket-types",
        requires: &["agents.assignment-event"],
        apply: migrate,
        tables: &[
            Table::exported(
                "tickets",
                "number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at, project_status_id, assigned_agent_id, chosen_type, type_id",
                Moves,
            ).legacy_export_order(29),
            Table::exported(
                "ticket_types",
                "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed",
                Moves,
            ),
            Table::omitted("workflow_undo", "device-local receipts for Undo of ticket types and setup", Unchanged),
        ],
    }, Migration {
        id: "ticket-types.effective-events",
        requires: &["ticket-types"],
        apply: migrate_effective_events,
        tables: &[],
    }, definitions::MIGRATION, Migration {
        id: "ticket-types.tag-conversion",
        requires: &["ticket-types.effective-events", "workflows.status-ownership"],
        apply: tag_conversion::migrate,
        tables: &[
            Table::exported(
                "tickets",
                "number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at, project_status_id, assigned_agent_id, chosen_type, type_id, type_tag",
                Moves,
            ).legacy_export_order(29),
            Table::exported(
                "ticket_types",
                "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, workflow_id, took_tags",
                Moves,
            ),
            Table::omitted("kept_type_tags", "device-local choices to keep Type tags as tags", Unchanged),
        ],
    }, project::MIGRATION, project::INSTRUCTIONS_MIGRATION, outcomes::MIGRATION, crate::workflow_runs::MIGRATION, crate::workflow_runs::AGENT_STEPS, crate::workflow_runs::DRIVEN_STEPS, crate::workflow_runs::CHECKS, crate::workflow_runs::STEP_STARTS, crate::workflow_runs::ASKING_RUNS, crate::workflow_runs::REPORT_RUNS, crate::workflow_runs::REPORT_SAW],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE ticket_types (
             id TEXT NOT NULL PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
             about TEXT NOT NULL DEFAULT '', icon TEXT NOT NULL DEFAULT '',
             color TEXT NOT NULL DEFAULT 'neutral', position INTEGER NOT NULL DEFAULT 0,
             description TEXT NOT NULL DEFAULT '', agent_id TEXT, instructions TEXT NOT NULL DEFAULT '',
             trashed INTEGER NOT NULL DEFAULT 0);
         ALTER TABLE tickets ADD COLUMN chosen_type TEXT;
         ALTER TABLE tickets ADD COLUMN type_id TEXT;
         CREATE INDEX tickets_chosen_type ON tickets(chosen_type) WHERE chosen_type IS NOT NULL;
         CREATE INDEX tickets_type ON tickets(type_id, project_id) WHERE type_id IS NOT NULL AND trashed = 0;
         CREATE INDEX ticket_history_type ON ticket_history (ticket_id, number DESC)
             WHERE kind = 'type';
         CREATE TABLE workflow_undo (id TEXT NOT NULL PRIMARY KEY, receipt TEXT NOT NULL);",
    )?;
    crate::sync::capture::migrate_workflow_capture(connection)?;
    connection.execute_batch(
        "CREATE TRIGGER workspace_event_ticket_type AFTER UPDATE OF chosen_type ON tickets
         WHEN OLD.chosen_type IS NOT NEW.chosen_type BEGIN
             INSERT INTO workspace_events (type, ticket_id, previous, current, actor)
             SELECT 'ticket.updated', NEW.id,
                 json_object('ticket_type', OLD.chosen_type), json_object('ticket_type', NEW.chosen_type),
                 CASE (SELECT applying FROM sync_capture) WHEN 1 THEN 'workspace_sync' ELSE 'person' END;
         END;",
    )?;
    Ok(())
}

fn migrate_effective_events(connection: &Transaction<'_>) -> Result<(), Error> {
    // A definition resolving on arrival is a projection change. Only a write that
    // changes the chosen and effective type is a ticket change.
    connection.execute_batch(
        "DROP TRIGGER IF EXISTS workspace_event_ticket_type;
         CREATE TRIGGER workspace_event_ticket_type AFTER UPDATE OF chosen_type ON tickets
         WHEN OLD.chosen_type IS NOT NEW.chosen_type AND OLD.type_id IS NOT NEW.type_id BEGIN
             INSERT INTO workspace_events (type, ticket_id, previous, current, actor)
             SELECT 'ticket.updated', NEW.id,
                 json_object('ticket_type', OLD.type_id), json_object('ticket_type', NEW.type_id),
                 CASE (SELECT applying FROM sync_capture) WHEN 1 THEN 'workspace_sync' ELSE 'person' END;
         END;",
    )?;
    Ok(())
}

/// The stable identity and appearance a ticket shows.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTypeRef {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub color: TicketTagColor,
}

impl FromSql for TicketTypeRef {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?).map_err(|error| FromSqlError::Other(Box::new(error)))
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketType {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub color: TicketTagColor,
    pub about: String,
    pub description: String,
    pub agent_id: Option<String>,
    pub instructions: String,
    #[serde(default)]
    pub workflow_id: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub took_tags: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeEntries {
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<TicketTagColor>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::deserialize_project_patch"
    )]
    pub agent_id: Option<Option<String>>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// The Project that alone gets `instructions`. Only a template sets this.
    #[serde(skip)]
    #[cfg_attr(feature = "desktop-bindings", ts(skip))]
    pub instructions_in: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowSetup {
    pub ticket_types: Vec<TicketType>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional = nullable))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_ticket_types: Vec<TicketTypeName>,
    #[serde(default)]
    pub workflows: Vec<Workflow>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub project_steps: BTreeMap<String, Vec<WorkflowStep>>,
    // Effective outcomes by source step, for the Settings views and trial.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub routes: BTreeMap<String, Vec<ResolvedWorkflowOutcome>>,
    #[serde(default)]
    pub follows: Vec<WorkflowFollow>,
    // Whether "once at the end" can be chosen, so a review step offers its
    // "Always ask me, also in a Plan" switch.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plans_review_once: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTypeName {
    pub id: String,
    pub name: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowCounts {
    pub ticket_types: BTreeMap<String, u32>,
    #[serde(default)]
    pub steps: BTreeMap<String, u32>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_conversion_offer: Option<TagConversionOffer>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SetupChange {
    SaveType {
        id: Option<String>,
        entries: TypeEntries,
    },
    DeleteType {
        id: String,
    },
    TakeTags {
        choices: Vec<TagConversionChoice>,
    },
    TurnTypeBackIntoTag {
        id: String,
    },
    SetTypeFields {
        id: String,
        field_ids: Vec<String>,
    },
    SaveWorkflow {
        id: Option<String>,
        from: Option<String>,
        name: Option<String>,
        about: Option<String>,
    },
    DeleteWorkflow {
        id: String,
        types_follow: Option<String>,
    },
    Follow {
        ticket_type: String,
        workflow: Option<String>,
    },
    FollowInProject {
        project: String,
        ticket_type: String,
        choice: Option<ProjectTypeChoice>,
    },
    CopyProjectWorkflow {
        project: String,
        workflow: String,
        #[serde(default)]
        #[cfg_attr(feature = "desktop-bindings", ts(optional = nullable))]
        edits: Vec<ProjectWorkflowEdit>,
    },
    RestoreWorkspaceWorkflow {
        project: String,
        workflow: String,
    },
    UseWorkspaceWorkflows {
        project: String,
    },
    SaveStep {
        workflow: String,
        id: Option<String>,
        entries: StepEntries,
    },
    DeleteStep {
        id: String,
    },
    OrderSteps {
        workflow: String,
        steps: Vec<String>,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupRequest {
    pub changes: Vec<SetupChange>,
    pub basis: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub moves: BTreeMap<String, String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupPreview {
    pub basis: String,
    pub affected_tickets: u32,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affected_automations: Option<u32>,
    pub older_devices: Vec<SyncDevice>,
    pub inactive_devices: Vec<SyncDevice>,
    #[serde(default)]
    pub requires_review: bool,
    #[serde(default)]
    pub mappings: Vec<MappingGroup>,
    #[serde(default)]
    pub automations_paused: u32,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_conversion: Option<TagConversionPreview>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedSetup {
    pub change: String,
    pub setup: WorkflowSetup,
    pub affected_tickets: u32,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SetupAnswer {
    Applied(AppliedSetup),
    Review(SetupPreview),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupUndone {
    pub setup: WorkflowSetup,
    pub restored_tickets: u32,
    pub skipped_tickets: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeTicketsRequest {
    pub tickets: Vec<String>,
    pub ticket_type: Option<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewedTicketsRequest {
    pub tickets: Vec<String>,
    pub to: TicketDestination,
    pub basis: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub moves: BTreeMap<String, String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum TicketDestination {
    Type(Option<String>),
    Project(Option<String>),
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewedTicketsAnswer {
    Applied(ChangedTickets),
    Asks {
        basis: String,
        mappings: Vec<MappingGroup>,
        notes: MoveNotes,
    },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedTickets {
    pub change: String,
    pub tickets: Vec<Ticket>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoneTickets {
    pub tickets: Vec<Ticket>,
    pub skipped_tickets: Vec<String>,
}

pub use move_notes::{MoveNotes, StoppedAgent};

const TYPE_COLUMNS: &str = "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, workflow_id, took_tags, projects, project_instructions";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredType {
    ticket_type: TicketType,
    key: String,
    #[serde(default)]
    projects: BTreeMap<String, String>,
    /// Words a template gave one Project's tickets of this type, by Project ID.
    #[serde(default)]
    project_instructions: BTreeMap<String, String>,
    position: i64,
    trashed: bool,
}

fn stored_type(row: &Row<'_>) -> rusqlite::Result<StoredType> {
    Ok(StoredType {
        ticket_type: TicketType {
            id: row.get(0)?,
            name: row.get(2)?,
            about: row.get(3)?,
            icon: row.get(4)?,
            color: row.get(5)?,
            description: row.get(7)?,
            agent_id: row.get(8)?,
            instructions: row.get(9)?,
            workflow_id: row.get(11)?,
            took_tags: serde_json::from_str(&row.get::<_, String>(12)?).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    12,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
        },
        key: row.get(1)?,
        projects: serde_json::from_str(&row.get::<_, String>(13)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                13,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        project_instructions: serde_json::from_str(&row.get::<_, String>(14)?).map_err(
            |error| {
                rusqlite::Error::FromSqlConversionFailure(
                    14,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            },
        )?,
        position: row.get(6)?,
        trashed: row.get(10)?,
    })
}

fn read_types(connection: &Connection) -> Result<Vec<StoredType>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT {TYPE_COLUMNS} FROM ticket_types ORDER BY position, name COLLATE NOCASE, id"
        ))?
        .query_map([], stored_type)?
        .collect::<Result<_, _>>()?)
}

fn read_type(connection: &Connection, id: &str) -> Result<Option<StoredType>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT {TYPE_COLUMNS} FROM ticket_types WHERE id = ?1"
        ))?
        .query_row([id], stored_type)
        .optional()?)
}

pub(crate) fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

pub(crate) fn type_id(key: &str) -> String {
    const TICKET_TYPE_NAMESPACE: Uuid = Uuid::from_u128(0xbe3b38ae_1827_4cfb_884d_bffdeb03d3fe);
    Uuid::new_v5(&TICKET_TYPE_NAMESPACE, key.as_bytes()).to_string()
}

pub(crate) fn resolve(connection: &Connection, text: &str) -> Result<TicketType, Error> {
    if let Some(stored) = read_type(connection, text.trim())?.filter(|stored| !stored.trashed) {
        return Ok(stored.ticket_type);
    }
    let available: Vec<_> = read_types(connection)?
        .into_iter()
        .filter(|stored| !stored.trashed)
        .map(|stored| stored.ticket_type)
        .collect();
    let key = name_key(text);
    let mut matching = available.iter().filter(|kind| name_key(&kind.name) == key);
    match (matching.next(), matching.next()) {
        (Some(found), None) => Ok(found.clone()),
        (Some(first), Some(second)) => Err(Error::TicketType(format!(
            "more than one ticket type matches {text:?}. Give its ID: {}",
            std::iter::once(first)
                .chain(std::iter::once(second))
                .chain(matching)
                .map(|kind| format!("{} ({})", kind.name, kind.id))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
        (None, _) if available.is_empty() => Err(Error::TicketType(format!(
            "unknown ticket type {text:?}. Create a type in Settings → Ticket types"
        ))),
        (None, _) => Err(Error::TicketType(format!(
            "unknown ticket type {text:?}. Choose one of: {}",
            available
                .iter()
                .map(|kind| kind.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

const TYPE_REF_SQL: &str =
    "json_object('id', ty.id, 'name', ty.name, 'icon', ty.icon, 'color', ty.color)";

pub(crate) fn ref_sql(row: &str) -> String {
    format!(
        "CASE WHEN {row}.type_id IS NOT NULL THEN
           (SELECT {TYPE_REF_SQL}
              FROM ticket_types ty WHERE ty.id = {row}.type_id AND ty.trashed = 0) END"
    )
}

pub(crate) fn list_refs<'a>(
    connection: &Connection,
    ids: impl Iterator<Item = &'a str>,
) -> Result<HashMap<String, TicketTypeRef>, Error> {
    let ids: HashSet<_> = ids.collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut statement = connection.prepare_cached(&format!(
        "SELECT ty.id, {TYPE_REF_SQL} FROM ticket_types ty
          WHERE ty.trashed = 0 AND ty.id IN (SELECT value FROM json_each(?1))"
    ))?;
    Ok(statement
        .query_map([serde_json::to_string(&ids)?], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn list_ref_sql(row: &str, has_types: bool) -> String {
    if has_types {
        ref_sql(row)
    } else {
        "NULL".to_owned()
    }
}

pub(crate) fn instructions_sql(row: &str) -> String {
    format!(
        "CASE WHEN {row}.type_id IS NOT NULL THEN
           (SELECT NULLIF(COALESCE(
               json_extract(ty.project_instructions, '$.\"' || {row}.project_id || '\"'),
               ty.instructions), '') FROM ticket_types ty
            WHERE ty.id = {row}.type_id AND ty.trashed = 0) END"
    )
}

pub(crate) fn setup(connection: &Connection) -> Result<WorkflowSetup, Error> {
    let (deleted, live): (Vec<_>, Vec<_>) = read_types(connection)?
        .into_iter()
        .partition(|stored| stored.trashed);
    let definitions = definitions::read(connection)?;
    let project_steps = definitions
        .values()
        .filter(|stored| !stored.trashed && definitions::private_statuses(&stored.workflow))
        .map(|stored| {
            let mut steps = stored.workflow.steps.clone();
            definitions::display_defaults(&mut steps);
            (stored.workflow.id.clone(), steps)
        })
        .collect();
    let follows = project::follows(connection, &live)?;
    let mut ticket_types = live
        .into_iter()
        .map(|stored| stored.ticket_type)
        .collect::<Vec<_>>();
    if ticket_types.iter().any(|kind| !kind.took_tags.is_empty()) {
        let winning = tag_conversion::aliases(connection)?;
        for kind in &mut ticket_types {
            kind.took_tags
                .retain(|tag| winning.get(tag) == Some(&kind.id));
        }
    }
    let routes = outcomes::setup_routes(
        connection,
        definitions
            .values()
            .filter(|stored| !stored.trashed)
            .map(|stored| &stored.workflow),
    )?;
    Ok(WorkflowSetup {
        plans_review_once: crate::plan_reviews::REPORTS_CAN_START,
        follows,
        ticket_types,
        workflows: definitions::ordered_live(definitions),
        project_steps,
        routes,
        deleted_ticket_types: deleted
            .into_iter()
            .map(|stored| TicketTypeName {
                id: stored.ticket_type.id,
                name: stored.ticket_type.name,
            })
            .collect(),
    })
}

fn validation(message: impl Into<String>) -> Error {
    Error::TicketType(message.into())
}

fn save_type(
    connection: &Connection,
    types: &mut BTreeMap<String, StoredType>,
    id: Option<&str>,
    entries: &TypeEntries,
    adding: Option<&BTreeSet<String>>,
) -> Result<String, Error> {
    let current = id
        .map(|id| {
            types
                .get(id)
                .filter(|stored| !stored.trashed)
                .ok_or_else(|| validation("that ticket type has been removed"))
        })
        .transpose()?;
    let name = entries
        .name
        .as_deref()
        .map(str::trim)
        .or_else(|| current.map(|stored| stored.ticket_type.name.as_str()))
        .unwrap_or_default();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(validation(
            "give the ticket type a name of 1 to 80 characters on one line",
        ));
    }
    let key = name_key(name);
    if types.values().any(|stored| {
        !stored.trashed
            && Some(stored.ticket_type.id.as_str()) != id
            && name_key(&stored.ticket_type.name) == key
    }) {
        return Err(validation(format!(
            "a ticket type named {name:?} already exists"
        )));
    }
    let mut target = if let Some(current) = current {
        current.clone()
    } else {
        let id = type_id(&key);
        if types.get(&id).is_some_and(|stored| !stored.trashed) {
            return Err(validation(format!(
                "the original name {name:?} already belongs to another ticket type"
            )));
        }
        let position = types
            .values()
            .map(|stored| stored.position)
            .max()
            .unwrap_or_default()
            .saturating_add(1);
        StoredType {
            ticket_type: TicketType {
                id,
                name: name.to_owned(),
                icon: String::new(),
                color: TicketTagColor::Neutral,
                about: String::new(),
                description: String::new(),
                agent_id: None,
                instructions: String::new(),
                workflow_id: None,
                took_tags: Vec::new(),
            },
            key,
            projects: BTreeMap::new(),
            project_instructions: BTreeMap::new(),
            position,
            trashed: false,
        }
    };
    let ticket_type = &mut target.ticket_type;
    ticket_type.name = name.to_owned();
    if let Some(icon) = entries.icon.as_deref() {
        if !icon.is_empty() {
            crate::TicketTagGlyph::new(icon)?;
        }
        ticket_type.icon = icon.to_owned();
    }
    if let Some(color) = entries.color {
        ticket_type.color = color;
    }
    let instructions = match &entries.instructions_in {
        Some(project) => target
            .project_instructions
            .entry(project.clone())
            .or_default(),
        None => &mut ticket_type.instructions,
    };
    for (entry, target) in [
        (&entries.about, &mut ticket_type.about),
        (&entries.description, &mut ticket_type.description),
        (&entries.instructions, instructions),
    ] {
        if let Some(text) = entry {
            if text.len() > 64 * 1024 {
                return Err(validation("ticket type text must be at most 64 KiB"));
            }
            target.clone_from(text);
        }
    }
    if entries.description.is_some() {
        let previous = current.map_or("", |stored| stored.ticket_type.description.as_str());
        let destinations = crate::embedded_attachments::destinations(&ticket_type.description);
        if !destinations.is_empty()
            && !destinations.is_subset(&crate::embedded_attachments::destinations(previous))
        {
            return Err(validation(
                "Remove new attachment links from the starting description. Add attachments after creating the ticket.",
            ));
        }
    }
    if let Some(agent_id) = &entries.agent_id {
        if let Some(id) = agent_id
            && !adding.is_some_and(|adding| adding.contains(id))
            && !crate::agents::exists(connection, id)?
        {
            return Err(validation("that default Agent is unavailable"));
        }
        ticket_type.agent_id.clone_from(agent_id);
    }
    let id = ticket_type.id.clone();
    types.insert(id.clone(), target);
    Ok(id)
}

fn store_type(connection: &Connection, stored: &StoredType) -> Result<(), Error> {
    let ticket_type = &stored.ticket_type;
    connection.prepare_cached(
        "INSERT INTO ticket_types
            (id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, workflow_id, took_tags, projects, project_instructions)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, about=excluded.about, icon=excluded.icon,
             color=excluded.color, position=excluded.position, description=excluded.description,
             agent_id=excluded.agent_id, instructions=excluded.instructions, trashed=excluded.trashed,
             workflow_id=excluded.workflow_id, took_tags=excluded.took_tags, projects=excluded.projects,
             project_instructions=excluded.project_instructions"
    )?.execute(params![
        ticket_type.id, stored.key, ticket_type.name, ticket_type.about, ticket_type.icon,
        ticket_type.color.as_str(), stored.position, ticket_type.description, ticket_type.agent_id,
        ticket_type.instructions, stored.trashed, ticket_type.workflow_id, serde_json::to_string(&ticket_type.took_tags)?, serde_json::to_string(&stored.projects)?, serde_json::to_string(&stored.project_instructions)?,
    ])?;
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
struct TypeWrite {
    before: Option<StoredType>,
    after: StoredType,
}

#[derive(Clone, Serialize, Deserialize)]
struct Assignment {
    id: String,
    reference: String,
    chosen: Option<String>,
    #[serde(default)]
    type_tag: Option<String>,
    type_history: Option<i64>,
    status_history: Option<i64>,
    #[serde(default)]
    project_history: Option<i64>,
    #[serde(default)]
    position: Option<placement::Position>,
}

fn assignment(row: &Row<'_>) -> rusqlite::Result<Assignment> {
    Ok(Assignment {
        id: row.get(0)?,
        reference: row.get(1)?,
        chosen: row.get(2)?,
        type_history: row.get(3)?,
        status_history: row.get(4)?,
        project_history: row.get(5)?,
        position: Some(placement::Position {
            project: row.get(6)?,
            type_id: row.get(7)?,
            kind: row.get::<_, String>(8)?.parse().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    8,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
            step: row.get(9)?,
        }),
        type_tag: row.get(10)?,
    })
}

const ASSIGNMENT_COLUMNS: &str = "t.id, t.reference, t.chosen_type,
    (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'type'),
    (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'status'),
    (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'project'),
    t.project_id, t.type_id, t.status, t.project_status_id, t.type_tag";

fn assigned(connection: &Connection, id: &str) -> Result<Vec<Assignment>, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT {ASSIGNMENT_COLUMNS} FROM tickets t WHERE t.chosen_type = ?1 ORDER BY t.id"
        ))?
        .query_map([id], assignment)?
        .collect::<Result<_, _>>()?)
}

fn ticket_assignment(connection: &Connection, id: &str) -> Result<Assignment, Error> {
    Ok(connection
        .prepare_cached(&format!(
            "SELECT {ASSIGNMENT_COLUMNS} FROM tickets t WHERE t.id = ?1"
        ))?
        .query_row([id], assignment)?)
}

type PausedAutomations = Vec<(String, crate::AutomationDefinition)>;

pub(crate) struct SetupPlan {
    pub(crate) preview: SetupPreview,
    types: Vec<TypeWrite>,
    tickets: Vec<placement::Move>,
    fields: Vec<FieldPlacement>,
    paused: PausedAutomations,
    workflows: Vec<WorkflowWrite>,
    projects: Vec<project::Write>,
    copy_bases: Vec<definitions::StoredWorkflow>,
    converted_tickets: Vec<String>,
    kept_tags: Vec<String>,
    turn_back: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct FieldPlacement {
    id: String,
    before: Vec<String>,
    after: Vec<String>,
}

fn editable_type<'a>(
    types: &'a mut BTreeMap<String, StoredType>,
    ticket_type: &str,
) -> Result<&'a mut StoredType, Error> {
    let key = name_key(ticket_type);
    let mut candidates = types.values_mut().filter(|stored| {
        !stored.trashed
            && (stored.ticket_type.id == ticket_type || name_key(&stored.ticket_type.name) == key)
    });
    let target = candidates
        .next()
        .ok_or_else(|| validation("that ticket type is no longer available"))?;
    if candidates.next().is_some() {
        return Err(validation("more than one ticket type has this name"));
    }
    Ok(target)
}

fn apply_copy_edits(
    workflows: &mut BTreeMap<String, definitions::StoredWorkflow>,
    workflow: &str,
    source: &str,
    edits: &[ProjectWorkflowEdit],
    seed: &str,
) -> Result<(), Error> {
    if edits.len() > 50 {
        return Err(validation("supply at most 50 edits to the copied Workflow"));
    }
    let step_id = |source: &str| definitions::copy_step_id(workflow, source);
    let copy_seed = format!("{workflow}:{seed}");
    let source_steps = &definitions::live(workflows, source)?.workflow.steps;
    let mut step_ids = source_steps
        .iter()
        .map(|step| (step.id.clone(), step_id(&step.id)))
        .collect::<BTreeMap<_, _>>();
    for edit in edits {
        if let ProjectWorkflowEdit::SaveStep { id: Some(id), .. } = edit {
            step_ids.entry(id.clone()).or_insert_with(|| step_id(id));
        }
    }
    for (index, edit) in edits.iter().enumerate() {
        match edit {
            ProjectWorkflowEdit::Rename { name } => {
                definitions::save(
                    workflows,
                    Some(workflow),
                    None,
                    Some(name),
                    None,
                    seed,
                    index,
                )?;
            }
            ProjectWorkflowEdit::SaveStep { id, entries } => {
                let copied = id.as_deref().map(step_id);
                let id = definitions::id_for(copied.as_deref(), &copy_seed, index, "step")?;
                let mut entries = entries.clone();
                if let Some(outcomes) = &mut entries.outcomes {
                    for outcome in outcomes {
                        if !outcomes::map_copy_outcome(outcome, &id, &step_ids) {
                            return Err(validation(
                                "choose an outcome destination in this Workflow",
                            ));
                        }
                    }
                }
                definitions::save_step(
                    workflows,
                    workflow,
                    Some(&id),
                    &entries,
                    &copy_seed,
                    index,
                )?;
            }
            ProjectWorkflowEdit::DeleteStep { id } => {
                definitions::delete_step(workflows, &step_id(id))?;
            }
            ProjectWorkflowEdit::OrderSteps { steps } => {
                let steps = steps.iter().map(|id| step_id(id)).collect::<Vec<_>>();
                definitions::order_steps(workflows, workflow, &steps)?;
            }
        }
    }
    Ok(())
}

fn plan_setup(connection: &Connection, request: &SetupRequest) -> Result<SetupPlan, Error> {
    plan_setup_in(connection, request, None)
}

struct TemplateSetup<'a> {
    project: Option<&'a str>,
    /// The Agents the template adds first, which a type may name already.
    agents: &'a BTreeSet<String>,
}

pub(crate) fn plan_template_setup(
    connection: &Connection,
    request: &SetupRequest,
    project: Option<&str>,
    agents: &BTreeSet<String>,
) -> Result<SetupPlan, Error> {
    plan_setup_in(connection, request, Some(TemplateSetup { project, agents }))
}

fn plan_setup_in(
    connection: &Connection,
    request: &SetupRequest,
    template: Option<TemplateSetup<'_>>,
) -> Result<SetupPlan, Error> {
    if request.changes.is_empty() || (template.is_none() && request.changes.len() > 100) {
        return Err(validation("supply 1 to 100 setup changes"));
    }
    let before: BTreeMap<_, _> = read_types(connection)?
        .into_iter()
        .map(|kind| (kind.ticket_type.id.clone(), kind))
        .collect();
    let mut after = before.clone();
    let before_workflows = definitions::read(connection)?;
    let mut after_workflows = before_workflows.clone();
    let old_projects = project::policies(connection)?;
    let mut new_projects = old_projects.clone();
    let mut copy_bases = Vec::new();
    let seed = request
        .basis
        .as_deref()
        .and_then(|basis| basis.split_once('.'))
        .and_then(|(seed, _)| Uuid::parse_str(seed).ok())
        .unwrap_or_else(Uuid::new_v4)
        .to_string();
    let mut changed = HashSet::new();
    let mut field_requests = BTreeMap::new();
    let mut conversion = None;
    let mut turn_back = None;
    for (index, change) in request.changes.iter().enumerate() {
        let id = match change {
            SetupChange::SaveType { id, entries } => {
                let adding = template.as_ref().map(|template| template.agents);
                save_type(connection, &mut after, id.as_deref(), entries, adding)?
            }
            SetupChange::TakeTags { choices } => {
                if request.changes.len() != 1 {
                    return Err(validation(
                        "review Type tag conversion as a separate setup change",
                    ));
                }
                let planned = tag_conversion::plan(connection, &mut after, choices)?;
                changed.extend(
                    after
                        .iter()
                        .filter(|(id, kind)| before.get(*id) != Some(*kind))
                        .map(|(id, _)| id.clone()),
                );
                conversion = Some(planned);
                continue;
            }
            SetupChange::DeleteType { id } | SetupChange::TurnTypeBackIntoTag { id } => {
                let stored = after
                    .get_mut(id)
                    .filter(|kind| !kind.trashed)
                    .ok_or_else(|| validation("that ticket type has been removed"))?;
                if matches!(change, SetupChange::TurnTypeBackIntoTag { .. }) {
                    if request.changes.len() != 1 {
                        return Err(validation(
                            "turn a type back into a tag as a separate setup change",
                        ));
                    }
                    let winning = tag_conversion::aliases(connection)?;
                    let mut released = stored.ticket_type.clone();
                    released
                        .took_tags
                        .retain(|tag| winning.get(tag) == Some(id));
                    turn_back = Some(
                        tag_conversion::turn_back_tag(&released)
                            .ok_or_else(|| {
                                validation("that ticket type has no current original tag")
                            })?
                            .to_owned(),
                    );
                    stored.trashed = true;
                    // An offline competing claim must not silently retake a tag
                    // that the person deliberately brought back.
                    for (other_id, other) in after.iter_mut().filter(|(_, kind)| !kind.trashed) {
                        let count = other.ticket_type.took_tags.len();
                        other
                            .ticket_type
                            .took_tags
                            .retain(|tag| !released.took_tags.contains(tag));
                        if other.ticket_type.took_tags.len() != count {
                            changed.insert(other_id.clone());
                        }
                    }
                } else {
                    stored.trashed = true;
                }
                id.clone()
            }
            SetupChange::SetTypeFields { id, field_ids } => {
                if field_requests.insert(id, field_ids).is_some() {
                    return Err(validation(
                        "change each type's fields once per setup request",
                    ));
                }
                continue;
            }
            SetupChange::SaveWorkflow {
                id,
                from,
                name,
                about,
            } => {
                definitions::save_scoped(
                    &mut after_workflows,
                    (
                        id.as_deref(),
                        template.as_ref().and_then(|scope| scope.project),
                    ),
                    from.as_deref(),
                    name.as_deref(),
                    about.as_deref(),
                    &seed,
                    index,
                )?;
                continue;
            }
            SetupChange::Follow {
                ticket_type,
                workflow,
            } => {
                if let Some(workflow) = workflow.as_deref().filter(|id| *id != EVERYDAY)
                    && definitions::live(&after_workflows, workflow)?
                        .workflow
                        .project_id
                        .is_some()
                {
                    return Err(validation(
                        "choose a Workspace Workflow for the Workspace type",
                    ));
                }
                let target = editable_type(&mut after, ticket_type)?;
                target.ticket_type.workflow_id = workflow.clone().filter(|id| id != EVERYDAY);
                changed.insert(target.ticket_type.id.clone());
                continue;
            }
            SetupChange::FollowInProject {
                project,
                ticket_type,
                choice,
            } => {
                let policy = project::active(&mut new_projects, project)?;
                if let Some(choice) = choice {
                    match choice {
                        ProjectTypeChoice::Own
                            if policy.source() == crate::ProjectStatusSource::Workspace =>
                        {
                            return Err(validation(
                                "this Project does not have its own or built-in statuses",
                            ));
                        }
                        ProjectTypeChoice::Workflow { id } => {
                            let workflow = &definitions::live(&after_workflows, id)?.workflow;
                            if workflow
                                .project_id
                                .as_deref()
                                .is_some_and(|owner| owner != project)
                            {
                                return Err(validation(
                                    "choose a Workflow available to this Project",
                                ));
                            }
                            if id != EVERYDAY
                                && (!workflow
                                    .steps
                                    .iter()
                                    .any(|step| step.kind == crate::Status::Done)
                                    || !workflow
                                        .steps
                                        .iter()
                                        .any(|step| definitions::is_open(step.kind)))
                            {
                                return Err(validation(
                                    "a Workflow needs a Done status and an open start",
                                ));
                            }
                        }
                        ProjectTypeChoice::Own => {}
                    }
                }
                let target = editable_type(&mut after, ticket_type)?;
                match choice {
                    Some(choice) => target
                        .projects
                        .insert(project.clone(), choice.as_stored().into()),
                    None => target.projects.remove(project),
                };
                changed.insert(target.ticket_type.id.clone());
                continue;
            }
            SetupChange::CopyProjectWorkflow {
                project,
                workflow,
                edits,
            } => {
                project::active(&mut new_projects, project)?;
                let id = definitions::project_copy(&mut after_workflows, project, workflow)?;
                copy_bases.push(definitions::live(&after_workflows, &id)?.clone());
                apply_copy_edits(&mut after_workflows, &id, workflow, edits, &seed)?;
                let copy = &definitions::live(&after_workflows, &id)?.workflow;
                if !copy
                    .steps
                    .iter()
                    .any(|step| step.kind == crate::Status::Done)
                    || !copy
                        .steps
                        .iter()
                        .any(|step| definitions::is_open(step.kind))
                {
                    return Err(validation(
                        "a Workflow needs a Done status and an open start",
                    ));
                }
                for stored in after.values_mut().filter(|stored| !stored.trashed) {
                    if stored.projects.get(project) == Some(workflow) {
                        stored.projects.insert(project.clone(), id.clone());
                        changed.insert(stored.ticket_type.id.clone());
                    }
                }
                continue;
            }
            SetupChange::RestoreWorkspaceWorkflow { project, workflow } => {
                project::active(&mut new_projects, project)?;
                let id = project::copy_id(project, workflow);
                let copy = after_workflows
                    .get_mut(&id)
                    .filter(|stored| !stored.trashed)
                    .ok_or_else(|| {
                        validation("that Project Workflow copy is no longer available")
                    })?;
                copy.trashed = true;
                copy.workflow.steps.clear();
                for stored in after.values_mut().filter(|stored| !stored.trashed) {
                    if stored.projects.get(project) == Some(&id) {
                        if stored.ticket_type.workflow_id.as_ref() == Some(workflow) {
                            stored.projects.remove(project);
                        } else {
                            stored.projects.insert(project.clone(), workflow.clone());
                        }
                        changed.insert(stored.ticket_type.id.clone());
                    }
                }
                continue;
            }
            SetupChange::UseWorkspaceWorkflows { project } => {
                let policy = project::active(&mut new_projects, project)?;
                policy.source = Some("workspace".into());
                policy.change = None;
                policy.typed = false;
                continue;
            }
            SetupChange::DeleteWorkflow { id, types_follow } => {
                if id == EVERYDAY {
                    return Err(validation("Everyday cannot be deleted"));
                }
                let replacement = types_follow.clone().filter(|other| other != EVERYDAY);
                if let Some(other) = &replacement {
                    if other == id {
                        return Err(validation("choose another Workflow for these types"));
                    }
                    definitions::live(&after_workflows, other)?;
                }
                let workflow = after_workflows
                    .get_mut(id)
                    .filter(|stored| {
                        !stored.trashed && !definitions::private_statuses(&stored.workflow)
                    })
                    .ok_or_else(|| validation("that Workflow is no longer available"))?;
                workflow.trashed = true;
                workflow.workflow.steps.clear();
                for stored in after.values_mut().filter(|stored| {
                    !stored.trashed && stored.ticket_type.workflow_id.as_ref() == Some(id)
                }) {
                    stored.ticket_type.workflow_id.clone_from(&replacement);
                    changed.insert(stored.ticket_type.id.clone());
                }
                continue;
            }
            SetupChange::SaveStep {
                workflow,
                id,
                entries,
            } => {
                definitions::save_step(
                    &mut after_workflows,
                    workflow,
                    id.as_deref(),
                    entries,
                    &seed,
                    index,
                )?;
                continue;
            }
            SetupChange::DeleteStep { id } => {
                definitions::delete_step(&mut after_workflows, id)?;
                continue;
            }
            SetupChange::OrderSteps { workflow, steps } => {
                definitions::order_steps(&mut after_workflows, workflow, steps)?;
                continue;
            }
        };
        if !changed.insert(id) {
            return Err(validation("change each ticket type once per setup request"));
        }
    }
    let fields = plan_fields(connection, &after, field_requests)?;
    let mut workflow_writes = Vec::new();
    for (id, next) in &after_workflows {
        let previous = before_workflows.get(id);
        if previous == Some(next) {
            continue;
        }
        outcomes::validate_targets(previous, next)?;
        let had_done = previous.is_some_and(|stored| {
            stored
                .workflow
                .steps
                .iter()
                .any(|step| step.kind == crate::Status::Done)
        });
        let has_done = next
            .workflow
            .steps
            .iter()
            .any(|step| step.kind == crate::Status::Done);
        if !next.trashed && had_done && !has_done {
            return Err(validation(format!(
                "{:?} needs a Done status",
                next.workflow.name
            )));
        }
        workflow_writes.push(WorkflowWrite {
            before: previous.cloned(),
            after: next.clone(),
        });
    }
    for ticket_type in after.values().filter(|stored| !stored.trashed) {
        if let Some(id) = &ticket_type.ticket_type.workflow_id
            && (before
                .get(&ticket_type.ticket_type.id)
                .is_none_or(|old| old.ticket_type.workflow_id.as_ref() != Some(id))
                || before_workflows.get(id) != after_workflows.get(id))
        {
            let workflow = &definitions::live(&after_workflows, id)?.workflow;
            if !workflow
                .steps
                .iter()
                .any(|step| step.kind == crate::Status::Done)
                || !workflow
                    .steps
                    .iter()
                    .any(|step| definitions::is_open(step.kind))
            {
                return Err(validation(format!(
                    "{:?} needs a Done status and an open start before a type can follow it",
                    workflow.name
                )));
            }
        }
    }
    let moves = if let Some(conversion) = &conversion {
        placement::plan_tag_conversion(
            connection,
            &conversion.replacements,
            &after_workflows,
            &after,
            &new_projects,
        )?
    } else {
        placement::plan_setup(
            connection,
            &before_workflows,
            &after_workflows,
            &before,
            &after,
            &old_projects,
            &new_projects,
        )?
    };
    let projects: Vec<_> = new_projects
        .into_iter()
        .filter_map(|(id, after)| {
            let before = old_projects.get(&id)?;
            (before != &after).then(|| project::Write {
                id,
                before: before.clone(),
                after,
            })
        })
        .collect();
    let mut types = Vec::new();
    for (id, next) in after {
        if !changed.contains(&id) {
            continue;
        }
        let previous = before.get(&id);
        if previous == Some(&next) {
            continue;
        }
        types.push(TypeWrite {
            before: previous.cloned(),
            after: next,
        });
    }
    let mut pausing = std::collections::BTreeSet::new();
    for change in &workflow_writes {
        if let Some(before) = &change.before {
            for removed in before.workflow.steps.iter().filter(|step| {
                !change
                    .after
                    .workflow
                    .steps
                    .iter()
                    .any(|remaining| remaining.id == step.id)
            }) {
                pausing.extend(crate::automations::enabled_using_status(
                    connection,
                    &removed.id,
                )?);
            }
        }
    }
    let removed_types = types
        .iter()
        .filter(|change| change.after.trashed)
        .map(|change| change.after.ticket_type.id.as_str())
        .collect::<HashSet<_>>();
    let type_automations = crate::automations::enabled_using_types(connection, &removed_types)?;
    let affected_automations =
        (!type_automations.is_empty()).then(|| count(type_automations.len()));
    let automations_paused = count(pausing.len());
    let mut paused = BTreeMap::from_iter(type_automations);
    for id in pausing {
        if let std::collections::btree_map::Entry::Vacant(entry) = paused.entry(id) {
            let definition = crate::automations::load_definition(connection, entry.key())?;
            entry.insert(definition);
        }
    }
    let paused = paused.into_iter().collect::<PausedAutomations>();
    let first = before.values().all(|stored| stored.trashed)
        && types.iter().any(|change| !change.after.trashed);
    let first_workflow = before_workflows
        .values()
        .all(|stored| stored.workflow.id == EVERYDAY || stored.trashed)
        && workflow_writes
            .iter()
            .any(|written| written.after.workflow.id != EVERYDAY && !written.after.trashed);
    let (older_devices, inactive_devices) = if first_workflow {
        crate::sync::setup::named_workflow_compatibility_devices(connection)?
    } else if first || conversion.is_some() {
        crate::sync::setup::workflow_compatibility_devices(connection)?
    } else {
        (Vec::new(), Vec::new())
    };
    let requires_review = conversion.is_some()
        || types.iter().any(|change| change.after.trashed)
        || workflow_writes.iter().any(|change| change.after.trashed)
        || !moves.groups.is_empty()
        || !older_devices.is_empty()
        || !inactive_devices.is_empty();
    let reviewed = serde_json::to_vec(&(
        &types,
        &moves.tickets,
        &moves.groups,
        &fields,
        &workflow_writes,
        &projects,
        &copy_bases,
        &paused,
        &older_devices,
        &inactive_devices,
        conversion
            .as_ref()
            .map(|plan| (&plan.preview, &plan.basis_members)),
        &turn_back,
    ))?;
    let kept_tags = conversion
        .as_ref()
        .map_or_else(Vec::new, |plan| plan.kept.clone());
    Ok(SetupPlan {
        preview: SetupPreview {
            basis: format!("{seed}.{:x}", Sha256::digest(reviewed)),
            affected_tickets: count(conversion.as_ref().map_or(
                moves.tickets.iter().filter(|ticket| !ticket.copied).count(),
                |plan| plan.affected.len(),
            )),
            affected_automations,
            older_devices,
            inactive_devices,
            requires_review,
            mappings: moves.groups,
            automations_paused,
            tag_conversion: conversion.as_ref().map(|plan| plan.preview.clone()),
        },
        types,
        tickets: moves.tickets,
        fields,
        paused,
        workflows: workflow_writes,
        projects,
        copy_bases,
        converted_tickets: conversion
            .map_or_else(Vec::new, |plan| plan.affected.into_iter().collect()),
        kept_tags,
        turn_back,
    })
}

fn plan_fields(
    connection: &Connection,
    types: &BTreeMap<String, StoredType>,
    requests: BTreeMap<&String, &Vec<String>>,
) -> Result<Vec<FieldPlacement>, Error> {
    if requests.is_empty() {
        return Ok(Vec::new());
    }
    let mut placements = crate::fields::workspace_type_placements(connection)?
        .into_iter()
        .map(|(id, types)| {
            (
                id.clone(),
                FieldPlacement {
                    id,
                    before: types.clone(),
                    after: types,
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    let aliases = tag_conversion::aliases(connection)?;
    for (type_id, fields) in requests {
        if types.get(type_id).is_none_or(|stored| stored.trashed) {
            return Err(validation("that ticket type has been removed"));
        }
        if fields.iter().any(|id| !placements.contains_key(id)) {
            return Err(validation(
                "one of the selected Workspace fields is no longer available",
            ));
        }
        let fields: HashSet<_> = fields.iter().collect();
        for (id, placement) in &mut placements {
            let names_type =
                |value: &String| value == type_id || aliases.get(value) == Some(type_id);
            let currently_has = placement.after.iter().any(names_type);
            match (currently_has, fields.contains(id)) {
                (false, true) => placement.after.push(type_id.clone()),
                (true, false) => placement.after.retain(|value| !names_type(value)),
                _ => continue,
            }
            placement.after.sort();
        }
    }
    Ok(placements
        .into_values()
        .filter(|placement| placement.before != placement.after)
        .collect())
}

fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

pub(crate) fn record_type_change(
    connection: &Connection,
    ticket_id: &str,
    from: Option<&str>,
    to: Option<&str>,
    agent: Option<&str>,
) -> Result<(), Error> {
    if from != to {
        history::record(
            connection,
            ticket_id,
            "type",
            from.unwrap_or_default(),
            to.unwrap_or_default(),
            agent,
        )?;
    }
    Ok(())
}

fn set_assignment(
    connection: &Connection,
    id: &str,
    before: Option<&str>,
    next: Option<&str>,
    agent: Option<&str>,
) -> Result<bool, Error> {
    let assignment = ticket_assignment(connection, id)?;
    if before == next && assignment.type_tag.is_none() {
        return Ok(false);
    }
    let previous = assignment
        .position
        .as_ref()
        .ok_or_else(|| validation("that ticket has no status"))?;
    let proposed = next.map(str::to_owned);
    let moved = placement::plan_home(
        connection,
        assignment.clone(),
        previous.project.clone(),
        proposed.clone(),
        proposed.clone(),
        None,
        None,
    )?;
    // Another type can mean another workflow, and so leave a person's review.
    if moved.as_ref().is_some_and(|move_| {
        move_.destination.type_id != previous.type_id || move_.destination.step != previous.step
    }) {
        outcomes::guard_review(connection, id, &assignment.reference, agent)?;
    }
    let (destination, source) = moved
        .as_ref()
        .map_or((previous, previous.step.as_deref()), |move_| {
            (&move_.destination, move_.source_status.as_deref())
        });
    if destination.kind != previous.kind {
        let ticket = crate::read_ticket(connection, &assignment.reference)?;
        crate::source::guard_change(connection, &ticket, None, None, destination.kind)?;
    }
    placement::write(
        connection,
        &assignment,
        next,
        None,
        destination,
        source,
        agent,
    )?;
    Ok(true)
}

pub(crate) fn change_assignment_by_tag(
    connection: &Connection,
    id: &str,
    name: &str,
    add: bool,
    agent: Option<&str>,
) -> Result<bool, Error> {
    let Some(alias) = tag_conversion::alias(connection, name)? else {
        return Ok(false);
    };
    let (before, effective): (Option<String>, Option<String>) = connection
        .prepare_cached("SELECT chosen_type, type_id FROM tickets WHERE id = ?1")?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    if (add && effective.as_ref() != Some(&alias)) || (!add && effective.as_ref() == Some(&alias)) {
        set_assignment(
            connection,
            id,
            before.as_deref(),
            add.then_some(alias.as_str()),
            agent,
        )?;
    }
    Ok(true)
}

pub(crate) fn alias_matches_ticket(
    connection: &Connection,
    id: &str,
    tag: &str,
) -> Result<bool, Error> {
    let Some(alias) = tag_conversion::alias(connection, tag)? else {
        return Ok(false);
    };
    Ok(connection
        .prepare_cached("SELECT type_id IS ?2 FROM tickets WHERE id = ?1")?
        .query_row(params![id, alias], |row| row.get(0))?)
}

pub(crate) fn clear_type_in_tag_group(
    connection: &Connection,
    id: &str,
    group: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let (chosen, effective): (Option<String>, Option<String>) = connection
        .prepare_cached("SELECT chosen_type, type_id FROM tickets WHERE id = ?1")?
        .query_row([id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let Some(effective) = effective else {
        return Ok(());
    };
    let aliases = tag_conversion::aliases(connection)?;
    let tags = connection
        .prepare_cached("SELECT tag_name FROM ticket_tag_definitions WHERE group_id = ?1")?
        .query_map([group], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if tags.iter().any(|tag| aliases.get(tag) == Some(&effective)) {
        set_assignment(connection, id, chosen.as_deref(), None, agent)?;
    }
    Ok(())
}

pub(crate) fn preserve_type_before_group_tag(
    connection: &Connection,
    id: &str,
    group: &str,
    agent: Option<&str>,
) -> Result<(), Error> {
    let converted: Option<(Option<String>, Option<String>)> = connection
        .prepare_cached(
            "SELECT t.chosen_type, t.type_id FROM tickets t
         WHERE t.id = ?1 AND t.type_tag IN (
            SELECT tag_name FROM ticket_tag_definitions WHERE group_id = ?2
         )",
        )?
        .query_row(params![id, group], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    if let Some((before, effective)) = converted {
        set_assignment(
            connection,
            id,
            before.as_deref(),
            effective.as_deref(),
            agent,
        )?;
    } else {
        let stale: Option<String> = connection
            .prepare_cached(
                "SELECT t.chosen_type FROM tickets t, ticket_tag_groups g
             WHERE t.id = ?1 AND g.id = ?2 AND g.name_key = 'type'
               AND t.type_id IS NULL AND t.chosen_type IS NOT NULL",
            )?
            .query_row(params![id, group], |row| row.get(0))
            .optional()?;
        if let Some(stale) = stale {
            set_assignment(connection, id, Some(&stale), None, agent)?;
        }
    }
    Ok(())
}

pub(crate) fn apply_type_defaults(
    connection: &Connection,
    type_name: &str,
    created: &Ticket,
    patch: &mut TicketPatch,
) -> Result<(), Error> {
    let ticket_type = resolve(connection, type_name)?;
    if patch.status.is_none() && patch.project_status.is_none() {
        let project = patch.project_id.as_ref().unwrap_or(&created.project_id);
        let owner =
            crate::statuses::owner_for_type(connection, project.as_deref(), Some(&ticket_type.id))?;
        // A named Workflow has a start, whether it is the type's own, a Project's
        // copy of it or its choice. Kept and built-in statuses have none.
        if let Some(workflow) =
            owner.filter(|owner| owner != "\0" && Some(owner) != project.as_ref())
        {
            let steps = placement::owner_steps(connection, Some(&workflow))?;
            if let Some(start) = placement::start(&steps) {
                patch.status = Some(start.kind);
                patch.project_status = Some(start.id.clone());
            }
        }
    }
    if patch.body.as_deref().unwrap_or(&created.body).is_empty()
        && !ticket_type.description.is_empty()
    {
        patch.body = Some(ticket_type.description);
    }
    if patch.assigned_agent.is_none()
        && created.assigned_agent.is_none()
        && let Some(agent_id) = ticket_type.agent_id
        && crate::agents::exists(connection, &agent_id)?
    {
        patch.assigned_agent = Some(Some(agent_id));
    }
    Ok(())
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowRef {
    pub id: String,
    pub name: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketPlace {
    pub workflow: WorkflowRef,
    pub step: WorkflowStep,
    pub ticket_type: Option<TicketTypeRef>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visit: Option<WorkflowVisit>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ways: Vec<WorkflowWay>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returns_to: Option<StatusChoice>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub returns_instead: bool,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_basis: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_decision: Option<WorkflowResultOrigin>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<crate::PlaceCheck>,
}

/// The named results a step of this ticket's Workflow has.
pub(crate) fn ways_at(
    connection: &Connection,
    ticket: &Ticket,
    step: &str,
) -> Result<Vec<WorkflowWay>, Error> {
    let owner = crate::statuses::owner_for_type(
        connection,
        ticket.project_id.as_deref(),
        ticket.ticket_type.as_ref().map(|type_| type_.id.as_str()),
    )?;
    let steps = placement::owner_steps(connection, owner.as_deref())?;
    match steps.iter().find(|candidate| candidate.id == step) {
        Some(from) => outcomes::ways(connection, owner.as_deref(), &steps, from),
        None => Ok(Vec::new()),
    }
}

pub(crate) fn ticket_place(
    connection: &Connection,
    ticket: &Ticket,
) -> Result<Option<TicketPlace>, Error> {
    let shown = ticket.project_status.as_ref();
    let configured = if let Some(shown) = shown {
        shown.id == crate::statuses::NEEDS_INFO_STATUS_ID
            || outcomes::has_outcomes(connection, &shown.id)?
            || connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_steps WHERE status_id = ?1 AND who IS NOT NULL)",
                [&shown.id],
                |row| row.get::<_, bool>(0),
            )?
    } else {
        false
    };
    let latest_decision = outcomes::latest_decision_for_ticket(connection, ticket)?;
    if !configured && ticket.ticket_type.is_none() && latest_decision.is_none() {
        return Ok(None);
    }
    let owner = crate::statuses::owner_for_type(
        connection,
        ticket.project_id.as_deref(),
        ticket.ticket_type.as_ref().map(|type_| type_.id.as_str()),
    )?;
    let id = owner.as_deref().unwrap_or(EVERYDAY);
    let name: Option<String> = connection
        .prepare_cached("SELECT name FROM workflows WHERE id = ?1 AND trashed = 0")?
        .query_row([id], |row| row.get(0))
        .optional()?;
    if name.is_none() && !configured && latest_decision.is_none() {
        return Ok(None);
    }
    let name = name
        .or_else(|| (id == EVERYDAY).then(|| "Everyday".to_owned()))
        .unwrap_or_else(|| "Project statuses".into());
    let mut steps = placement::owner_steps(connection, owner.as_deref())?;
    if steps.is_empty() {
        steps = definitions::virtual_steps();
    }
    definitions::display_defaults(&mut steps);
    let waiting = shown.is_some_and(|shown| shown.id == crate::statuses::NEEDS_INFO_STATUS_ID);
    let step = if waiting {
        outcomes::needs_info()
    } else {
        shown
            .and_then(|shown| {
                steps
                    .iter()
                    .find(|step| step.id == shown.id && step.kind == ticket.status)
            })
            .or_else(|| placement::step_for_kind(&steps, ticket.status))
            .cloned()
            .unwrap_or_else(|| WorkflowStep {
                id: definitions::builtin_id(ticket.status),
                name: ticket.status.to_string(),
                kind: ticket.status,
                color: TicketTagColor::Neutral,
                default: true,
                start: false,
                outcomes: Vec::new(),
                only_outcomes: false,
                always_asks: false,
                about: String::new(),
                who: None,
                says: String::new(),
            })
    };
    let visit = outcomes::visit(connection, ticket)?;
    let ways = outcomes::ways(connection, owner.as_deref(), &steps, &step)?;
    let (returns_to, returns_instead) = if waiting {
        outcomes::waiting_return(connection, ticket, &visit, id, &steps)?
            .map_or((None, false), |(target, instead)| (Some(target), instead))
    } else if step.person_reviews()
        && !step.outcomes.is_empty()
        && !ways.iter().any(|way| way.way == OutcomeWay::Back)
    {
        (Some(back_fallback(&steps)), false)
    } else {
        (None, false)
    };
    let decision_basis = if let Some(returns_to) = &returns_to {
        Some(outcomes::decision_basis(&(
            id,
            &step.id,
            &returns_to.id,
            returns_to.kind,
            returns_instead,
        ))?)
    } else if step.person_reviews() && !step.outcomes.is_empty() {
        let fallback = back_fallback(&steps);
        Some(outcomes::decision_basis(&(
            id,
            &step.id,
            &fallback.id,
            fallback.kind,
        ))?)
    } else {
        None
    };
    let last_decision = outcomes::latest_decision(connection, &ticket.id, &visit)?;
    let check = crate::workflow_runs::check_of_visit(connection, &ticket.id, &visit.id)?;
    Ok(Some(TicketPlace {
        workflow: WorkflowRef {
            id: id.into(),
            name,
        },
        step,
        ticket_type: ticket.ticket_type.clone(),
        visit: Some(visit),
        ways,
        returns_to,
        returns_instead,
        decision_basis,
        last_decision,
        check,
    }))
}

/// The owner and steps of the workflow the ticket follows.
pub(crate) fn ticket_steps(
    connection: &Connection,
    ticket: &Ticket,
) -> Result<(Option<String>, Vec<WorkflowStep>), Error> {
    let owner = crate::statuses::owner_for_type(
        connection,
        ticket.project_id.as_deref(),
        ticket.ticket_type.as_ref().map(|type_| type_.id.as_str()),
    )?;
    let steps = placement::owner_steps(connection, owner.as_deref())?;
    Ok((owner, steps))
}

pub(super) fn back_fallback(steps: &[WorkflowStep]) -> StatusChoice {
    placement::step_for_kind(steps, crate::Status::InProgress)
        .map(StatusChoice::from)
        .unwrap_or_else(|| placement::virtual_choice(crate::Status::InProgress))
}

pub(crate) fn target_type(
    connection: &Connection,
    stored_type_id: Option<&str>,
    patch: &TicketPatch,
) -> Result<Option<String>, Error> {
    match &patch.ticket_type {
        Some(choice) => Ok(choice
            .as_deref()
            .map(|name| resolve(connection, name))
            .transpose()?
            .map(|ticket_type| ticket_type.id)),
        None => Ok(stored_type_id.map(str::to_owned)),
    }
}

pub(crate) fn change_home(
    connection: &Connection,
    ticket: &Ticket,
    patch: &TicketPatch,
    type_id: Option<String>,
    requested: Option<(crate::Status, Option<&str>)>,
) -> Result<Option<bool>, Error> {
    let project = patch.project_id.as_ref().unwrap_or(&ticket.project_id);
    let before = ticket_assignment(connection, &ticket.id)?;
    let raw = before.type_tag.clone();
    let previous_choice = before.chosen.clone();
    let chosen = if patch.ticket_type.is_some() {
        type_id.clone()
    } else {
        before.chosen.clone()
    };
    let Some(moved) = placement::plan_home(
        connection,
        before,
        project.clone(),
        chosen,
        type_id,
        requested,
        None,
    )?
    else {
        if patch.ticket_type.is_some() && raw.is_some() {
            set_assignment(
                connection,
                &ticket.id,
                previous_choice.as_deref(),
                previous_choice.as_deref(),
                patch.editing_agent.as_deref(),
            )?;
            return Ok(Some(false));
        }
        return Ok(None);
    };
    crate::source::guard_change(connection, ticket, None, None, moved.destination.kind)?;
    let changed = moved.before.position.as_ref().is_some_and(|before| {
        before.kind != moved.destination.kind
            || (before.step != moved.destination.step
                && moved.source_status != moved.destination.step)
    });
    placement::write(
        connection,
        &moved.before,
        moved.chosen.as_deref(),
        if patch.ticket_type.is_some() {
            None
        } else {
            raw.as_deref()
        },
        &moved.destination,
        moved.source_status.as_deref(),
        patch.editing_agent.as_deref(),
    )?;
    Ok(Some(changed))
}

#[derive(Serialize, Deserialize)]
struct AssignmentWrite {
    before: Assignment,
    after: Assignment,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Undo {
    Setup {
        types: Vec<TypeWrite>,
        tickets: Vec<AssignmentWrite>,
        fields: Vec<FieldPlacement>,
        #[serde(default)]
        paused: PausedAutomations,
        #[serde(default)]
        workflows: Vec<WorkflowWrite>,
        #[serde(default)]
        projects: Vec<project::Write>,
        #[serde(default)]
        converted_tickets: Vec<String>,
        #[serde(default)]
        turned_back: Vec<(String, String)>,
        #[serde(default)]
        kept_tags: Vec<String>,
    },
    Tickets {
        tickets: Vec<AssignmentWrite>,
    },
}

fn remember(connection: &Connection, undo: &Undo) -> Result<String, Error> {
    let change = Uuid::new_v4().to_string();
    connection
        .prepare_cached("INSERT INTO workflow_undo (id, receipt) VALUES (?1, ?2)")?
        .execute(params![change, serde_json::to_string(undo)?])?;
    Ok(change)
}

fn take_undo(connection: &Connection, change: &str) -> Result<Undo, Error> {
    let receipt: Option<String> = connection
        .prepare_cached("DELETE FROM workflow_undo WHERE id = ?1 RETURNING receipt")?
        .query_row([change], |row| row.get(0))
        .optional()?;
    let receipt =
        receipt.ok_or_else(|| validation("the change is missing or has already been undone"))?;
    Ok(serde_json::from_str(&receipt)?)
}

fn with_setup_actor<T>(
    connection: &Connection,
    change: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    let previous = events::actor(connection)?;
    events::set_actor(connection, Some(events::Acting::StatusSetup))?;
    let result = change()?;
    events::set_actor(connection, previous)?;
    Ok(result)
}

fn refresh_changed_aliases(connection: &Connection, types: &[TypeWrite]) -> Result<(), Error> {
    let aliases = types
        .iter()
        .filter(|change| tag_conversion::aliases_changed(change.before.as_ref(), &change.after))
        .flat_map(|change| change.before.iter().chain(std::iter::once(&change.after)))
        .flat_map(|stored| &stored.ticket_type.took_tags)
        .collect::<std::collections::BTreeSet<_>>();
    for name in aliases {
        tag_conversion::refresh_tag(connection, name)?;
    }
    Ok(())
}

fn apply_setup(connection: &Connection, request: &SetupRequest) -> Result<SetupAnswer, Error> {
    // The one way a request says who works at a step, and whether a review always asks.
    for change in &request.changes {
        let SetupChange::SaveStep { id, entries, .. } = change else {
            continue;
        };
        let step = id.as_deref().unwrap_or_default();
        if let Some(who) = &entries.who {
            outcomes::guard_step_owner(connection, step, who)?;
        }
        if entries.always_asks.is_some() {
            outcomes::guard_review_steps(connection, None, &[step])?;
        }
    }
    let plan = plan_setup(connection, request)?;
    let preview = &plan.preview;
    if preview
        .tag_conversion
        .as_ref()
        .is_some_and(|review| !review.ready)
        || ((request.basis.is_some() || preview.requires_review)
            && request.basis.as_ref() != Some(&preview.basis))
    {
        return Ok(SetupAnswer::Review(plan.preview));
    }
    let chooses = outcomes::by_the_app(connection)?;
    let before = automatic_steps(connection)?;
    let workflows = live_workflows(connection)?;
    let mut left_alone = std::collections::BTreeSet::new();
    for change in &request.changes {
        if let SetupChange::SaveStep {
            id: Some(id),
            entries,
            ..
        } = change
            && let Some(who) = &entries.who
            && crate::workflow_runs::lowers_while_off(connection, id, who)?
        {
            left_alone.insert(id.clone());
        }
    }
    let applied = write_setup_plan(connection, plan, &request.moves)?;
    left_alone.extend(switch_copies(connection, &workflows, chooses)?);
    // Choosing Automatic in the app switches the step on for this computer. A change
    // that only leaves it as it was, made here or elsewhere, switches nothing on.
    if chooses {
        let mut chosen: std::collections::BTreeSet<String> = automatic_steps(connection)?
            .difference(&before)
            .map(|(step, _)| step.clone())
            .collect();
        chosen.extend(request.changes.iter().filter_map(|change| match change {
            SetupChange::SaveStep {
                id: Some(id),
                entries,
                ..
            } if entries.who.is_some() => Some(id.clone()),
            _ => None,
        }));
        for step in chosen.difference(&left_alone) {
            crate::workflow_runs::follow_choice(connection, step)?;
        }
    }
    Ok(SetupAnswer::Applied(applied))
}

fn live_workflows(connection: &Connection) -> Result<std::collections::BTreeSet<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT id FROM workflows WHERE trashed = 0")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// A copied step starts its Agent by itself here only where the step it came from does.
/// What a person set differently for the copy is their choice. Returns the steps of the
/// copies made since `before`.
fn switch_copies(
    connection: &Connection,
    before: &std::collections::BTreeSet<String>,
    chooses: bool,
) -> Result<std::collections::BTreeSet<String>, Error> {
    let mut copied = std::collections::BTreeSet::new();
    if live_workflows(connection)?.is_subset(before) {
        return Ok(copied);
    }
    let workflows = definitions::read(connection)?;
    for stored in workflows.values() {
        let copy = &stored.workflow;
        let Some(source) = copy.copy_of.as_ref().and_then(|id| workflows.get(id)) else {
            continue;
        };
        if stored.trashed || before.contains(&copy.id) {
            continue;
        }
        for step in &copy.steps {
            // An earlier copy for the same Project had the same step IDs.
            crate::workflow_runs::switch_off(connection, &step.id)?;
            let same = source.workflow.steps.iter().find(|from| {
                from.who == step.who && definitions::copy_step_id(&copy.id, &from.id) == step.id
            });
            let on = match same {
                Some(from) => crate::workflow_runs::step_starts_here(connection, &from.id)?,
                None => true,
            };
            if chooses && on {
                crate::workflow_runs::follow_choice(connection, &step.id)?;
            }
            copied.insert(step.id.clone());
        }
    }
    Ok(copied)
}

/// Every step of every live workflow and Project, with the workflow's ID and name.
pub(crate) fn every_step(
    connection: &Connection,
) -> Result<Vec<(String, String, definitions::WorkflowStep)>, Error> {
    let mut workflows: Vec<_> = definitions::read(connection)?
        .into_values()
        .filter(|stored| !stored.trashed)
        .collect();
    workflows.sort_by(|left, right| {
        (left.position, &left.workflow.id).cmp(&(right.position, &right.workflow.id))
    });
    Ok(workflows
        .into_iter()
        .flat_map(|stored| {
            let workflow = stored.workflow;
            let (id, name) = (workflow.id, workflow.name);
            workflow
                .steps
                .into_iter()
                .map(move |step| (id.clone(), name.clone(), step))
        })
        .collect())
}

fn automatic_steps(
    connection: &Connection,
) -> Result<std::collections::BTreeSet<(String, String)>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT status_id, who FROM workflow_steps
          WHERE json_extract(who, '$.starts') = 'by_itself'",
    )?;
    Ok(statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

/// Saves who works at steps once a person has answered for it. The caller has made
/// sure that it is a person.
pub(crate) fn allow_steps(
    connection: &Connection,
    changes: Vec<SetupChange>,
) -> Result<AppliedSetup, Error> {
    let plan = plan_setup(
        connection,
        &SetupRequest {
            changes,
            basis: None,
            moves: BTreeMap::new(),
        },
    )?;
    write_setup_plan(connection, plan, &BTreeMap::new())
}

pub(crate) fn write_template_setup(
    connection: &Connection,
    plan: SetupPlan,
    choices: &BTreeMap<String, String>,
) -> Result<AppliedSetup, Error> {
    write_setup_plan(connection, plan, choices)
}

fn write_setup_plan(
    connection: &Connection,
    plan: SetupPlan,
    choices: &BTreeMap<String, String>,
) -> Result<AppliedSetup, Error> {
    let SetupPlan {
        preview,
        types,
        tickets,
        fields,
        paused,
        converted_tickets,
        kept_tags,
        turn_back,
        mut workflows,
        projects,
        copy_bases,
    } = plan;
    with_setup_actor(connection, || {
        for (id, _) in &paused {
            crate::automations::switch_off(connection, id)?;
        }
        for written in &projects {
            project::store_policy(connection, &written.id, &written.after)?;
        }
        for copy in &copy_bases {
            let before = workflows
                .iter()
                .find(|written| written.after.workflow.id == copy.workflow.id)
                .and_then(|written| written.before.as_ref());
            // Keep the actual wire record before the Project's first edit. The
            // definitions and the edits still commit or roll back together.
            definitions::store(connection, before, copy)?;
            project::remember_copy_base(connection, &copy.workflow)?;
        }
        for workflow in &mut workflows {
            placement::transfer_deleted_start(workflow, &preview.mappings, choices);
            placement::transfer_deleted_outcomes(workflow, &preview.mappings, choices);
            let before = copy_bases
                .iter()
                .find(|copy| copy.workflow.id == workflow.after.workflow.id)
                .or(workflow.before.as_ref());
            definitions::store(connection, before, &workflow.after)?;
        }
        for change in &types {
            store_type(connection, &change.after)?;
            let was_live = change.before.as_ref().is_some_and(|kind| !kind.trashed);
            if !was_live && !change.after.trashed {
                refresh_effective_type(connection, &change.after.ticket_type.id, true)?;
            }
        }
        refresh_changed_aliases(connection, &types)?;
        for id in &kept_tags {
            connection
                .prepare_cached("INSERT INTO kept_type_tags(tag_id) VALUES (?1)")?
                .execute([id])?;
        }
        for placement in &fields {
            crate::fields::set_workspace_type_placement(
                connection,
                &placement.id,
                &placement.after,
            )?;
        }
        let mut assignments = Vec::with_capacity(tickets.len());
        let mut turned_back = Vec::new();
        for mut moved in tickets {
            let derived = moved.destination.clone();
            placement::apply_choice(&mut moved, &preview.mappings, choices)?;
            if moved.derived_alias {
                let (_, shown) = crate::statuses::of_ticket(connection, &moved.before.id)?;
                let current = ticket_assignment(connection, &moved.before.id)?;
                let already_there = current.position.as_ref().is_some_and(|position| {
                    position.kind == moved.destination.kind && shown == moved.destination.step
                });
                if moved.destination == derived || already_there {
                    continue;
                }
            }
            let raw = tag_conversion::raw_tag(connection, &moved.before.id)?;
            let mut anchor = moved.before.clone();
            if moved.derived_alias {
                anchor.type_tag.clone_from(&raw);
                if let Some(position) = &mut anchor.position {
                    position.type_id.clone_from(&moved.destination.type_id);
                }
            }
            placement::write(
                connection,
                &anchor,
                moved.chosen.as_deref(),
                raw.as_deref(),
                &moved.destination,
                if moved.copied {
                    moved.destination.step.as_deref()
                } else {
                    moved.source_status.as_deref()
                },
                None,
            )?;
            if let Some(tag) = &turn_back
                && moved.before.chosen.is_some()
                && tag_conversion::restore_explicit_tag(connection, &moved.before.id, tag)?
            {
                turned_back.push((moved.before.id.clone(), tag.clone()));
            }
            let after = ticket_assignment(connection, &moved.before.id)?;
            assignments.push(AssignmentWrite {
                before: moved.before,
                after,
            });
        }
        let change = remember(
            connection,
            &Undo::Setup {
                types,
                tickets: assignments,
                fields,
                paused,
                workflows,
                projects,
                converted_tickets,
                turned_back,
                kept_tags,
            },
        )?;
        Ok(AppliedSetup {
            change,
            setup: setup(connection)?,
            affected_tickets: preview.affected_tickets,
        })
    })
}

fn undo_assignments(
    connection: &Connection,
    tickets: Vec<AssignmentWrite>,
    before_reprojecting: &BTreeMap<String, Assignment>,
) -> Result<(Vec<String>, Vec<String>), Error> {
    let mut restored = Vec::new();
    let mut skipped = Vec::new();
    for written in tickets {
        let current = ticket_assignment(connection, &written.after.id)?;
        let previous_live = written
            .before
            .chosen
            .as_deref()
            .map(|id| read_type(connection, id))
            .transpose()?
            .flatten()
            .is_some_and(|kind| !kind.trashed);
        let observed = before_reprojecting.get(&current.id).unwrap_or(&current);
        if observed.chosen != written.after.chosen
            || observed.type_tag != written.after.type_tag
            || observed.type_history != written.after.type_history
            || observed.status_history != written.after.status_history
            || (written.after.position.is_some() && observed.position != written.after.position)
            || (written.after.position.is_some()
                && observed.project_history != written.after.project_history)
            || (written.before.chosen.is_some() && !previous_live)
        {
            skipped.push(current.reference);
        } else {
            if let Some(previous) = written.before.position.as_ref() {
                let (_, shown) = crate::statuses::of_ticket(connection, &current.id)?;
                placement::write(
                    connection,
                    &current,
                    written.before.chosen.as_deref(),
                    written.before.type_tag.as_deref(),
                    previous,
                    shown.as_deref(),
                    None,
                )?;
            } else {
                set_assignment(
                    connection,
                    &current.id,
                    current.chosen.as_deref(),
                    written.before.chosen.as_deref(),
                    None,
                )?;
            }
            if let Some(tag) = &written.before.type_tag {
                tag_conversion::restore_alias_to_ticket(connection, &current.id, tag)?;
            }
            restored.push(current.reference);
        }
    }
    Ok((restored, skipped))
}

/// After a yes to a template's Agents, a person can set a step back to what it arrived
/// with by hand, which also drops what the template asked for. Puts that note back, so
/// such a step counts as unchanged, and names the steps that still have more access.
pub(crate) fn rest_template_access(
    connection: &Connection,
    change: &str,
) -> Result<Vec<String>, Error> {
    let receipt: Option<String> = connection
        .prepare_cached("SELECT receipt FROM workflow_undo WHERE id = ?1")?
        .query_row([change], |row| row.get(0))
        .optional()?;
    let Some(Ok(Undo::Setup { workflows, .. })) =
        receipt.map(|receipt| serde_json::from_str(&receipt))
    else {
        // Undo itself refuses a change that is missing.
        return Ok(Vec::new());
    };
    let current = definitions::read(connection)?;
    let mut more = Vec::new();
    for written in workflows {
        let Some(now) = current.get(&written.after.workflow.id) else {
            continue;
        };
        let mut rested = now.clone();
        for step in &mut rested.workflow.steps {
            let added = written.after.workflow.steps.iter();
            let Some(Some(StepWho::Agent {
                access: arrived,
                asks_for: wanted,
                ..
            })) = added
                .into_iter()
                .find(|one| one.id == step.id)
                .map(|one| &one.who)
            else {
                continue;
            };
            let Some(StepWho::Agent {
                access, asks_for, ..
            }) = &mut step.who
            else {
                continue;
            };
            if *access != *arrived {
                more.push(format!("{} in {}", step.name, now.workflow.name));
            } else if asks_for.is_none() {
                *asks_for = *wanted;
            }
        }
        if rested != *now && rested == written.after {
            definitions::store(connection, Some(now), &rested)?;
        }
    }
    Ok(more)
}

pub(crate) fn verify_template_setup_undo(
    connection: &Connection,
    change: &str,
) -> Result<(), Error> {
    let receipt: String = connection
        .prepare_cached("SELECT receipt FROM workflow_undo WHERE id = ?1")?
        .query_row([change], |row| row.get(0))
        .optional()?
        .ok_or_else(|| validation("the change is missing or has already been undone"))?;
    let Undo::Setup {
        types,
        tickets,
        workflows,
        ..
    } = serde_json::from_str(&receipt)?
    else {
        return Err(validation("the template setup receipt is missing"));
    };
    let current = read_types(connection)?;
    let recorded: HashSet<_> = tickets
        .iter()
        .map(|write| write.after.id.as_str())
        .collect();
    let owners = definitions::read(connection)?;
    for written in workflows {
        let workflow = written.after.workflow;
        if current.iter().filter(|kind| !kind.trashed).any(|kind| {
            let id = &kind.ticket_type.id;
            let expected = types.iter().find(|write| &write.after.ticket_type.id == id);
            let uses = kind.ticket_type.workflow_id.as_ref() == Some(&workflow.id)
                || kind.projects.values().any(|id| id == &workflow.id);
            uses && expected.is_none()
        }) || owners
            .values()
            .any(|item| !item.trashed && item.workflow.copy_of.as_ref() == Some(&workflow.id))
        {
            return Err(validation(format!("{:?} is in use", workflow.name)));
        }
        let mut references = connection.prepare_cached(
            "SELECT id, reference FROM tickets
             WHERE project_status_id IN (SELECT id FROM project_statuses WHERE project_id = ?1)",
        )?;
        for result in references.query_map([&workflow.id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (id, reference) = result?;
            if !recorded.contains(id.as_str()) {
                return Err(validation(format!("{reference} uses {:?}", workflow.name)));
            }
        }
    }
    Ok(())
}

fn undo_setup(connection: &Connection, change: &str) -> Result<SetupUndone, Error> {
    let Undo::Setup {
        types,
        tickets,
        fields,
        paused,
        workflows,
        projects,
        converted_tickets,
        turned_back,
        kept_tags,
    } = take_undo(connection, change)?
    else {
        return Err(validation("this is a ticket change, not a setup change"));
    };
    let affected_projects = projects
        .iter()
        .map(|written| written.id.clone())
        .chain(
            workflows
                .iter()
                .filter_map(|written| written.after.workflow.project_id.clone()),
        )
        .chain(types.iter().flat_map(|written| {
            let before = written
                .before
                .iter()
                .flat_map(|before| before.projects.keys());
            written.after.projects.keys().chain(before).cloned()
        }))
        .collect::<std::collections::BTreeSet<_>>();
    with_setup_actor(connection, || {
        if !projects.is_empty() {
            let current = project::policies(connection)?;
            for written in &projects {
                if current.get(&written.id) != Some(&written.after) {
                    return Err(validation("the Project changed since this workflow edit"));
                }
                project::store_policy(connection, &written.id, &written.before)?;
            }
        }
        let alias_update = types.iter().any(|written| {
            tag_conversion::aliases_changed(written.before.as_ref(), &written.after)
        });
        let before_reprojecting = if alias_update {
            tickets
                .iter()
                .map(|written| {
                    ticket_assignment(connection, &written.after.id)
                        .map(|before| (before.id.clone(), before))
                })
                .collect::<Result<BTreeMap<_, _>, _>>()?
        } else {
            BTreeMap::new()
        };
        let mut aliases_restored = 0;
        let mut aliases_skipped = Vec::new();
        for id in converted_tickets
            .iter()
            .filter(|id| !before_reprojecting.contains_key(*id))
        {
            let raw = connection
                .prepare_cached("SELECT reference, type_tag FROM tickets WHERE id = ?1")?
                .query_row([id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })
                .optional()?;
            match raw {
                Some((_, Some(_))) => aliases_restored += 1,
                Some((reference, None)) => aliases_skipped.push(reference),
                None => {}
            }
        }
        if !workflows.is_empty() {
            let current = definitions::read(connection)?;
            for written in &workflows {
                if current.get(&written.after.workflow.id) != Some(&written.after) {
                    return Err(validation(format!(
                        "{} changed since this edit",
                        written.after.workflow.name
                    )));
                }
            }
            for written in workflows {
                let before = written.before.unwrap_or_else(|| {
                    let mut removed = written.after.clone();
                    removed.trashed = true;
                    removed.workflow.steps.clear();
                    removed
                });
                definitions::store(connection, Some(&written.after), &before)?;
            }
        }
        let mut live: Vec<_> = read_types(connection)?
            .into_iter()
            .filter(|stored| !stored.trashed)
            .collect();
        live.retain(|candidate| {
            !types
                .iter()
                .any(|written| candidate.ticket_type.id == written.after.ticket_type.id)
        });
        for written in &types {
            let id = &written.after.ticket_type.id;
            if read_type(connection, id)?.as_ref() != Some(&written.after) {
                return Err(validation(format!(
                    "{} changed since this edit",
                    written.after.ticket_type.name
                )));
            }
            if let Some(previous) = written.before.as_ref().filter(|stored| !stored.trashed) {
                let key = name_key(&previous.ticket_type.name);
                if live
                    .iter()
                    .any(|stored| name_key(&stored.ticket_type.name) == key)
                {
                    return Err(validation(format!(
                        "a ticket type named {:?} already exists",
                        previous.ticket_type.name
                    )));
                }
                live.push(previous.clone());
            }
        }
        if !fields.is_empty() {
            let current = crate::fields::workspace_type_placements(connection)?;
            for placement in &fields {
                if current.get(&placement.id) != Some(&placement.after) {
                    return Err(validation(
                        "a Workspace field placement changed since this edit",
                    ));
                }
                crate::fields::set_workspace_type_placement(
                    connection,
                    &placement.id,
                    &placement.before,
                )?;
            }
        }
        let removed = types
            .iter()
            .filter(|write| write.before.as_ref().is_none_or(|before| before.trashed))
            .map(|write| write.after.ticket_type.id.as_str())
            .collect();
        for (id, _) in crate::automations::enabled_using_types(connection, &removed)? {
            crate::automations::switch_off(connection, &id)?;
        }
        let mut restored_types = Vec::new();
        for written in types {
            let after = written.after;
            let before = written.before.unwrap_or_else(|| StoredType {
                trashed: true,
                ..after.clone()
            });
            if before.trashed
                && !after.trashed
                && !after.ticket_type.took_tags.is_empty()
                && !assigned(connection, &after.ticket_type.id)?.is_empty()
            {
                return Err(validation(format!(
                    "{} was assigned to a ticket after the conversion",
                    after.ticket_type.name
                )));
            }
            store_type(connection, &before)?;
            if before.trashed != after.trashed {
                refresh_effective_type(connection, &before.ticket_type.id, !before.trashed)?;
            }
            restored_types.push(TypeWrite {
                before: Some(after),
                after: before,
            });
        }
        refresh_changed_aliases(connection, &restored_types)?;
        for id in kept_tags {
            connection
                .prepare_cached("DELETE FROM kept_type_tags WHERE tag_id = ?1")?
                .execute([id])?;
        }
        let (restored, mut skipped) = undo_assignments(connection, tickets, &before_reprojecting)?;
        skipped.extend(aliases_skipped);
        for (id, tag) in turned_back {
            if restored.contains(&ticket_assignment(connection, &id)?.reference) {
                tag_conversion::remove_restored_tag(connection, &id, &tag)?;
            }
        }
        project::carry_later_tickets(connection, &affected_projects)?;
        for (id, previous) in paused {
            match crate::automations::load_definition(connection, &id) {
                Ok(current) if current == previous => {
                    crate::automations::switch_on_again(connection, &id)?
                }
                Ok(_) | Err(Error::AutomationNotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(SetupUndone {
            setup: setup(connection)?,
            restored_tickets: count(restored.len() + aliases_restored),
            skipped_tickets: skipped,
        })
    })
}

// Assignments from sync may reference a definition that is absent or deleted. Restoring
// the definition recovers their meaning locally, without changing their synced choice.
pub(crate) fn refresh_effective_type(
    connection: &Connection,
    id: &str,
    live: bool,
) -> Result<(), Error> {
    tag_conversion::refresh_type_choice(connection, id)?;
    let effective = live.then_some(id);
    let mut stmt = connection.prepare_cached(
        "SELECT id, project_id, status, project_status_id FROM tickets
          WHERE chosen_type = ?1 AND type_tag IS NULL AND type_id IS NOT ?2",
    )?;
    let tickets = stmt
        .query_map(params![id, effective], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (ticket, project, kind, status) in tickets {
        let kind: crate::Status = kind.parse()?;
        let remains_valid = match status.as_deref() {
            Some(step) => crate::statuses::belongs_for_type(
                connection,
                step,
                project.as_deref(),
                effective,
                kind,
            )?,
            None => true,
        };
        let step = if remains_valid {
            status
        } else {
            crate::statuses::carried_for_type(
                connection,
                status.as_deref(),
                project.as_deref(),
                effective,
                kind,
            )?
        };
        connection
            .prepare_cached(
                "UPDATE tickets SET type_id = ?2, project_status_id = ?3 WHERE id = ?1",
            )?
            .execute(params![ticket, effective, step])?;
    }
    Ok(())
}

fn change_tickets(
    connection: &write_scope::WriteScope<'_>,
    request: &ChangeTicketsRequest,
) -> Result<ChangedTickets, Error> {
    if request.tickets.is_empty() || request.tickets.len() > 100 {
        return Err(validation("select 1 to 100 tickets"));
    }
    let choice = request
        .ticket_type
        .as_deref()
        .map(|name| resolve(connection, name))
        .transpose()?;
    let patch = TicketPatch {
        ticket_type: Some(choice.map(|kind| kind.id)),
        ..TicketPatch::default()
    };
    let mut unique = HashSet::new();
    let mut tickets = Vec::with_capacity(request.tickets.len());
    let mut written = Vec::with_capacity(request.tickets.len());
    let deadline = ticket_change::Deadline::from_now();
    for reference in &request.tickets {
        deadline.check()?;
        let id = crate::relationships::id(connection, reference)?;
        if !unique.insert(id.clone()) {
            continue;
        }
        let before = ticket_assignment(connection, &id)?;
        let delta = ticket_change::edit(connection, reference, &patch, ticket_change::Mode::Bulk)?;
        let after = ticket_assignment(connection, &id)?;
        if before.type_history != after.type_history || before.type_tag != after.type_tag {
            written.push(AssignmentWrite { before, after });
        }
        let ticket = crate::read_ticket(connection, reference)?;
        ticket_change::record_patch_auto_link(connection, &ticket, &delta, false, false)?;
        tickets.push(ticket);
    }
    let change = remember(connection, &Undo::Tickets { tickets: written })?;
    Ok(ChangedTickets { change, tickets })
}

fn reviewed_change_tickets(
    connection: &write_scope::WriteScope<'_>,
    request: &ReviewedTicketsRequest,
) -> Result<ReviewedTicketsAnswer, Error> {
    if request.tickets.is_empty() || request.tickets.len() > 100 {
        return Err(validation("select 1 to 100 tickets"));
    }
    let target_type = match &request.to {
        TicketDestination::Type(Some(name)) => Some(resolve(connection, name)?.id),
        TicketDestination::Type(None) | TicketDestination::Project(_) => None,
    };
    if let TicketDestination::Project(Some(project)) = &request.to {
        crate::projects::ensure_active_id(connection, project)?;
    }
    let mut groups = BTreeMap::new();
    let mut unique = HashSet::new();
    let mut planned = Vec::with_capacity(request.tickets.len());
    let deadline = ticket_change::Deadline::from_now();
    for reference in &request.tickets {
        deadline.check()?;
        let ticket = crate::read_ticket(connection, reference)?;
        if ticket.trashed {
            return Err(Error::Trashed(ticket.reference));
        }
        if !unique.insert(ticket.id.clone()) {
            continue;
        }
        let before = ticket_assignment(connection, &ticket.id)?;
        let (project, chosen, effective) = match &request.to {
            TicketDestination::Type(_) => (
                ticket.project_id.clone(),
                target_type.clone(),
                target_type.clone(),
            ),
            TicketDestination::Project(project) => (
                project.clone(),
                before.chosen.clone(),
                ticket.ticket_type.as_ref().map(|type_| type_.id.clone()),
            ),
        };
        let moved = placement::plan_home(
            connection,
            before,
            project,
            chosen,
            effective,
            None,
            Some(&mut groups),
        )?;
        if moved.as_ref().is_some_and(|moved| {
            moved
                .before
                .position
                .as_ref()
                .is_some_and(|before| before != &moved.destination)
        }) {
            outcomes::guard_review(connection, &ticket.id, &ticket.reference, None)?;
        }
        planned.push((ticket, moved));
    }
    let mappings: Vec<_> = groups.into_values().collect();
    let reviewed = serde_json::to_vec(&(
        &mappings,
        planned
            .iter()
            .filter_map(|(_, moved)| moved.as_ref())
            .collect::<Vec<_>>(),
    ))?;
    let basis = format!("{:x}", Sha256::digest(reviewed));
    if (!mappings.is_empty() || request.basis.is_some()) && request.basis.as_ref() != Some(&basis) {
        let notes = move_notes::read(connection, &planned, &mappings)?;
        return Ok(ReviewedTicketsAnswer::Asks {
            basis,
            mappings,
            notes,
        });
    }
    let mut written = Vec::new();
    let mut tickets = Vec::new();
    for (ticket, moved) in planned {
        if let Some(mut moved) = moved {
            placement::apply_choice(&mut moved, &mappings, &request.moves)?;
            crate::source::guard_change(connection, &ticket, None, None, moved.destination.kind)?;
            placement::write(
                connection,
                &moved.before,
                moved.chosen.as_deref(),
                match &request.to {
                    TicketDestination::Type(_) => None,
                    TicketDestination::Project(_) => moved.before.type_tag.as_deref(),
                },
                &moved.destination,
                moved.source_status.as_deref(),
                None,
            )?;
            written.push(AssignmentWrite {
                after: ticket_assignment(connection, &ticket.id)?,
                before: moved.before,
            });
        }
        tickets.push(crate::read_ticket(connection, &ticket.reference)?);
    }
    let change = remember(connection, &Undo::Tickets { tickets: written })?;
    Ok(ReviewedTicketsAnswer::Applied(ChangedTickets {
        change,
        tickets,
    }))
}

fn undo_change_tickets(connection: &Connection, change: &str) -> Result<UndoneTickets, Error> {
    let Undo::Tickets { tickets } = take_undo(connection, change)? else {
        return Err(validation("this is a setup change, not a ticket change"));
    };
    for ticket in &tickets {
        outcomes::guard_review(connection, &ticket.after.id, &ticket.after.reference, None)?;
    }
    // A ticket in Trash stays as it is until somebody restores it.
    let mut live = Vec::with_capacity(tickets.len());
    let mut trashed = Vec::new();
    for ticket in tickets {
        let (reference, in_trash): (String, bool) = connection
            .prepare_cached("SELECT reference, trashed FROM tickets WHERE id = ?1")?
            .query_row([&ticket.after.id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        if in_trash {
            trashed.push(reference);
        } else {
            live.push(ticket);
        }
    }
    with_setup_actor(connection, || {
        let (restored, mut skipped_tickets) = undo_assignments(connection, live, &BTreeMap::new())?;
        skipped_tickets.extend(trashed);
        let tickets = restored
            .iter()
            .map(|reference| crate::read_ticket(connection, reference))
            .collect::<Result<_, _>>()?;
        Ok(UndoneTickets {
            tickets,
            skipped_tickets,
        })
    })
}

fn replayable<T: DeserializeOwned + Serialize>(
    connection: &Connection,
    request_id: &str,
    operation: &str,
    request: &impl Serialize,
    apply: impl FnOnce(&write_scope::WriteScope<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    if request_id.trim().is_empty() {
        return Err(Error::EmptyRequestId);
    }
    let canonical = serde_json::to_string(&(operation, request))?;
    write_scope::run(connection, |scope| {
        if let Some(saved) = write_scope::replay_outcome(scope, request_id, &canonical)? {
            return Ok(saved);
        }
        crate::upload_destination::reject_reserved_request(scope, request_id)?;
        let result = apply(scope)?;
        write_scope::save_outcome(scope, request_id, &canonical, &result)?;
        Ok(result)
    })
}

impl Workspace {
    pub fn workflow_setup(&self) -> Result<WorkflowSetup, Error> {
        read_scope::run(&self.connection, setup)
    }

    pub fn named_workflow_compatibility_devices(
        &self,
    ) -> Result<(Vec<SyncDevice>, Vec<SyncDevice>), Error> {
        read_scope::run(
            &self.connection,
            crate::sync::setup::named_workflow_compatibility_devices,
        )
    }

    pub fn workflows(&self, project: Option<&str>) -> Result<Vec<Workflow>, Error> {
        read_scope::run(&self.connection, |connection| {
            let mut workflows = definitions::ordered_live(definitions::read(connection)?);
            let Some(project) = project else {
                return Ok(workflows);
            };
            let policies = project::policies(connection)?;
            let policy = policies
                .get(project)
                .ok_or_else(|| Error::ProjectNotFound(project.into()))?;
            let types = read_types(connection)?;
            let mut ids = HashSet::new();
            for ticket_type in std::iter::once(None).chain(
                types
                    .iter()
                    .filter(|ty| !ty.trashed)
                    .map(|ty| Some(ty.ticket_type.id.as_str())),
            ) {
                let owner =
                    crate::statuses::owner_for_type(connection, Some(project), ticket_type)?;
                ids.insert(owner.unwrap_or_else(|| EVERYDAY.into()));
            }
            workflows.retain(|workflow| {
                ids.contains(&workflow.id) || workflow.project_id.as_deref() == Some(project)
            });
            if let Some(owner) = ids.iter().find(|id| *id == project || id.as_str() == "\0") {
                let mut steps = placement::owner_steps(connection, Some(owner))?;
                if steps.is_empty() {
                    steps = definitions::virtual_steps();
                }
                definitions::display_defaults(&mut steps);
                workflows.insert(
                    0,
                    Workflow {
                        id: project.into(),
                        name: match policy.source() {
                            crate::ProjectStatusSource::BuiltIn => "Built-in statuses",
                            _ => "Project statuses",
                        }
                        .into(),
                        about: String::new(),
                        project_id: Some(project.into()),
                        copy_of: None,
                        steps,
                    },
                );
            }
            Ok(workflows)
        })
    }

    pub fn ticket_type(&self, name: &str) -> Result<TicketType, Error> {
        read_scope::run(&self.connection, |connection| resolve(connection, name))
    }

    pub fn workflow_counts(&self, project: Option<&str>) -> Result<WorkflowCounts, Error> {
        read_scope::run(&self.connection, |connection| {
            let ticket_types = connection
                .prepare_cached(
                    "SELECT type_id, COUNT(*) FROM tickets
                 WHERE trashed = 0 AND type_id IS NOT NULL AND (?1 IS NULL OR project_id = ?1)
                 GROUP BY type_id",
                )?
                .query_map([project], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let (sql, values) = match project {
                Some(project) => ("SELECT project_id, type_id, status, project_status_id, count(*)
                    FROM tickets WHERE trashed = 0 AND project_id = ?1
                    GROUP BY project_id, type_id, status, project_status_id", Some(project)),
                None => ("SELECT project_id, type_id, status, project_status_id, count(*)
                    FROM tickets WHERE trashed = 0 GROUP BY project_id, type_id, status, project_status_id", None),
            };
            let mut statement = connection.prepare_cached(sql)?;
            let mut rows = statement.query(rusqlite::params_from_iter(values))?;
            let mut resolved = std::collections::HashMap::new();
            let mut definitions = std::collections::HashMap::new();
            let mut steps = BTreeMap::<String, u32>::new();
            while let Some(row) = rows.next()? {
                let pair: (Option<String>, Option<String>) = (row.get(0)?, row.get(1)?);
                let owner = match resolved.entry(pair) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let (project, ticket_type) = entry.key();
                        let owner = crate::statuses::owner_for_type(
                            connection,
                            project.as_deref(),
                            ticket_type.as_deref(),
                        )?;
                        entry.insert(owner)
                    }
                };
                let owned = match definitions.entry(owner.clone()) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let owned = placement::owner_steps(connection, entry.key().as_deref())?;
                        entry.insert(owned)
                    }
                };
                let kind: crate::Status = row.get::<_, String>(2)?.parse()?;
                let stored: Option<String> = row.get(3)?;
                let id = stored
                    .or_else(|| placement::step_for_kind(owned, kind).map(|step| step.id.clone()))
                    .unwrap_or_else(|| definitions::builtin_id(kind));
                let count: u32 = row.get(4)?;
                let total = steps.entry(id).or_default();
                *total = total.saturating_add(count);
            }
            Ok(WorkflowCounts {
                ticket_types,
                steps,
                tag_conversion_offer: if project.is_none() {
                    tag_conversion::offer(connection)?
                } else {
                    None
                },
            })
        })
    }

    pub fn preview_setup(&self, request: &SetupRequest) -> Result<SetupPreview, Error> {
        read_scope::run(&self.connection, |connection| {
            Ok(plan_setup(connection, request)?.preview)
        })
    }

    pub fn change_setup(
        &mut self,
        request_id: &str,
        request: &SetupRequest,
    ) -> Result<SetupAnswer, Error> {
        if request
            .changes
            .iter()
            .any(|change| matches!(change, SetupChange::TakeTags { .. }))
            && let Some(basis) = request.basis.as_ref()
        {
            if request_id.trim().is_empty() {
                return Err(Error::EmptyRequestId);
            }
            let canonical = serde_json::to_string(&("change_setup", request))?;
            if let Some(saved) =
                write_scope::replay_outcome(&self.connection, request_id, &canonical)?
            {
                return Ok(saved);
            }
            let preview = self.preview_setup(request)?;
            if preview.basis == *basis
                && preview
                    .tag_conversion
                    .as_ref()
                    .is_some_and(|review| review.ready)
            {
                self.save_manual_restore_point()?;
                // The write below replans under the lock so the reviewed data still matches.
            } else {
                return Ok(SetupAnswer::Review(preview));
            }
        }
        replayable(
            &self.connection,
            request_id,
            "change_setup",
            request,
            |connection| apply_setup(connection, request),
        )
    }

    pub fn undo_setup(&mut self, request_id: &str, change: &str) -> Result<SetupUndone, Error> {
        replayable(
            &self.connection,
            request_id,
            "undo_setup",
            &change,
            |connection| undo_setup(connection, change),
        )
    }

    pub fn change_tickets(
        &mut self,
        request_id: &str,
        request: &ChangeTicketsRequest,
    ) -> Result<ChangedTickets, Error> {
        replayable(
            &self.connection,
            request_id,
            "change_tickets",
            request,
            |connection| change_tickets(connection, request),
        )
    }

    pub fn reviewed_change_tickets(
        &mut self,
        request_id: &str,
        request: &ReviewedTicketsRequest,
    ) -> Result<ReviewedTicketsAnswer, Error> {
        replayable(
            &self.connection,
            request_id,
            "reviewed_change_tickets",
            request,
            |connection| reviewed_change_tickets(connection, request),
        )
    }

    pub fn undo_change_tickets(
        &mut self,
        request_id: &str,
        change: &str,
    ) -> Result<UndoneTickets, Error> {
        replayable(
            &self.connection,
            request_id,
            "undo_change_tickets",
            &change,
            |connection| undo_change_tickets(connection, change),
        )
    }

    pub(crate) fn change_setup_in(&mut self, request: &SetupRequest) -> Result<SetupAnswer, Error> {
        if request
            .changes
            .iter()
            .any(|change| matches!(change, SetupChange::TakeTags { .. }))
        {
            return Err(validation("convert Type tags in the app"));
        }
        write_scope::run(&self.connection, |scope| apply_setup(scope, request))
    }

    pub(crate) fn undo_template_setup(&mut self, change: &str) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            let undone = undo_setup(scope, change)?;
            if let Some(ticket) = undone.skipped_tickets.first() {
                return Err(validation(format!(
                    "{ticket} changed since the template was added"
                )));
            }
            Ok(())
        })
    }

    pub(crate) fn undo_setup_in(&mut self, change: &str) -> Result<SetupUndone, Error> {
        write_scope::run(&self.connection, |scope| undo_setup(scope, change))
    }

    pub(crate) fn change_tickets_in(
        &mut self,
        request: &ChangeTicketsRequest,
    ) -> Result<ChangedTickets, Error> {
        write_scope::run(&self.connection, |scope| change_tickets(scope, request))
    }

    pub(crate) fn undo_change_tickets_in(&mut self, change: &str) -> Result<UndoneTickets, Error> {
        write_scope::run(&self.connection, |scope| undo_change_tickets(scope, change))
    }
}

pub(crate) use definitions::builtin_id as builtin_status_id;
