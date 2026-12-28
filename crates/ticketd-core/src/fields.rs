//! Ticket fields (ADR 0071): the fields a Project defines and the values tickets hold.
//!
//! [`Def::normalize`] is the one place that checks a value and gives it its stored form.
//! The command line, JSON writes and sync all use it. A value belongs to a ticket and a
//! field, not to a Project, so it stays when the ticket's type or Project changes, and it
//! may arrive before its field.

use std::collections::{BTreeMap, HashMap};

use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::format::named::Migration;
use crate::format::{ChangeToken::Moves, Storage, Table};
use crate::sync_files::{SyncValue, canonical_number};
use crate::write_scope::{self, WriteScope};
use crate::{Error, StatusPlace, Workspace, history, projects};

/// The longest name a field may have.
const MAX_NAME: usize = 80;
/// The space left between two positions, so that moving a field changes one row.
const GAP: i64 = 1000;

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[],
    migrations: &[Migration {
        id: "fields.ticket-fields",
        requires: &[],
        apply: migrate,
        tables: &[
            Table::exported("ticket_fields", "id, name, type, trashed", Moves),
            Table::exported(
                "project_fields",
                "id, project_id, field_id, position, on_cards, types, trashed",
                Moves,
            ),
            Table::exported("ticket_field_values", "ticket_id, field_id, value", Moves),
        ],
    }],
};

fn migrate(connection: &Transaction<'_>) -> Result<(), Error> {
    // No key names the field or the Project: either may arrive after what names it.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS ticket_fields (
            id TEXT NOT NULL PRIMARY KEY,
            name TEXT NOT NULL,
            type TEXT NOT NULL,
            trashed INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS project_fields (
            id TEXT NOT NULL PRIMARY KEY,
            project_id TEXT,
            field_id TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            on_cards INTEGER NOT NULL DEFAULT 0,
            types TEXT NOT NULL DEFAULT '[]',
            trashed INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS project_fields_by_project ON project_fields(project_id);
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
}

impl FieldType {
    pub const ALL: [Self; 5] = [
        Self::Text,
        Self::Number,
        Self::Date,
        Self::Link,
        Self::Checkbox,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Date => "date",
            Self::Link => "link",
            Self::Checkbox => "checkbox",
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
    /// Text, a number or `true`.
    #[cfg_attr(feature = "desktop-bindings", ts(type = "string | number | boolean"))]
    pub value: Value,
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
          WHERE {row}.kind = 'field:' || tf.id)"
    )
}

/// One field of a Project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectField {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    pub on_cards: bool,
    /// The ticket types it shows on; empty means all.
    pub types: Vec<String>,
    /// Tickets of the Project holding a value, those in Trash excluded.
    pub tickets: u64,
}

/// A field removed from a Project; [`Workspace::restore_project_field`] takes it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFieldRemoval {
    pub id: String,
    pub name: String,
    /// Tickets of the Project holding a value, those in Trash excluded.
    pub tickets: u64,
}

/// What to change about one field; what is left out stays.
#[derive(Debug, Default, Clone)]
pub struct ProjectFieldEdit {
    pub name: Option<String>,
    pub on_cards: Option<bool>,
    /// Replaces the ticket types; empty means all.
    pub types: Option<Vec<String>>,
}

/// A field as a value is checked against it.
pub(crate) struct Def {
    pub id: String,
    pub name: String,
    pub kind: FieldType,
}

