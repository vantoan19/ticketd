//! Lists narrowed and ordered by a Project's fields and the assigned Agent. Conditions
//! and orders are SQL over `tickets t`, so that pages and counts see the same tickets.
//!
//! A filter or order on a field that is deleted, or that the filter's one Project doesn't
//! use, is left out: it must not hide every ticket. So is a deleted option.

use std::collections::HashSet;

use chrono::{Datelike, Days, Local, Months, NaiveDate};
use icu_normalizer::DecomposingNormalizer;
use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::fields::{self, Def, FieldType};
use crate::sync_files::SyncValue;
use crate::{Error, TicketFilter, Workspace, assigned_agent};

/// The `field` of a filter or order that means the assigned Agent, whether or not the
/// Project shows it among its fields.
const AGENT: &str = "agent";

/// How a ticket's value is compared. This week, next week and this month are counted
/// from the day the list is read here.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldTest {
    Empty,
    Equals,
    Contains,
    AtLeast,
    AtMost,
    Before,
    After,
    ThisWeek,
    NextWeek,
    ThisMonth,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketFieldCondition {
    pub is: FieldTest,
    /// An option's or Agent's ID, text, a number or a day. For this week and next week,
    /// the day weeks start on, `0` for Sunday (also when empty) to `6`. Else empty.
    #[serde(default)]
    pub value: String,
}

/// What one field must hold. A ticket passes with any of the conditions; the bounds
/// (at least, at most, before, after) count as one that asks for all of them.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketFieldFilter {
    /// A field's ID, or `agent` for the assigned Agent.
    pub field: String,
    pub conditions: Vec<TicketFieldCondition>,
}

/// What a list is ordered by. Empty values come last in both directions, and equal
/// ones newest first.
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketSort {
    /// `updated`, `created`, `agent` or a field's ID.
    pub by: String,
    pub descending: bool,
}

/// Text as people compare it: without capitals and accents.
fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    DecomposingNormalizer::new_nfd()
        .normalize(text)
        .chars()
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}'))
        .flat_map(char::to_lowercase)
        // Letters that carry their mark in one piece.
        .map(|c| match c {
            'đ' => 'd',
            'ø' => 'o',
            'ł' => 'l',
            other => other,
        })
        .collect()
}

pub(crate) fn register_fold(connection: &Connection) -> Result<(), Error> {
    connection.create_scalar_function(
        "ticketd_fold",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |context| Ok(context.get::<Option<String>>(0)?.map(|text| fold(&text))),
    )?;
    Ok(())
}

enum Target {
    Agent,
    Field { id: String, kind: FieldType },
}

/// What a filter or order names, or `None` when it names nothing here.
fn target(
    connection: &Connection,
    project: Option<&str>,
    field: &str,
) -> Result<Option<Target>, Error> {
    if field == AGENT {
        return Ok(Some(Target::Agent));
    }
    let kind: Option<String> = connection
        .prepare_cached(&format!(
            "SELECT f.type FROM ticket_fields f WHERE f.id = ?1 AND {}
                AND (?2 IS NULL OR EXISTS (SELECT 1 FROM project_fields p
                      WHERE (p.project_id = ?2 OR p.workspace = 1) AND p.field_id = f.id AND p.trashed = 0 AND p.inherited = 0))
                AND NOT EXISTS (SELECT 1 FROM project_fields local WHERE local.project_id = ?2
                      AND local.field_id = f.id AND local.trashed = 1)",
            fields::used_sql("f.id")
        ))?
        .query_row(params![field, project], |row| row.get(0))
        .optional()?;
    Ok(kind
        .and_then(|kind| FieldType::parse(&kind))
        .map(|kind| match kind {
            FieldType::Agent => Target::Agent,
            kind => Target::Field {
                id: field.to_owned(),
                kind,
            },
        }))
}

/// The value of one field on the ticket row `t`; binds the field's ID.
const ROW: &str = "FROM ticket_field_values fv WHERE fv.ticket_id = t.id AND fv.field_id = ?";
/// The options a ticket shows of one choice field; binds the field's ID.
const CHOSEN: &str = "FROM ticket_field_values fv JOIN json_tree(fv.value) j
    JOIN ticket_field_options o ON o.id = j.value AND o.field_id = fv.field_id AND o.trashed = 0
    WHERE fv.ticket_id = t.id AND fv.field_id = ?";

