//! Workspace vocabulary travels independently of individual ticket choices.
//! Membership and order share one snapshot; artwork is bounded per tag.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Error, TagCollection, TicketTagColor, TicketTagGroup, TicketTagIcon, TicketTagLook, read_scope,
    sync_files::{self, MissingTarget, SyncKind, SyncRecord, SyncValue},
    tags, ticket_tag_groups,
};

use super::{RecordKind, capture::mark_dirty, engine::touch};

pub(crate) const GROUP_VALUES: &str = "group_values";
const GROUP_FIELD: &str = "tag_group_";

pub(crate) fn group_id(field: &str) -> Option<&str> {
    field
        .strip_prefix(GROUP_FIELD)
        .filter(|id| sync_files::is_guid(id))
}

fn group_field(id: &str) -> String {
    format!("{GROUP_FIELD}{id}")
}

macro_rules! layout_id {
    () => {
        "93833a4b-73e3-4fb3-833c-7a3363538cab"
    };
}
pub(crate) const LAYOUT_ID: &str = layout_id!();

/// Review offers only values the Workspace can apply under its current layout.
macro_rules! applicable_conflict {
    () => {
        "(
    sync_conflicts.kind <> 'ticket' OR sync_conflicts.field NOT GLOB 'tag_group_*' OR EXISTS (
        SELECT 1 FROM ticket_tag_groups AS tag_group
        WHERE tag_group.id = substr(sync_conflicts.field, length('tag_group_') + 1)
          AND (tag_group.scope & 1) <> 0
          AND (sync_conflicts.remote IS NULL OR EXISTS (
              SELECT 1 FROM ticket_tag_definitions
              WHERE group_id = tag_group.id AND tag_name = json_extract(sync_conflicts.remote, '$.text')
          ))
    )
)"
    };
}
pub(super) use applicable_conflict;

pub(super) fn withdraw_obsolete_conflicts(connection: &Connection) -> Result<(), Error> {
    // A choice may be waiting for a layout. Remove it once the Workspace has
    // seen that membership (or a removed group) and it no longer applies.
    let count = connection.execute(
        concat!(
            "DELETE FROM sync_conflicts WHERE NOT ",
            applicable_conflict!(),
            " AND (
            EXISTS (
                SELECT 1 FROM ticket_tag_sync_known_groups AS seen
                WHERE seen.id = substr(sync_conflicts.field, length('tag_group_') + 1)
                  AND NOT EXISTS (SELECT 1 FROM ticket_tag_groups WHERE id = seen.id AND (scope & 1) <> 0)
            ) OR EXISTS (
                SELECT 1 FROM ticket_tag_sync_known_memberships AS seen
                WHERE seen.group_id = substr(sync_conflicts.field, length('tag_group_') + 1)
                  AND seen.tag_name = json_extract(sync_conflicts.remote, '$.text')
            )
        )"
        ),
        [],
    )?;
    if count != 0 {
        touch(connection)?;
    }
    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    #[serde(serialize_with = "serialize_legacy_groups")]
    groups: Vec<TicketTagGroup>,
    membership: BTreeMap<String, String>,
    other_look: TicketTagLook,
}

fn serialize_legacy_groups<S>(groups: &[TicketTagGroup], serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    #[derive(Serialize)]
    struct LegacyGroup<'a> {
        id: &'a str,
        name: &'a str,
        look: TicketTagLook,
    }
    groups
        .iter()
        .map(|group| LegacyGroup {
            id: &group.id,
            name: &group.name,
            look: group.look,
        })
        .collect::<Vec<_>>()
        .serialize(serializer)
}

fn invalid(message: impl Into<String>) -> Error {
    Error::SyncFile(message.into())
}

pub(crate) fn is_vocabulary(kind: SyncKind) -> bool {
    matches!(
        kind,
        SyncKind::TicketTagLayout | SyncKind::TicketTagAppearance
    )
}

