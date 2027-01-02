//! Ticket fields (ADR 0071): the fields a Project defines and the values tickets hold.
//!
//! [`Def::normalize`] is the one place that checks a value and gives it its stored form.
//! The command line, JSON writes and sync all use it. A value belongs to a ticket and a
//! field, not to a Project, so it stays when the ticket's type or Project changes, and it
//! may arrive before its field.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::format::named::Migration;
use crate::format::{ChangeToken::Moves, Storage, Table};
use crate::ordered_names::{self, GAP};
use crate::sync_files::{SyncValue, canonical_number, is_guid};
use crate::write_scope::{self, WriteScope};
use crate::{Error, StatusPlace, TicketTagColor, Workspace, history, projects};

// Existing per-owner ranks fit in 52 bits. Give each owner a disjoint tier
// while keeping every rank representable exactly as a JavaScript integer.
const RANK_TIER: i64 = 1 << 52;
const MAX_RANK: i64 = (1 << 53) - 1;

pub(crate) fn read_project_rank(text: &str) -> Option<i64> {
    let rank: i64 = text.parse().ok()?;
    (-MAX_RANK..=MAX_RANK).contains(&rank).then_some(rank)
}

fn default_rank_sql(placement: &str) -> String {
    format!(
        "MAX(-{RANK_TIER} + 1, MIN({RANK_TIER} - 1, {placement}.position))
        + CASE {placement}.workspace WHEN 1 THEN -{RANK_TIER} ELSE {RANK_TIER} END"
    )
}

fn workspace_owns_sql(field: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM project_fields owner WHERE owner.field_id = {field} AND owner.workspace = 1)"
    )
}

// An older local placement can arrive before or after its field's promotion.
// Its original settings already act as overrides once the Workspace owns it.
fn local_setting_sql(placement: &str, column: &str, original: &str) -> String {
    format!("COALESCE({placement}.{column}, CASE {placement}.inherited WHEN 0 THEN {original} END)")
}

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[
        Migration {
            id: "fields.ticket-fields",
            requires: &[],
            apply: migrate,
            tables: &[
                Table::exported("ticket_fields", "id, name, type", Moves),
                Table::exported(
                    "project_fields",
                    "id, project_id, field_id, position, on_cards, types, trashed",
                    Moves,
                ),
                Table::exported("ticket_field_values", "ticket_id, field_id, value", Moves),
            ],
        },
        Migration {
            id: "fields.ticket-field-options",
            requires: &["fields.ticket-fields"],
            apply: migrate_options,
            tables: &[Table::exported(
                "ticket_field_options",
                "id, field_id, name, color, position, trashed",
                Moves,
            )],
        },
        Migration {
            id: "fields.workspace-placement",
            requires: &["fields.ticket-fields"],
            apply: |connection| {
                crate::format::add_column_if_missing(
                    connection,
                    "project_fields",
                    "workspace",
                    "INTEGER NOT NULL DEFAULT 0 CHECK (workspace = 0 OR (workspace = 1 AND project_id IS NULL))",
                )?;
                connection.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS project_fields_workspace_by_field ON project_fields(field_id) WHERE workspace = 1")?;
                Ok(())
            },
            tables: &[Table::exported(
                "project_fields",
                "id, project_id, field_id, position, on_cards, types, trashed, workspace",
                Moves,
            )],
        },
        Migration {
            id: "fields.project-placement-overrides",
            requires: &["fields.workspace-placement"],
            apply: migrate_placement_overrides,
            tables: &[Table::exported(
                "project_fields",
                "id, project_id, field_id, position, on_cards, types, trashed, workspace, inherited, position_override, cards_override, types_override",
                Moves,
            )],
        },
        Migration {
            id: "fields.promotion-sync-fence",
            requires: &[
                "fields.project-placement-overrides",
                "fields.ticket-field-options",
            ],
            apply: migrate_promotion_fence,
            tables: &[
                Table::exported("ticket_fields", "id, name, type, promotion_fence", Moves),
                Table::exported(
                    "ticket_field_options",
                    "id, field_id, name, color, position, trashed, promotion_fence",
                    Moves,
                ),
            ],
        },
    ],
};

fn migrate_promotion_fence(connection: &Transaction<'_>) -> Result<(), Error> {
    for table in ["ticket_fields", "ticket_field_options"] {
        crate::format::add_column_if_missing(
            connection,
            table,
            "promotion_fence",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    Ok(())
}

fn migrate_placement_overrides(connection: &Transaction<'_>) -> Result<(), Error> {
    for (column, definition) in [
        (
            "inherited",
            "INTEGER NOT NULL DEFAULT 0 CHECK (inherited = 0 OR (inherited = 1 AND project_id IS NOT NULL))",
        ),
        ("position_override", "INTEGER"),
        ("cards_override", "INTEGER"),
        ("types_override", "TEXT"),
    ] {
        crate::format::add_column_if_missing(connection, "project_fields", column, definition)?;
    }
    connection.execute_batch("CREATE INDEX IF NOT EXISTS project_fields_by_project_and_field ON project_fields(project_id, field_id);
        CREATE INDEX IF NOT EXISTS project_field_overrides_by_project ON project_fields(project_id) WHERE inherited = 1 OR position_override IS NOT NULL;")?;
    Ok(())
}

fn migrate_options(connection: &Transaction<'_>) -> Result<(), Error> {
    // No key names the field: an option may arrive before it.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS ticket_field_options (
            id TEXT NOT NULL PRIMARY KEY,
            field_id TEXT NOT NULL,
            name TEXT NOT NULL,
            color TEXT NOT NULL DEFAULT 'neutral',
            position INTEGER NOT NULL DEFAULT 0,
            trashed INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS ticket_field_options_by_field ON ticket_field_options(field_id);",
    )?;
    crate::sync::migrate_field_option_capture(connection)
}

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    // No key names the field or the Project: either may arrive after what names it.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS ticket_fields (
            id TEXT NOT NULL PRIMARY KEY,
            name TEXT NOT NULL,
            type TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS project_fields (
            id TEXT NOT NULL PRIMARY KEY,
            project_id TEXT,
            field_id TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            on_cards INTEGER NOT NULL DEFAULT 0,
            types TEXT NOT NULL DEFAULT '[]',
            trashed INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS project_fields_by_project ON project_fields(project_id);
         CREATE INDEX IF NOT EXISTS project_fields_by_field ON project_fields(field_id);
         CREATE TABLE IF NOT EXISTS ticket_field_values (
            ticket_id TEXT NOT NULL,
            field_id TEXT NOT NULL,
            value TEXT NOT NULL,
            PRIMARY KEY (ticket_id, field_id));",
    )?;
    crate::sync::migrate_field_capture(connection)
}

/// What a field holds. A field's type never changes.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    Text,
    Number,
    Date,
    Link,
    Checkbox,
    /// One of the field's options.
    Single,
    /// Any number of the field's options.
    Multiple,
    /// Where a Project shows the assigned Agent. It holds no values of its own.
    Agent,
}

impl FieldType {
    pub const ALL: [Self; 8] = [
        Self::Text,
        Self::Number,
        Self::Date,
        Self::Link,
        Self::Checkbox,
        Self::Single,
        Self::Multiple,
        Self::Agent,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Date => "date",
            Self::Link => "link",
            Self::Checkbox => "checkbox",
            Self::Single => "single",
            Self::Multiple => "multiple",
            Self::Agent => "agent",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// What a value of this type looks like, for errors.
    fn accepts(self) -> &'static str {
        match self {
            Self::Text => "one line of text",
            Self::Number => "a number with at most 15 significant digits, up to 10^18",
            Self::Date => "a calendar day as YYYY-MM-DD",
            Self::Link => "an http://, https:// or ticketd:// link",
            Self::Checkbox => "true or false",
            Self::Single => "the name or ID of one option",
            Self::Multiple => "a list of option names or IDs",
            Self::Agent => "no value",
        }
    }
}

/// The value of one field on one ticket.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketFieldValue {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    /// Text, a number, `true`, or for a choice field a [`FieldOption`] or a list of them.
    #[cfg_attr(
        feature = "desktop-bindings",
        ts(
            type = "string | number | boolean | import(\"./FieldOption\").FieldOption | Array<import(\"./FieldOption\").FieldOption>"
        )
    )]
    pub value: Value,
}

/// One option of a choice field, as output shows it. Every Project using the field
/// shares it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOption {
    pub id: String,
    pub name: String,
    pub color: TicketTagColor,
}

/// A deleted option; [`Workspace::restore_field_option`] takes it back.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldOptionRemoval {
    pub id: String,
    pub name: String,
    /// Tickets holding it in any Project, those in Trash excluded.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub tickets: u64,
}

/// A field as a history entry names it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketFieldRef {
    pub id: String,
    pub name: String,
}

impl FromSql for TicketFieldRef {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?).map_err(|error| FromSqlError::Other(Box::new(error)))
    }
}

/// The `field` of the history row `row`, read as a [`TicketFieldRef`].
pub(crate) fn history_sql(row: &str) -> String {
    format!(
        "(SELECT json_object('id', tf.id, 'name', tf.name) FROM ticket_fields tf
          WHERE tf.id = substr({row}.kind, 7) AND {row}.kind LIKE 'field:%')"
    )
}

/// One field of a Project.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectField {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    /// The definition belongs to the Workspace.
    #[serde(default)]
    pub workspace: bool,
    /// The effective rank in this view, comparable across owners.
    #[serde(default)]
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub position: i64,
    #[serde(default)]
    pub position_overridden: bool,
    #[serde(default)]
    pub cards_overridden: bool,
    #[serde(default)]
    pub types_overridden: bool,
    pub on_cards: bool,
    /// The ticket types it shows on; empty means all.
    pub types: Vec<String>,
    /// Tickets of the Project holding a value, those in Trash excluded.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub tickets: u64,
    /// Those of them whose type the field is not shown on: they keep their value.
    #[serde(default)]
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub kept: u64,
    /// A choice field's options in order.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<FieldOption>,
}

/// One field of a Project, as the app's list of Projects carries it.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectFieldColumn {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    pub workspace: bool,
    /// The default rank, comparable across owners.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub position: i64,
    pub on_cards: bool,
    /// The ticket types it shows on; empty means all.
    pub types: Vec<String>,
    /// A choice field's options in order.
    pub options: Vec<FieldOption>,
}

/// A Project's differences from the placement of a field in its owning catalog.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectFieldOverride {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional, type = "number"))]
    pub position: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub on_cards: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub types: Option<Vec<String>>,
    pub excluded: bool,
}

/// A field removed from a Project; [`Workspace::restore_project_field`] takes it back.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFieldRemoval {
    pub id: String,
    pub name: String,
    /// Tickets holding a value. A Workspace deletion includes Trash.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
    pub tickets: u64,
}

/// Outcome of deleting a Workspace field against a previous impact preview.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", content = "preview", rename_all = "snake_case")]
pub enum WorkspaceFieldDelete {
    Deleted(ProjectFieldRemoval),
    Changed(ProjectFieldRemoval),
}

/// What to change about one field; what is left out stays.
#[derive(Debug, Default, Clone)]
pub struct ProjectFieldEdit {
    pub name: Option<String>,
    pub on_cards: Option<bool>,
    /// Replaces the ticket types; empty means all.
    pub types: Option<Vec<String>>,
}

/// An option as stored, deleted ones included.
#[derive(Debug, Clone, Deserialize)]
struct Choice {
    id: String,
    name: String,
    color: TicketTagColor,
    position: i64,
    trashed: u8,
}

/// The options of the field `field`, an SQL expression, as JSON for [`def_at`].
pub(crate) fn options_sql(field: &str) -> String {
    format!(
        "(SELECT json_group_array(json_object('id', o.id, 'name', o.name, 'color', o.color,
            'position', o.position, 'trashed', o.trashed))
           FROM ticket_field_options o WHERE o.field_id = {field})"
    )
}

/// A field as a value is checked against it.
#[derive(Clone)]
pub(crate) struct Def {
    pub id: String,
    pub name: String,
    pub kind: FieldType,
    /// In order; empty unless it is a choice field.
    options: Vec<Choice>,
}

/// The option a text names by id or name. Two of one name are never picked between.
fn pick<'a>(
    field: &str,
    options: impl Iterator<Item = &'a Choice> + Clone,
    text: &str,
) -> Result<&'a Choice, Error> {
    if let Some(option) = options.clone().find(|option| option.id == text) {
        return Ok(option);
    }
    let lower = text.trim().to_lowercase();
    let mut named = options
        .clone()
        .filter(|option| option.name.to_lowercase() == lower);
    match (named.next(), named.next()) {
        (Some(option), None) => Ok(option),
        (Some(first), Some(second)) => Err(Error::TicketField(format!(
            "two options of '{field}' are named '{text}'; use an ID: {}, {}",
            first.id, second.id
        ))),
        (None, _) => {
            let choices: Vec<_> = options.map(|option| option.name.as_str()).collect();
            Err(Error::TicketField(if choices.is_empty() {
                format!("'{text}' is not an option of '{field}'; it has none")
            } else {
                format!(
                    "'{text}' is not an option of '{field}'; choose one of: {}",
                    choices.join(", ")
                )
            }))
        }
    }
}

/// The option ids a stored value names.
fn members(value: &SyncValue) -> Vec<&str> {
    match value {
        SyncValue::Text(id) => vec![id],
        SyncValue::Set(ids) => ids.iter().map(String::as_str).collect(),
        SyncValue::Number(_) | SyncValue::Flag(_) => Vec::new(),
    }
}

impl Def {
    fn is_choice(&self) -> bool {
        matches!(self.kind, FieldType::Single | FieldType::Multiple)
    }

    /// The options that aren't deleted.
    fn live(&self) -> impl Iterator<Item = &Choice> + Clone {
        self.options.iter().filter(|option| option.trashed == 0)
    }