/// The first and last day of this week, next week or this month, from `today`. Weeks
/// start on `first_day`, counted from Sunday.
fn period(test: FieldTest, today: NaiveDate, first_day: u32) -> Option<(NaiveDate, NaiveDate)> {
    let into_week = (today.weekday().num_days_from_sunday() + 7 - first_day % 7) % 7;
    let start = today.checked_sub_days(Days::new(into_week.into()))?;
    let week = |from: NaiveDate| Some((from, from.checked_add_days(Days::new(6))?));
    match test {
        FieldTest::ThisWeek => week(start),
        FieldTest::NextWeek => week(start.checked_add_days(Days::new(7))?),
        FieldTest::ThisMonth => {
            let first = today.with_day(1)?;
            let next = first.checked_add_months(Months::new(1))?;
            Some((first, next.pred_opt()?))
        }
        _ => None,
    }
}

/// Which of `option_ids` are non-trashed options of `field_id`.
fn live_options(
    connection: &Connection,
    field_id: &str,
    option_ids: &[&str],
) -> Result<HashSet<String>, Error> {
    match option_ids {
        [] => Ok(HashSet::new()),
        [only] => {
            let live: bool = connection
                .prepare_cached(
                    "SELECT EXISTS (SELECT 1 FROM ticket_field_options
                      WHERE id = ?1 AND field_id = ?2 AND trashed = 0)",
                )?
                .query_row(params![only, field_id], |row| row.get(0))?;
            let mut set = HashSet::new();
            if live {
                set.insert((*only).to_owned());
            }
            Ok(set)
        }
        many => {
            let ids_json = serde_json::to_string(many)?;
            let mut stmt = connection.prepare_cached(
                "SELECT id FROM ticket_field_options
                  WHERE field_id = ?1 AND trashed = 0
                    AND id IN (SELECT value FROM json_each(?2))",
            )?;
            let found = stmt
                .query_map(params![field_id, ids_json], |row| row.get(0))?
                .collect::<Result<HashSet<String>, _>>()?;
            Ok(found)
        }
    }
}

fn push_in_placeholders(sql: &mut String, count: usize) {
    sql.push_str("IN (");
    for index in 0..count {
        if index > 0 {
            sql.push_str(", ");
        }
        sql.push('?');
    }
    sql.push(')');
}

fn bound_operator(test: FieldTest) -> Option<&'static str> {
    match test {
        FieldTest::AtLeast => Some(">="),
        FieldTest::AtMost => Some("<="),
        FieldTest::Before => Some("<"),
        FieldTest::After => Some(">"),
        _ => None,
    }
}

