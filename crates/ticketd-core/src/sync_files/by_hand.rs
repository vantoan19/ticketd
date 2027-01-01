//! Names written by hand in a ticket's file. Sync looks them up once the Projects,
//! statuses, Agents and fields of the same run are applied, so that only ids reach
//! the Workspace. Anything wrong fails the whole file and names the line.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    ASSIGNED_AGENT, DUPLICATE_RESTORE_PROJECT_STATUS, FIELD_PREFIX, PROJECT_STATUS, SyncKind,
    SyncRecord, SyncValue, TICKET_TYPE, bad, is_guid, text,
};
use crate::statuses::{self, Named};
use crate::{Error, Status, assigned_agent, fields};

static KIND_OF_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT kind FROM project_statuses WHERE id = ?1 AND project_id IS {} AND trashed = 0",
        statuses::owner_sql_for_type("?2", "?3")
    )
});

/// Lazily populated cache of ticket field definitions by field ID, scoped to one
/// download batch and cleared whenever a field or option definition changes.
#[derive(Default)]
pub(crate) struct FieldDefsCache {
    by_id: HashMap<String, Option<fields::Def>>,
}

impl FieldDefsCache {
    pub(crate) fn clear(&mut self) {
        self.by_id.clear();
    }

    fn get(&mut self, c: &Connection, id: &str) -> Result<Option<&fields::Def>, Error> {
        if self.by_id.contains_key(id) {
            return Ok(self.by_id.get(id).and_then(Option::as_ref));
        }
        let def = fields::by_id(c, id)?;
        Ok(self.by_id.entry(id.to_owned()).or_insert(def).as_ref())
    }
}

fn set_field(
    fields: &mut BTreeMap<String, SyncValue>,
    key: String,
    value: SyncValue,
    changed: &mut bool,
) {
    if fields.get(&key) != Some(&value) {
        fields.insert(key, value);
        *changed = true;
    }
}

impl SyncRecord {
    /// Whether a ticket's record still holds a name where ticketd keeps an id or a
    /// kind, as only a file edited by hand does. Such a record is never applied.
    pub fn holds_names(&self) -> bool {
        self.kind == SyncKind::Ticket
            && self.fields.iter().any(|(name, value)| match name.as_str() {
                "status" => text(&self.fields, name).is_none_or(|s| s.parse::<Status>().is_err()),
                PROJECT_STATUS
                | DUPLICATE_RESTORE_PROJECT_STATUS
                | ASSIGNED_AGENT
                | TICKET_TYPE => text(&self.fields, name).is_none_or(|id| !is_guid(id)),
                _ => name.strip_prefix(FIELD_PREFIX).is_some_and(|key| {
                    !is_guid(key)
                        || matches!(value, SyncValue::Set(ids) if ids.iter().any(|id| !is_guid(id)))
                }),
            })
    }
}

/// The fault of one line of the file.
fn line(entry: &str, error: impl std::fmt::Display) -> Error {
    bad(format!("line '{entry}': {error}"))
}

/// Turn the names a ticket's file holds into ids, make its two status lines agree and
/// put changed field values in their stored form. `base` is the last synced copy and
/// `origin` the file's status origin. True when the record changed, so that the file
/// must be written again.
pub(crate) fn resolve_ticket_names(
    c: &Connection,
    record: &mut SyncRecord,
    base: Option<&SyncRecord>,
    origin: Option<&str>,
    field_defs: Option<&mut FieldDefsCache>,
) -> Result<bool, Error> {
    if record.kind != SyncKind::Ticket {
        return Ok(false);
    }
    let mut changed = false;
    if let Some(agent) = text(&record.fields, ASSIGNED_AGENT)
        && !is_guid(agent)
    {
        let id = assigned_agent::resolve(c, &record.id, agent)
            .map_err(|error| line(ASSIGNED_AGENT, error))?;
        set_field(
            &mut record.fields,
            ASSIGNED_AGENT.into(),
            SyncValue::Text(id),
            &mut changed,
        );
    }
    if let Some(choice) = text(&record.fields, TICKET_TYPE)
        && !is_guid(choice)
    {
        let ticket_type =
            crate::workflows::resolve(c, choice).map_err(|error| line(TICKET_TYPE, error))?;
        set_field(
            &mut record.fields,
            TICKET_TYPE.into(),
            SyncValue::Text(ticket_type.id),
            &mut changed,
        );
    }
    resolve_status(c, record, base, origin, &mut changed)?;
    resolve_fields(c, record, base, field_defs, &mut changed)?;
    Ok(changed)
}

