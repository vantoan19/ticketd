//! Workspace ticket types and atomic changes to their setup.

use std::collections::{BTreeMap, HashSet};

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
    }, Migration {
        id: "ticket-types.tag-conversion",
        requires: &["ticket-types.effective-events"],
        apply: tag_conversion::migrate,
        tables: &[
            Table::exported(
                "tickets",
                "number, id, reference, title, status, body, project_id, plan_id, trashed, updated_at, project_status_id, assigned_agent_id, chosen_type, type_id, type_tag",
                Moves,
            ).legacy_export_order(29),
            Table::exported(
                "ticket_types",
                "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, took_tags",
                Moves,
            ),
            Table::omitted("kept_type_tags", "device-local choices to keep Type tags as tags", Unchanged),
        ],
    }],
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
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowSetup {
    pub ticket_types: Vec<TicketType>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional = nullable))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted_ticket_types: Vec<TicketTypeName>,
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
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupRequest {
    pub changes: Vec<SetupChange>,
    pub basis: Option<String>,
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

const TYPE_COLUMNS: &str = "id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, took_tags";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredType {
    ticket_type: TicketType,
    key: String,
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
            took_tags: serde_json::from_str(&row.get::<_, String>(11)?).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    11,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
        },
        key: row.get(1)?,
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
    let available = setup(connection)?.ticket_types;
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

pub(crate) fn ref_sql(row: &str) -> String {
    format!(
        "CASE WHEN {row}.type_id IS NOT NULL THEN
           (SELECT json_object('id', ty.id, 'name', ty.name, 'icon', ty.icon, 'color', ty.color)
              FROM ticket_types ty WHERE ty.id = {row}.type_id AND ty.trashed = 0) END"
    )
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
           (SELECT NULLIF(ty.instructions, '') FROM ticket_types ty
            WHERE ty.id = {row}.type_id AND ty.trashed = 0) END"
    )
}