    /// The options a stored value shows: not the deleted ones, nor one that hasn't arrived.
    fn chosen(&self, stored: &SyncValue) -> Vec<&Choice> {
        let ids = members(stored);
        self.live()
            .filter(|option| ids.contains(&option.id.as_str()))
            .collect()
    }

    /// The stored form of some option ids.
    fn choice_value(&self, ids: BTreeSet<String>) -> Option<SyncValue> {
        match self.kind {
            FieldType::Single => ids.into_iter().next().map(SyncValue::Text),
            _ => (!ids.is_empty()).then_some(SyncValue::Set(ids)),
        }
    }

    /// What a person sees of a stored value, in its stored form.
    fn visible(&self, stored: &SyncValue) -> Option<SyncValue> {
        if !self.is_choice() {
            return Some(stored.clone());
        }
        let ids = self
            .chosen(stored)
            .into_iter()
            .map(|option| option.id.clone());
        self.choice_value(ids.collect())
    }

    /// What to store for `new`. Multiple choice keeps the options nobody can see, so that
    /// restoring a deleted one brings it back.
    fn keeping_hidden(&self, new: Option<SyncValue>, old: Option<&SyncValue>) -> Option<SyncValue> {
        let (FieldType::Multiple, Some(old)) = (self.kind, old) else {
            return new;
        };
        let seen: Vec<&str> = self.chosen(old).iter().map(|o| o.id.as_str()).collect();
        let mut ids: BTreeSet<String> = members(old)
            .into_iter()
            .filter(|id| !seen.contains(id))
            .map(str::to_owned)
            .collect();
        ids.extend(new.iter().flat_map(members).map(str::to_owned));
        self.choice_value(ids)
    }

    fn refuse(&self, input: &Value) -> Error {
        Error::TicketField(format!(
            "{input} is not a value for '{}'; it takes {}",
            self.name,
            self.kind.accepts()
        ))
    }

    /// The option ids a caller names: one text, or for multiple choice a list.
    fn choose(&self, input: &Value) -> Result<Option<SyncValue>, Error> {
        let texts: Vec<&str> = match input {
            Value::Null => Vec::new(),
            Value::String(text) if text.trim().is_empty() => Vec::new(),
            Value::String(text) => vec![text],
            Value::Array(list) if self.kind == FieldType::Multiple => list
                .iter()
                .map(Value::as_str)
                .collect::<Option<_>>()
                .ok_or_else(|| self.refuse(input))?,
            _ => return Err(self.refuse(input)),
        };
        let ids = texts
            .into_iter()
            .map(|text| Ok(pick(&self.name, self.live(), text.trim())?.id.clone()))
            .collect::<Result<_, Error>>()?;
        Ok(self.choice_value(ids))
    }

    /// The stored form of a value from a ticket's file. An option id is kept even when
    /// the option is deleted or has not arrived yet.
    pub(crate) fn arriving(&self, value: &SyncValue) -> Result<Option<SyncValue>, Error> {
        if !self.is_choice() {
            return self.normalize(&input_of(value));
        }
        // An empty text empties a choice as it does every other type.
        if matches!(value, SyncValue::Text(text) if text.trim().is_empty()) {
            return Ok(None);
        }
        let given = members(value);
        if given.is_empty() || (self.kind == FieldType::Single && given.len() > 1) {
            return Err(self.refuse(&input_of(value)));
        }
        let ids = given
            .into_iter()
            .map(|text| {
                Ok(if is_guid(text) {
                    text.to_owned()
                } else {
                    pick(&self.name, self.live(), text)?.id.clone()
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(self.choice_value(ids))
    }

    /// The stored form of `input`, or `None` when it empties the field.
    pub(crate) fn normalize(&self, input: &Value) -> Result<Option<SyncValue>, Error> {
        if self.kind == FieldType::Agent {
            return Err(Error::TicketField(format!(
                "'{}' holds no value of its own; use --assigned-agent or \"assigned_agent\"",
                self.name
            )));
        }
        let refuse = || self.refuse(input);
        let text = match input {
            Value::Null => return Ok(None),
            Value::String(text) if text.trim().is_empty() => return Ok(None),
            Value::String(text) => Some(text.trim()),
            _ => None,
        };
        let value = match self.kind {
            FieldType::Text => text
                .filter(|text| !text.contains(['\n', '\r']))
                .map(|text| SyncValue::Text(text.into())),
            FieldType::Number => match (text, input) {
                (Some(text), _) => number(text),
                (None, Value::Number(given)) => number(&given.to_string()),
                _ => None,
            }
            .map(SyncValue::Number),
            FieldType::Date => text
                .filter(|text| is_day(text))
                .map(|text| SyncValue::Text(text.into())),
            FieldType::Link => text
                .filter(|text| is_link(text))
                .map(|text| SyncValue::Text(text.into())),
            FieldType::Checkbox => {
                // `yes` and `no` can only mean a tick and no tick.
                let is = |text: &str, words: [&str; 2]| {
                    words.iter().any(|word| text.eq_ignore_ascii_case(word))
                };
                let ticked = match (text, input) {
                    (Some(text), _) if is(text, ["true", "yes"]) => true,
                    (Some(text), _) if is(text, ["false", "no"]) => false,
                    (None, Value::Bool(ticked)) => *ticked,
                    _ => return Err(refuse()),
                };
                // An unticked checkbox is empty.
                return Ok(ticked.then_some(SyncValue::Flag(true)));
            }
            FieldType::Single | FieldType::Multiple => return self.choose(input),
            FieldType::Agent => return Err(refuse()),
        };
        value.map(Some).ok_or_else(refuse)
    }

    /// The value as output shows it; `None` when what is stored does not fit the type,
    /// which only a file that arrived before its field can bring.
    fn shown(&self, stored: &SyncValue) -> Option<Value> {
        self.shown_with_options(&self.options, stored)
    }

    fn shown_with_options(&self, options: &[Choice], stored: &SyncValue) -> Option<Value> {
        match self.kind {
            FieldType::Single => {
                let option = match stored {
                    SyncValue::Text(id) => options
                        .iter()
                        .find(|option| option.trashed == 0 && option.id == *id),
                    SyncValue::Set(ids) => options
                        .iter()
                        .find(|option| option.trashed == 0 && ids.contains(&option.id)),
                    _ => None,
                }?;
                Some(serde_json::json!({
                    "id": option.id, "name": option.name, "color": option.color
                }))
            }
            FieldType::Multiple => {
                let list: Vec<Value> = match stored {
                    SyncValue::Set(ids) => options
                        .iter()
                        .filter(|option| option.trashed == 0 && ids.contains(&option.id))
                        .map(|option| {
                            serde_json::json!({
                                "id": option.id, "name": option.name, "color": option.color
                            })
                        })
                        .collect(),
                    SyncValue::Text(id) => options
                        .iter()
                        .filter(|option| option.trashed == 0 && option.id == *id)
                        .map(|option| {
                            serde_json::json!({
                                "id": option.id, "name": option.name, "color": option.color
                            })
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                (!list.is_empty()).then_some(Value::Array(list))
            }
            FieldType::Text => match stored {
                SyncValue::Text(text) => {
                    let trimmed = text.trim();
                    (!trimmed.is_empty() && !trimmed.contains(['\n', '\r']))
                        .then(|| Value::String(trimmed.to_owned()))
                }
                _ => None,
            },
            FieldType::Number => match stored {
                SyncValue::Number(text) => number(text).and_then(|n| serde_json::from_str(&n).ok()),
                SyncValue::Text(text) => {
                    let trimmed = text.trim();
                    (!trimmed.is_empty())
                        .then(|| number(trimmed).and_then(|n| serde_json::from_str(&n).ok()))
                        .flatten()
                }
                _ => None,
            },
            FieldType::Date => match stored {
                SyncValue::Text(text) => {
                    let trimmed = text.trim();
                    is_day(trimmed).then(|| Value::String(trimmed.to_owned()))
                }
                _ => None,
            },
            FieldType::Link => match stored {
                SyncValue::Text(text) => {
                    let trimmed = text.trim();
                    (!trimmed.is_empty() && is_link(trimmed))
                        .then(|| Value::String(trimmed.to_owned()))
                }
                _ => None,
            },
            FieldType::Checkbox => match stored {
                SyncValue::Flag(true) => Some(Value::Bool(true)),
                SyncValue::Text(text) => {
                    let trimmed = text.trim();
                    (trimmed.eq_ignore_ascii_case("true") || trimmed.eq_ignore_ascii_case("yes"))
                        .then_some(Value::Bool(true))
                }
                _ => None,
            },
            FieldType::Agent => None,
        }
    }
}

/// A number in its one spelling, refusing one that would not be kept exactly.
fn number(text: &str) -> Option<String> {
    let mantissa = text.split(['e', 'E']).next().unwrap_or_default();
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    if digits.trim_matches('0').len() > 15 {
        return None;
    }
    canonical_number(text.parse().ok()?)
}

fn is_link(text: &str) -> bool {
    !text.chars().any(|c| c.is_whitespace() || c.is_control())
        && url::Url::parse(text).is_ok_and(|url| match url.scheme() {
            "http" | "https" => url.host_str().is_some(),
            scheme => scheme == "ticketd",
        })
}

/// A stored value as [`Def::normalize`] reads it.
fn input_of(value: &SyncValue) -> Value {
    match value {
        SyncValue::Text(text) => Value::String(text.clone()),
        SyncValue::Number(number) => {
            serde_json::from_str(number).unwrap_or_else(|_| Value::String(number.clone()))
        }
        SyncValue::Flag(flag) => Value::Bool(*flag),
        SyncValue::Set(members) => members.iter().cloned().map(Value::String).collect(),
    }
}

impl Def {
    /// A value as history words it, empty for no value: options by their names now.
    fn words(&self, value: Option<&SyncValue>) -> String {
        match value {
            None => String::new(),
            Some(value) if self.is_choice() => {
                let names: Vec<_> = self.chosen(value).iter().map(|o| o.name.as_str()).collect();
                names.join(", ")
            }
            Some(SyncValue::Text(text) | SyncValue::Number(text)) => text.clone(),
            Some(SyncValue::Flag(flag)) => flag.to_string(),
            Some(SyncValue::Set(members)) => members.iter().cloned().collect::<Vec<_>>().join(", "),
        }
    }
}

/// The field whose id, name, type and options start at column `first`. `None` for a
/// type a later ticketd added, which is left alone.
fn def_at(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Option<Def>> {
    let kind: String = row.get(first + 2)?;
    let Some(kind) = FieldType::parse(&kind) else {
        return Ok(None);
    };
    Ok(Some(Def {
        id: row.get(first)?,
        name: row.get(first + 1)?,
        kind,
        options: options_at(row, first + 3)?,
    }))
}

fn options_at(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Vec<Choice>> {
    let json: String = row.get(column)?;
    let mut options: Vec<Choice> = serde_json::from_str(&json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })?;
    in_order(&mut options);
    Ok(options)
}

fn in_order(options: &mut [Choice]) {
    options.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
}

pub(crate) fn defs(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Def>, Error> {
    Ok(connection
        .prepare_cached(sql)?
        .query_map(params, |row| def_at(row, 0))?
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()?)
}

/// Whether `text` is a calendar day, as a field stores it.
pub(crate) fn is_day(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digit = |i: usize| -> Option<u32> {
        let b = bytes[i];
        b.is_ascii_digit().then(|| u32::from(b - b'0'))
    };
    let Some(year) = (|| Some(digit(0)? * 1000 + digit(1)? * 100 + digit(2)? * 10 + digit(3)?))()
    else {
        return false;
    };
    let Some(month) = (|| Some(digit(5)? * 10 + digit(6)?))() else {
        return false;
    };
    let Some(day) = (|| Some(digit(8)? * 10 + digit(9)?))() else {
        return false;
    };
    chrono::NaiveDate::from_ymd_opt(year as i32, month, day).is_some()
}

/// Whether some Project uses the field whose ID is the SQL expression `field`. It is
/// never stored: a value of its own would sync apart from the rows it follows from, and
/// one desktop's removal could then hide a field another just gave a Project.
pub(crate) fn used_sql(field: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM project_fields used WHERE used.field_id = {field}
            AND used.trashed = 0 AND (used.workspace = 1 OR (used.project_id IS NOT NULL AND used.inherited = 0))
            AND NOT EXISTS (SELECT 1 FROM project_fields removed
                WHERE removed.field_id = {field} AND removed.workspace = 1 AND removed.trashed = 1))"
    )
}

/// Portable Markdown uses IDs for excluded values and Workspace-related name collisions.
pub(crate) fn explicit_export_field_ids(
    connection: &Connection,
    ticket: &crate::Ticket,
) -> Result<BTreeSet<String>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT f.id, f.name, p.workspace, EXISTS (SELECT 1 FROM project_fields local
                    WHERE local.project_id = ?1 AND local.field_id = f.id AND local.trashed = 1)
           FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
          WHERE (p.workspace = 1 OR p.project_id = ?1) AND p.inherited = 0 AND p.trashed = 0 AND {}",
        used_sql("f.id"),
    ))?;
    let names = statement.query_map([ticket.project_id.as_deref()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, bool>(2)?,
            row.get::<_, bool>(3)?,
        ))
    })?;
    let mut same_name = BTreeMap::<String, (BTreeSet<String>, bool)>::new();
    let mut explicit = BTreeSet::new();
    for name in names {
        let (id, name, workspace, excluded) = name?;
        if excluded {
            if !ticket.fields.iter().any(|field| field.id == id) {
                continue;
            }
            explicit.insert(id.clone());
        }
        let (ids, has_workspace) = same_name.entry(name.to_lowercase()).or_default();
        ids.insert(id);
        *has_workspace |= workspace;
    }
    for field in &ticket.fields {
        if let Some((ids, true)) = same_name.get_mut(&field.name.to_lowercase()) {
            ids.insert(field.id.clone());
        }
    }
    explicit.extend(
        same_name
            .into_iter()
            .filter(|(_, (ids, workspace))| ids.len() > 1 && *workspace)
            .flat_map(|(_, (ids, _))| ids),
    );
    Ok(explicit)
}

/// The field with this id, used or not.
pub(crate) fn by_id(connection: &Connection, field_id: &str) -> Result<Option<Def>, Error> {
    Ok(defs(
        connection,
        &format!(
            "SELECT f.id, f.name, f.type, {} FROM ticket_fields f WHERE f.id = ?1",
            options_sql("f.id")
        ),
        [field_id],
    )?
    .pop())
}

fn pick_by_name<'a>(
    candidates: &'a [Def],
    key: &str,
    lower: &str,
) -> Result<Option<&'a Def>, Error> {
    let mut named = candidates
        .iter()
        .filter(|def| def.name.to_lowercase() == lower);
    let Some(first) = named.next() else {
        return Ok(None);
    };
    if let Some(second) = named.next() {
        let mut ids = vec![first.id.as_str(), second.id.as_str()];
        ids.extend(named.map(|def| def.id.as_str()));
        return Err(Error::TicketField(format!(
            "two fields are named '{key}'; use an ID: {}",
            ids.join(", ")
        )));
    }
    Ok(Some(first))
}