/// The field conditions of a filter, as `" AND ..."` clauses.
pub(crate) fn conditions(
    connection: &Connection,
    filter: &TicketFilter,
) -> Result<(String, Vec<Value>), Error> {
    use FieldTest as Is;
    let mut sql = String::new();
    let mut values = Vec::new();
    let mut today: Option<NaiveDate> = None;
    for field in &filter.fields {
        let Some(target) = target(connection, filter.project.as_deref(), &field.field)? else {
            continue;
        };
        match target {
            Target::Agent => {
                let mut has_empty = false;
                let mut equals: Vec<&str> = Vec::new();
                for wanted in &field.conditions {
                    match wanted.is {
                        Is::Empty => has_empty = true,
                        Is::Equals => {
                            let given = wanted.value.as_str();
                            if !equals.contains(&given)
                                && assigned_agent::exists_for_filter(connection, given)?
                            {
                                equals.push(given);
                            }
                        }
                        _ => {}
                    }
                }
                let mut parts: Vec<String> = Vec::new();
                let mut part_values: Vec<Value> = Vec::new();
                if has_empty {
                    parts.push("t.assigned_agent_id IS NULL".into());
                }
                match equals.as_slice() {
                    [] => {}
                    [only] => {
                        parts.push("t.assigned_agent_id = ?".into());
                        part_values.push((*only).to_owned().into());
                    }
                    many => {
                        let mut clause = String::from("t.assigned_agent_id ");
                        push_in_placeholders(&mut clause, many.len());
                        parts.push(clause);
                        part_values.extend(many.iter().map(|v| Value::from((*v).to_owned())));
                    }
                }
                if !parts.is_empty() {
                    sql.push_str(&format!(" AND ({})", parts.join(" OR ")));
                    values.extend(part_values);
                }
            }
            Target::Field { id, kind } => {
                let mut has_empty = false;
                let mut has_any_row = false;
                let mut row_any: Vec<String> = Vec::new();
                let mut row_any_values: Vec<Value> = Vec::new();
                let mut row_bounds: Vec<String> = Vec::new();
                let mut row_bound_values: Vec<Value> = Vec::new();

                match kind {
                    FieldType::Single | FieldType::Multiple => {
                        let mut candidates: Vec<&str> = Vec::new();
                        for wanted in &field.conditions {
                            match wanted.is {
                                Is::Empty => has_empty = true,
                                Is::Equals => {
                                    let given = wanted.value.as_str();
                                    if !candidates.contains(&given) {
                                        candidates.push(given);
                                    }
                                }
                                _ => {}
                            }
                        }
                        if !candidates.is_empty() {
                            let live = live_options(connection, &id, &candidates)?;
                            let matched: Vec<&str> = candidates
                                .into_iter()
                                .filter(|candidate| live.contains(*candidate))
                                .collect();
                            match (kind, matched.as_slice()) {
                                (_, []) => {}
                                (FieldType::Single, [only]) => {
                                    row_any.push(
                                        "json_type(fv.value, '$.text') = 'text' AND fv.value ->> '$.text' = ?"
                                            .into(),
                                    );
                                    row_any_values.push((*only).to_owned().into());
                                }
                                (FieldType::Single, many) => {
                                    let mut clause = String::from(
                                        "json_type(fv.value, '$.text') = 'text' AND fv.value ->> '$.text' ",
                                    );
                                    push_in_placeholders(&mut clause, many.len());
                                    row_any.push(clause);
                                    row_any_values
                                        .extend(many.iter().map(|v| Value::from((*v).to_owned())));
                                }
                                (FieldType::Multiple, [only]) => {
                                    row_any.push(
                                        "instr(fv.value, ?) > 0 AND EXISTS (SELECT 1 FROM json_tree(fv.value) j WHERE j.value = ?)"
                                            .into(),
                                    );
                                    row_any_values.push((*only).to_owned().into());
                                    row_any_values.push((*only).to_owned().into());
                                }
                                (FieldType::Multiple, many) => {
                                    let mut clause = String::from(
                                        "EXISTS (SELECT 1 FROM json_tree(fv.value) j WHERE j.value ",
                                    );
                                    push_in_placeholders(&mut clause, many.len());
                                    clause.push(')');
                                    row_any.push(clause);
                                    row_any_values
                                        .extend(many.iter().map(|v| Value::from((*v).to_owned())));
                                }
                                _ => {}
                            }
                        }
                    }
                    FieldType::Checkbox => {
                        // Only ticked boxes are stored.
                        for wanted in &field.conditions {
                            match (wanted.is, wanted.value.as_str()) {
                                (Is::Empty, _) | (Is::Equals, "false") => has_empty = true,
                                (Is::Equals, "true") => has_any_row = true,
                                _ => {}
                            }
                        }
                    }
                    FieldType::Text | FieldType::Link => {
                        let mut equals: Vec<String> = Vec::new();
                        for wanted in &field.conditions {
                            match wanted.is {
                                Is::Empty => has_empty = true,
                                Is::Equals => {
                                    let folded = fold(&wanted.value);
                                    if !equals.contains(&folded) {
                                        equals.push(folded);
                                    }
                                }
                                Is::Contains => {
                                    row_any.push(
                                        "instr(ticketd_fold(fv.value ->> '$.text'), ?) > 0".into(),
                                    );
                                    row_any_values.push(fold(&wanted.value).into());
                                }
                                _ => {}
                            }
                        }
                        match equals.as_slice() {
                            [] => {}
                            [only] => {
                                row_any.push("ticketd_fold(fv.value ->> '$.text') = ?".into());
                                row_any_values.push(only.clone().into());
                            }
                            many => {
                                let mut clause =
                                    String::from("ticketd_fold(fv.value ->> '$.text') ");
                                push_in_placeholders(&mut clause, many.len());
                                row_any.push(clause);
                                row_any_values.extend(many.iter().cloned().map(Value::from));
                            }
                        }
                    }
                    FieldType::Number => {
                        let mut equals: Vec<f64> = Vec::new();
                        for wanted in &field.conditions {
                            if wanted.is == Is::Empty {
                                has_empty = true;
                            } else if wanted.is == Is::Equals {
                                if let Ok(number) = wanted.value.parse::<f64>()
                                    && !equals.contains(&number)
                                {
                                    equals.push(number);
                                }
                            } else if let Some(operator) = bound_operator(wanted.is)
                                && let Ok(number) = wanted.value.parse::<f64>()
                            {
                                row_bounds.push(format!(
                                    "CAST(fv.value ->> '$.number' AS REAL) {operator} ?"
                                ));
                                row_bound_values.push(number.into());
                            }
                        }
                        match equals.as_slice() {
                            [] => {}
                            [only] => {
                                row_any.push("CAST(fv.value ->> '$.number' AS REAL) = ?".into());
                                row_any_values.push((*only).into());
                            }
                            many => {
                                let mut clause =
                                    String::from("CAST(fv.value ->> '$.number' AS REAL) ");
                                push_in_placeholders(&mut clause, many.len());
                                row_any.push(clause);
                                row_any_values.extend(many.iter().copied().map(Value::from));
                            }
                        }
                    }
                    FieldType::Date => {
                        let mut equals: Vec<&str> = Vec::new();
                        for wanted in &field.conditions {
                            let given = wanted.value.as_str();
                            if wanted.is == Is::Empty {
                                has_empty = true;
                            } else if wanted.is == Is::Equals {
                                if fields::is_day(given) && !equals.contains(&given) {
                                    equals.push(given);
                                }
                            } else if let Some(operator) = bound_operator(wanted.is) {
                                if fields::is_day(given) {
                                    row_bounds.push(format!("fv.value ->> '$.text' {operator} ?"));
                                    row_bound_values.push(given.to_owned().into());
                                }
                            } else {
                                let first_day = given.parse().unwrap_or(0);
                                let now = *today.get_or_insert_with(|| Local::now().date_naive());
                                if let Some((from, to)) = period(wanted.is, now, first_day) {
                                    row_any.push("fv.value ->> '$.text' BETWEEN ? AND ?".into());
                                    row_any_values.push(from.to_string().into());
                                    row_any_values.push(to.to_string().into());
                                }
                            }
                        }
                        match equals.as_slice() {
                            [] => {}
                            [only] => {
                                row_any.push("fv.value ->> '$.text' = ?".into());
                                row_any_values.push((*only).to_owned().into());
                            }
                            many => {
                                let mut clause = String::from("fv.value ->> '$.text' ");
                                push_in_placeholders(&mut clause, many.len());
                                row_any.push(clause);
                                row_any_values
                                    .extend(many.iter().map(|v| Value::from((*v).to_owned())));
                            }
                        }
                    }
                    FieldType::Agent => {}
                }

                let mut outer_parts: Vec<String> = Vec::new();
                let mut outer_values: Vec<Value> = Vec::new();
                if has_any_row {
                    outer_parts.push(format!("EXISTS (SELECT 1 {ROW})"));
                    outer_values.push(Value::from(id.clone()));
                } else {
                    if !row_bounds.is_empty() {
                        if row_bounds.len() == 1 {
                            row_any.extend(row_bounds);
                        } else {
                            row_any.push(format!("({})", row_bounds.join(" AND ")));
                        }
                        row_any_values.extend(row_bound_values);
                    }
                    if !row_any.is_empty() {
                        let combined = row_any.join(" OR ");
                        outer_parts.push(format!("EXISTS (SELECT 1 {ROW} AND ({combined}))"));
                        outer_values.push(Value::from(id.clone()));
                        outer_values.extend(row_any_values);
                    }
                }
                if has_empty {
                    if matches!(kind, FieldType::Single | FieldType::Multiple) {
                        outer_parts.push(format!("NOT EXISTS (SELECT 1 {CHOSEN})"));
                    } else {
                        outer_parts.push(format!("NOT EXISTS (SELECT 1 {ROW})"));
                    }
                    outer_values.push(Value::from(id));
                }
                if !outer_parts.is_empty() {
                    sql.push_str(&format!(" AND ({})", outer_parts.join(" OR ")));
                    values.extend(outer_values);
                }
            }
        }
    }
    Ok((sql, values))
}