pub(crate) fn setup(connection: &Connection) -> Result<WorkflowSetup, Error> {
    let (deleted, live): (Vec<_>, Vec<_>) = read_types(connection)?
        .into_iter()
        .partition(|stored| stored.trashed);
    Ok(WorkflowSetup {
        ticket_types: live.into_iter().map(|stored| stored.ticket_type).collect(),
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
                took_tags: Vec::new(),
            },
            key,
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
    for (entry, target) in [
        (&entries.about, &mut ticket_type.about),
        (&entries.description, &mut ticket_type.description),
        (&entries.instructions, &mut ticket_type.instructions),
    ] {
        if let Some(text) = entry {
            if text.len() > 64 * 1024 {
                return Err(validation("ticket type text must be at most 64 KiB"));
            }
            target.clone_from(text);
        }
    }
    if let Some(agent_id) = &entries.agent_id {
        if let Some(id) = agent_id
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
            (id, key, name, about, icon, color, position, description, agent_id, instructions, trashed, took_tags)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(id) DO UPDATE SET name=excluded.name, about=excluded.about, icon=excluded.icon,
             color=excluded.color, position=excluded.position, description=excluded.description,
             agent_id=excluded.agent_id, instructions=excluded.instructions, trashed=excluded.trashed,
             took_tags=excluded.took_tags"
    )?.execute(params![
        ticket_type.id, stored.key, ticket_type.name, ticket_type.about, ticket_type.icon,
        ticket_type.color.as_str(), stored.position, ticket_type.description, ticket_type.agent_id,
        ticket_type.instructions, stored.trashed,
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
}

fn assignment(row: &Row<'_>) -> rusqlite::Result<Assignment> {
    Ok(Assignment {
        id: row.get(0)?,
        reference: row.get(1)?,
        chosen: row.get(2)?,
        type_history: row.get(3)?,
        status_history: row.get(4)?,
        type_tag: row.get(5)?,
    })
}

const ASSIGNMENT_COLUMNS: &str = "t.id, t.reference, t.chosen_type,
    (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'type'),
    (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'status'), t.type_tag";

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

struct SetupPlan {
    preview: SetupPreview,
    types: Vec<TypeWrite>,
    tickets: Vec<Assignment>,
    fields: Vec<FieldPlacement>,
    paused: PausedAutomations,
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

fn plan_setup(connection: &Connection, request: &SetupRequest) -> Result<SetupPlan, Error> {
    if request.changes.is_empty() || request.changes.len() > 100 {
        return Err(validation("supply 1 to 100 setup changes"));
    }
    let before: BTreeMap<_, _> = read_types(connection)?
        .into_iter()
        .map(|kind| (kind.ticket_type.id.clone(), kind))
        .collect();
    let mut after = before.clone();
    let mut changed = HashSet::new();
    let mut field_requests = BTreeMap::new();
    let mut conversion = None;
    let mut turn_back = None;
    for change in &request.changes {
        let id = match change {
            SetupChange::SaveType { id, entries } => {
                save_type(connection, &mut after, id.as_deref(), entries)?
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
                    turn_back = Some(
                        tag_conversion::turn_back_tag(&stored.ticket_type)
                            .ok_or_else(|| validation("that ticket type has no original tag"))?
                            .to_owned(),
                    );
                }
                stored.trashed = true;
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
        };
        if !changed.insert(id) {
            return Err(validation("change each ticket type once per setup request"));
        }
    }
    let fields = plan_fields(connection, &after, field_requests)?;
    let mut types = Vec::new();
    let mut tickets = Vec::new();
    for (id, next) in after {
        if !changed.contains(&id) {
            continue;
        }
        let previous = before.get(&id);
        if previous == Some(&next) {
            continue;
        }
        if next.trashed {
            tickets.extend(assigned(connection, &id)?);
        }
        types.push(TypeWrite {
            before: previous.cloned(),
            after: next,
        });
    }
    let first = before.values().all(|stored| stored.trashed)
        && types.iter().any(|change| !change.after.trashed);
    let (older_devices, inactive_devices) = if first || conversion.is_some() {
        crate::sync::setup::workflow_compatibility_devices(connection)?
    } else {
        (Vec::new(), Vec::new())
    };
    let removed = types
        .iter()
        .filter(|change| change.after.trashed)
        .map(|change| change.after.ticket_type.id.as_str())
        .collect::<HashSet<_>>();
    let paused = crate::automations::enabled_using_types(connection, &removed)?;
    let reviewed = serde_json::to_vec(&(
        &types,
        &tickets,
        &fields,
        &older_devices,
        &inactive_devices,
        &paused,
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
            basis: format!("{:x}", Sha256::digest(reviewed)),
            affected_tickets: count(
                tickets.len() + conversion.as_ref().map_or(0, |plan| plan.affected.len()),
            ),
            affected_automations: (!paused.is_empty()).then(|| count(paused.len())),
            older_devices,
            inactive_devices,
            tag_conversion: conversion.as_ref().map(|plan| plan.preview.clone()),
        },
        types,
        tickets,
        fields,
        paused,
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
    let raw = tag_conversion::raw_tag(connection, id)?;
    if before == next && raw.is_none() {
        return Ok(false);
    }
    let effective: Option<String> = connection
        .prepare_cached("SELECT type_id FROM tickets WHERE id = ?1")?
        .query_row([id], |row| row.get(0))?;
    connection
        .prepare_cached(
            "UPDATE tickets SET chosen_type = ?1, type_tag = NULL,
             type_id = (SELECT id FROM ticket_types WHERE id = ?1 AND trashed = 0)
         WHERE id = ?2",
        )?
        .execute(params![next, id])?;
    let from = before.or(effective.as_deref());
    record_type_change(connection, id, from, next, agent)?;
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

pub(crate) fn change_assignment(
    connection: &Connection,
    ticket_id: &str,
    patch: &TicketPatch,
) -> Result<bool, Error> {
    let Some(choice) = &patch.ticket_type else {
        return Ok(false);
    };
    let old: Option<String> = connection
        .prepare_cached("SELECT chosen_type FROM tickets WHERE id = ?1")?
        .query_row([ticket_id], |row| row.get(0))?;
    let next = choice
        .as_deref()
        .map(|name| resolve(connection, name))
        .transpose()?;
    set_assignment(
        connection,
        ticket_id,
        old.as_deref(),
        next.as_ref().map(|kind| kind.id.as_str()),
        patch.editing_agent.as_deref(),
    )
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
    let SetupPlan {
        preview,
        types,
        tickets,
        fields,
        paused,
        converted_tickets,
        kept_tags,
        turn_back,
    } = plan_setup(connection, request)?;
    let delete = types.iter().any(|change| change.after.trashed);
    let warn = !preview.older_devices.is_empty() || !preview.inactive_devices.is_empty();
    if preview
        .tag_conversion
        .as_ref()
        .is_some_and(|review| !review.ready)
        || ((request.basis.is_some() || delete || warn || preview.tag_conversion.is_some())
            && request.basis.as_ref() != Some(&preview.basis))
    {
        return Ok(SetupAnswer::Review(preview));
    }
    with_setup_actor(connection, || {
        for (id, _) in &paused {
            crate::automations::switch_off(connection, id)?;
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
        for before in tickets {
            set_assignment(connection, &before.id, before.chosen.as_deref(), None, None)?;
            if let Some(tag) = &turn_back {
                if tag_conversion::restore_explicit_tag(connection, &before.id, tag)? {
                    turned_back.push((before.id.clone(), tag.clone()));
                }
            }
            let after = ticket_assignment(connection, &before.id)?;
            assignments.push(AssignmentWrite { before, after });
        }
        let change = remember(
            connection,
            &Undo::Setup {
                types,
                tickets: assignments,
                fields,
                paused,
                converted_tickets,
                turned_back,
                kept_tags,
            },
        )?;
        Ok(SetupAnswer::Applied(AppliedSetup {
            change,
            setup: setup(connection)?,
            affected_tickets: preview.affected_tickets,
        }))
    })
}

fn undo_assignments(
    connection: &Connection,
    tickets: Vec<AssignmentWrite>,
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
        if current.chosen != written.after.chosen
            || current.type_tag != written.after.type_tag
            || current.type_history != written.after.type_history
            || current.status_history != written.after.status_history
            || (written.before.chosen.is_some() && !previous_live)
        {
            skipped.push(current.reference);
        } else {
            set_assignment(
                connection,
                &current.id,
                current.chosen.as_deref(),
                written.before.chosen.as_deref(),
                None,
            )?;
            if let Some(tag) = &written.before.type_tag {
                if tag_conversion::alias(connection, tag)?.is_some() {
                    tag_conversion::project_incoming_tags(
                        connection,
                        &current.id,
                        &mut std::collections::BTreeSet::from([tag.clone()]),
                    )?;
                } else {
                    tag_conversion::restore_explicit_tag(connection, &current.id, tag)?;
                }
            }
            restored.push(current.reference);
        }
    }
    Ok((restored, skipped))
}

fn undo_setup(connection: &Connection, change: &str) -> Result<SetupUndone, Error> {
    let Undo::Setup {
        types,
        tickets,
        fields,
        paused,
        converted_tickets,
        turned_back,
        kept_tags,
    } = take_undo(connection, change)?
    else {
        return Err(validation("this is a ticket change, not a setup change"));
    };
    with_setup_actor(connection, || {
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
        let (restored, skipped) = undo_assignments(connection, tickets)?;
        for (id, tag) in turned_back {
            if restored.contains(&ticket_assignment(connection, &id)?.reference) {
                tag_conversion::remove_restored_tag(connection, &id, &tag)?;
            }
        }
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
            restored_tickets: count(restored.len() + converted_tickets.len()),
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
    connection
        .prepare_cached(
            "UPDATE tickets SET type_id = ?2 WHERE chosen_type = ?1 AND type_tag IS NULL AND type_id IS NOT ?2",
        )?
        .execute(params![id, effective])?;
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

fn undo_change_tickets(connection: &Connection, change: &str) -> Result<UndoneTickets, Error> {
    let Undo::Tickets { tickets } = take_undo(connection, change)? else {
        return Err(validation("this is a setup change, not a ticket change"));
    };
    with_setup_actor(connection, || {
        let (restored, skipped_tickets) = undo_assignments(connection, tickets)?;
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
            Ok(WorkflowCounts {
                ticket_types,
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