// Each trigger advances the mark once, including when it marks several records.
macro_rules! capture {
    ($table:literal, $event:literal) => {
        capture!($table, $event, $event, "", layout, "")
    };
    ($table:literal, $name:literal, $event:literal, $condition:literal, $key:ident, $extra:literal) => {
        concat!(
            "CREATE TRIGGER sync_capture_", $table, "_", $name, " AFTER ", $event, " ON ", $table,
            "
         WHEN (SELECT applying FROM sync_capture) = 0", $condition, " BEGIN
             UPDATE sync_capture SET marks = marks + 1;
             INSERT INTO sync_dirty (kind, id, mark)
             VALUES (", capture!(@key $key), ", (SELECT marks FROM sync_capture))
             ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;
             ", $extra, "
         END;"
        )
    };
    (@key layout) => {
        concat!("'ticket_tag_layout', '", layout_id!(), "'")
    };
    (@key appearance) => {
        "'ticket_tag_appearance', NEW.id"
    };
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "ALTER TABLE sync_files ADD COLUMN displaced_tag_assignments TEXT;
         CREATE TABLE ticket_tag_sync_format (
             ticket_id TEXT PRIMARY KEY NOT NULL REFERENCES tickets(id) ON DELETE CASCADE
         );
         CREATE TABLE ticket_tag_sync_known_groups (id TEXT PRIMARY KEY NOT NULL);
         INSERT INTO ticket_tag_sync_known_groups (id) SELECT id FROM ticket_tag_groups;
         CREATE TRIGGER ticket_tag_sync_known_group AFTER INSERT ON ticket_tag_groups
         BEGIN
             INSERT INTO ticket_tag_sync_known_groups (id) VALUES (NEW.id)
             ON CONFLICT(id) DO NOTHING;
         END;
         CREATE TABLE ticket_tag_sync_known_memberships (
             tag_name TEXT NOT NULL,
             group_id TEXT NOT NULL,
             PRIMARY KEY (tag_name, group_id)
         );
         INSERT INTO ticket_tag_sync_known_memberships (tag_name, group_id)
         SELECT tag_name, group_id FROM ticket_tag_definitions WHERE group_id IS NOT NULL;
         CREATE TRIGGER ticket_tag_sync_known_membership AFTER UPDATE OF group_id ON ticket_tag_definitions
         WHEN NEW.group_id IS NOT NULL AND NEW.group_id IS NOT OLD.group_id
         BEGIN
             INSERT INTO ticket_tag_sync_known_memberships (tag_name, group_id)
             VALUES (NEW.tag_name, NEW.group_id)
             ON CONFLICT(tag_name, group_id) DO NOTHING;
         END;
         INSERT INTO ticket_tag_sync_format (ticket_id)
         SELECT DISTINCT assignment.ticket_id FROM ticket_tags assignment
         JOIN ticket_tag_definitions definition ON definition.tag_name = assignment.tag_name
         WHERE definition.group_id IS NOT NULL;
         UPDATE sync_capture SET marks = marks + 1 WHERE EXISTS(SELECT 1 FROM ticket_tag_sync_format);
         INSERT INTO sync_dirty (kind, id, mark)
         SELECT 'ticket', ticket_id, (SELECT marks FROM sync_capture) FROM ticket_tag_sync_format WHERE true
         ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;
         CREATE TRIGGER ticket_tag_sync_format_insert AFTER INSERT ON ticket_tags
         WHEN EXISTS(SELECT 1 FROM ticket_tag_definitions
                     WHERE tag_name = NEW.tag_name AND group_id IS NOT NULL)
         BEGIN
             INSERT INTO ticket_tag_sync_format (ticket_id) VALUES (NEW.ticket_id)
             ON CONFLICT(ticket_id) DO NOTHING;
         END;",
    )?;
    connection.execute_batch(concat!(
        capture!("ticket_tag_groups", "INSERT"),
        capture!("ticket_tag_groups", "UPDATE"),
        capture!("ticket_tag_groups", "DELETE"),
        capture!("ticket_tag_appearance", "INSERT"),
        capture!("ticket_tag_appearance", "UPDATE"),
        capture!(
            "ticket_tag_definitions",
            "UPDATE_OF_group_id",
            "UPDATE OF group_id",
            " AND NEW.group_id IS NOT OLD.group_id",
            layout,
            "INSERT INTO ticket_tag_sync_format (ticket_id)
             SELECT ticket_id FROM ticket_tags WHERE tag_name = NEW.tag_name
             ON CONFLICT(ticket_id) DO NOTHING;
             INSERT INTO sync_dirty (kind, id, mark)
             SELECT 'ticket', ticket_id, (SELECT marks FROM sync_capture)
             FROM ticket_tags WHERE tag_name = NEW.tag_name
             ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;
             INSERT INTO sync_dirty (kind, id, mark)
             VALUES ('ticket_tag_appearance', NEW.id, (SELECT marks FROM sync_capture))
             ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;"
        ),
        capture!(
            "ticket_tag_definitions",
            "UPDATE_OF_color",
            "UPDATE OF color, description, icon",
            " AND (NEW.color IS NOT OLD.color OR NEW.description IS NOT OLD.description OR NEW.icon IS NOT OLD.icon)",
            appearance,
            ""
        )
    ))?;
    Ok(())
}