impl Def {
    /// The stored form of `input`, or `None` when it empties the field.
    pub(crate) fn normalize(&self, input: &Value) -> Result<Option<SyncValue>, Error> {
        let refuse = || {
            Error::TicketField(format!(
                "{input} is not a value for '{}'; it takes {}",
                self.name,
                self.kind.accepts()
            ))
        };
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
                .filter(|text| {
                    chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
                        .is_ok_and(|day| day.format("%Y-%m-%d").to_string() == **text)
                })
                .map(|text| SyncValue::Text(text.into())),
            FieldType::Link => text
                .filter(|text| is_link(text))
                .map(|text| SyncValue::Text(text.into())),
            FieldType::Checkbox => {
                let ticked = match (text, input) {
                    (Some(text), _) if text.eq_ignore_ascii_case("true") => true,
                    (Some(text), _) if text.eq_ignore_ascii_case("false") => false,
                    (None, Value::Bool(ticked)) => *ticked,
                    _ => return Err(refuse()),
                };
                // An unticked checkbox is empty.
                return Ok(ticked.then_some(SyncValue::Flag(true)));
            }
        };
        value.map(Some).ok_or_else(refuse)
    }

    /// The value as output shows it; `None` when what is stored does not fit the type,
    /// which only a file that arrived before its field can bring.
    fn shown(&self, stored: &SyncValue) -> Option<Value> {
        match self.normalize(&input_of(stored)).ok().flatten()? {
            SyncValue::Text(text) => Some(Value::String(text)),
            SyncValue::Number(number) => serde_json::from_str(&number).ok(),
            SyncValue::Flag(flag) => Some(Value::Bool(flag)),
            SyncValue::Set(_) => None,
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

/// A value as history words it, empty for no value.
fn words(value: Option<&SyncValue>) -> String {
    match value {
        None => String::new(),
        Some(SyncValue::Text(text) | SyncValue::Number(text)) => text.clone(),
        Some(SyncValue::Flag(flag)) => flag.to_string(),
        Some(SyncValue::Set(members)) => members.iter().cloned().collect::<Vec<_>>().join(", "),
    }
}

fn def_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Def>> {
    let kind: String = row.get(2)?;
    // A type a later ticketd added is left alone.
    Ok(match FieldType::parse(&kind) {
        Some(kind) => Some(Def {
            id: row.get(0)?,
            name: row.get(1)?,
            kind,
        }),
        None => None,
    })
}

fn defs(
    connection: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Def>, Error> {
    Ok(connection
        .prepare_cached(sql)?
        .query_map(params, def_from_row)?
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()?)
}

/// The field with this id, trashed or not.
pub(crate) fn by_id(connection: &Connection, field_id: &str) -> Result<Option<Def>, Error> {
    Ok(defs(
        connection,
        "SELECT id, name, type FROM ticket_fields WHERE id = ?1",
        [field_id],
    )?
    .pop())
}

/// The field a caller names on a ticket: by id, then by name among the fields of the
/// ticket's Project, then among those the ticket holds a value for.
fn find(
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
            "SELECT f.id, f.name, f.type FROM ticket_fields f
              WHERE f.id = ?1 AND f.trashed = 0 AND NOT {removed_here}"
        ),
        params![key, project_id],
    )?
    .pop()
    {
        return Ok(def);
    }
    let of_project = defs(
        connection,
        "SELECT f.id, f.name, f.type FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
          WHERE p.project_id = ?1 AND p.trashed = 0 AND f.trashed = 0 ORDER BY p.position, f.id",
        [project_id],
    )?;
    let held = defs(
        connection,
        &format!(
            "SELECT f.id, f.name, f.type FROM ticket_field_values v
               JOIN ticket_fields f ON f.id = v.field_id
              WHERE v.ticket_id = ?1 AND f.trashed = 0 AND NOT {removed_here}"
        ),
        params![ticket_id, project_id],
    )?;
    let lower = key.trim().to_lowercase();
    let choices: Vec<String> = of_project.iter().map(|def| def.name.clone()).collect();
    for candidates in [of_project, held] {
        let mut named: Vec<Def> = candidates
            .into_iter()
            .filter(|def| def.name.to_lowercase() == lower)
            .collect();
        if named.len() > 1 {
            let ids: Vec<&str> = named.iter().map(|def| def.id.as_str()).collect();
            return Err(Error::TicketField(format!(
                "two fields are named '{key}'; use an ID: {}",
                ids.join(", ")
            )));
        }
        if let Some(def) = named.pop() {
            return Ok(def);
        }
    }
    Err(Error::TicketField(if choices.is_empty() {
        format!("'{key}' is not a field; the ticket's Project has none")
    } else {
        format!(
            "'{key}' is not a field of the ticket's Project; choose one of: {}",
            choices.join(", ")
        )
    }))
}

fn stored(
    connection: &Connection,
    ticket_id: &str,
    field_id: &str,
) -> Result<Option<SyncValue>, Error> {
    let value: Option<String> = connection
        .prepare_cached(
            "SELECT value FROM ticket_field_values WHERE ticket_id = ?1 AND field_id = ?2",
        )?
        .query_row([ticket_id, field_id], |row| row.get(0))
        .optional()?;
    Ok(value.map(|text| serde_json::from_str(&text)).transpose()?)
}

fn store(
    connection: &Connection,
    ticket_id: &str,
    field_id: &str,
    value: Option<&SyncValue>,
) -> Result<(), Error> {
    match value {
        Some(value) => connection.execute(
            "INSERT INTO ticket_field_values (ticket_id, field_id, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(ticket_id, field_id) DO UPDATE SET value = excluded.value",
            params![ticket_id, field_id, serde_json::to_string(value)?],
        )?,
        None => connection.execute(
            "DELETE FROM ticket_field_values WHERE ticket_id = ?1 AND field_id = ?2",
            [ticket_id, field_id],
        )?,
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
    let mut expectations = HashMap::new();
    for (key, value) in expected {
        let def = find(scope, ticket_id, project_id, key)?;
        expectations.insert(def.id.clone(), def.normalize(value).ok());
    }
    let mut writes = BTreeMap::new();
    for (key, input) in fields {
        let def = find(scope, ticket_id, project_id, key)?;
        let new = def.normalize(input)?;
        let old = stored(scope, ticket_id, &def.id)?;
        if expectations
            .get(&def.id)
            .is_some_and(|expected| expected.as_ref() != Some(&old))
        {
            return Err(Error::TicketChanged(reference.to_owned()));
        }
        if writes.insert(def.id, (old, new)).is_some() {
            return Err(Error::TicketField(format!("'{}' is set twice", def.name)));
        }
    }
    let mut changed = false;
    for (field_id, (old, new)) in writes {
        if old == new {
            continue;
        }
        store(scope, ticket_id, &field_id, new.as_ref())?;
        history::record(
            scope,
            ticket_id,
            &format!("field:{field_id}"),
            &words(old.as_ref()),
            &words(new.as_ref()),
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
        (Some(def), Some(value)) => {
            def.normalize(&input_of(value))
                .map_err(|error| match error {
                    Error::TicketField(words) => Error::SyncFile(words),
                    other => other,
                })?
        }
        (_, value) => value.cloned(),
    };
    store(connection, ticket_id, field_id, value.as_ref())
}

/// The values each ticket of a page shows, in its Project's order. A field removed from
/// the ticket's Project is left out; one the Project never had still shows.
pub(crate) fn of_tickets(
    connection: &Connection,
    ids: &str,
) -> Result<HashMap<String, Vec<TicketFieldValue>>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT v.ticket_id, f.id, f.name, f.type, v.value
           FROM ticket_field_values v
           JOIN ticket_fields f ON f.id = v.field_id AND f.trashed = 0
           JOIN tickets t ON t.id = v.ticket_id
           LEFT JOIN project_fields p ON p.project_id = t.project_id AND p.field_id = f.id
          WHERE v.ticket_id IN (SELECT value FROM json_each(?1)) AND COALESCE(p.trashed, 0) = 0
          ORDER BY p.position IS NULL, p.position, f.name, f.id",
    )?;
    let mut rows = statement.query([ids])?;
    let mut values: HashMap<String, Vec<TicketFieldValue>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let Some(kind) = FieldType::parse(&row.get::<_, String>(3)?) else {
            continue;
        };
        let def = Def {
            id: row.get(1)?,
            name: row.get(2)?,
            kind,
        };
        let stored: SyncValue = serde_json::from_str(&row.get::<_, String>(4)?)?;
        if let Some(value) = def.shown(&stored) {
            values
                .entry(row.get(0)?)
                .or_default()
                .push(TicketFieldValue {
                    id: def.id,
                    name: def.name,
                    kind,
                    value,
                });
        }
    }
    Ok(values)
}