/// The id of the Project's status that a `project_status` line names.
fn status_id(
    c: &Connection,
    project: Option<&str>,
    type_id: Option<&str>,
    name: &str,
) -> Result<String, Error> {
    match statuses::resolve_for_type(c, project, type_id, name)? {
        Named::Status { id, .. } => Ok(id),
        Named::Kind(_) => Err(Error::ProjectStatus(format!(
            "the ticket's workflow has no status named '{name}'; a kind goes on the 'status' line"
        ))),
    }
}

/// The kind of this id, when it is in the ticket's workflow.
fn kind_of(
    c: &Connection,
    id: &str,
    project: Option<&str>,
    type_id: Option<&str>,
) -> Result<Option<Status>, Error> {
    let kind: Option<String> = c
        .prepare_cached(&KIND_OF_SQL)?
        .query_row(params![id, project, type_id], |row| row.get(0))
        .optional()?;
    Ok(kind.map(|kind| kind.parse::<Status>()).transpose()?)
}

/// Whether the status lines were edited by hand. A change ticketd makes writes a new
/// origin above the header, and a hand edit leaves the old one, which this desktop
/// knows.
fn known_origin(c: &Connection, origin: Option<&str>) -> Result<bool, Error> {
    let Some(origin) = origin else {
        return Ok(true);
    };
    Ok(c.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM ticket_history WHERE origin_id = ?1)
             OR EXISTS(SELECT 1 FROM record_origins WHERE id = ?1)",
    )?
    .query_row([origin], |row| row.get(0))?)
}

/// `status` is the kind and `project_status` the Project's status. By hand, changing
/// one of them is enough and the other follows.
fn resolve_status(
    c: &Connection,
    record: &mut SyncRecord,
    base: Option<&SyncRecord>,
    origin: Option<&str>,
    changed: &mut bool,
) -> Result<(), Error> {
    let project = text(&record.fields, "project").map(str::to_owned);
    let project = project.as_deref();
    let type_id = super::effective_file_type(c, &record.fields)?;
    let type_id = type_id.as_deref();
    let mut named = false;
    for entry in [PROJECT_STATUS, DUPLICATE_RESTORE_PROJECT_STATUS] {
        if let Some(name) = text(&record.fields, entry)
            && !is_guid(name)
        {
            let id = status_id(c, project, type_id, name).map_err(|error| line(entry, error))?;
            set_field(
                &mut record.fields,
                entry.into(),
                SyncValue::Text(id),
                changed,
            );
            named = true;
        }
    }
    let Some(written) = text(&record.fields, "status").map(str::to_owned) else {
        return Ok(());
    };
    let status = text(&record.fields, PROJECT_STATUS).map(str::to_owned);
    let field_changed =
        |entry: &str, now: Option<&str>| base.is_some_and(|base| text(&base.fields, entry) != now);
    let status_changed = field_changed("status", Some(&written));
    let project_status_changed = field_changed(PROJECT_STATUS, status.as_deref());
    let disagree = |kind: Status| {
        bad(format!(
            "lines 'status' and '{PROJECT_STATUS}' disagree: '{written}' is not the status of kind \
             {kind} on the other line; change only one of them, or make them agree"
        ))
    };

    let Ok(mut kind) = written.parse::<Status>() else {
        // A status by its name on the `status` line.
        let (id, kind) = match statuses::resolve_for_type(c, project, type_id, &written)
            .map_err(|e| line("status", e))?
        {
            Named::Status { id, kind } => (Some(id), kind),
            Named::Kind(kind) => (None, kind),
        };
        set_field(
            &mut record.fields,
            "status".into(),
            SyncValue::Text(kind.to_string()),
            changed,
        );
        if let Some(id) = id {
            // The other line may still say what it said before, and then follows.
            if let Some(other) = &status
                && *other != id
                && (base.is_none() || project_status_changed)
            {
                let other = kind_of(c, other, project, type_id)?.unwrap_or(kind);
                return Err(disagree(other));
            }
            set_field(
                &mut record.fields,
                PROJECT_STATUS.into(),
                SyncValue::Text(id),
                changed,
            );
        }
        return Ok(());
    };

    if base.is_none() {
        if !named {
            return Ok(());
        }
        let other = match &status {
            Some(id) => kind_of(c, id, project, type_id)?,
            None => None,
        };
        return match other {
            Some(other) if other != kind => Err(disagree(other)),
            _ => Ok(()),
        };
    }
    // A status that changed its kind can arrive in a ticket's file before its own:
    // both lines are then right, and ticketd wrote them.
    if !(status_changed || project_status_changed) || !(named || known_origin(c, origin)?) {
        return Ok(());
    }
    let other = match &status {
        Some(id) => kind_of(c, id, project, type_id)?,
        None => None,
    };
    match other {
        Some(other) if other != kind && status_changed && project_status_changed => {
            return Err(disagree(other));
        }
        Some(other) if other != kind && project_status_changed => kind = other,
        _ => {}
    }
    set_field(
        &mut record.fields,
        "status".into(),
        SyncValue::Text(kind.to_string()),
        changed,
    );
    if !status_changed || project_status_changed || other == Some(kind) {
        return Ok(());
    }
    // Only the kind line changed. A status of the effective workflow with that
    // name and kind wins, otherwise use the workflow's default for that kind.
    let follows = match statuses::resolve_for_type(c, project, type_id, &written)
        .map_err(|error| line("status", error))?
    {
        Named::Status { id, kind: named } if named == kind => Some(id),
        _ if status.is_some() => statuses::carried_for_type(c, None, project, type_id, kind)?,
        _ => None,
    };
    match follows {
        Some(id) => set_field(
            &mut record.fields,
            PROJECT_STATUS.into(),
            SyncValue::Text(id),
            changed,
        ),
        None => {
            if record.fields.remove(PROJECT_STATUS).is_some() {
                *changed = true;
            }
        }
    }
    Ok(())
}