fn not_a_field(of_project: &[Def], key: &str) -> Error {
    Error::TicketField(if of_project.is_empty() {
        format!("'{key}' is not a field; none are available for this ticket")
    } else {
        let choices: Vec<&str> = of_project.iter().map(|def| def.name.as_str()).collect();
        format!(
            "'{key}' is not a field available to this ticket; choose one of: {}",
            choices.join(", ")
        )
    })
}

pub(crate) fn available_defs(
    connection: &Connection,
    project_id: Option<&str>,
) -> Result<Vec<Def>, Error> {
    defs(
        connection,
        &format!(
            "SELECT f.id, f.name, f.type, {} FROM ticket_fields f
              WHERE EXISTS (SELECT 1 FROM project_fields p WHERE p.field_id = f.id
                  AND (p.project_id = ?1 OR p.workspace = 1) AND p.inherited = 0 AND p.trashed = 0)
              AND NOT EXISTS (SELECT 1 FROM project_fields local WHERE local.project_id = ?1
                  AND local.field_id = f.id AND local.trashed = 1)
              AND {} ORDER BY f.name, f.id",
            options_sql("f.id"),
            used_sql("f.id"),
        ),
        [project_id],
    )
}

/// The field a caller names on a ticket: by id, then by name among the fields of the
/// ticket's Project, then among those the ticket holds a value for.
pub(crate) fn find(
    connection: &Connection,
    ticket_id: &str,
    project_id: Option<&str>,
    key: &str,
) -> Result<Def, Error> {
    let removed_here = "EXISTS (SELECT 1 FROM project_fields r
        WHERE r.project_id = ?2 AND r.field_id = f.id AND r.trashed = 1)";
    if let Some(def) = defs(
        connection,
        &format!(
            "SELECT f.id, f.name, f.type, {} FROM ticket_fields f
              WHERE f.id = ?1 AND {} AND NOT {removed_here}",
            options_sql("f.id"),
            used_sql("f.id")
        ),
        params![key, project_id],
    )?
    .pop()
    {
        return Ok(def);
    }
    let of_project = available_defs(connection, project_id)?;
    let lower = key.trim().to_lowercase();
    if let Some(def) = pick_by_name(&of_project, key, &lower)? {
        return Ok(def.clone());
    }
    let held = defs(
        connection,
        &format!(
            "SELECT f.id, f.name, f.type, {} FROM ticket_field_values v
               JOIN ticket_fields f ON f.id = v.field_id
              WHERE v.ticket_id = ?1 AND {} AND NOT {removed_here}",
            options_sql("f.id"),
            used_sql("f.id")
        ),
        params![ticket_id, project_id],
    )?;
    if let Some(def) = pick_by_name(&held, key, &lower)? {
        return Ok(def.clone());
    }
    Err(not_a_field(&of_project, key))
}

fn store(
    connection: &Connection,
    ticket_id: &str,
    field_id: &str,
    value: Option<&SyncValue>,
) -> Result<(), Error> {
    match value {
        Some(value) => connection
            .prepare_cached(
                "INSERT INTO ticket_field_values (ticket_id, field_id, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT(ticket_id, field_id) DO UPDATE SET value = excluded.value",
            )?
            .execute(params![ticket_id, field_id, serde_json::to_string(value)?])?,
        None => connection
            .prepare_cached(
                "DELETE FROM ticket_field_values WHERE ticket_id = ?1 AND field_id = ?2",
            )?
            .execute([ticket_id, field_id])?,
    };
    Ok(())
}

/// Write the values a change names, keyed by field name or id. A key of `expected` guards
/// its field alone: a change based on an older value is refused as a whole. Returns
/// whether any value changed.
pub(crate) fn change(
    scope: &WriteScope<'_>,
    ticket_id: &str,
    reference: &str,
    project_id: Option<&str>,
    fields: &BTreeMap<String, Value>,
    expected: &BTreeMap<String, Value>,
    agent: Option<&str>,
) -> Result<bool, Error> {
    if fields.is_empty() && expected.is_empty() {
        return Ok(false);
    }
    let of_project = available_defs(scope, project_id)?;
    change_with_defs(
        scope,
        (ticket_id, reference, project_id),
        &of_project,
        false,
        fields,
        expected,
        agent,
    )
}

/// Like [`change`], reusing pre-loaded field definitions for `project_id` and skipping
/// the existing-values query when `known_empty` guarantees the ticket has no stored values.
pub(crate) fn change_with_defs(
    scope: &WriteScope<'_>,
    (ticket_id, reference, project_id): (&str, &str, Option<&str>),
    of_project: &[Def],
    known_empty: bool,
    fields: &BTreeMap<String, Value>,
    expected: &BTreeMap<String, Value>,
    agent: Option<&str>,
) -> Result<bool, Error> {
    if fields.is_empty() && expected.is_empty() {
        return Ok(false);
    }
    let removed_here = "EXISTS (SELECT 1 FROM project_fields r
        WHERE r.project_id = ?2 AND r.field_id = f.id AND r.trashed = 1)";
    let used = used_sql("f.id");
    let options = options_sql("f.id");
    let mut stored_raw: HashMap<String, String> = HashMap::new();
    let mut held: Vec<Def> = Vec::new();
    if !known_empty {
        let mut stmt = scope.prepare_cached(&format!(
            "SELECT v.field_id, v.value,
                    CASE WHEN f.id IS NOT NULL AND {used} AND NOT {removed_here} THEN 1 ELSE 0 END,
                    f.name, f.type,
                    CASE WHEN f.id IS NOT NULL AND {used} AND NOT {removed_here} THEN {options} ELSE '[]' END
               FROM ticket_field_values v
               LEFT JOIN ticket_fields f ON f.id = v.field_id
              WHERE v.ticket_id = ?1"
        ))?;
        let mut rows = stmt.query(params![ticket_id, project_id])?;
        while let Some(row) = rows.next()? {
            let field_id: String = row.get(0)?;
            let raw_value: String = row.get(1)?;
            stored_raw.insert(field_id.clone(), raw_value);
            let usable: bool = row.get(2)?;
            if usable
                && let Some(kind_text) = row.get::<_, Option<String>>(4)?
                && let Some(kind) = FieldType::parse(&kind_text)
            {
                held.push(Def {
                    id: field_id,
                    name: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    kind,
                    options: options_at(row, 5)?,
                });
            }
        }
    }
    let mut extra_keys: Vec<&str> = Vec::new();
    for key in expected.keys().chain(fields.keys()) {
        let key = key.as_str();
        if !of_project.iter().any(|def| def.id == key)
            && !held.iter().any(|def| def.id == key)
            && !extra_keys.contains(&key)
        {
            extra_keys.push(key);
        }
    }
    let extra_by_id: HashMap<String, Def> = match extra_keys.as_slice() {
        [] => HashMap::new(),
        [only] => defs(
            scope,
            &format!(
                "SELECT f.id, f.name, f.type, {options} FROM ticket_fields f
                  WHERE f.id = ?1 AND {used} AND NOT {removed_here}"
            ),
            params![only, project_id],
        )?
        .into_iter()
        .map(|def| (def.id.clone(), def))
        .collect(),
        keys => {
            let keys_json = serde_json::to_string(keys)?;
            defs(
                scope,
                &format!(
                    "SELECT f.id, f.name, f.type, {options} FROM ticket_fields f
                      WHERE f.id IN (SELECT value FROM json_each(?1)) AND {used} AND NOT {removed_here}"
                ),
                params![keys_json, project_id],
            )?
            .into_iter()
            .map(|def| (def.id.clone(), def))
            .collect()
        }
    };
    let resolve = |key: &str| -> Result<&Def, Error> {
        if let Some(def) = of_project.iter().find(|def| def.id == key) {
            return Ok(def);
        }
        if let Some(def) = held.iter().find(|def| def.id == key) {
            return Ok(def);
        }
        if let Some(def) = extra_by_id.get(key) {
            return Ok(def);
        }
        let lower = key.trim().to_lowercase();
        if let Some(def) = pick_by_name(of_project, key, &lower)? {
            return Ok(def);
        }
        if let Some(def) = pick_by_name(&held, key, &lower)? {
            return Ok(def);
        }
        Err(not_a_field(of_project, key))
    };
    let mut expectations = HashMap::new();
    for (key, value) in expected {
        let def = resolve(key)?;
        expectations.insert(def.id.clone(), def.normalize(value).ok());
    }
    let mut writes = BTreeMap::new();
    for (key, input) in fields {
        let def = resolve(key)?;
        let new = def.normalize(input)?;
        let old = stored_raw
            .get(&def.id)
            .map(|text| serde_json::from_str::<SyncValue>(text))
            .transpose()?;
        let seen = old.as_ref().and_then(|old| def.visible(old));
        if expectations
            .get(&def.id)
            .is_some_and(|expected| expected.as_ref() != Some(&seen))
        {
            return Err(Error::TicketChanged(reference.to_owned()));
        }
        let name = def.name.clone();
        if writes
            .insert(def.id.clone(), (def, old, seen, new))
            .is_some()
        {
            return Err(Error::TicketField(format!("'{name}' is set twice")));
        }
    }
    let mut changed = false;
    for (field_id, (def, old, seen, new)) in writes {
        if seen == new {
            continue;
        }
        let kept = def.keeping_hidden(new.clone(), old.as_ref());
        store(scope, ticket_id, &field_id, kept.as_ref())?;
        history::record(
            scope,
            ticket_id,
            &format!("field:{field_id}"),
            &def.words(seen.as_ref()),
            &def.words(new.as_ref()),
            agent,
        )?;
        changed = true;
    }
    Ok(changed)
}

/// Every value a ticket holds, as its file carries them: by field id, whether or not the
/// field is here.
pub(crate) fn file_values(
    connection: &Connection,
    ticket_id: &str,
) -> Result<Vec<(String, SyncValue)>, Error> {
    let rows = connection
        .prepare_cached("SELECT field_id, value FROM ticket_field_values WHERE ticket_id = ?1")?
        .query_map([ticket_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, value)| Ok((id, serde_json::from_str(&value)?)))
        .collect()
}

/// Take a value from a ticket's file. A field that is here checks it; one that has not
/// arrived keeps it as written.
pub(crate) fn apply_file_value(
    connection: &Connection,
    ticket_id: &str,
    field_id: &str,
    value: Option<&SyncValue>,
) -> Result<(), Error> {
    let value = match (by_id(connection, field_id)?, value) {
        // A refused value is that one file's fault: it is skipped, the rest syncs.
        (Some(def), Some(value)) => def.arriving(value).map_err(|error| match error {
            Error::TicketField(words) => Error::SyncFile(words),
            other => other,
        })?,
        (_, value) => value.cloned(),
    };
    store(connection, ticket_id, field_id, value.as_ref())
}

/// Short-circuited `used_sql("f.id")` when `w` (`workspace = 1`) and `p`
/// (`project_id = ticket.project_id`) are already left-joined on `field_id = f.id`.
const USED_JOINED_SQL: &str = "((w.id IS NOT NULL AND w.trashed = 0) \
    OR (w.id IS NULL AND ((p.id IS NOT NULL AND p.trashed = 0 AND p.inherited = 0) \
        OR EXISTS (SELECT 1 FROM project_fields used \
                    WHERE used.field_id = f.id AND used.trashed = 0 \
                      AND used.project_id IS NOT NULL AND used.inherited = 0))))";

/// The values the ticket row `row` shows, read as [`RowFields`] with the row's own query.
/// Excluded Workspace fields and values carried from other Projects are kept without a placement.
/// A deleted private placement is omitted, as before.
pub(crate) fn row_sql(row: &str) -> String {
    format!(
        "(SELECT json_group_array(json_object('id', f.id, 'name', f.name, 'type', f.type,
              'position', CASE WHEN p.trashed = 1 THEN NULL
                  WHEN w.id IS NOT NULL THEN COALESCE({}, {})
                  WHEN p.id IS NOT NULL THEN COALESCE(p.position_override, {}) END,
              'options', json({}), 'value', v.value))
            FROM ticket_field_values v
            JOIN ticket_fields f ON f.id = v.field_id
            LEFT JOIN project_fields p ON p.project_id = {row}.project_id AND p.field_id = f.id
            LEFT JOIN project_fields w ON w.workspace = 1 AND w.field_id = f.id
           WHERE v.ticket_id = {row}.id AND (COALESCE(p.trashed, 0) = 0 OR w.id IS NOT NULL)
             AND {USED_JOINED_SQL})",
        local_setting_sql("p", "position_override", &default_rank_sql("p")),
        default_rank_sql("w"),
        default_rank_sql("p"),
        options_sql("f.id"),
    )
}

/// The values of one ticket, in its Project's order.
pub(crate) struct RowFields(pub Vec<TicketFieldValue>);