pub(crate) fn ids(connection: &Connection, kind: SyncKind) -> Result<Vec<String>, Error> {
    if kind == SyncKind::TicketTagLayout {
        let layout: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM ticket_tag_groups)
              OR EXISTS(SELECT 1 FROM ticket_tag_appearance)
              OR EXISTS(SELECT 1 FROM sync_files WHERE kind = 'ticket_tag_layout' AND id = ?1)
              OR EXISTS(SELECT 1 FROM sync_dirty WHERE kind = 'ticket_tag_layout' AND id = ?1)",
            [LAYOUT_ID],
            |row| row.get(0),
        )?;
        return Ok(layout.then_some(LAYOUT_ID.to_owned()).into_iter().collect());
    }
    let mut tags = connection.prepare(
        "SELECT id FROM ticket_tag_definitions
         WHERE group_id IS NOT NULL OR color <> 'neutral' OR description IS NOT NULL OR icon IS NOT NULL
         UNION SELECT id FROM sync_files WHERE kind = 'ticket_tag_appearance'
         UNION SELECT id FROM sync_dirty WHERE kind = 'ticket_tag_appearance'
         ORDER BY id",
    )?;
    Ok(tags
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn read(
    connection: &Connection,
    kind: SyncKind,
    id: &str,
) -> Result<Option<SyncRecord>, Error> {
    let fields = match kind {
        SyncKind::TicketTagLayout if id == LAYOUT_ID => {
            let layout = read_scope::run(connection, |connection| {
                if ids(connection, kind)?.is_empty() {
                    return Ok(None);
                }
                let groups = connection
                    .prepare_cached(
                        "SELECT id, name, look, 1 FROM ticket_tag_groups ORDER BY position",
                    )?
                    .query_map([], ticket_tag_groups::group_from_row)?
                    .collect::<Result<_, _>>()?;
                let membership = membership(connection)?;
                let other_look = connection
                    .query_row(
                        "SELECT other_look FROM ticket_tag_appearance WHERE singleton = 1",
                        [],
                        |row| row.get(0),
                    )
                    .optional()?
                    .unwrap_or(TicketTagLook::Dot);
                Ok(Some(Layout {
                    groups,
                    membership,
                    other_look,
                }))
            })?;
            let Some(layout) = layout else {
                return Ok(None);
            };
            BTreeMap::from([(
                "body".into(),
                SyncValue::Text(serde_json::to_string_pretty(&layout)?),
            )])
        }
        SyncKind::TicketTagAppearance => {
            let values = connection
                .prepare_cached("SELECT tag_name, color, description, icon FROM ticket_tag_definitions WHERE id = ?1
                     AND (group_id IS NOT NULL OR color <> 'neutral' OR description IS NOT NULL OR icon IS NOT NULL
                          OR EXISTS(SELECT 1 FROM sync_files WHERE kind = 'ticket_tag_appearance' AND id = ?1)
                          OR EXISTS(SELECT 1 FROM sync_dirty WHERE kind = 'ticket_tag_appearance' AND id = ?1))")?
                .query_row([id], |row| {
                    Ok([
                        ("name", row.get::<_, Option<String>>(0)?),
                        ("color", row.get(1)?),
                        ("description", row.get(2)?),
                        ("icon", row.get(3)?),
                    ])
                })
                .optional()?;
            let Some(values) = values else {
                return Ok(None);
            };
            values
                .into_iter()
                .filter_map(|(field, value)| Some((field.to_owned(), SyncValue::Text(value?))))
                .collect()
        }
        _ => return Ok(None),
    };
    Ok(Some(SyncRecord {
        kind,
        id: id.to_owned(),
        fields,
        parts: Vec::new(),
    }))
}

fn membership(connection: &Connection) -> Result<BTreeMap<String, String>, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT tag_name, group_id FROM ticket_tag_definitions WHERE group_id IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

pub(super) fn unpublished_membership(
    connection: &Connection,
    remote: Option<&SyncRecord>,
) -> Result<BTreeSet<String>, Error> {
    let local = membership(connection)?;
    let remote = remote
        .map(layout)
        .transpose()?
        .map_or_else(BTreeMap::new, |layout| layout.membership);
    Ok(local
        .keys()
        .chain(remote.keys())
        .filter(|tag| local.get(*tag) != remote.get(*tag))
        .cloned()
        .collect())
}

pub(super) fn uses_membership(record: &SyncRecord, changed: &BTreeSet<String>) -> bool {
    !changed.is_empty() && !assignment_names(record, &BTreeMap::new()).is_disjoint(changed)
}

fn layout(record: &SyncRecord) -> Result<Layout, Error> {
    if record.id != LAYOUT_ID {
        return Err(invalid("the ticket tag layout has a fixed id"));
    }
    let layout: Layout =
        serde_json::from_str(sync_files::text(&record.fields, "body").unwrap_or(""))
            .map_err(|error| invalid(format!("invalid ticket tag layout: {error}")))?;
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for group in &layout.groups {
        if ticket_tag_groups::validate_group_name(&group.name)
            .map_err(|error| invalid(error.to_string()))?
            != group.name
            || !names.insert(group.name.to_lowercase())
            || !sync_files::is_guid(&group.id)
            || !ids.insert(&group.id)
        {
            return Err(invalid(
                "ticket tag group names and ids must be unique and valid",
            ));
        }
    }
    for (name, group) in &layout.membership {
        if !valid_name(name) || !ids.contains(group) {
            return Err(invalid(
                "ticket tag membership must name stored tags and groups in the layout",
            ));
        }
    }
    Ok(layout)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name == name.trim().to_lowercase()
}

pub(crate) fn validate(record: &SyncRecord) -> Result<(), Error> {
    if record.kind == SyncKind::TicketTagLayout {
        layout(record)?;
    } else {
        let name = sync_files::text(&record.fields, "name").unwrap_or("");
        if !valid_name(name) || ticket_tag_groups::id_for_name(name) != record.id {
            return Err(invalid("the ticket tag's name must match its id"));
        }
        if let Some(icon) = sync_files::text(&record.fields, "icon") {
            let icon: TicketTagIcon = serde_json::from_str(icon)
                .map_err(|error| invalid(format!("invalid ticket tag icon: {error}")))?;
            icon.validate()
                .map_err(|error| invalid(error.to_string()))?;
        }
        if let Some(description) = sync_files::text(&record.fields, "description")
            && ticket_tag_groups::validate_description(Some(description))
                .map_err(|error| invalid(error.to_string()))?
                != Some(description)
        {
            return Err(invalid(
                "the ticket tag description must be a trimmed nonempty line",
            ));
        }
    }
    Ok(())
}

pub(crate) fn canonicalize(record: &mut SyncRecord) -> Result<(), Error> {
    if record.kind == SyncKind::TicketTagLayout {
        record.fields.insert(
            "body".into(),
            SyncValue::Text(serde_json::to_string_pretty(&layout(record)?)?),
        );
    }
    Ok(())
}

pub(crate) fn apply(
    connection: &Connection,
    record: &SyncRecord,
) -> Result<Vec<MissingTarget>, Error> {
    if record.kind == SyncKind::TicketTagAppearance {
        let field = |name| sync_files::text(&record.fields, name);
        tags::ensure_name(connection, field("name").unwrap_or(""))?;
        connection.execute(
            "UPDATE ticket_tag_definitions SET color = ?2, description = ?3, icon = ?4 WHERE id = ?1
             AND (color IS NOT ?2 OR description IS NOT ?3 OR icon IS NOT ?4)",
            params![record.id, field("color").unwrap_or(TicketTagColor::Neutral.as_str()), field("description"), field("icon")],
        )?;
        return Ok(Vec::new());
    }

    let next = layout(record)?;
    // Legacy layout records have no scope. Keep a surviving group's local scope
    // when applying a rename, reorder or membership edit from that format.
    let local_scopes: BTreeMap<String, i64> = connection
        .prepare_cached("SELECT id, scope FROM ticket_tag_groups")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let scope_for = |group: &str| {
        local_scopes
            .get(group)
            .copied()
            .unwrap_or(TagCollection::Tickets.bit())
    };
    let mut assignments = connection.prepare_cached(
        "SELECT ticket_id, assignment.tag_name,
                CASE WHEN (old_group.scope & 1) <> 0 THEN definition.group_id END
         FROM ticket_tags assignment
         JOIN ticket_tag_definitions definition ON definition.tag_name = assignment.tag_name
         LEFT JOIN ticket_tag_groups old_group ON old_group.id = definition.group_id
         WHERE definition.group_id IS NOT NULL OR assignment.tag_name IN (SELECT key FROM json_each(?1))",
    )?;
    let membership = serde_json::to_string(&next.membership)?;
    let mut seen = BTreeSet::new();
    let mut overlapping = BTreeSet::new();
    let mut changed = BTreeSet::new();
    for assignment in assignments.query_map([&membership], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })? {
        let (ticket, tag, old_group) = assignment?;
        let group = next
            .membership
            .get(&tag)
            .filter(|group| (scope_for(group) & TagCollection::Tickets.bit()) != 0);
        if let Some(group) = group
            && !seen.insert((ticket.clone(), group))
        {
            overlapping.insert((ticket.clone(), group.clone()));
        }
        if old_group.as_ref() != group {
            changed.insert(ticket);
        }
    }
    for collection in [TagCollection::Documents, TagCollection::Files] {
        let (table, item_id) = collection.assignments();
        let mut query = connection.prepare_cached(&format!(
            "SELECT assignment.{item_id}, membership.value
             FROM {table} AS assignment JOIN json_each(?1) AS membership ON membership.key = assignment.tag_name
             GROUP BY assignment.{item_id}, membership.value
             HAVING COUNT(*) > 1",
        ))?;
        for row in query.query_map([&membership], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (id, group) = row?;
            if (scope_for(&group) & collection.bit()) != 0 {
                overlapping.insert((id, group));
            }
        }
    }
    if !overlapping.is_empty() {
        return Ok(overlapping
            .into_iter()
            .map(|(id, group)| MissingTarget {
                field: group_field(&group),
                id,
            })
            .collect());
    }
    if read(connection, record.kind, &record.id)?.as_ref() == Some(record) {
        return Ok(Vec::new());
    }
    connection.execute_batch(
        "UPDATE ticket_tag_definitions SET group_id = NULL WHERE group_id IS NOT NULL;
         DELETE FROM ticket_tag_groups;",
    )?;
    for (position, group) in (1i64..).zip(next.groups) {
        connection.execute(
            "INSERT INTO ticket_tag_groups (position, id, name, name_key, look, scope) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![position, group.id, group.name, group.name.to_lowercase(), group.look.as_str(), scope_for(&group.id)],
        )?;
    }
    for (tag, group) in next.membership {
        tags::ensure_name(connection, &tag)?;
        connection.execute(
            "UPDATE ticket_tag_definitions SET group_id = ?2 WHERE tag_name = ?1",
            params![tag, group],
        )?;
    }
    connection.execute(
        "INSERT INTO ticket_tag_appearance (singleton, other_look) VALUES (1, ?1)
         ON CONFLICT(singleton) DO UPDATE SET other_look = excluded.other_look",
        [next.other_look.as_str()],
    )?;
    for ticket in changed {
        connection.execute(
            "INSERT INTO ticket_tag_sync_format (ticket_id) VALUES (?1) ON CONFLICT(ticket_id) DO NOTHING",
            [&ticket],
        )?;
        mark_dirty(connection, RecordKind::Ticket, &ticket)?;
    }
    Ok(Vec::new())
}

pub(super) fn empty_layout() -> SyncRecord {
    SyncRecord {
        kind: SyncKind::TicketTagLayout,
        id: LAYOUT_ID.into(),
        fields: BTreeMap::from([(
            "body".into(),
            SyncValue::Text(
                "{\n  \"groups\": [],\n  \"membership\": {},\n  \"other_look\": \"dot\"\n}".into(),
            ),
        )]),
        parts: Vec::new(),
    }
}

/// Within the engine each group is an ordinary scalar. The format marker is
/// sticky even when the last value cleared.
pub(crate) fn read_ticket(connection: &Connection, record: &mut SyncRecord) -> Result<(), Error> {
    let protected: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM ticket_tag_sync_format WHERE ticket_id = ?1)",
        [&record.id],
        |row| row.get(0),
    )?;
    if protected {
        record
            .fields
            .insert(GROUP_VALUES.into(), SyncValue::Flag(true));
    }
    project(connection, record)
}