/// A field named by its name takes its id, and every value that was written or changed
/// takes its stored form.
fn resolve_fields(
    c: &Connection,
    record: &mut SyncRecord,
    base: Option<&SyncRecord>,
    mut field_defs: Option<&mut FieldDefsCache>,
    changed: &mut bool,
) -> Result<(), Error> {
    let project = text(&record.fields, "project").map(str::to_owned);
    let keys: Vec<String> = record
        .fields
        .keys()
        .filter_map(|name| name.strip_prefix(FIELD_PREFIX))
        .map(str::to_owned)
        .collect();
    for key in keys {
        let entry = format!("fields: {key}");
        let name = format!("{FIELD_PREFIX}{key}");
        let by_id = is_guid(&key);
        // A value the last synced copy holds was checked when it got there.
        if by_id && base.is_some_and(|base| base.fields.get(&name) == record.fields.get(&name)) {
            continue;
        }
        let owned_def;
        let def: Option<&fields::Def> = if by_id {
            match field_defs.as_deref_mut() {
                Some(cache) => cache.get(c, &key)?,
                None => {
                    owned_def = fields::by_id(c, &key)?;
                    owned_def.as_ref()
                }
            }
        } else {
            owned_def = Some(
                fields::find(c, &record.id, project.as_deref(), &key)
                    .map_err(|error| line(&entry, error))?,
            );
            owned_def.as_ref()
        };
        let Some(def) = def else {
            // Kept until its field arrives, which only ids can do.
            if matches!(record.fields.get(&name), Some(SyncValue::Set(ids)) if ids.iter().any(|id| !is_guid(id)))
            {
                return Err(line(
                    &entry,
                    "the field is not on this computer yet; give options by their IDs",
                ));
            }
            continue;
        };
        if by_id {
            let Some(existing) = record.fields.get(&name) else {
                continue;
            };
            match def
                .arriving(existing)
                .map_err(|error| line(&entry, error))?
            {
                Some(value) => {
                    if &value != existing {
                        record.fields.insert(name, value);
                        *changed = true;
                    }
                }
                None => {
                    record.fields.remove(&name);
                    *changed = true;
                }
            }
        } else {
            let resolved = format!("{FIELD_PREFIX}{}", def.id);
            if record.fields.contains_key(&resolved) {
                return Err(line(
                    &entry,
                    format!("'{}' is given twice; keep one line", def.name),
                ));
            }
            let Some(value) = record.fields.remove(&name) else {
                continue;
            };
            *changed = true;
            if let Some(value) = def.arriving(&value).map_err(|error| line(&entry, error))? {
                record.fields.insert(resolved, value);
            }
        }
    }
    Ok(())
}