impl FromSql for RowFields {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        #[derive(Deserialize)]
        struct Held {
            id: String,
            name: String,
            #[serde(rename = "type")]
            kind: String,
            position: Option<i64>,
            options: Vec<Choice>,
            value: String,
        }
        let parse = |error| FromSqlError::Other(Box::new(error));
        let text = value.as_str()?;
        if text == "[]" {
            return Ok(Self(Vec::new()));
        }
        let mut held: Vec<Held> = serde_json::from_str(text).map_err(parse)?;
        held.sort_by(|a, b| match (a.position, b.position) {
            (Some(left), Some(right)) => (left, &a.id).cmp(&(right, &b.id)),
            _ => {
                (a.position.is_none(), &a.name, &a.id).cmp(&(b.position.is_none(), &b.name, &b.id))
            }
        });
        let mut values = Vec::new();
        for mut field in held {
            // A type a later ticketd added is left alone.
            let Some(kind) = FieldType::parse(&field.kind) else {
                continue;
            };
            in_order(&mut field.options);
            let def = Def {
                id: field.id,
                name: field.name,
                kind,
                options: field.options,
            };
            let stored: SyncValue = serde_json::from_str(&field.value).map_err(parse)?;
            if let Some(value) = def.shown(&stored) {
                values.push(TicketFieldValue {
                    id: def.id,
                    name: def.name,
                    kind,
                    value,
                });
            }
        }
        Ok(Self(values))
    }
}

/// The values each ticket of a page shows, loaded in two flat queries instead of
/// per-ticket correlated JSON aggregation.
pub(crate) fn of_tickets(
    connection: &Connection,
    ids: &str,
) -> Result<HashMap<String, Vec<TicketFieldValue>>, Error> {
    struct HeldRow {
        ticket_id: String,
        field_id: String,
        name: String,
        kind: FieldType,
        position: Option<i64>,
        raw_value: String,
    }
    let mut statement = connection.prepare_cached(&format!(
        "SELECT v.ticket_id, f.id, f.name, f.type,
                CASE WHEN p.trashed = 1 THEN NULL
                     WHEN w.id IS NOT NULL THEN COALESCE({}, {})
                     WHEN p.id IS NOT NULL THEN COALESCE(p.position_override, {}) END,
                v.value
           FROM json_each(?1) j
           JOIN tickets t ON t.id = j.value
           JOIN ticket_field_values v ON v.ticket_id = t.id
           JOIN ticket_fields f ON f.id = v.field_id
           LEFT JOIN project_fields p ON p.project_id = t.project_id AND p.field_id = f.id
           LEFT JOIN project_fields w ON w.workspace = 1 AND w.field_id = f.id
          WHERE (COALESCE(p.trashed, 0) = 0 OR w.id IS NOT NULL)
            AND {USED_JOINED_SQL}",
        local_setting_sql("p", "position_override", &default_rank_sql("p")),
        default_rank_sql("w"),
        default_rank_sql("p"),
    ))?;
    let mut rows = statement.query([ids])?;
    let mut held: Vec<HeldRow> = Vec::new();
    let mut choice_fields: BTreeSet<String> = BTreeSet::new();
    while let Some(row) = rows.next()? {
        let kind_text: String = row.get(3)?;
        let Some(kind) = FieldType::parse(&kind_text) else {
            continue;
        };
        let field_id: String = row.get(1)?;
        if matches!(kind, FieldType::Single | FieldType::Multiple) {
            choice_fields.insert(field_id.clone());
        }
        held.push(HeldRow {
            ticket_id: row.get(0)?,
            field_id,
            name: row.get(2)?,
            kind,
            position: row.get(4)?,
            raw_value: row.get(5)?,
        });
    }
    drop(rows);
    drop(statement);
    if held.is_empty() {
        return Ok(HashMap::new());
    }
    let mut options_by_field: HashMap<String, Vec<Choice>> = HashMap::new();
    if !choice_fields.is_empty() {
        let field_ids_json = serde_json::to_string(&choice_fields)?;
        let mut opt_stmt = connection.prepare_cached(
            "SELECT field_id, id, name, color, position, trashed
               FROM ticket_field_options
              WHERE field_id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut opt_rows = opt_stmt.query([field_ids_json])?;
        while let Some(row) = opt_rows.next()? {
            let color_text: String = row.get(3)?;
            let color = serde_json::from_value(color_text.into())?;
            options_by_field
                .entry(row.get(0)?)
                .or_default()
                .push(Choice {
                    id: row.get(1)?,
                    name: row.get(2)?,
                    color,
                    position: row.get(4)?,
                    trashed: row.get(5)?,
                });
        }
        for options in options_by_field.values_mut() {
            in_order(options);
        }
    }
    let mut by_ticket: HashMap<String, Vec<HeldRow>> = HashMap::new();
    for item in held {
        by_ticket
            .entry(item.ticket_id.clone())
            .or_default()
            .push(item);
    }
    let mut result = HashMap::with_capacity(by_ticket.len());
    for (ticket_id, mut items) in by_ticket {
        items.sort_by(|a, b| match (a.position, b.position) {
            (Some(left), Some(right)) => (left, &a.field_id).cmp(&(right, &b.field_id)),
            _ => (a.position.is_none(), &a.name, &a.field_id).cmp(&(
                b.position.is_none(),
                &b.name,
                &b.field_id,
            )),
        });
        let mut values = Vec::with_capacity(items.len());
        for item in items {
            let stored: SyncValue = serde_json::from_str(&item.raw_value)?;
            let options = options_by_field
                .get(&item.field_id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let def = Def {
                id: item.field_id,
                name: item.name,
                kind: item.kind,
                options: Vec::new(),
            };
            if let Some(value) = def.shown_with_options(options, &stored) {
                values.push(TicketFieldValue {
                    id: def.id,
                    name: def.name,
                    kind: def.kind,
                    value,
                });
            }
        }
        result.insert(ticket_id, values);
    }
    Ok(result)
}

fn load_live_options(
    connection: &Connection,
    field_ids: &[&str],
) -> Result<HashMap<String, Vec<FieldOption>>, Error> {
    if field_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ids_json = serde_json::to_string(field_ids)?;
    let mut stmt = connection.prepare_cached(
        "SELECT field_id, id, name, color
           FROM ticket_field_options
          WHERE trashed = 0 AND field_id IN (SELECT value FROM json_each(?1))
          ORDER BY field_id, position, id",
    )?;
    let mut by_field: HashMap<String, Vec<FieldOption>> = HashMap::new();
    let mut rows = stmt.query([ids_json])?;
    while let Some(row) = rows.next()? {
        let color_text: String = row.get(3)?;
        let color: TicketTagColor = serde_json::from_value(color_text.into())?;
        by_field.entry(row.get(0)?).or_default().push(FieldOption {
            id: row.get(1)?,
            name: row.get(2)?,
            color,
        });
    }
    Ok(by_field)
}

/// The fields of every Project that has any, without their counts of tickets.
fn columns(
    connection: &Connection,
    workspace_only: bool,
) -> Result<BTreeMap<Option<String>, Vec<ProjectFieldColumn>>, Error> {
    let owner = if workspace_only {
        "p.workspace = 1".to_owned()
    } else {
        format!(
            "p.project_id IS NOT NULL AND p.inherited = 0 AND NOT {}",
            workspace_owns_sql("p.field_id")
        )
    };
    let mut statement = connection.prepare_cached(&format!(
        "SELECT p.project_id, f.id, f.name, f.type, p.on_cards, p.types, {}
           FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
          WHERE {owner} AND p.trashed = 0
          ORDER BY p.project_id, p.position, f.id",
        default_rank_sql("p"),
    ))?;
    let mut rows = statement.query([])?;
    let mut projects: BTreeMap<Option<String>, Vec<ProjectFieldColumn>> = BTreeMap::new();
    let mut choice_field_ids: BTreeSet<String> = BTreeSet::new();
    while let Some(row) = rows.next()? {
        let kind_text: String = row.get(3)?;
        let Some(kind) = FieldType::parse(&kind_text) else {
            continue;
        };
        let id: String = row.get(1)?;
        if matches!(kind, FieldType::Single | FieldType::Multiple) {
            choice_field_ids.insert(id.clone());
        }
        let types: String = row.get(5)?;
        let owner: Option<String> = row.get(0)?;
        let workspace = owner.is_none();
        projects.entry(owner).or_default().push(ProjectFieldColumn {
            options: Vec::new(),
            id,
            name: row.get(2)?,
            kind,
            workspace,
            position: row.get(6)?,
            on_cards: row.get(4)?,
            types: serde_json::from_str(&types)?,
        });
    }
    drop(rows);
    drop(statement);
    if !choice_field_ids.is_empty() {
        let ids: Vec<&str> = choice_field_ids.iter().map(String::as_str).collect();
        let options_by_field = load_live_options(connection, &ids)?;
        for columns in projects.values_mut() {
            for column in columns {
                if let Some(options) = options_by_field.get(&column.id) {
                    column.options = options.clone();
                }
            }
        }
    }
    Ok(projects)
}

/// The Project's fields in order, or the removed ones.
fn list(
    connection: &Connection,
    project_id: Option<&str>,
    removed: bool,
) -> Result<Vec<ProjectField>, Error> {
    list_counting(connection, project_id, removed, project_id, false)
}

fn list_meta(
    connection: &Connection,
    project_id: Option<&str>,
    removed: bool,
) -> Result<Vec<ProjectField>, Error> {
    list_fields(connection, project_id, removed, project_id, false, false)
}

fn list_counting(
    connection: &Connection,
    project_id: Option<&str>,
    removed: bool,
    count_project: Option<&str>,
    excluded: bool,
) -> Result<Vec<ProjectField>, Error> {
    list_fields(
        connection,
        project_id,
        removed,
        count_project,
        excluded,
        true,
    )
}

fn populate_field_details(
    connection: &Connection,
    fields: &mut [ProjectField],
    count_project: Option<&str>,
) -> Result<(), Error> {
    if fields.is_empty() {
        return Ok(());
    }
    let targets: Vec<(&str, &str, String)> = fields
        .iter()
        .map(|field| {
            let types = if field.types.is_empty() {
                "[]".to_owned()
            } else {
                serde_json::to_string(&field.types)?
            };
            Ok((field.id.as_str(), field.kind.as_str(), types))
        })
        .collect::<Result<_, Error>>()?;
    let targets_json = serde_json::to_string(&targets)?;
    let mut count_rows: HashMap<String, (u64, u64)> = HashMap::new();
    let mut stmt = if count_project.is_some() {
        connection.prepare_cached(
            "WITH target_fields AS MATERIALIZED (
                 SELECT json_extract(value, '$[0]') AS id,
                        json_extract(value, '$[1]') AS type,
                        json_extract(value, '$[2]') AS types
                   FROM json_each(?1)
             ),
             scoped_tickets AS MATERIALIZED (
                 SELECT id, assigned_agent_id, type_id FROM tickets
                  WHERE project_id = ?2 AND trashed = 0
             )
             SELECT f.id,
                    COUNT(*),
                    CASE WHEN f.types = '[]' THEN 0 ELSE SUM(
                        CASE WHEN NOT EXISTS (
                            SELECT 1 FROM json_each(f.types) y
                             WHERE y.value = t.type_id OR EXISTS (
                                 SELECT 1 FROM ticket_tags g
                                  WHERE g.ticket_id = t.id AND g.tag_name = y.value
                             )
                        ) THEN 1 ELSE 0 END
                    ) END
               FROM scoped_tickets t
               JOIN ticket_field_values v ON v.ticket_id = t.id
               JOIN target_fields f ON f.id = v.field_id AND f.type <> 'agent'
              WHERE f.type NOT IN ('single', 'multiple')
                 OR (f.type = 'single'
                     AND json_type(v.value, '$.text') = 'text'
                     AND EXISTS (
                         SELECT 1 FROM ticket_field_options o
                          WHERE o.id = v.value ->> '$.text' AND o.field_id = f.id AND o.trashed = 0
                     ))
                 OR (f.type = 'multiple'
                     AND EXISTS (
                         SELECT 1 FROM json_tree(v.value) j JOIN ticket_field_options o
                           ON o.id = j.value AND o.field_id = f.id AND o.trashed = 0
                     ))
              GROUP BY f.id, f.types
             UNION ALL
             SELECT f.id,
                    COUNT(*),
                    CASE WHEN f.types = '[]' THEN 0 ELSE SUM(
                        CASE WHEN NOT EXISTS (
                            SELECT 1 FROM json_each(f.types) y
                             WHERE y.value = t.type_id OR EXISTS (
                                 SELECT 1 FROM ticket_tags g
                                  WHERE g.ticket_id = t.id AND g.tag_name = y.value
                             )
                        ) THEN 1 ELSE 0 END
                    ) END
               FROM target_fields f
               JOIN scoped_tickets t ON t.assigned_agent_id IS NOT NULL
              WHERE f.type = 'agent'
              GROUP BY f.id, f.types",
        )?
    } else {
        connection.prepare_cached(
            "WITH target_fields AS MATERIALIZED (
                 SELECT json_extract(value, '$[0]') AS id,
                        json_extract(value, '$[1]') AS type,
                        json_extract(value, '$[2]') AS types
                   FROM json_each(?1)
             )
             SELECT f.id,
                    COUNT(*),
                    CASE WHEN f.types = '[]' THEN 0 ELSE SUM(
                        CASE WHEN NOT EXISTS (
                            SELECT 1 FROM json_each(f.types) y
                             WHERE y.value = t.type_id OR EXISTS (
                                 SELECT 1 FROM ticket_tags g
                                  WHERE g.ticket_id = t.id AND g.tag_name = y.value
                             )
                        ) THEN 1 ELSE 0 END
                    ) END
               FROM ticket_field_values v
               JOIN target_fields f ON f.id = v.field_id AND f.type <> 'agent'
               JOIN tickets t ON t.id = v.ticket_id AND t.trashed = 0
              WHERE f.type NOT IN ('single', 'multiple')
                 OR (f.type = 'single'
                     AND json_type(v.value, '$.text') = 'text'
                     AND EXISTS (
                         SELECT 1 FROM ticket_field_options o
                          WHERE o.id = v.value ->> '$.text' AND o.field_id = f.id AND o.trashed = 0
                     ))
                 OR (f.type = 'multiple'
                     AND EXISTS (
                         SELECT 1 FROM json_tree(v.value) j JOIN ticket_field_options o
                           ON o.id = j.value AND o.field_id = f.id AND o.trashed = 0
                     ))
              GROUP BY f.id, f.types
             UNION ALL
             SELECT f.id,
                    COUNT(*),
                    CASE WHEN f.types = '[]' THEN 0 ELSE SUM(
                        CASE WHEN NOT EXISTS (
                            SELECT 1 FROM json_each(f.types) y
                             WHERE y.value = t.type_id OR EXISTS (
                                 SELECT 1 FROM ticket_tags g
                                  WHERE g.ticket_id = t.id AND g.tag_name = y.value
                             )
                        ) THEN 1 ELSE 0 END
                    ) END
               FROM target_fields f
               JOIN tickets t ON t.trashed = 0 AND t.assigned_agent_id IS NOT NULL
              WHERE f.type = 'agent'
              GROUP BY f.id, f.types",
        )?
    };
    let mut counts = if let Some(count_project) = count_project {
        stmt.query(params![targets_json, count_project])?
    } else {
        stmt.query(params![targets_json])?
    };
    while let Some(row) = counts.next()? {
        count_rows.insert(row.get(0)?, (row.get(1)?, row.get(2)?));
    }
    drop(counts);
    drop(stmt);
    let choice_ids: Vec<&str> = fields
        .iter()
        .filter(|field| matches!(field.kind, FieldType::Single | FieldType::Multiple))
        .map(|field| field.id.as_str())
        .collect();
    let mut options_by_field = load_live_options(connection, &choice_ids)?;
    for field in fields.iter_mut() {
        if let Some((tickets, kept)) = count_rows.remove(&field.id) {
            field.tickets = tickets;
            field.kept = kept;
        }
        if let Some(options) = options_by_field.remove(&field.id) {
            field.options = options;
        }
    }
    Ok(())
}