pub(crate) fn decode_values(record: &mut SyncRecord) -> Result<(), Error> {
    if let Some(SyncValue::Set(values)) = record.fields.remove(GROUP_VALUES) {
        for entry in values {
            let (group, tag) = entry
                .split_once(' ')
                .ok_or_else(|| invalid("a group value must contain the group id and tag name"))?;
            if !sync_files::is_guid(group) || !valid_name(tag) {
                return Err(invalid(
                    "a group value must contain a lowercase group id and stored tag name",
                ));
            }
            if record
                .fields
                .insert(group_field(group), SyncValue::Text(tag.into()))
                .is_some()
            {
                return Err(invalid(
                    "a ticket can have only one value from each tag group",
                ));
            }
        }
    }
    record
        .fields
        .insert(GROUP_VALUES.into(), SyncValue::Flag(true));
    Ok(())
}

pub(crate) fn write_values(fields: &BTreeMap<String, SyncValue>) -> BTreeSet<String> {
    encoded_group_values(fields)
        .map(|(group, tag)| format!("{group} {tag}"))
        .collect()
}

pub(super) fn same_group_values(left: &SyncRecord, right: &SyncRecord) -> bool {
    encoded_group_values(&left.fields).eq(encoded_group_values(&right.fields))
}

fn encoded_group_values(
    fields: &BTreeMap<String, SyncValue>,
) -> impl Iterator<Item = (&str, &str)> {
    fields.iter().filter_map(|(field, value)| {
        let group = group_id(field)?;
        let SyncValue::Text(tag) = value else {
            return None;
        };
        Some((group, tag.as_str()))
    })
}