/// How a filter's order reads: an optional `LEFT JOIN` over `tickets t`, the `ORDER BY`
/// terms, the materialized key columns for outer ordering, and the outer `SELECT` expression
/// over `page p` / `tickets t` that produces `TicketRow::sort_value`.
pub(crate) struct Sorted {
    pub join: String,
    pub join_values: Vec<Value>,
    pub order: String,
    pub key_columns: String,
    pub outer_order: String,
    pub value_keys: &'static str,
    pub value: String,
    pub value_values: Vec<Value>,
}

impl Default for Sorted {
    fn default() -> Self {
        Self {
            join: String::new(),
            join_values: Vec::new(),
            order: "t.number DESC".into(),
            key_columns: String::new(),
            outer_order: "t.number DESC".into(),
            value_keys: "",
            value: "NULL".into(),
            value_values: Vec::new(),
        }
    }
}

pub(crate) fn sorted(connection: &Connection, filter: &TicketFilter) -> Result<Sorted, Error> {
    let Some(sort) = &filter.sort else {
        return Ok(Sorted::default());
    };
    let direction = if sort.descending { "DESC" } else { "ASC" };
    match sort.by.as_str() {
        "created" => Ok(Sorted {
            order: format!("t.number {direction}"),
            outer_order: format!("t.number {direction}"),
            ..Sorted::default()
        }),
        "updated" => {
            let clause = if sort.descending {
                "t.updated_at DESC, t.number DESC".to_owned()
            } else {
                "t.updated_at ASC NULLS LAST, t.number DESC".to_owned()
            };
            Ok(Sorted {
                order: clause.clone(),
                outer_order: clause,
                ..Sorted::default()
            })
        }
        by => match target(connection, filter.project.as_deref(), by)? {
            None => Ok(Sorted::default()),
            Some(Target::Agent) => {
                let name = "NULLIF(saa.name, '')";
                Ok(Sorted {
                    join: " LEFT JOIN automation_agents saa ON saa.id = t.assigned_agent_id".into(),
                    join_values: Vec::new(),
                    key_columns: format!(", ticketd_fold({name}) AS _sk0, {name} AS _sk1"),
                    order: format!(
                        "_sk0 {direction} NULLS LAST, _sk1 {direction} NULLS LAST, t.number DESC"
                    ),
                    outer_order: format!(
                        "t._sk0 {direction} NULLS LAST, t._sk1 {direction} NULLS LAST, t.number DESC"
                    ),
                    value_keys: ", _sk1",
                    value: "p._sk1".into(),
                    value_values: Vec::new(),
                })
            }
            Some(Target::Field { id, kind }) => {
                let join = " LEFT JOIN ticket_field_values sfv ON sfv.ticket_id = t.id AND sfv.field_id = ?";
                match kind {
                    FieldType::Text | FieldType::Link => {
                        let text = "sfv.value ->> '$.text'";
                        Ok(Sorted {
                            join: join.into(),
                            join_values: vec![Value::from(id)],
                            key_columns: format!(", ticketd_fold({text}) AS _sk0, {text} AS _sk1"),
                            order: format!(
                                "_sk0 {direction} NULLS LAST, _sk1 {direction} NULLS LAST, t.number DESC"
                            ),
                            outer_order: format!(
                                "t._sk0 {direction} NULLS LAST, t._sk1 {direction} NULLS LAST, t.number DESC"
                            ),
                            value_keys: ", _sk1",
                            value: "p._sk1".into(),
                            value_values: Vec::new(),
                        })
                    }
                    FieldType::Number => {
                        let number = "sfv.value ->> '$.number'";
                        let outer_id = Value::from(id.clone());
                        Ok(Sorted {
                            join: join.into(),
                            join_values: vec![Value::from(id)],
                            key_columns: format!(", CAST({number} AS REAL) AS _sk0"),
                            order: format!("_sk0 {direction} NULLS LAST, t.number DESC"),
                            outer_order: format!("t._sk0 {direction} NULLS LAST, t.number DESC"),
                            value_keys: ", _sk0",
                            value: "CASE WHEN p._sk0 IS NOT NULL THEN \
                                    (SELECT ov.value ->> '$.number' FROM ticket_field_values ov \
                                     WHERE ov.ticket_id = t.id AND ov.field_id = ?) END"
                                .into(),
                            value_values: vec![outer_id],
                        })
                    }
                    FieldType::Date => {
                        let text = "sfv.value ->> '$.text'";
                        Ok(Sorted {
                            join: join.into(),
                            join_values: vec![Value::from(id)],
                            key_columns: format!(", {text} AS _sk0"),
                            order: format!("_sk0 {direction} NULLS LAST, t.number DESC"),
                            outer_order: format!("t._sk0 {direction} NULLS LAST, t.number DESC"),
                            value_keys: ", _sk0",
                            value: "p._sk0".into(),
                            value_values: Vec::new(),
                        })
                    }
                    FieldType::Checkbox => {
                        let ticked = "CASE WHEN sfv.ticket_id IS NOT NULL THEN 'true' END";
                        Ok(Sorted {
                            join: join.into(),
                            join_values: vec![Value::from(id)],
                            key_columns: format!(", {ticked} AS _sk0"),
                            order: format!("_sk0 {direction} NULLS LAST, t.number DESC"),
                            outer_order: format!("t._sk0 {direction} NULLS LAST, t.number DESC"),
                            value_keys: ", _sk0",
                            value: "p._sk0".into(),
                            value_values: Vec::new(),
                        })
                    }
                    FieldType::Single => Ok(Sorted {
                        join: format!(
                            "{join} LEFT JOIN ticket_field_options sfo \
                             ON sfo.id = CASE WHEN json_type(sfv.value, '$.text') = 'text' \
                                         THEN sfv.value ->> '$.text' END \
                             AND sfo.field_id = sfv.field_id AND sfo.trashed = 0"
                        ),
                        join_values: vec![Value::from(id)],
                        key_columns: ", sfo.position AS _sk0, sfo.id AS _sk1".into(),
                        order: format!(
                            "_sk0 {direction} NULLS LAST, _sk1 {direction} NULLS LAST, t.number DESC"
                        ),
                        outer_order: format!(
                            "t._sk0 {direction} NULLS LAST, t._sk1 {direction} NULLS LAST, t.number DESC"
                        ),
                        value_keys: ", _sk1",
                        value: "CASE WHEN p._sk1 IS NOT NULL THEN \
                                (SELECT o.name FROM ticket_field_options o WHERE o.id = p._sk1) END"
                            .into(),
                        value_values: Vec::new(),
                    }),
                    FieldType::Multiple => {
                        // Pack signed 64-bit `o.position` into a fixed 20-byte order-preserving
                        // ASCII prefix followed by `o.id`, halving `json_tree` calls per row.
                        let packed = "CASE WHEN sfv.value IS NOT NULL THEN \
                            (SELECT CASE \
                                WHEN o.position >= 0 THEN '1' || printf('%019d', o.position) \
                                WHEN o.position = -9223372036854775808 THEN '00000000000000000000' \
                                ELSE '0' || printf('%019d', (o.position + 9223372036854775807) + 1) \
                             END || o.id \
                             FROM json_tree(sfv.value) j \
                             JOIN ticket_field_options o ON o.id = j.value \
                              AND o.field_id = sfv.field_id AND o.trashed = 0 \
                             ORDER BY o.position, o.id LIMIT 1) END";
                        let outer_id = Value::from(id.clone());
                        Ok(Sorted {
                            join: join.into(),
                            join_values: vec![Value::from(id)],
                            key_columns: format!(", {packed} AS _sk0"),
                            order: format!("_sk0 {direction} NULLS LAST, t.number DESC"),
                            outer_order: format!("t._sk0 {direction} NULLS LAST, t.number DESC"),
                            value_keys: ", _sk0",
                            value: "CASE WHEN p._sk0 IS NOT NULL THEN \
                                    (SELECT group_concat(name, ', ') FROM \
                                     (SELECT o.name AS name \
                                      FROM ticket_field_values ov \
                                      JOIN json_tree(ov.value) j \
                                      JOIN ticket_field_options o ON o.id = j.value \
                                       AND o.field_id = ov.field_id AND o.trashed = 0 \
                                      WHERE ov.ticket_id = t.id AND ov.field_id = ? \
                                      ORDER BY o.position, o.id)) END"
                                .into(),
                            value_values: vec![outer_id],
                        })
                    }
                    FieldType::Agent => Ok(Sorted::default()),
                }
            }
        },
    }
}