fn list_fields(
    connection: &Connection,
    project_id: Option<&str>,
    removed: bool,
    count_project: Option<&str>,
    excluded: bool,
    with_details: bool,
) -> Result<Vec<ProjectField>, Error> {
    if let Some(project_id) = project_id {
        projects::exists(connection, project_id)?;
    }
    let local_cards = local_setting_sql("local", "cards_override", "local.on_cards");
    let local_types = local_setting_sql("local", "types_override", "local.types");
    let local_rank = local_setting_sql("local", "position_override", &default_rank_sql("local"));
    let types = format!("COALESCE({local_types}, p.types)");
    let rows = connection
        .prepare_cached(&format!(
            "SELECT f.id, f.name, f.type, COALESCE({local_cards}, p.on_cards), {types},
                    COALESCE({local_rank}, p.position_override, {}) AS effective_rank,
                    {local_rank} IS NOT NULL OR p.position_override IS NOT NULL,
                    {local_cards} IS NOT NULL, {local_types} IS NOT NULL
               FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
               LEFT JOIN project_fields local ON p.workspace = 1 AND local.project_id = ?3
                    AND local.field_id = p.field_id
               WHERE (p.project_id = ?1 OR (p.workspace = 1 AND ?1 IS NULL)) AND p.trashed = ?2
                 AND p.inherited = 0 AND COALESCE(local.trashed, 0) = ?4
                 AND (p.workspace = 1 OR NOT {})
                 AND (?2 OR {}) ORDER BY effective_rank, f.id",
            default_rank_sql("p"),
            workspace_owns_sql("p.field_id"),
            used_sql("f.id"),
        ))?
        .query_map(
            params![project_id, removed, count_project, excluded],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, bool>(6)?,
                    row.get::<_, bool>(7)?,
                    row.get::<_, bool>(8)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut fields = Vec::with_capacity(rows.len());
    for (
        id,
        name,
        kind,
        on_cards,
        types,
        position,
        position_overridden,
        cards_overridden,
        types_overridden,
    ) in rows
    {
        let Some(kind) = FieldType::parse(&kind) else {
            continue;
        };
        fields.push(ProjectField {
            tickets: 0,
            kept: 0,
            types: serde_json::from_str(&types)?,
            id,
            name,
            kind,
            workspace: project_id.is_none(),
            position,
            position_overridden,
            cards_overridden,
            types_overridden,
            on_cards,
            options: Vec::new(),
        });
    }
    if with_details {
        populate_field_details(connection, &mut fields, count_project)?;
    }
    Ok(fields)
}

fn effective_fields(
    connection: &Connection,
    project_id: Option<&str>,
    with_details: bool,
) -> Result<Vec<ProjectField>, Error> {
    if let Some(project_id) = project_id {
        projects::exists(connection, project_id)?;
    }
    let mut fields = list_fields(connection, None, false, project_id, false, false)?;
    if let Some(project_id) = project_id {
        let private = list_fields(
            connection,
            Some(project_id),
            false,
            Some(project_id),
            false,
            false,
        )?;
        fields.retain(|shared| {
            !private.iter().any(|field| {
                field.id == shared.id
                    || (shared.kind == FieldType::Agent && field.kind == FieldType::Agent)
            })
        });
        fields.extend(private);
        fields.sort_by(|left, right| (left.position, &left.id).cmp(&(right.position, &right.id)));
    }
    if with_details {
        populate_field_details(connection, &mut fields, project_id)?;
    }
    Ok(fields)
}

fn effective(
    connection: &Connection,
    project_id: Option<&str>,
) -> Result<Vec<ProjectField>, Error> {
    effective_fields(connection, project_id, true)
}

fn effective_meta(
    connection: &Connection,
    project_id: Option<&str>,
) -> Result<Vec<ProjectField>, Error> {
    effective_fields(connection, project_id, false)
}

fn excluded_fields(connection: &Connection, project_id: &str) -> Result<Vec<ProjectField>, Error> {
    projects::exists(connection, project_id)?;
    list_counting(connection, None, false, Some(project_id), true)
}

fn excluded_meta(connection: &Connection, project_id: &str) -> Result<Vec<ProjectField>, Error> {
    projects::exists(connection, project_id)?;
    list_fields(connection, None, false, Some(project_id), true, false)
}

fn placement_overrides(
    connection: &Connection,
) -> Result<BTreeMap<String, Vec<ProjectFieldOverride>>, Error> {
    let mut statement = connection.prepare_cached(&format!(
        "SELECT p.project_id, p.field_id,
                CASE WHEN w.id IS NOT NULL THEN {} ELSE p.position_override END,
                CASE WHEN w.id IS NOT NULL THEN {} ELSE p.cards_override END,
                CASE WHEN w.id IS NOT NULL THEN {} ELSE p.types_override END, p.trashed
           FROM project_fields p LEFT JOIN project_fields w ON w.workspace = 1 AND w.field_id = p.field_id
          WHERE p.project_id IS NOT NULL AND (w.id IS NOT NULL OR p.inherited = 1
                    OR (p.position_override IS NOT NULL AND p.trashed = 0))
          ORDER BY p.project_id, p.field_id",
        local_setting_sql("p", "position_override", &default_rank_sql("p")),
        local_setting_sql("p", "cards_override", "p.on_cards"),
        local_setting_sql("p", "types_override", "p.types"),
    ))?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            ProjectFieldOverride {
                id: row.get(1)?,
                position: row.get(2)?,
                on_cards: row.get(3)?,
                types: None,
                excluded: row.get(5)?,
            },
            row.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut by_project: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for row in rows {
        let (project, mut difference, types) = row?;
        difference.types = types.as_deref().map(serde_json::from_str).transpose()?;
        by_project.entry(project).or_default().push(difference);
    }
    Ok(by_project)
}

fn required_index<T>(
    fields: &[T],
    id_of: impl Fn(&T) -> &str,
    name_of: impl Fn(&T) -> &str,
    text: &str,
) -> Result<usize, Error> {
    if let Some(index) = fields.iter().position(|field| id_of(field) == text) {
        return Ok(index);
    }
    let lower = text.trim().to_lowercase();
    let mut named = fields
        .iter()
        .enumerate()
        .filter(|(_, field)| name_of(field).to_lowercase() == lower);
    match (named.next(), named.next()) {
        (Some((index, _)), None) => Ok(index),
        (Some((_, first)), Some((_, second))) => Err(Error::TicketField(format!(
            "two fields are named '{text}'; use an ID: {}, {}",
            id_of(first),
            id_of(second)
        ))),
        (None, _) => {
            let choices: Vec<_> = fields.iter().map(name_of).collect();
            Err(Error::TicketField(format!(
                "'{text}' is not a field here; choose one of: {}",
                choices.join(", ")
            )))
        }
    }
}

/// The field a text names, by id or name. Two of one name are never picked between.
fn required<'a>(fields: &'a [ProjectField], text: &str) -> Result<&'a ProjectField, Error> {
    let index = required_index(
        fields,
        |field| field.id.as_str(),
        |field| field.name.as_str(),
        text,
    )?;
    Ok(&fields[index])
}

fn required_owned<'a>(
    fields: &'a [ProjectField],
    project_id: Option<&str>,
    text: &str,
) -> Result<&'a ProjectField, Error> {
    let field = required(fields, text)?;
    if project_id.is_some() && field.workspace {
        return Err(Error::TicketField(format!(
            "'{}' belongs to the Workspace; change it in Workspace fields",
            field.name
        )));
    }
    Ok(field)
}

/// The trimmed name, if a field other than `id` may have it.
fn valid_name(fields: &[ProjectField], id: &str, name: &str) -> Result<String, Error> {
    let refuse = |why: String| Err(Error::TicketField(why));
    // `--field NAME=VALUE` ends the name at the first `=`.
    let name = ordered_names::trimmed("field", name, Some('=')).map_err(Error::TicketField)?;
    let lower = name.to_lowercase();
    if fields
        .iter()
        .any(|field| field.id != id && field.name.to_lowercase() == lower)
    {
        return refuse(format!("this Project already has a field named '{name}'"));
    }
    Ok(name.to_owned())
}

pub(crate) fn validate_template_field(
    connection: &Connection,
    project: Option<&str>,
    name: &str,
) -> Result<(), Error> {
    let name = valid_name(&list_meta(connection, project, false)?, "", name)?;
    if project.is_some() {
        check_project_name(connection, "", &name, Reserved::WhenUsed)
    } else {
        check_workspace_name(connection, "", &name, Reserved::WhenUsed)
    }
}

/// Which removed fields keep their name from another owner.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reserved {
    /// Every one, so bringing it back always works.
    Always,
    /// Those a ticket has a value for. A template's Undo removes fields nobody used,
    /// and the same template can then go elsewhere.
    WhenUsed,
}

fn check_workspace_name(
    connection: &Connection,
    id: &str,
    name: &str,
    reserved: Reserved,
) -> Result<(), Error> {
    let lower = name.to_lowercase();
    let conflicts = connection
        .prepare_cached(
            "SELECT DISTINCT q.name, f.name FROM project_fields p
            JOIN projects q ON q.id = p.project_id JOIN ticket_fields f ON f.id = p.field_id
            WHERE f.id <> ?1
              AND (p.trashed = 0 OR ?2 OR EXISTS (SELECT 1 FROM ticket_field_values v WHERE v.field_id = f.id))
            ORDER BY q.name, q.id",
        )?
        .query_map(params![id, reserved == Reserved::Always], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let projects: Vec<_> = conflicts
        .iter()
        .filter(|(_, field)| field.to_lowercase() == lower)
        .map(|(project, _)| project.as_str())
        .collect();
    if !projects.is_empty() {
        return Err(Error::TicketField(format!(
            "'{name}' is already a field in {}",
            projects.join(", ")
        )));
    }
    Ok(())
}

fn check_project_name(
    connection: &Connection,
    id: &str,
    name: &str,
    reserved: Reserved,
) -> Result<(), Error> {
    let lower = name.to_lowercase();
    let mut statement = connection.prepare_cached(
        "SELECT f.name FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
          WHERE p.workspace = 1 AND f.id <> ?1
            AND (p.trashed = 0 OR ?2 OR EXISTS (SELECT 1 FROM ticket_field_values v WHERE v.field_id = f.id))",
    )?;
    for field in statement.query_map(params![id, reserved == Reserved::Always], |row| {
        row.get::<_, String>(0)
    })? {
        if field?.to_lowercase() == lower {
            return Err(Error::TicketField(format!(
                "the Workspace already has a field named '{name}'"
            )));
        }
    }
    Ok(())
}

/// The ticket types as stored: the names of tags in the tag group named Type, sorted.
/// A name already on the field stays, whether or not that type still exists.
fn valid_types(
    connection: &Connection,
    types: &[String],
    kept: &[String],
) -> Result<String, Error> {
    let known = connection
        .prepare_cached(
            "SELECT d.tag_name FROM ticket_tag_definitions d
               JOIN ticket_tag_groups g ON g.id = d.group_id
              WHERE g.name_key = 'type' ORDER BY d.tag_name",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let ticket_types = crate::workflows::setup(connection)?.ticket_types;
    let mut wanted = Vec::new();
    for given in types {
        let name = given.trim().to_lowercase();
        if kept.contains(&name) {
            wanted.push(name);
            continue;
        }
        if let Some(id) = crate::workflows::tag_conversion::alias(connection, &name)? {
            wanted.push(id);
            continue;
        }
        if known.contains(&name) {
            wanted.push(name);
            continue;
        }
        if let Some(ticket_type) = ticket_types.iter().find(|kind| kind.id == name) {
            wanted.push(ticket_type.id.clone());
            continue;
        }
        if !ticket_types.is_empty() {
            wanted.push(crate::workflows::resolve(connection, given)?.id);
            continue;
        }
        return Err(Error::TicketField(format!(
            "'{given}' is not a ticket type; the tags of the Type group are: {}",
            if known.is_empty() {
                "none".into()
            } else {
                known.join(", ")
            }
        )));
    }
    wanted.sort();
    wanted.dedup();
    Ok(serde_json::to_string(&wanted)?)
}

/// The fields a Project's tickets, or the Workspace's, can be asked for, with the ticket
/// types that ask. The Agent field is the assignee, not one of them.
pub(crate) fn asked_by_types(
    connection: &Connection,
    project: Option<&str>,
) -> Result<Vec<ProjectField>, Error> {
    let mut fields = effective(connection, project)?;
    fields.retain(|field| field.kind != FieldType::Agent);
    project_type_placements(connection, fields.iter_mut().map(|field| &mut field.types))?;
    Ok(fields)
}

pub(crate) fn workspace_type_placements(
    connection: &Connection,
) -> Result<BTreeMap<String, Vec<String>>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT p.field_id, p.types FROM project_fields p
           JOIN ticket_fields f ON p.field_id = f.id
          WHERE p.workspace = 1 AND p.trashed = 0 AND f.type <> 'agent'",
    )?;
    let fields = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    fields
        .map(|row| {
            let (id, types) = row?;
            Ok((id, serde_json::from_str(&types)?))
        })
        .collect()
}