fn holding(connection: &Connection, project_id: &str, field_id: &str) -> Result<u64, Error> {
    Ok(connection.query_row(
        "SELECT COUNT(*) FROM ticket_field_values v JOIN tickets t ON t.id = v.ticket_id
          WHERE t.project_id = ?1 AND t.trashed = 0 AND v.field_id = ?2",
        [project_id, field_id],
        |row| row.get(0),
    )?)
}

/// The Project's fields in order, or the removed ones.
fn list(
    connection: &Connection,
    project_id: &str,
    removed: bool,
) -> Result<Vec<ProjectField>, Error> {
    projects::find(connection, project_id)?;
    let rows = connection
        .prepare_cached(
            "SELECT f.id, f.name, f.type, p.on_cards, p.types
               FROM project_fields p JOIN ticket_fields f ON f.id = p.field_id
              WHERE p.project_id = ?1 AND p.trashed = ?2 AND (f.trashed = 0 OR ?2)
              ORDER BY p.position, f.id",
        )?
        .query_map(params![project_id, removed], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut fields = Vec::new();
    for (id, name, kind, on_cards, types) in rows {
        let Some(kind) = FieldType::parse(&kind) else {
            continue;
        };
        fields.push(ProjectField {
            tickets: holding(connection, project_id, &id)?,
            types: serde_json::from_str(&types)?,
            id,
            name,
            kind,
            on_cards,
        });
    }
    Ok(fields)
}

/// The field a text names, by id or name. Two of one name are never picked between.
fn required<'a>(fields: &'a [ProjectField], text: &str) -> Result<&'a ProjectField, Error> {
    if let Some(field) = fields.iter().find(|field| field.id == text) {
        return Ok(field);
    }
    let lower = text.trim().to_lowercase();
    let mut named = fields
        .iter()
        .filter(|field| field.name.to_lowercase() == lower);
    match (named.next(), named.next()) {
        (Some(field), None) => Ok(field),
        (Some(first), Some(second)) => Err(Error::TicketField(format!(
            "two fields are named '{text}'; use an ID: {}, {}",
            first.id, second.id
        ))),
        (None, _) => {
            let choices: Vec<_> = fields.iter().map(|field| field.name.as_str()).collect();
            Err(Error::TicketField(format!(
                "'{text}' is not a field of this Project; choose one of: {}",
                choices.join(", ")
            )))
        }
    }
}