/// The field a person names, by ID or name, among those in use: the filter's Project's,
/// or every Project's.
fn named(connection: &Connection, filter: &TicketFilter, name: &str) -> Result<Def, Error> {
    let mut used = fields::defs(
        connection,
        &format!(
            "SELECT f.id, f.name, f.type, {} FROM ticket_fields f
              WHERE {} AND ((?1 IS NULL AND NOT ?2) OR (?2 AND f.id = ?3) OR EXISTS (SELECT 1 FROM project_fields p
                    WHERE p.field_id = f.id AND p.trashed = 0 AND p.inherited = 0 AND (p.project_id = ?1 OR p.workspace = 1)))
                AND NOT EXISTS (SELECT 1 FROM project_fields local WHERE local.project_id = ?1
                      AND local.field_id = f.id AND local.trashed = 1)
              ORDER BY f.name, f.id",
            fields::options_sql("f.id"),
            fields::used_sql("f.id")
        ),
        params![filter.project, filter.unlinked, name],
    )?;
    if let Some(at) = used.iter().position(|def| def.id == name) {
        return Ok(used.swap_remove(at));
    }
    let mut choices: Vec<String> = used.iter().map(|def| def.name.clone()).collect();
    let wanted = name.trim().to_lowercase();
    used.retain(|def| def.name.to_lowercase() == wanted);
    // Each Project has an Agent field of its own, and all of them are one thing.
    if used.iter().all(|def| def.kind == FieldType::Agent) {
        used.truncate(1);
    }
    if used.len() > 1 {
        let ids: Vec<&str> = used.iter().map(|def| def.id.as_str()).collect();
        return Err(Error::TicketField(format!(
            "more than one field is named '{name}'; use an ID: {}",
            ids.join(", ")
        )));
    }
    used.pop().ok_or_else(|| {
        choices.dedup();
        Error::TicketField(if choices.is_empty() {
            format!("'{name}' is not a field; there are none here")
        } else {
            format!(
                "'{name}' is not a field; choose one of: {}",
                choices.join(", ")
            )
        })
    })
}