pub(crate) fn set_workspace_type_placement(
    connection: &Connection,
    field: &str,
    types: &[String],
) -> Result<(), Error> {
    connection.prepare_cached(
        "UPDATE project_fields SET types = ?2 WHERE workspace = 1 AND trashed = 0 AND field_id = ?1"
    )?.execute(params![field, serde_json::to_string(types)?])?;
    Ok(())
}

/// Drops a Project's own types for a Workspace field, so it follows again.
pub(crate) fn follow_workspace_types(
    connection: &Connection,
    project: &str,
    field: &str,
) -> Result<(), Error> {
    connection
        .prepare_cached(
            "UPDATE project_fields SET types_override = NULL
              WHERE project_id = ?1 AND field_id = ?2",
        )?
        .execute(params![project, field])?;
    Ok(())
}

/// The position beside another field.
fn position_at(
    connection: &Connection,
    project_id: Option<&str>,
    moving: &str,
    place: StatusPlace<'_>,
) -> Result<i64, Error> {
    let (name, after) = match place {
        StatusPlace::Before(name) => (name, false),
        StatusPlace::After(name) => (name, true),
    };
    if let Some(project_id) = project_id {
        projects::exists(connection, project_id)?;
    }
    let local_rank = local_setting_sql("local", "position_override", &default_rank_sql("local"));
    let mut others = connection
        .prepare_cached(&format!(
            "SELECT f.id, f.name, f.type, p.position,
                    COALESCE({local_rank}, p.position_override, {}) AS effective_rank
               FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
               LEFT JOIN project_fields local ON p.workspace = 1 AND local.project_id = ?1
                    AND local.field_id = p.field_id
              WHERE (p.project_id = ?1 OR (p.workspace = 1 AND ?1 IS NULL)) AND p.trashed = 0
                AND p.inherited = 0 AND COALESCE(local.trashed, 0) = 0
                AND (p.workspace = 1 OR NOT {})
                AND {} ORDER BY effective_rank, f.id",
            default_rank_sql("p"),
            workspace_owns_sql("p.field_id"),
            used_sql("f.id"),
        ))?
        .query_map([project_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    others.retain(|(id, _, kind, _)| id != moving && FieldType::parse(kind).is_some());
    let target_index = required_index(
        &others,
        |(id, _, _, _)| id.as_str(),
        |(_, field_name, _, _)| field_name.as_str(),
        name,
    )?;
    let index = target_index + usize::from(after);
    let order: Vec<(&str, i64)> = others
        .iter()
        .map(|(id, _, _, position)| (id.as_str(), *position))
        .collect();
    ordered_names::position_at(&order, index, |field_id, position| {
        connection
            .prepare_cached(
                "UPDATE project_fields SET position = ?1 WHERE (project_id = ?2 OR (workspace = 1 AND ?2 IS NULL)) AND field_id = ?3",
            )?
            .execute(params![position, project_id, field_id])?;
        Ok(())
    })
}

/// The ID of a Project's row for a field: the same on every desktop.
fn row_id(project_id: Option<&str>, field_id: &str) -> String {
    let name = match project_id {
        Some(project_id) => format!("project_field:{project_id}:{field_id}"),
        None => format!("workspace_field:{field_id}"),
    };
    Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes()).to_string()
}

fn project_placement_id(project_id: &str, field_id: &str) -> String {
    row_id(Some(project_id), field_id)
}

pub(crate) fn workspace_placement_id(field_id: &str) -> String {
    row_id(None, field_id)
}

/// The ID of a Project's Agent field: the same on every desktop.
fn agent_field_id(project_id: Option<&str>) -> String {
    let name = match project_id {
        Some(project_id) => format!("ticket_field:{project_id}:agent"),
        None => "ticket_field:workspace:agent".to_owned(),
    };
    Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes()).to_string()
}

fn ensure_override(
    connection: &Connection,
    project_id: &str,
    field: &ProjectField,
) -> Result<(), Error> {
    if field.workspace {
        // A pre-promotion Project placement can arrive after the Workspace
        // placement. Keep its settings when the first local edit materializes it.
        inherit_placements(connection, &field.id, Some(project_id), None)?;
        connection.execute(
            "INSERT INTO project_fields (id, project_id, field_id, inherited) SELECT ?1, ?2, ?3, 1
              WHERE NOT EXISTS (SELECT 1 FROM project_fields WHERE project_id = ?2 AND field_id = ?3)",
            params![project_placement_id(project_id, &field.id), project_id, field.id],
        )?;
    }
    Ok(())
}

/// Keep the row identities and settings while changing their role to local placement overrides.
fn inherit_placements(
    connection: &Connection,
    field: &str,
    only_project: Option<&str>,
    follows_defaults: Option<&str>,
) -> Result<(), Error> {
    connection.execute(
        &format!("UPDATE project_fields SET inherited = 1,
                position_override = CASE WHEN project_id = ?3 THEN NULL ELSE COALESCE(position_override, {}) END,
                cards_override = CASE WHEN project_id = ?3 THEN NULL ELSE on_cards END,
                types_override = CASE WHEN project_id = ?3 THEN NULL ELSE types END
              WHERE field_id = ?1 AND project_id IS NOT NULL AND inherited = 0
                AND (?2 IS NULL OR project_id = ?2)", default_rank_sql("project_fields")),
        params![field, only_project, follows_defaults],
    )?;
    Ok(())
}

fn set_project_rank(
    connection: &Connection,
    project_id: &str,
    field: &ProjectField,
    rank: i64,
) -> Result<(), Error> {
    ensure_override(connection, project_id, field)?;
    connection.execute(
        "UPDATE project_fields SET position_override = ?3 WHERE project_id = ?1 AND field_id = ?2",
        params![project_id, field.id, rank],
    )?;
    Ok(())
}

fn project_owns_order(fields: &[ProjectField]) -> bool {
    fields
        .iter()
        .all(|field| !field.workspace && !field.position_overridden)
}

fn project_rank_at(
    connection: &Connection,
    project_id: &str,
    mut others: Vec<ProjectField>,
    moving: &str,
    place: Option<StatusPlace<'_>>,
) -> Result<i64, Error> {
    others.retain(|field| field.id != moving);
    let index = match place {
        Some(place) => {
            let (name, after) = match place {
                StatusPlace::Before(name) => (name, false),
                StatusPlace::After(name) => (name, true),
            };
            let target = &required(&others, name)?.id;
            others
                .iter()
                .position(|field| &field.id == target)
                .unwrap_or_default()
                + usize::from(after)
        }
        None => others.len(),
    };
    let below = index.checked_sub(1).and_then(|below| others.get(below));
    match (below, others.get(index)) {
        (None, None) => return Ok(0),
        (None, Some(above)) if above.position > -MAX_RANK => {
            return Ok((above.position - GAP).max(-MAX_RANK));
        }
        (Some(below), None) if below.position < MAX_RANK => {
            return Ok((below.position + GAP).min(MAX_RANK));
        }
        (Some(below), Some(above)) if above.position - below.position > 1 => {
            return Ok(below.position + (above.position - below.position) / 2);
        }
        _ => {}
    }

    // A dense run (including positions tied by sync) needs room. Keep every
    // placement outside this run on its original inherited or local rank.
    let (mut first, mut end) = (index, index);
    loop {
        let left = first
            .checked_sub(1)
            .map_or(-MAX_RANK - 1, |i| others[i].position);
        let right = others.get(end).map_or(MAX_RANK + 1, |field| field.position);
        let slots = i64::try_from(end - first + 2)
            .map_err(|_| Error::TicketField("too many fields to order".into()))?;
        let gap = (right - left) / slots;
        if gap > 0 {
            let mut rank = left;
            let mut moving_rank = left + gap;
            for (boundary, field) in others.iter().enumerate().take(end).skip(first) {
                rank += gap;
                if boundary == index {
                    moving_rank = rank;
                    rank += gap;
                }
                set_project_rank(connection, project_id, field, rank)?;
            }
            if index == end {
                moving_rank = rank + gap;
            }
            return Ok(moving_rank);
        }
        if end < others.len() {
            end += 1;
        } else {
            first = first
                .checked_sub(1)
                .ok_or_else(|| Error::TicketField("too many fields to order".into()))?;
        }
    }
}

/// The place beside another field, or after the last one.
fn place_at(
    connection: &Connection,
    project_id: Option<&str>,
    field_id: &str,
    place: Option<StatusPlace<'_>>,
) -> Result<i64, Error> {
    Ok(match place {
        Some(place) => position_at(connection, project_id, field_id, place)?,
        None => connection.query_row(
            "SELECT COALESCE(MAX(position), 0) + ?2 FROM project_fields
              WHERE (project_id = ?1 OR (workspace = 1 AND ?1 IS NULL)) AND inherited = 0 AND trashed = 0",
            params![project_id, GAP],
            |row| row.get(0),
        )?,
    })
}

/// Give a Project a field, or give back one it had removed, with its own place, card
/// mark and ticket types.
fn join(
    connection: &Connection,
    project_id: Option<&str>,
    field_id: &str,
    on_cards: bool,
    types: &[String],
    place: Option<StatusPlace<'_>>,
) -> Result<(), Error> {
    let types = valid_types(connection, types, &[])?;
    let (position, rank) = if let Some(project_id) = project_id {
        let fields = effective_meta(connection, Some(project_id))?;
        if project_owns_order(&fields) {
            (
                place_at(connection, Some(project_id), field_id, place)?,
                None,
            )
        } else {
            let position = place_at(connection, Some(project_id), field_id, None)?;
            let needs_rank = place.is_some()
                || fields
                    .last()
                    .is_some_and(|last| last.position >= position + RANK_TIER);
            let rank = needs_rank
                .then(|| project_rank_at(connection, project_id, fields, field_id, place))
                .transpose()?;
            (position, rank)
        }
    } else {
        (place_at(connection, None, field_id, place)?, None)
    };
    connection.execute(
        "INSERT INTO project_fields (id, project_id, field_id, position, on_cards, types, workspace, position_override)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET position = excluded.position,
             on_cards = excluded.on_cards, types = excluded.types, trashed = 0,
             position_override = excluded.position_override",
        params![
            row_id(project_id, field_id),
            project_id,
            field_id,
            position,
            on_cards,
            types,
            project_id.is_none(),
            rank,
        ],
    )?;
    Ok(())
}

/// The field some Project uses that a text names, by id or name.
fn shared(connection: &Connection, text: &str) -> Result<(String, String), Error> {
    let mut fields = connection
        // Each Project has an Agent field of its own.
        .prepare_cached(&format!(
            "SELECT f.id, f.name FROM ticket_fields f WHERE f.type <> 'agent' AND {} ORDER BY f.id",
            used_sql("f.id")
        ))?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let lower = text.trim().to_lowercase();
    let by_id = fields.iter().any(|(id, _)| id == text);
    fields.retain(|(id, name)| {
        if by_id {
            id == text
        } else {
            name.to_lowercase() == lower
        }
    });
    match fields.as_slice() {
        [field] => Ok(field.clone()),
        [] => Err(Error::TicketField(format!(
            "no Project has a field named '{text}'; give a new one a type"
        ))),
        _ => {
            let ids: Vec<&str> = fields.iter().map(|(id, _)| id.as_str()).collect();
            Err(Error::TicketField(format!(
                "two fields are named '{text}'; use an ID: {}",
                ids.join(", ")
            )))
        }
    }
}

/// The choice field a Project's options are changed through.
fn choice_field(
    connection: &Connection,
    project_id: Option<&str>,
    field: &str,
) -> Result<Def, Error> {
    if let Some(project_id) = project_id {
        projects::ensure_active_id(connection, project_id)?;
    }
    let fields = effective_meta(connection, project_id)?;
    let id = &required_owned(&fields, project_id, field)?.id;
    let def = by_id(connection, id)?.ok_or_else(|| Error::NotFound(id.clone()))?;
    if !def.is_choice() {
        return Err(Error::TicketField(format!(
            "'{}' is not a choice field; only those have options",
            def.name
        )));
    }
    Ok(def)
}

/// The trimmed name, if an option of the field other than `id` may have it.
fn valid_option_name(def: &Def, id: &str, name: &str) -> Result<String, Error> {
    let name = ordered_names::trimmed("option", name, None).map_err(Error::TicketField)?;
    let lower = name.to_lowercase();
    if def
        .live()
        .any(|option| option.id != id && option.name.to_lowercase() == lower)
    {
        return Err(Error::TicketField(format!(
            "'{}' already has an option named '{name}'",
            def.name
        )));
    }
    Ok(name.to_owned())
}

/// The position of an option beside another, or after the last one.
fn option_position(
    connection: &Connection,
    def: &Def,
    moving: &str,
    place: Option<StatusPlace<'_>>,
) -> Result<i64, Error> {
    let others: Vec<&Choice> = def.live().filter(|option| option.id != moving).collect();
    let order: Vec<_> = others
        .iter()
        .map(|option| (option.id.as_str(), option.position))
        .collect();
    let index = match place {
        None => others.len(),
        Some(place) => {
            let (name, after) = match place {
                StatusPlace::Before(name) => (name, false),
                StatusPlace::After(name) => (name, true),
            };
            let target = &pick(&def.name, others.iter().copied(), name)?.id;
            others
                .iter()
                .position(|option| &option.id == target)
                .unwrap_or_default()
                + usize::from(after)
        }
    };
    ordered_names::position_at(&order, index, |id, position| {
        connection.execute(
            "UPDATE ticket_field_options SET position = ?1 WHERE id = ?2",
            params![position, id],
        )?;
        Ok(())
    })
}

fn set_removed(
    connection: &Connection,
    project_id: Option<&str>,
    field_id: &str,
    removed: bool,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE project_fields SET trashed = ?3 WHERE (project_id = ?1 OR (workspace = 1 AND ?1 IS NULL)) AND field_id = ?2",
        params![project_id, field_id, removed],
    )?;
    Ok(())
}