pub(crate) fn validate_choice(field: &str, value: &SyncValue) -> Result<(), Error> {
    if (field == GROUP_VALUES && *value == SyncValue::Flag(true))
        || (group_id(field).is_some() && matches!(value, SyncValue::Text(tag) if valid_name(tag)))
    {
        return Ok(());
    }
    Err(invalid("invalid ticket tag group value"))
}

fn assignment_names(record: &SyncRecord, pending: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut names = match record.fields.get("tags") {
        Some(SyncValue::Set(names)) => names.clone(),
        _ => BTreeSet::new(),
    };
    for tag in pending.values() {
        names.remove(tag);
    }
    names.extend(
        encoded_group_values(&record.fields)
            .filter(|(group, _)| !pending.contains_key(*group))
            .map(|(_, tag)| tag.to_owned()),
    );
    names
}

struct Assignments {
    ordinary: BTreeSet<String>,
    grouped: BTreeMap<String, BTreeSet<String>>,
}

fn classify(connection: &Connection, names: BTreeSet<String>) -> Result<Assignments, Error> {
    let mut ordinary = BTreeSet::new();
    let mut grouped = BTreeMap::<_, BTreeSet<_>>::new();
    for tag in names {
        match ticket_tag_groups::group_of(connection, &tag)? {
            Some(group) => {
                grouped.entry(group).or_default().insert(tag);
            }
            None => {
                ordinary.insert(tag);
            }
        }
    }
    Ok(Assignments { ordinary, grouped })
}