/// The rest of `text` after `prefix`, whatever its capital letters.
fn after<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let (start, rest) = text.split_at_checked(prefix.len())?;
    start.eq_ignore_ascii_case(prefix).then(|| rest.trim())
}

/// What a person's words ask of a field.
fn asked(connection: &Connection, def: &Def, text: &str) -> Result<TicketFieldCondition, Error> {
    use FieldTest as Is;
    let text = text.trim();
    let (is, given) = match def.kind {
        FieldType::Date if text.eq_ignore_ascii_case("this week") => (Is::ThisWeek, ""),
        FieldType::Date if text.eq_ignore_ascii_case("next week") => (Is::NextWeek, ""),
        FieldType::Date if text.eq_ignore_ascii_case("this month") => (Is::ThisMonth, ""),
        FieldType::Date => after(text, "before ")
            .map(|day| (Is::Before, day))
            .or_else(|| after(text, "after ").map(|day| (Is::After, day)))
            .unwrap_or((Is::Equals, text)),
        FieldType::Number => after(text, "at least ")
            .map(|number| (Is::AtLeast, number))
            .or_else(|| after(text, "at most ").map(|number| (Is::AtMost, number)))
            .unwrap_or((Is::Equals, text)),
        FieldType::Text | FieldType::Link => after(text, "contains ")
            .map(|part| (Is::Contains, part))
            .unwrap_or((Is::Equals, text)),
        _ => (Is::Equals, text),
    };
    let value = match (def.kind, is) {
        (_, Is::ThisWeek | Is::NextWeek | Is::ThisMonth) => String::new(),
        (FieldType::Agent, _) => assigned_agent::resolve_for_filter(connection, given)?,
        // Text is searched for as written, and a link's part need not be a link.
        (FieldType::Text | FieldType::Link, _) => given.to_owned(),
        // An unticked box is stored as nothing, and is asked for as `false`.
        (FieldType::Checkbox, _) if !given.is_empty() => def
            .normalize(&Json::String(given.to_owned()))?
            .is_some()
            .to_string(),
        _ => match def.normalize(&Json::String(given.to_owned()))? {
            Some(SyncValue::Text(value) | SyncValue::Number(value)) => value,
            Some(SyncValue::Flag(flag)) => flag.to_string(),
            Some(SyncValue::Set(ids)) => ids.into_iter().next().unwrap_or_default(),
            None => String::new(),
        },
    };
    if value.is_empty() && !matches!(is, Is::ThisWeek | Is::NextWeek | Is::ThisMonth) {
        return Err(Error::TicketField(format!(
            "no value given for '{}'; to find tickets without one, ask for empty",
            def.name
        )));
    }
    Ok(TicketFieldCondition { is, value })
}