fn removal(
    connection: &Connection,
    field: &ProjectField,
    project_id: Option<&str>,
) -> Result<ProjectFieldRemoval, Error> {
    let tickets = if let Some(project_id) = project_id {
        match field.kind {
            FieldType::Agent => connection
                .prepare_cached(
                    "SELECT COUNT(*) FROM tickets
                      WHERE project_id = ?1 AND trashed = 0 AND assigned_agent_id IS NOT NULL",
                )?
                .query_row([project_id], |row| row.get(0))?,
            FieldType::Single => connection
                .prepare_cached(
                    "SELECT COUNT(*) FROM ticket_field_values v
                       JOIN tickets t ON t.id = v.ticket_id
                      WHERE v.field_id = ?1 AND t.project_id = ?2 AND t.trashed = 0
                        AND json_type(v.value, '$.text') = 'text'
                        AND EXISTS (SELECT 1 FROM ticket_field_options o
                            WHERE o.id = v.value ->> '$.text' AND o.field_id = ?1 AND o.trashed = 0)",
                )?
                .query_row([field.id.as_str(), project_id], |row| row.get(0))?,
            FieldType::Multiple => connection
                .prepare_cached(
                    "SELECT COUNT(*) FROM ticket_field_values v
                       JOIN tickets t ON t.id = v.ticket_id
                      WHERE v.field_id = ?1 AND t.project_id = ?2 AND t.trashed = 0
                        AND EXISTS (SELECT 1 FROM json_tree(v.value) j JOIN ticket_field_options o
                            ON o.id = j.value AND o.field_id = ?1 AND o.trashed = 0)",
                )?
                .query_row([field.id.as_str(), project_id], |row| row.get(0))?,
            _ => connection
                .prepare_cached(
                    "SELECT COUNT(*) FROM ticket_field_values v
                       JOIN tickets t ON t.id = v.ticket_id
                      WHERE v.field_id = ?1 AND t.project_id = ?2 AND t.trashed = 0",
                )?
                .query_row([field.id.as_str(), project_id], |row| row.get(0))?,
        }
    } else if field.kind == FieldType::Agent {
        connection
            .prepare_cached("SELECT COUNT(*) FROM tickets WHERE assigned_agent_id IS NOT NULL")?
            .query_row([], |row| row.get(0))?
    } else {
        connection
            .prepare_cached(
                "SELECT COUNT(*) FROM ticket_field_values v
                   JOIN tickets t ON t.id = v.ticket_id
                  WHERE v.field_id = ?1",
            )?
            .query_row([&field.id], |row| row.get(0))?
    };
    Ok(ProjectFieldRemoval {
        id: field.id.clone(),
        name: field.name.clone(),
        tickets,
    })
}

fn project_type_placements<'a>(
    connection: &Connection,
    placements: impl IntoIterator<Item = &'a mut Vec<String>>,
) -> Result<(), Error> {
    let mut aliases = None;
    for placement in placements {
        if placement.is_empty() {
            continue;
        }
        let names = match &aliases {
            Some(aliases) => aliases,
            None => aliases.insert(crate::workflows::tag_conversion::aliases(connection)?),
        };
        if names.is_empty() {
            break;
        }
        for name in placement.iter_mut() {
            if let Some(type_id) = names.get(name) {
                name.clone_from(type_id);
            }
        }
        placement.sort_unstable();
        placement.dedup();
    }
    Ok(())
}