/// Project a saved file through today's membership before comparing changes.
/// A move itself is never a selection edit. Ambiguous legacy values stay in
/// the flat field until all their candidates can be accounted for.
pub(crate) fn project(connection: &Connection, record: &mut SyncRecord) -> Result<(), Error> {
    if record.kind != SyncKind::Ticket {
        return Ok(());
    }
    let pending = pending_group_values(connection, record)?;
    project_ticket(connection, record, pending)
}

/// Before a layout arrives, the local database holds an encoded choice as an
/// ordinary tag. Its last remote copy identifies which group that name came from.
pub(super) fn project_local(
    connection: &Connection,
    record: &mut SyncRecord,
    base: &SyncRecord,
) -> Result<(), Error> {
    let Some(SyncValue::Set(ordinary)) = record.fields.get("tags") else {
        return Ok(());
    };
    let mut pending = pending_group_values(connection, base)?;
    pending.retain(|_, tag| ordinary.contains(tag));
    if pending.is_empty() {
        return Ok(());
    }
    // A saved group value replaces the temporary ordinary assignment made
    // while its previous value's membership was unavailable.
    let superseded: BTreeSet<_> = pending
        .extract_if(.., |group, _| {
            record.fields.contains_key(&group_field(group))
        })
        .map(|(_, tag)| tag)
        .collect();
    if let Some(SyncValue::Set(ordinary)) = record.fields.get_mut("tags") {
        ordinary.retain(|tag| !superseded.contains(tag));
    }
    project_ticket(connection, record, pending)
}