/// How a filter names a field. The Agent's is the same whichever Project's was named.
fn filtered_as(def: &Def) -> &str {
    if def.kind == FieldType::Agent {
        AGENT
    } else {
        &def.id
    }
}

fn require(filter: &mut TicketFilter, field: &str, condition: TicketFieldCondition) {
    match filter
        .fields
        .iter_mut()
        .find(|wanted| wanted.field == field)
    {
        Some(wanted) => wanted.conditions.push(condition),
        None => filter.fields.push(TicketFieldFilter {
            field: field.to_owned(),
            conditions: vec![condition],
        }),
    }
}

impl Workspace {
    /// Narrow a filter to what `text` asks of the field `name`. Asking twice of one field
    /// finds either.
    pub fn filter_field(
        &self,
        filter: &mut TicketFilter,
        name: &str,
        text: &str,
    ) -> Result<(), Error> {
        let def = named(&self.connection, filter, name)?;
        let condition = asked(&self.connection, &def, text)?;
        require(filter, filtered_as(&def), condition);
        Ok(())
    }

    /// Narrow a filter to the tickets without a value for the field `name`.
    pub fn filter_empty_field(&self, filter: &mut TicketFilter, name: &str) -> Result<(), Error> {
        let def = named(&self.connection, filter, name)?;
        let empty = TicketFieldCondition {
            is: FieldTest::Empty,
            value: String::new(),
        };
        require(filter, filtered_as(&def), empty);
        Ok(())
    }