/// The trimmed name, if a field other than `id` may have it.
fn valid_name(fields: &[ProjectField], id: &str, name: &str) -> Result<String, Error> {
    let name = name.trim();
    let refuse = |why: String| Err(Error::TicketField(why));
    if name.is_empty() {
        return refuse("a field name cannot be empty".into());
    }
    // `--field NAME=VALUE` ends the name at the first `=`.
    if name.contains(['\n', '\r', '=']) {
        return refuse("a field name is one line without '='".into());
    }
    if name.chars().count() > MAX_NAME {
        return refuse(format!("a field name has at most {MAX_NAME} characters"));
    }
    let lower = name.to_lowercase();
    if fields
        .iter()
        .any(|field| field.id != id && field.name.to_lowercase() == lower)
    {
        return refuse(format!("this Project already has a field named '{name}'"));
    }
    Ok(name.to_owned())
}

/// The ticket types as stored: the names of tags in the tag group named Type, sorted.
/// A name already on the field stays, whether or not that type still exists.
fn valid_types(
    connection: &Connection,
    types: &[String],
    kept: &[String],
) -> Result<String, Error> {
    let known = connection
        .prepare(
            "SELECT d.tag_name FROM ticket_tag_definitions d
               JOIN ticket_tag_groups g ON g.id = d.group_id
              WHERE g.name_key = 'type' ORDER BY d.tag_name",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut wanted = Vec::new();
    for given in types {
        let name = given.trim().to_lowercase();
        if !known.contains(&name) && !kept.contains(&name) {
            return Err(Error::TicketField(format!(
                "'{given}' is not a ticket type; the tags of the Type group are: {}",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            )));
        }
        wanted.push(name);
    }
    wanted.sort();
    wanted.dedup();
    Ok(serde_json::to_string(&wanted)?)
}

/// The position beside another field, renumbering only when no gap is left.
fn position_at(
    connection: &Connection,
    project_id: &str,
    moving: &str,
    place: StatusPlace<'_>,
) -> Result<i64, Error> {
    let (name, after) = match place {
        StatusPlace::Before(name) => (name, false),
        StatusPlace::After(name) => (name, true),
    };
    let mut others = list(connection, project_id, false)?;
    others.retain(|field| field.id != moving);
    let target = required(&others, name)?.id.clone();
    let position_of = |field_id: &str| -> Result<i64, Error> {
        Ok(connection.query_row(
            "SELECT position FROM project_fields WHERE project_id = ?1 AND field_id = ?2",
            [project_id, field_id],
            |row| row.get(0),
        )?)
    };
    let index = others
        .iter()
        .position(|field| field.id == target)
        .unwrap_or_default()
        + usize::from(after);
    for renumbered in [false, true] {
        let below = match index.checked_sub(1) {
            Some(index) => Some(position_of(&others[index].id)?),
            None => None,
        };
        let above = match others.get(index) {
            Some(field) => Some(position_of(&field.id)?),
            None => None,
        };
        match (below, above) {
            (Some(below), Some(above)) if above - below > 1 => {
                return Ok(below + (above - below) / 2);
            }
            (Some(below), None) => return Ok(below + GAP),
            (None, Some(above)) => return Ok(above - GAP),
            (None, None) => return Ok(GAP),
            _ if renumbered => break,
            _ => {
                for (number, field) in (1..).zip(&others) {
                    connection.execute(
                        "UPDATE project_fields SET position = ?1 WHERE project_id = ?2 AND field_id = ?3",
                        params![number * GAP, project_id, field.id],
                    )?;
                }
            }
        }
    }
    Err(Error::TicketField("no room left in the order".into()))
}

/// The ID of a Project's row for a field: the same on every desktop.
fn row_id(project_id: &str, field_id: &str) -> String {
    let name = format!("project_field:{project_id}:{field_id}");
    Uuid::new_v5(&Uuid::NAMESPACE_OID, name.as_bytes()).to_string()
}

fn set_removed(
    connection: &Connection,
    project_id: &str,
    field_id: &str,
    removed: bool,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE project_fields SET trashed = ?3 WHERE project_id = ?1 AND field_id = ?2",
        params![project_id, field_id, removed],
    )?;
    // The field goes to Trash only when no Project uses it any more.
    connection.execute(
        "UPDATE ticket_fields SET trashed = NOT EXISTS (
             SELECT 1 FROM project_fields WHERE field_id = ?1 AND trashed = 0)
          WHERE id = ?1",
        [field_id],
    )?;
    Ok(())
}