/// Compare a retained flat tag with its previous assignment by name while
/// keeping the group values available for scalar conflict review.
pub(super) fn align_pending_tag_aliases(
    connection: &Connection,
    base: &mut SyncRecord,
    local: &mut SyncRecord,
    incoming: &SyncRecord,
) -> Result<(), Error> {
    let Some(SyncValue::Set(ordinary)) = incoming.fields.get("tags") else {
        return Ok(());
    };
    let pending = pending_group_values(connection, incoming)?;
    if pending.is_empty() {
        return Ok(());
    }
    for tag in ordinary {
        let Some(group) = ticket_tag_groups::group_of(connection, tag)? else {
            continue;
        };
        if !pending.contains_key(&group) {
            continue;
        }
        let field = group_field(&group);
        let value = SyncValue::Text(tag.clone());
        for record in [&mut *base, &mut *local] {
            if record.fields.get(&field) == Some(&value)
                && let SyncValue::Set(tags) = record
                    .fields
                    .entry("tags".into())
                    .or_insert_with(|| SyncValue::Set(BTreeSet::new()))
            {
                tags.insert(tag.clone());
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LayoutStatus {
    Unreadable,
    Pending,
    Applied,
}

/// Membership of the exact layout in this pass's listing.
pub(super) fn layout_status(connection: &Connection, version: &str) -> Result<LayoutStatus, Error> {
    let applied: Option<bool> = connection.query_row(
        "SELECT wanted IS NULL AND NOT EXISTS (
             SELECT 1 FROM sync_conflicts WHERE kind = 'ticket_tag_layout' AND id = ?1
         )
         FROM sync_files
         WHERE kind = 'ticket_tag_layout' AND id = ?1 AND version = ?2
           AND content IS NOT NULL AND NOT newer
           AND NOT EXISTS (SELECT 1 FROM sync_notices WHERE cause = 'unreadable:ticket_tag_layout:' || ?1 || ':' || ?2)
           AND NOT EXISTS (SELECT 1 FROM sync_notices WHERE cause = 'identity-collision:ticket_tag_layout:' || ?1)",
        [LAYOUT_ID, version],
        |row| row.get(0),
    ).optional()?;
    Ok(match applied {
        Some(true) => LayoutStatus::Applied,
        Some(false) => LayoutStatus::Pending,
        None => LayoutStatus::Unreadable,
    })
}

/// Compare a retained tag under the same membership on each side. A changed
/// historical pair can also come from either an old or a returning layout.
pub(super) fn needs_confirmed_layout(
    connection: &Connection,
    remote: &SyncRecord,
    previous_remote: &SyncRecord,
    base: &SyncRecord,
    local: &SyncRecord,
) -> Result<bool, Error> {
    let previous_names = assignment_names(previous_remote, &BTreeMap::new());
    let local_names = assignment_names(local, &BTreeMap::new());
    for (group, tag) in encoded_group_values(&remote.fields) {
        let field = group_field(group);
        if previous_names.contains(tag) {
            // Until the layout arrives, a move can look like a new choice in
            // an empty destination and resurrect a tag this device cleared.
            // A prior choice in the destination makes this a replacement,
            // which a waiting layout may need the ticket file to settle.
            if !previous_remote.fields.contains_key(&field)
                && !base.fields.contains_key(&field)
                && ticket_tag_groups::group_of(connection, tag)?.as_deref() != Some(group)
            {
                return Ok(true);
            }
            continue;
        }
        if base.fields.get(&field) == local.fields.get(&field) || local_names.contains(tag) {
            continue;
        }
        let historical: bool = connection.prepare_cached(
            "SELECT EXISTS (
                SELECT 1 FROM ticket_tag_sync_known_memberships
                WHERE group_id = ?1 AND tag_name = ?2
                  AND EXISTS (SELECT 1 FROM ticket_tag_groups WHERE id = ?1)
                  AND NOT EXISTS (SELECT 1 FROM ticket_tag_definitions WHERE tag_name = ?2 AND group_id = ?1)
            )",
        )?.query_row([group, tag], |row| row.get(0))?;
        if historical {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn copy_assignments(target: &mut SyncRecord, from: &SyncRecord) {
    let assignment = |field: &str| field == "tags" || group_id(field).is_some();
    target.fields.retain(|field, _| !assignment(field));
    target.fields.extend(
        from.fields
            .iter()
            .filter(|(field, _)| assignment(field))
            .map(|(field, value)| (field.clone(), value.clone())),
    );
}

pub(super) fn assignment_snapshot(record: &SyncRecord) -> SyncRecord {
    let mut snapshot = SyncRecord {
        kind: record.kind,
        id: record.id.clone(),
        fields: BTreeMap::new(),
        parts: Vec::new(),
    };
    copy_assignments(&mut snapshot, record);
    if let Some(group_values) = record.fields.get(GROUP_VALUES) {
        snapshot
            .fields
            .insert(GROUP_VALUES.into(), group_values.clone());
    }
    snapshot
}

fn pending_group_values(
    connection: &Connection,
    record: &SyncRecord,
) -> Result<BTreeMap<String, String>, Error> {
    let mut values = BTreeMap::new();
    for (group, tag) in encoded_group_values(&record.fields) {
        // The encoded pair can precede its layout. Keep a pair that is absent
        // from the current layout and that this device has never applied.
        // Previously seen pairs and removed groups follow the current layout.
        let waiting: bool = connection
            .prepare_cached(
                "SELECT NOT EXISTS(SELECT 1 FROM ticket_tag_sync_known_groups WHERE id = ?1)
                 OR (
                     EXISTS(SELECT 1 FROM ticket_tag_groups WHERE id = ?1)
                     AND NOT EXISTS(SELECT 1 FROM ticket_tag_definitions WHERE tag_name = ?2 AND group_id = ?1)
                     AND NOT EXISTS(SELECT 1 FROM ticket_tag_sync_known_memberships WHERE tag_name = ?2 AND group_id = ?1)
                 )",
            )?
            .query_row([group, tag], |row| row.get(0))?;
        if waiting {
            values.insert(group.to_owned(), tag.to_owned());
        }
    }
    Ok(values)
}

fn project_ticket(
    connection: &Connection,
    record: &mut SyncRecord,
    pending: BTreeMap<String, String>,
) -> Result<(), Error> {
    let Assignments {
        mut ordinary,
        grouped,
    } = classify(connection, assignment_names(record, &pending))?;
    record
        .fields
        .retain(|field, _| field != "tags" && group_id(field).is_none());
    if !grouped.is_empty() || !pending.is_empty() {
        record
            .fields
            .insert(GROUP_VALUES.into(), SyncValue::Flag(true));
    }
    for (group, names) in grouped {
        // Keep the pending encoded choice in its own field and retain any
        // names the current layout projects into that same group.
        if names.len() == 1 && !pending.contains_key(&group) {
            if let Some(name) = names.into_iter().next() {
                record
                    .fields
                    .insert(group_field(&group), SyncValue::Text(name));
            }
        } else {
            ordinary.extend(names);
        }
    }
    record.fields.extend(
        pending
            .into_iter()
            .map(|(group, tag)| (group_field(&group), SyncValue::Text(tag))),
    );
    if !ordinary.is_empty() {
        record
            .fields
            .insert("tags".into(), SyncValue::Set(ordinary));
    }
    Ok(())
}

pub(crate) fn ticket_assignments(
    connection: &Connection,
    record: &SyncRecord,
    missing: &mut Vec<MissingTarget>,
) -> Result<BTreeSet<String>, Error> {
    let pending = pending_group_values(connection, record)?;
    let Assignments {
        ordinary: mut wanted,
        grouped,
    } = classify(connection, assignment_names(record, &pending))?;
    if record.fields.contains_key(GROUP_VALUES) || !grouped.is_empty() {
        connection.execute(
            "INSERT INTO ticket_tag_sync_format (ticket_id) VALUES (?1) ON CONFLICT(ticket_id) DO NOTHING",
            [&record.id],
        )?;
    }
    for (group, names) in grouped {
        if names.len() > 1 {
            // A flat writer may know several values for one group. Keep the
            // device's selection and retain the competing values for retry.
            missing.push(MissingTarget {
                field: group_field(&group),
                id: record.id.clone(),
            });
            if let Some(existing) = ticket_tag_groups::selected(connection, &record.id, &group)? {
                wanted.insert(existing.name);
            }
        } else {
            wanted.extend(names);
        }
    }
    for (group, tag) in pending {
        // An unseen group can expose its tag as ordinary until the layout
        // arrives. An existing membership would set a different group.
        if ticket_tag_groups::group_of(connection, &tag)?.is_some() {
            missing.push(MissingTarget {
                field: group_field(&group),
                id: record.id.clone(),
            });
        } else {
            wanted.insert(tag);
        }
    }
    for tag in &wanted {
        tags::ensure_name(connection, tag)?;
    }
    Ok(wanted)
}

pub(crate) fn has_ambiguous_choices(
    connection: &Connection,
    record: &SyncRecord,
) -> Result<bool, Error> {
    let pending = pending_group_values(connection, record)?;
    let Assignments { grouped, .. } = classify(connection, assignment_names(record, &pending))?;
    Ok(grouped.values().any(|names| names.len() > 1))
}

pub(crate) fn supersede_waiting_choice(
    connection: &Connection,
    ticket_id: &str,
    group_id: &str,
    choice: Option<&str>,
    expected_candidate: Option<&str>,
) -> Result<(), Error> {
    let pending: Option<String> = connection
        .query_row(
            "SELECT wanted FROM sync_files WHERE kind = 'ticket' AND id = ?1",
            [ticket_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let Some(pending) = pending else {
        return Ok(());
    };
    let Ok(mut wanted) = SyncRecord::parse(&pending) else {
        return Ok(());
    };
    project(connection, &mut wanted)?;
    let pending_groups = pending_group_values(connection, &wanted)?;
    let Assignments { grouped, .. } =
        classify(connection, assignment_names(&wanted, &pending_groups))?;
    let candidates = grouped.get(group_id);
    if expected_candidate.is_some_and(|name| {
        !candidates.is_some_and(|values| values.len() > 1 && values.contains(name))
    }) {
        return Ok(());
    }
    if let (Some(candidates), Some(SyncValue::Set(ordinary))) =
        (candidates, wanted.fields.get_mut("tags"))
    {
        ordinary.retain(|name| !candidates.contains(name));
        if ordinary.is_empty() {
            wanted.fields.remove("tags");
        }
    }
    let field = group_field(group_id);
    if let Some(choice) = choice {
        wanted.fields.insert(field, SyncValue::Text(choice.into()));
    } else {
        wanted.fields.remove(&field);
    }
    let resolved = wanted.to_markdown();
    if resolved != pending {
        connection.execute(
            "UPDATE sync_files SET wanted = ?2 WHERE kind = 'ticket' AND id = ?1",
            params![ticket_id, resolved],
        )?;
        mark_dirty(connection, RecordKind::Ticket, ticket_id)?;
    }
    Ok(())
}

pub(super) fn waiting_candidates(
    connection: &Connection,
    record: &SyncRecord,
    target: &MissingTarget,
) -> Result<BTreeSet<String>, Error> {
    let Some(group) = group_id(&target.field) else {
        return Ok(BTreeSet::new());
    };
    if record.kind == SyncKind::TicketTagLayout {
        let waiting = layout(record)?;
        return Ok(tags::for_ticket(connection, &target.id)?
            .into_iter()
            .filter(|name| waiting.membership.get(name).is_some_and(|id| id == group))
            .collect());
    }
    let pending = pending_group_values(connection, record)?;
    let Assignments { mut grouped, .. } = classify(connection, assignment_names(record, &pending))?;
    Ok(grouped
        .remove(group)
        .filter(|candidates| candidates.len() > 1)
        .unwrap_or_default())
}