    /// Narrow a filter to the tickets assigned to an Agent, or to nobody.
    pub fn filter_assigned_agent(
        &self,
        filter: &mut TicketFilter,
        agent: Option<&str>,
    ) -> Result<(), Error> {
        let condition = match agent {
            Some(agent) => TicketFieldCondition {
                is: FieldTest::Equals,
                value: assigned_agent::resolve_for_filter(&self.connection, agent)?,
            },
            None => TicketFieldCondition {
                is: FieldTest::Empty,
                value: String::new(),
            },
        };
        require(filter, AGENT, condition);
        Ok(())
    }

    /// Order a filter by `updated`, `created`, the Agent or a field. Times start with the
    /// latest and fields with the first; `reverse` turns that round.
    pub fn sort_tickets(
        &self,
        filter: &mut TicketFilter,
        name: &str,
        reverse: bool,
    ) -> Result<(), Error> {
        let wanted = name.trim().to_lowercase();
        let time = match wanted.as_str() {
            "updated" | "last updated" => Some("updated"),
            "created" => Some("created"),
            _ => None,
        };
        let by = match time {
            Some(time) => time.to_owned(),
            None => match named(&self.connection, filter, name) {
                Ok(def) if def.kind == FieldType::Link => {
                    return Err(Error::TicketField(format!(
                        "'{}' is a link field; lists aren't sorted by links",
                        def.name
                    )));
                }
                Ok(def) => filtered_as(&def).to_owned(),
                Err(_) if wanted == AGENT => AGENT.to_owned(),
                Err(error) => return Err(error),
            },
        };
        filter.sort = Some(TicketSort {
            by,
            descending: time.is_some() != reverse,
        });
        Ok(())
    }
}