impl Workspace {
    /// The fields of every Project that has any, for screens that show many tickets.
    pub fn project_field_columns(
        &self,
    ) -> Result<BTreeMap<String, Vec<ProjectFieldColumn>>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut catalog = columns(connection, false)?;
            project_type_placements(
                connection,
                catalog.values_mut().flatten().map(|field| &mut field.types),
            )?;
            Ok(catalog
                .into_iter()
                .filter_map(|(owner, fields)| owner.map(|project| (project, fields)))
                .collect())
        })
    }

    /// The Workspace's shared fields without their ticket counts.
    pub fn workspace_field_columns(&self) -> Result<Vec<ProjectFieldColumn>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut fields = columns(connection, true)?.remove(&None).unwrap_or_default();
            project_type_placements(connection, fields.iter_mut().map(|field| &mut field.types))?;
            Ok(fields)
        })
    }

    /// The fields of a Project, in order.
    pub fn project_fields(&self, project_id: &str) -> Result<Vec<ProjectField>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut fields = effective(connection, Some(project_id))?;
            project_type_placements(connection, fields.iter_mut().map(|field| &mut field.types))?;
            Ok(fields)
        })
    }

    /// Shared fields the Project has left out, showing the settings Restore returns to.
    pub fn excluded_project_fields(&self, project_id: &str) -> Result<Vec<ProjectField>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut fields = excluded_fields(connection, project_id)?;
            project_type_placements(connection, fields.iter_mut().map(|field| &mut field.types))?;
            Ok(fields)
        })
    }

    /// Project placement differences for composing the two catalogs without per-Project reads.
    pub fn project_field_overrides(
        &self,
    ) -> Result<BTreeMap<String, Vec<ProjectFieldOverride>>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut overrides = placement_overrides(connection)?;
            project_type_placements(
                connection,
                overrides
                    .values_mut()
                    .flatten()
                    .filter_map(|field| field.types.as_mut()),
            )?;
            Ok(overrides)
        })
    }

    /// The Workspace's shared fields in order, with usage across all tickets.
    pub fn workspace_fields(&self) -> Result<Vec<ProjectField>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let mut fields = list(connection, None, false)?;
            project_type_placements(connection, fields.iter_mut().map(|field| &mut field.types))?;
            Ok(fields)
        })
    }

    /// Give the Workspace an existing Project field with the same definition and values.
    pub fn promote_project_field(
        &mut self,
        project_id: &str,
        field: &str,
    ) -> Result<ProjectField, Error> {
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active_id(scope, project_id)?;
            let project_fields = effective_meta(scope, Some(project_id))?;
            let field = required_owned(&project_fields, Some(project_id), field)?;
            let mut workspace_fields = list_meta(scope, None, false)?;
            workspace_fields.extend(list_meta(scope, None, true)?);
            if workspace_fields.iter().any(|other| other.id == field.id) {
                return Err(Error::TicketField(format!(
                    "'{}' already belongs to the Workspace",
                    field.name
                )));
            }
            if workspace_fields
                .iter()
                .any(|other| other.name.to_lowercase() == field.name.to_lowercase())
            {
                return Err(Error::TicketField(format!(
                    "the Workspace already has a field named '{}'",
                    field.name
                )));
            }
            if field.kind == FieldType::Agent
                && workspace_fields
                    .iter()
                    .any(|other| other.kind == FieldType::Agent)
            {
                return Err(Error::TicketField(
                    "the Workspace already has an Agent field".into(),
                ));
            }
            check_workspace_name(scope, &field.id, &field.name, Reserved::Always)?;

            let place = project_fields
                .iter()
                .skip_while(|other| other.id != field.id)
                .skip(1)
                .find(|other| other.workspace)
                .map(|other| StatusPlace::Before(&other.id));
            let position = place_at(scope, None, &field.id, place)?;
            // Preserve the exact stored type names, even if their tags were retired.
            let types = serde_json::to_string(&field.types)?;
            scope.execute(
                "INSERT INTO project_fields (id, field_id, position, on_cards, types, workspace)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1)",
                params![
                    workspace_placement_id(&field.id),
                    field.id,
                    position,
                    field.on_cards,
                    types
                ],
            )?;
            inherit_placements(scope, &field.id, None, Some(project_id))?;
            // A format-20 reader can still have a private placement locally.
            // Fence its former definition and options as well as the placements.
            scope.execute(
                "UPDATE ticket_fields SET promotion_fence = 1 WHERE id = ?1",
                [&field.id],
            )?;
            scope.execute(
                "UPDATE ticket_field_options SET promotion_fence = 1 WHERE field_id = ?1",
                [&field.id],
            )?;
            list(scope, None, false)?
                .into_iter()
                .find(|other| other.id == field.id)
                .ok_or_else(|| Error::NotFound(field.id.clone()))
        })
    }

    /// Add a field at the end of the order, or beside another one.
    pub fn add_project_field(
        &mut self,
        project_id: &str,
        name: &str,
        kind: FieldType,
        on_cards: bool,
        types: &[String],
        place: Option<StatusPlace<'_>>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.add_field_in(
            Some(project_id),
            name,
            kind,
            on_cards,
            types,
            place,
            Reserved::Always,
        )
    }

    /// Add a Workspace field.
    pub fn add_workspace_field(
        &mut self,
        name: &str,
        kind: FieldType,
        on_cards: bool,
        types: &[String],
        place: Option<StatusPlace<'_>>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.add_field_in(None, name, kind, on_cards, types, place, Reserved::Always)
    }

    /// Add a template's field. Unlike a field a person adds, it may take the name of a
    /// removed field that no ticket has a value for.
    pub(crate) fn add_template_field(
        &mut self,
        project_id: Option<&str>,
        name: &str,
        kind: FieldType,
        on_cards: bool,
        types: &[String],
    ) -> Result<Vec<ProjectField>, Error> {
        self.add_field_in(
            project_id,
            name,
            kind,
            on_cards,
            types,
            None,
            Reserved::WhenUsed,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one field's settings, as its callers have them"
    )]
    fn add_field_in(
        &mut self,
        project_id: Option<&str>,
        name: &str,
        kind: FieldType,
        on_cards: bool,
        types: &[String],
        place: Option<StatusPlace<'_>>,
        reserved: Reserved,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            if let Some(project_id) = project_id {
                projects::ensure_active_id(scope, project_id)?;
            }
            let existing = list_meta(scope, project_id, false)?;
            let id = if kind == FieldType::Agent {
                if existing.iter().any(|field| field.kind == kind) {
                    return Err(Error::TicketField(
                        if project_id.is_some() {
                            "this Project already shows the Agent"
                        } else {
                            "the Workspace already shows the Agent"
                        }
                        .into(),
                    ));
                }
                agent_field_id(project_id)
            } else {
                Uuid::new_v4().to_string()
            };
            let name = valid_name(&existing, &id, name)?;
            if project_id.is_some() {
                check_project_name(scope, &id, &name, reserved)?;
            } else {
                check_workspace_name(scope, &id, &name, reserved)?;
            }
            // Only the Agent field has a fixed ID, so only it can be here already.
            scope.execute(
                "INSERT INTO ticket_fields (id, name, type) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET name = excluded.name",
                params![id, name, kind.as_str()],
            )?;
            // The switch rules the Agent's face, which cards showed before the field.
            let on_cards = on_cards || kind == FieldType::Agent;
            join(scope, project_id, &id, on_cards, types, place)?;
            effective(scope, project_id)
        })
    }

    /// Add a field another Project uses, named or by id. The Projects share its options;
    /// each has its own place, card mark and ticket types.
    pub fn add_existing_project_field(
        &mut self,
        project_id: &str,
        field: &str,
        on_cards: bool,
        types: &[String],
        place: Option<StatusPlace<'_>>,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active_id(scope, project_id)?;
            let existing = effective_meta(scope, Some(project_id))?;
            let (id, name) = shared(scope, field)?;
            if existing.iter().any(|field| field.id == id) {
                return Err(Error::TicketField(format!(
                    "this Project already has '{name}'"
                )));
            }
            let inherited: bool = scope.query_row(
                "SELECT EXISTS (SELECT 1 FROM project_fields WHERE workspace = 1 AND field_id = ?1)",
                [&id], |row| row.get(0),
            )?;
            if inherited {
                return Err(Error::TicketField(format!(
                    "'{name}' belongs to the Workspace; restore the excluded field to use it again"
                )));
            }
            valid_name(&existing, &id, &name)?;
            check_project_name(scope, &id, &name, Reserved::Always)?;
            join(scope, Some(project_id), &id, on_cards, types, place)?;
            effective(scope, Some(project_id))
        })
    }

    /// Rename a field, or change where it shows. Its type never changes.
    pub fn edit_project_field(
        &mut self,
        project_id: &str,
        field: &str,
        edit: ProjectFieldEdit,
    ) -> Result<Vec<ProjectField>, Error> {
        self.edit_field_in(Some(project_id), field, edit)
    }

    /// Edit a Workspace field.
    pub fn edit_workspace_field(
        &mut self,
        field: &str,
        edit: ProjectFieldEdit,
    ) -> Result<Vec<ProjectField>, Error> {
        self.edit_field_in(None, field, edit)
    }

    fn edit_field_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
        edit: ProjectFieldEdit,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            if let Some(project_id) = project_id {
                projects::ensure_active_id(scope, project_id)?;
            }
            let existing = effective_meta(scope, project_id)?;
            let field = required(&existing, field)?;
            if let Some(project_id) = project_id.filter(|_| field.workspace) {
                if edit.name.is_some() {
                    required_owned(&existing, Some(project_id), &field.id)?;
                }
                let types = edit
                    .types
                    .as_ref()
                    .map(|types| valid_types(scope, types, &field.types))
                    .transpose()?;
                if edit.on_cards.is_some() || types.is_some() {
                    ensure_override(scope, project_id, field)?;
                    scope.execute(
                        "UPDATE project_fields SET cards_override = COALESCE(?3, cards_override),
                             types_override = COALESCE(?4, types_override)
                          WHERE project_id = ?1 AND field_id = ?2",
                        params![project_id, field.id, edit.on_cards, types],
                    )?;
                }
                return effective(scope, Some(project_id));
            }
            if let Some(name) = &edit.name {
                let name = valid_name(&existing, &field.id, name)?;
                // The name must be free in every Project that shares the field.
                let shared_with = scope
                    .prepare_cached(
                        "SELECT p.project_id FROM project_fields p JOIN projects q ON q.id = p.project_id
                          WHERE p.field_id = ?1 AND p.inherited = 0 AND p.trashed = 0",
                    )?
                    .query_map([&field.id], |row| row.get::<_, String>(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                if project_id.is_some() {
                    check_project_name(scope, &field.id, &name, Reserved::Always)?;
                } else {
                    check_workspace_name(scope, &field.id, &name, Reserved::Always)?;
                }
                let other_projects: Vec<String> = shared_with
                    .into_iter()
                    .filter(|other| Some(other.as_str()) != project_id)
                    .collect();
                if !other_projects.is_empty() {
                    let projects_json = serde_json::to_string(&other_projects)?;
                    let lower = name.to_lowercase();
                    let mut stmt = scope.prepare_cached(&format!(
                        "SELECT f.name, f.type
                           FROM project_fields p
                           JOIN ticket_fields f ON f.id = p.field_id
                          WHERE p.project_id IN (SELECT value FROM json_each(?1))
                            AND p.trashed = 0
                            AND p.inherited = 0
                            AND f.id <> ?2
                            AND NOT {}
                            AND {}",
                        workspace_owns_sql("p.field_id"),
                        used_sql("f.id"),
                    ))?;
                    let mut rows = stmt.query(params![projects_json, field.id])?;
                    while let Some(row) = rows.next()? {
                        let other_name: String = row.get(0)?;
                        let other_type: String = row.get(1)?;
                        if FieldType::parse(&other_type).is_some()
                            && other_name.to_lowercase() == lower
                        {
                            return Err(Error::TicketField(format!(
                                "this Project already has a field named '{name}'"
                            )));
                        }
                    }
                }
                scope.execute(
                    "UPDATE ticket_fields SET name = ?2 WHERE id = ?1",
                    params![field.id, name],
                )?;
            }
            let types = match &edit.types {
                Some(types) => valid_types(scope, types, &field.types)?,
                None => serde_json::to_string(&field.types)?,
            };
            scope.execute(
                "UPDATE project_fields SET on_cards = ?3, types = ?4
                  WHERE (project_id = ?1 OR (workspace = 1 AND ?1 IS NULL)) AND field_id = ?2",
                params![
                    project_id,
                    field.id,
                    edit.on_cards.unwrap_or(field.on_cards),
                    types
                ],
            )?;
            effective(scope, project_id)
        })
    }

    /// Put a field before or after another one.
    pub fn move_project_field(
        &mut self,
        project_id: &str,
        field: &str,
        place: StatusPlace<'_>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.move_field_in(Some(project_id), field, place)
    }

    /// Move a Workspace field.
    pub fn move_workspace_field(
        &mut self,
        field: &str,
        place: StatusPlace<'_>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.move_field_in(None, field, place)
    }

    fn move_field_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
        place: StatusPlace<'_>,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            if let Some(project_id) = project_id {
                projects::ensure_active_id(scope, project_id)?;
            }
            let fields = effective_meta(scope, project_id)?;
            let field = required(&fields, field)?.clone();
            if let Some(project_id) = project_id.filter(|_| !project_owns_order(&fields)) {
                let rank = project_rank_at(scope, project_id, fields, &field.id, Some(place))?;
                set_project_rank(scope, project_id, &field, rank)?;
            } else {
                let position = position_at(scope, project_id, &field.id, place)?;
                scope.execute(
                    "UPDATE project_fields SET position = ?3 WHERE (project_id = ?1 OR (workspace = 1 AND ?1 IS NULL)) AND field_id = ?2",
                    params![project_id, field.id, position],
                )?;
            }
            effective(scope, project_id)
        })
    }

    /// Remove a field from a Project. Ticket values stay, hidden, until it is restored.
    pub fn delete_project_field(
        &mut self,
        project_id: &str,
        field: &str,
    ) -> Result<ProjectFieldRemoval, Error> {
        self.delete_field_in(Some(project_id), field)
    }

    /// Delete a Workspace field.
    pub fn delete_workspace_field(&mut self, field: &str) -> Result<ProjectFieldRemoval, Error> {
        self.delete_field_in(None, field)
    }

    fn delete_field_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
    ) -> Result<ProjectFieldRemoval, Error> {
        write_scope::run(&self.connection, |scope| {
            if let Some(project_id) = project_id {
                projects::ensure_active_id(scope, project_id)?;
            }
            let existing = effective_meta(scope, project_id)?;
            let field = required(&existing, field)?;
            if let Some(project_id) = project_id {
                ensure_override(scope, project_id, field)?;
            }
            let planned = removal(scope, field, project_id)?;
            set_removed(scope, project_id, &field.id, true)?;
            Ok(planned)
        })
    }

    /// Count tickets with a value, including Trash. An Agent field counts every assignment.
    pub fn preview_workspace_field_delete(
        &self,
        field: &str,
    ) -> Result<ProjectFieldRemoval, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            let existing = list_meta(connection, None, false)?;
            let field = required(&existing, field)?;
            removal(connection, field, None)
        })
    }

    /// Delete a Workspace field once its impact still matches the reviewed preview.
    pub fn delete_workspace_field_if_unchanged(
        &mut self,
        field: &str,
        expected: &ProjectFieldRemoval,
    ) -> Result<WorkspaceFieldDelete, Error> {
        write_scope::run(&self.connection, |scope| {
            let existing = list_meta(scope, None, false)?;
            let field = required(&existing, field)?;
            let current = removal(scope, field, None)?;
            if current != *expected {
                return Ok(WorkspaceFieldDelete::Changed(current));
            }
            set_removed(scope, None, &field.id, true)?;
            Ok(WorkspaceFieldDelete::Deleted(current))
        })
    }

    /// Undo a removal: the field returns with its place and its values.
    pub fn restore_project_field(
        &mut self,
        project_id: &str,
        field: &str,
    ) -> Result<Vec<ProjectField>, Error> {
        self.restore_field_in(Some(project_id), field)
    }

    /// Restore a Workspace field.
    pub fn restore_workspace_field(&mut self, field: &str) -> Result<Vec<ProjectField>, Error> {
        self.restore_field_in(None, field)
    }

    fn restore_field_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            if let Some(project_id) = project_id {
                projects::ensure_active_id(scope, project_id)?;
            }
            let mut removed = list_meta(scope, project_id, true)?;
            if let Some(project_id) = project_id {
                removed.extend(excluded_meta(scope, project_id)?);
            }
            let field = required(&removed, field)?;
            if project_id.is_none() || !field.workspace {
                valid_name(
                    &list_meta(scope, project_id, false)?,
                    &field.id,
                    &field.name,
                )?;
                if project_id.is_some() {
                    check_project_name(scope, &field.id, &field.name, Reserved::Always)?;
                } else {
                    check_workspace_name(scope, &field.id, &field.name, Reserved::Always)?;
                }
            }
            if let Some(project_id) = project_id {
                ensure_override(scope, project_id, field)?;
            }
            set_removed(scope, project_id, &field.id, false)?;
            effective(scope, project_id)
        })
    }

    /// Add an option to a choice field, at the end unless placed.
    pub fn add_field_option(
        &mut self,
        project_id: &str,
        field: &str,
        name: &str,
        color: TicketTagColor,
        place: Option<StatusPlace<'_>>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.add_field_option_in(Some(project_id), field, name, color, place)
    }

    /// Add a Workspace field option.
    pub fn add_workspace_field_option(
        &mut self,
        field: &str,
        name: &str,
        color: TicketTagColor,
        place: Option<StatusPlace<'_>>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.add_field_option_in(None, field, name, color, place)
    }

    fn add_field_option_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
        name: &str,
        color: TicketTagColor,
        place: Option<StatusPlace<'_>>,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            let def = choice_field(scope, project_id, field)?;
            let id = Uuid::new_v4().to_string();
            let name = valid_option_name(&def, &id, name)?;
            let position = option_position(scope, &def, &id, place)?;
            scope.execute(
                "INSERT INTO ticket_field_options (id, field_id, name, color, position)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, def.id, name, color.as_str(), position],
            )?;
            effective(scope, project_id)
        })
    }

    /// Rename or color an option. No ticket changes.
    pub fn edit_field_option(
        &mut self,
        project_id: &str,
        field: &str,
        option: &str,
        name: Option<&str>,
        color: Option<TicketTagColor>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.edit_field_option_in(Some(project_id), field, option, name, color)
    }

    /// Edit a Workspace field option.
    pub fn edit_workspace_field_option(
        &mut self,
        field: &str,
        option: &str,
        name: Option<&str>,
        color: Option<TicketTagColor>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.edit_field_option_in(None, field, option, name, color)
    }

    fn edit_field_option_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
        option: &str,
        name: Option<&str>,
        color: Option<TicketTagColor>,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            let def = choice_field(scope, project_id, field)?;
            let option = pick(&def.name, def.live(), option)?;
            let name = match name {
                Some(name) => valid_option_name(&def, &option.id, name)?,
                None => option.name.clone(),
            };
            scope.execute(
                "UPDATE ticket_field_options SET name = ?2, color = ?3 WHERE id = ?1",
                params![option.id, name, color.unwrap_or(option.color).as_str()],
            )?;
            effective(scope, project_id)
        })
    }

    /// Put an option before or after another one.
    pub fn move_field_option(
        &mut self,
        project_id: &str,
        field: &str,
        option: &str,
        place: StatusPlace<'_>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.move_field_option_in(Some(project_id), field, option, place)
    }

    /// Move a Workspace field option.
    pub fn move_workspace_field_option(
        &mut self,
        field: &str,
        option: &str,
        place: StatusPlace<'_>,
    ) -> Result<Vec<ProjectField>, Error> {
        self.move_field_option_in(None, field, option, place)
    }

    fn move_field_option_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
        option: &str,
        place: StatusPlace<'_>,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            let def = choice_field(scope, project_id, field)?;
            let id = &pick(&def.name, def.live(), option)?.id;
            let position = option_position(scope, &def, id, Some(place))?;
            scope.execute(
                "UPDATE ticket_field_options SET position = ?2 WHERE id = ?1",
                params![id, position],
            )?;
            effective(scope, project_id)
        })
    }

    /// Delete an option. Ticket values stay, hidden, until it is restored.
    pub fn delete_field_option(
        &mut self,
        project_id: &str,
        field: &str,
        option: &str,
    ) -> Result<FieldOptionRemoval, Error> {
        self.delete_field_option_in(Some(project_id), field, option)
    }

    /// Delete a Workspace field option.
    pub fn delete_workspace_field_option(
        &mut self,
        field: &str,
        option: &str,
    ) -> Result<FieldOptionRemoval, Error> {
        self.delete_field_option_in(None, field, option)
    }

    fn delete_field_option_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
        option: &str,
    ) -> Result<FieldOptionRemoval, Error> {
        write_scope::run(&self.connection, |scope| {
            let def = choice_field(scope, project_id, field)?;
            let option = pick(&def.name, def.live(), option)?;
            let tickets = if def.kind == FieldType::Single {
                scope
                    .prepare_cached(
                        "SELECT COUNT(*) FROM ticket_field_values v JOIN tickets t ON t.id = v.ticket_id
                          WHERE v.field_id = ?1 AND t.trashed = 0
                            AND json_type(v.value, '$.text') = 'text'
                            AND v.value ->> '$.text' = ?2",
                    )?
                    .query_row([&def.id, &option.id], |row| row.get(0))?
            } else {
                scope
                    .prepare_cached(
                        "SELECT COUNT(*) FROM ticket_field_values v JOIN tickets t ON t.id = v.ticket_id
                          WHERE v.field_id = ?1 AND t.trashed = 0
                            AND instr(v.value, ?2) > 0
                            AND EXISTS (SELECT 1 FROM json_tree(v.value) j WHERE j.value = ?2)",
                    )?
                    .query_row([&def.id, &option.id], |row| row.get(0))?
            };
            scope.execute(
                "UPDATE ticket_field_options SET trashed = 1 WHERE id = ?1",
                [&option.id],
            )?;
            Ok(FieldOptionRemoval {
                id: option.id.clone(),
                name: option.name.clone(),
                tickets,
            })
        })
    }

    /// Undo a deletion: the option returns with its place, and tickets show it again.
    pub fn restore_field_option(
        &mut self,
        project_id: &str,
        field: &str,
        option: &str,
    ) -> Result<Vec<ProjectField>, Error> {
        self.restore_field_option_in(Some(project_id), field, option)
    }

    /// Restore a Workspace field option.
    pub fn restore_workspace_field_option(
        &mut self,
        field: &str,
        option: &str,
    ) -> Result<Vec<ProjectField>, Error> {
        self.restore_field_option_in(None, field, option)
    }

    fn restore_field_option_in(
        &mut self,
        project_id: Option<&str>,
        field: &str,
        option: &str,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            let def = choice_field(scope, project_id, field)?;
            let deleted = def.options.iter().filter(|option| option.trashed != 0);
            let option = pick(&def.name, deleted, option)?;
            valid_option_name(&def, &option.id, &option.name)?;
            scope.execute(
                "UPDATE ticket_field_options SET trashed = 0 WHERE id = ?1",
                [&option.id],
            )?;
            effective(scope, project_id)
        })
    }
}