impl Workspace {
    /// The fields of a Project, in order.
    pub fn project_fields(&self, project_id: &str) -> Result<Vec<ProjectField>, Error> {
        crate::read_scope::run(&self.connection, |connection| {
            list(connection, project_id, false)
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
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active(scope, project_id)?;
            let existing = list(scope, project_id, false)?;
            let id = Uuid::new_v4().to_string();
            let name = valid_name(&existing, &id, name)?;
            let types = valid_types(scope, types, &[])?;
            let position = match place {
                Some(place) => position_at(scope, project_id, &id, place)?,
                None => scope.query_row(
                    "SELECT COALESCE(MAX(position), 0) + ?2 FROM project_fields
                      WHERE project_id = ?1 AND trashed = 0",
                    params![project_id, GAP],
                    |row| row.get(0),
                )?,
            };
            scope.execute(
                "INSERT INTO ticket_fields (id, name, type) VALUES (?1, ?2, ?3)",
                params![id, name, kind.as_str()],
            )?;
            scope.execute(
                "INSERT INTO project_fields (id, project_id, field_id, position, on_cards, types)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    row_id(project_id, &id),
                    project_id,
                    id,
                    position,
                    on_cards,
                    types
                ],
            )?;
            list(scope, project_id, false)
        })
    }

    /// Rename a field, or change where it shows. Its type never changes.
    pub fn edit_project_field(
        &mut self,
        project_id: &str,
        field: &str,
        edit: ProjectFieldEdit,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active(scope, project_id)?;
            let existing = list(scope, project_id, false)?;
            let field = required(&existing, field)?;
            if let Some(name) = &edit.name {
                let name = valid_name(&existing, &field.id, name)?;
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
                  WHERE project_id = ?1 AND field_id = ?2",
                params![
                    project_id,
                    field.id,
                    edit.on_cards.unwrap_or(field.on_cards),
                    types
                ],
            )?;
            list(scope, project_id, false)
        })
    }

    /// Put a field before or after another one.
    pub fn move_project_field(
        &mut self,
        project_id: &str,
        field: &str,
        place: StatusPlace<'_>,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active(scope, project_id)?;
            let id = required(&list(scope, project_id, false)?, field)?
                .id
                .clone();
            let position = position_at(scope, project_id, &id, place)?;
            scope.execute(
                "UPDATE project_fields SET position = ?3 WHERE project_id = ?1 AND field_id = ?2",
                params![project_id, id, position],
            )?;
            list(scope, project_id, false)
        })
    }

    /// Remove a field from a Project. Ticket values stay, hidden, until it is restored.
    pub fn delete_project_field(
        &mut self,
        project_id: &str,
        field: &str,
    ) -> Result<ProjectFieldRemoval, Error> {
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active(scope, project_id)?;
            let existing = list(scope, project_id, false)?;
            let field = required(&existing, field)?;
            set_removed(scope, project_id, &field.id, true)?;
            Ok(ProjectFieldRemoval {
                id: field.id.clone(),
                name: field.name.clone(),
                tickets: field.tickets,
            })
        })
    }

    /// Undo a removal: the field returns with its place and its values.
    pub fn restore_project_field(
        &mut self,
        project_id: &str,
        field: &str,
    ) -> Result<Vec<ProjectField>, Error> {
        write_scope::run(&self.connection, |scope| {
            projects::ensure_active(scope, project_id)?;
            let removed = list(scope, project_id, true)?;
            let field = required(&removed, field)?;
            valid_name(&list(scope, project_id, false)?, &field.id, &field.name)?;
            set_removed(scope, project_id, &field.id, false)?;
            list(scope, project_id, false)
        })
    }
}
