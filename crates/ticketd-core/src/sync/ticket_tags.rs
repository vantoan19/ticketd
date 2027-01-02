//! Workspace vocabulary travels independently of individual ticket choices.
//! Membership and order share one snapshot; artwork is bounded per tag.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "document_tag_sync_format",
        "device-local Workspace sync format markers",
        Unchanged,
    ),
    Table::omitted(
        "ticket_tag_sync_format",
        "device-local Workspace sync format markers",
        Unchanged,
    ),
    Table::omitted(
        "ticket_tag_sync_known_groups",
        "device-local history of the group identities used by Workspace sync",
        Unchanged,
    ),
    Table::omitted(
        "ticket_tag_sync_known_memberships",
        "device-local history of the tag memberships used by Workspace sync",
        Unchanged,
    ),
]);

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Error, TagCollection, TicketTagColor, TicketTagGroup, TicketTagIcon, TicketTagLook, read_scope,
    scoped_tags,
    sync_files::{self, MissingTarget, SyncKind, SyncRecord, SyncValue},
    tags, ticket_tag_groups,
};

use super::{capture::mark_dirty, engine::touch};

pub(crate) const GROUP_VALUES: &str = "group_values";
pub(crate) const SCOPED_TICKET: &str = "scoped_ticket_tag_layout";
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

pub(crate) const fn collection(kind: SyncKind) -> Option<TagCollection> {
    match kind {
        SyncKind::Ticket => Some(TagCollection::Tickets),
        SyncKind::Document => Some(TagCollection::Documents),
        SyncKind::AttachmentTags => Some(TagCollection::Files),
        _ => None,
    }
}

const fn kind(collection: TagCollection) -> SyncKind {
    match collection {
        TagCollection::Tickets => SyncKind::Ticket,
        TagCollection::Documents => SyncKind::Document,
        TagCollection::Files => SyncKind::AttachmentTags,
    }
}

macro_rules! collection_bit {
    () => {
        "CASE sync_conflicts.kind WHEN 'ticket' THEN 1 WHEN 'document' THEN 2 WHEN 'attachment_tags' THEN 4 ELSE 0 END"
    };
}

pub(super) use collection_bit;

/// Review offers only values the Workspace can apply under its current layout.
macro_rules! applicable_conflict {
    () => {
        concat!("(
    sync_conflicts.kind NOT IN ('ticket', 'document', 'attachment_tags') OR sync_conflicts.field NOT GLOB 'tag_group_*' OR EXISTS (
        SELECT 1 FROM ticket_tag_groups AS tag_group
        WHERE tag_group.id = substr(sync_conflicts.field, length('tag_group_') + 1)
          AND (tag_group.scope & ", $crate::sync::ticket_tags::collection_bit!(), ") <> 0
          AND (sync_conflicts.remote IS NULL OR EXISTS (
              SELECT 1 FROM ticket_tag_definitions
              WHERE group_id = tag_group.id AND tag_name = json_extract(sync_conflicts.remote, '$.text')
          ))
    )
)")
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
                  AND (
                     NOT EXISTS (SELECT 1 FROM ticket_tag_groups WHERE id = seen.id)
                     OR ((seen.scope & ",
            collection_bit!(),
            ") <> 0
                         AND NOT EXISTS (SELECT 1 FROM ticket_tag_groups
                                         WHERE id = seen.id AND (scope & ",
            collection_bit!(),
            ") <> 0))
                  )
            ) OR EXISTS (
                SELECT 1 FROM ticket_tag_sync_known_memberships AS seen
                JOIN ticket_tag_groups AS active ON active.id = seen.group_id
                WHERE seen.group_id = substr(sync_conflicts.field, length('tag_group_') + 1)
                  AND (active.scope & ",
            collection_bit!(),
            ") <> 0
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
    groups: Vec<LayoutGroup>,
    membership: BTreeMap<String, String>,
    other_look: TicketTagLook,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scopes: Option<BTreeMap<String, BTreeSet<TagCollection>>>,
}

pub(crate) fn has_scopes(body: Option<&str>) -> bool {
    body.and_then(|body| serde_json::from_str::<Layout>(body).ok())
        .is_some_and(|layout| layout.scopes.is_some())
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LayoutGroup {
    id: String,
    name: String,
    look: TicketTagLook,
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

/// Installation at format 118 only. The previous capture ladder remains intact.
pub(crate) fn migrate_scoped(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(concat!(
        "ALTER TABLE ticket_tag_sync_known_groups ADD COLUMN scope INTEGER NOT NULL DEFAULT 1;
         DROP TRIGGER ticket_tag_sync_known_group;
         ALTER TABLE sync_capture ADD COLUMN scoped_tag_layout INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE ticket_tag_sync_format ADD COLUMN scoped_layout INTEGER NOT NULL DEFAULT 0;
         INSERT INTO ticket_tag_sync_format (ticket_id, scoped_layout)
         SELECT DISTINCT assignment.ticket_id, 1
         FROM ticket_tags AS assignment
         JOIN ticket_tag_definitions AS definition ON definition.tag_name = assignment.tag_name
         JOIN ticket_tag_groups AS tag_group ON tag_group.id = definition.group_id
         WHERE (tag_group.scope & 1) = 0
         ON CONFLICT(ticket_id) DO UPDATE SET scoped_layout = 1;
         CREATE TRIGGER ticket_scoped_tag_format_insert AFTER INSERT ON ticket_tags
         WHEN EXISTS (SELECT 1 FROM ticket_tag_definitions AS definition
                      JOIN ticket_tag_groups AS tag_group ON tag_group.id = definition.group_id
                      WHERE definition.tag_name = NEW.tag_name AND (tag_group.scope & 1) = 0)
         BEGIN
             INSERT INTO ticket_tag_sync_format (ticket_id, scoped_layout) VALUES (NEW.ticket_id, 1)
             ON CONFLICT(ticket_id) DO UPDATE SET scoped_layout = 1;
         END;
         CREATE TRIGGER ticket_scoped_tag_format_membership AFTER UPDATE OF group_id ON ticket_tag_definitions
         WHEN (SELECT applying FROM sync_capture) = 0 AND NEW.group_id IS NOT OLD.group_id
           AND EXISTS (SELECT 1 FROM ticket_tag_groups WHERE id IN (OLD.group_id, NEW.group_id) AND (scope & 1) = 0)
         BEGIN
             INSERT INTO ticket_tag_sync_format (ticket_id, scoped_layout)
             SELECT ticket_id, 1 FROM ticket_tags WHERE tag_name = NEW.tag_name
             ON CONFLICT(ticket_id) DO UPDATE SET scoped_layout = 1;
         END;
         UPDATE sync_capture SET scoped_tag_layout = EXISTS(SELECT 1 FROM ticket_tag_groups WHERE scope <> 1);
         CREATE TABLE document_tag_sync_format (
             document_id TEXT PRIMARY KEY NOT NULL REFERENCES documents(id) ON DELETE CASCADE
         );
         INSERT INTO document_tag_sync_format (document_id)
         SELECT DISTINCT assignment.document_id
         FROM document_tags AS assignment
         JOIN ticket_tag_definitions AS definition ON definition.tag_name = assignment.tag_name
         JOIN ticket_tag_groups AS tag_group ON tag_group.id = definition.group_id
         WHERE (tag_group.scope & 2) <> 0;
         CREATE TRIGGER document_tag_sync_format_insert AFTER INSERT ON document_tags
         WHEN EXISTS(SELECT 1 FROM ticket_tag_definitions AS definition
                     JOIN ticket_tag_groups AS tag_group ON tag_group.id = definition.group_id
                     WHERE definition.tag_name = NEW.tag_name AND (tag_group.scope & 2) <> 0)
         BEGIN
             INSERT INTO document_tag_sync_format (document_id) VALUES (NEW.document_id)
             ON CONFLICT(document_id) DO NOTHING;
         END;
         UPDATE ticket_tag_sync_known_groups
         SET scope = scope | (SELECT scope FROM ticket_tag_groups WHERE id = ticket_tag_sync_known_groups.id)
         WHERE id IN (SELECT id FROM ticket_tag_groups);
         UPDATE sync_capture SET marks = marks + 1;
         INSERT INTO sync_dirty (kind, id, mark)
         SELECT 'document', document_id, (SELECT marks FROM sync_capture) FROM document_tag_sync_format WHERE true
         ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;
         INSERT INTO sync_dirty (kind, id, mark)
         SELECT 'ticket', ticket_id, (SELECT marks FROM sync_capture) FROM ticket_tag_sync_format WHERE scoped_layout = 1
         ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;
         INSERT INTO sync_dirty (kind, id, mark)
         SELECT 'ticket_tag_layout', '", layout_id!(), "', marks FROM sync_capture WHERE scoped_tag_layout = 1
         ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;"
    ))?;
    for event in ["INSERT", "UPDATE OF scope"] {
        let name = if event == "INSERT" { "insert" } else { "scope" };
        connection.execute_batch(&format!(
            "CREATE TRIGGER ticket_tag_sync_known_group_{name} AFTER {event} ON ticket_tag_groups
             BEGIN
                 INSERT INTO ticket_tag_sync_known_groups (id, scope)
                 VALUES (NEW.id, NEW.scope)
                 ON CONFLICT(id) DO UPDATE SET scope = scope | excluded.scope;
                 UPDATE sync_capture SET scoped_tag_layout = 1 WHERE NEW.scope <> 1;
             END;"
        ))?;
    }
    for collection in TagCollection::ALL {
        let record = kind(collection);
        let (table, id) = collection.assignments();
        let bit = collection.bit();
        let kind = record.name();
        let managed = if collection == TagCollection::Files {
            "AND EXISTS (SELECT 1 FROM attachments WHERE id = attachment_id AND kind = 'local_snapshot')"
        } else {
            ""
        };
        let mark = |filter| {
            format!(
                "UPDATE sync_capture SET marks = marks + 1;
             INSERT INTO sync_dirty (kind, id, mark)
             SELECT '{kind}', assignment.{id}, (SELECT marks FROM sync_capture)
             FROM {table} AS assignment
             WHERE {filter} {managed}
             ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;"
            )
        };
        let protect = |filter| {
            if record == SyncKind::Ticket {
                return format!(
                    "INSERT INTO ticket_tag_sync_format (ticket_id, scoped_layout)
                     SELECT assignment.ticket_id, 1 FROM ticket_tags AS assignment WHERE {filter}
                     ON CONFLICT(ticket_id) DO UPDATE SET scoped_layout = 1;"
                );
            }
            if record == SyncKind::Document {
                return format!(
                    "INSERT INTO document_tag_sync_format (document_id)
                     SELECT assignment.document_id FROM document_tags AS assignment WHERE {filter}
                     ON CONFLICT(document_id) DO NOTHING;"
                );
            }
            String::new()
        };
        let assigned_group =
            "tag_name IN (SELECT tag_name FROM ticket_tag_definitions WHERE group_id = NEW.id)";
        connection.execute_batch(&format!(
            "CREATE TRIGGER sync_capture_{table}_scope AFTER UPDATE OF scope ON ticket_tag_groups
             WHEN (SELECT applying FROM sync_capture) = 0 AND (old.scope & {bit}) <> (new.scope & {bit})
             BEGIN
                 {} {}
             END;",
            mark(assigned_group), protect(assigned_group)
        ))?;
        // Ticket membership capture was installed at format 115.
        if collection != TagCollection::Tickets {
            let assigned_tag = "assignment.tag_name = NEW.tag_name";
            connection.execute_batch(&format!(
                "CREATE TRIGGER sync_capture_{table}_membership AFTER UPDATE OF group_id ON ticket_tag_definitions
                 WHEN (SELECT applying FROM sync_capture) = 0 AND NEW.group_id IS NOT OLD.group_id
                   AND EXISTS(SELECT 1 FROM ticket_tag_groups
                              WHERE id IN (NEW.group_id, OLD.group_id) AND (scope & {bit}) <> 0)
                 BEGIN
                     {} {}
                 END;",
                mark(assigned_tag), protect(assigned_tag)
            ))?;
        }
    }
    for (event, row) in [("insert", "NEW"), ("delete", "OLD")] {
        connection.execute_batch(&format!(
            "CREATE TRIGGER sync_capture_attachment_tags_{event} AFTER {event} ON attachment_tags
             WHEN (SELECT applying FROM sync_capture) = 0
               AND EXISTS (SELECT 1 FROM attachments WHERE id = {row}.attachment_id AND kind = 'local_snapshot')
             BEGIN
                 UPDATE sync_capture SET marks = marks + 1;
                 INSERT INTO sync_dirty (kind, id, mark)
                 VALUES ('attachment_tags', {row}.attachment_id, (SELECT marks FROM sync_capture))
                 ON CONFLICT(kind, id) DO UPDATE SET mark = excluded.mark;
             END;"
        ))?;
    }
    Ok(())
}

pub(crate) fn managed_attachment(connection: &Connection, id: &str) -> Result<bool, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM attachments WHERE id = ?1 AND kind = 'local_snapshot')",
        )?
        .query_row([id], |row| row.get(0))?)
}

pub(crate) fn attachment_ids(connection: &Connection) -> Result<Vec<String>, Error> {
    Ok(connection.prepare_cached(
        "SELECT id FROM attachments WHERE kind = 'local_snapshot'
          AND (EXISTS (SELECT 1 FROM attachment_tags assignment WHERE assignment.attachment_id = attachments.id)
            OR EXISTS (SELECT 1 FROM sync_files WHERE kind = 'attachment_tags' AND id = attachments.id)
            OR EXISTS (SELECT 1 FROM sync_dirty WHERE kind = 'attachment_tags' AND id = attachments.id))
         ORDER BY id"
    )?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
}

pub(super) fn unsynced_attachment_ids(connection: &Connection) -> Result<Vec<String>, Error> {
    Ok(connection.prepare_cached(
        "SELECT DISTINCT assignment.attachment_id FROM attachment_tags AS assignment
         JOIN attachments AS attachment ON attachment.id = assignment.attachment_id
         WHERE attachment.kind = 'local_snapshot'
           AND NOT EXISTS (SELECT 1 FROM sync_files WHERE kind = 'attachment_tags' AND id = attachment.id)
           AND NOT EXISTS (SELECT 1 FROM sync_dirty WHERE kind = 'attachment_tags' AND id = attachment.id)
         ORDER BY assignment.attachment_id"
    )?.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
}

pub(super) fn empty_attachment(id: &str) -> SyncRecord {
    SyncRecord {
        kind: SyncKind::AttachmentTags,
        id: id.to_owned(),
        fields: BTreeMap::from([(GROUP_VALUES.into(), SyncValue::Flag(true))]),
        parts: Vec::new(),
    }
}

pub(crate) fn read_attachment_with_vocab(
    connection: &Connection,
    id: &str,
    vocab: Option<&TagVocabulary>,
) -> Result<Option<SyncRecord>, Error> {
    if !managed_attachment(connection, id)? {
        return Ok(None);
    }
    let mut record = empty_attachment(id);
    let tags = scoped_tags::assigned_tags(connection, TagCollection::Files, id)?;
    if !tags.is_empty() {
        record
            .fields
            .insert("tags".into(), SyncValue::Set(tags.into_iter().collect()));
    }
    project_with_vocab(connection, &mut record, vocab)?;
    Ok(Some(record))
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
                let groups: Vec<TicketTagGroup> = connection
                    .prepare_cached(
                        "SELECT id, name, look, scope FROM ticket_tag_groups ORDER BY position",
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
                let scoped: bool = connection.query_row(
                    "SELECT scoped_tag_layout FROM sync_capture",
                    [],
                    |row| row.get(0),
                )?;
                let scopes = scoped.then(|| {
                    groups
                        .iter()
                        .map(|group: &TicketTagGroup| (group.id.clone(), group.scope.clone()))
                        .collect()
                });
                Ok(Some(Layout {
                    groups: groups
                        .into_iter()
                        .map(|group| LayoutGroup {
                            id: group.id,
                            name: group.name,
                            look: group.look,
                        })
                        .collect(),
                    membership,
                    other_look,
                    scopes,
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

pub(super) type MembershipChanges = BTreeSet<(TagCollection, String)>;

pub(super) fn unpublished_membership(
    connection: &Connection,
    remote: Option<&SyncRecord>,
) -> Result<MembershipChanges, Error> {
    let scopes: BTreeMap<String, i64> = connection
        .prepare_cached("SELECT id, scope FROM ticket_tag_groups")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let local = membership(connection)?;
    let remote = remote.map(layout).transpose()?;
    let mut changed = BTreeSet::new();
    for collection in TagCollection::ALL {
        for tag in local
            .keys()
            .chain(remote.iter().flat_map(|layout| layout.membership.keys()))
        {
            let here = local.get(tag).filter(|group| {
                scopes
                    .get(*group)
                    .is_some_and(|bits| bits & collection.bit() != 0)
            });
            let there = remote.as_ref().and_then(|layout| {
                layout.membership.get(tag).filter(|group| {
                    layout
                        .scopes
                        .as_ref()
                        .and_then(|scopes| scopes.get(*group))
                        .map_or(collection == TagCollection::Tickets, |scope| {
                            scope.contains(&collection)
                        })
                })
            });
            if here != there {
                changed.insert((collection, tag.clone()));
            }
        }
    }
    Ok(changed)
}

pub(super) fn uses_membership(record: &SyncRecord, changed: &MembershipChanges) -> bool {
    collection(record.kind).is_some_and(|collection| {
        !changed.is_empty()
            && assignment_names(record, &BTreeMap::new())
                .into_iter()
                .any(|tag| changed.contains(&(collection, tag)))
    })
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
    if let Some(scopes) = &layout.scopes
        && scopes.keys().collect::<BTreeSet<_>>() != ids
    {
        return Err(invalid("tag group scopes must name every group"));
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

pub(crate) fn canonicalize_layout(
    record: &mut SyncRecord,
    scoped_format: bool,
) -> Result<(), Error> {
    let layout = layout(record)?;
    match (scoped_format, layout.scopes.is_some()) {
        (true, false) => return Err(invalid("sync file format 8 requires tag group scopes")),
        (false, true) => return Err(invalid("tag group scopes require sync file format 8")),
        _ => {}
    }
    record.fields.insert(
        "body".into(),
        SyncValue::Text(serde_json::to_string_pretty(&layout)?),
    );
    Ok(())
}

/// Restore the appearance of a name brought back by a synced assignment or group.
pub(crate) fn ensure_name(connection: &Connection, name: &str) -> Result<(), Error> {
    if !tags::ensure_name(connection, name)? {
        return Ok(());
    }
    // Template Undo removes the unused local definition, but an unchanged
    // appearance file is still shared and will not be downloaded again.
    let id = ticket_tag_groups::id_for_name(name);
    let content: Option<String> = connection
        .prepare_cached(
            "SELECT content FROM sync_files
             WHERE kind = 'ticket_tag_appearance' AND id = ?1 AND content IS NOT NULL",
        )?
        .query_row([&id], |row| row.get(0))
        .optional()?;
    if let Some(record) = content.and_then(|content| SyncRecord::parse(&content).ok())
        && record.kind == SyncKind::TicketTagAppearance
        && record.id == id
        && sync_files::text(&record.fields, "name") == Some(name)
    {
        apply_appearance(connection, &record)?;
    }
    Ok(())
}

fn apply_appearance(connection: &Connection, record: &SyncRecord) -> Result<(), Error> {
    let field = |name| sync_files::text(&record.fields, name);
    connection.execute(
        "UPDATE ticket_tag_definitions SET color = ?2, description = ?3, icon = ?4 WHERE id = ?1
         AND (color IS NOT ?2 OR description IS NOT ?3 OR icon IS NOT ?4)",
        params![
            record.id,
            field("color").unwrap_or(TicketTagColor::Neutral.as_str()),
            field("description"),
            field("icon")
        ],
    )?;
    Ok(())
}

pub(crate) fn apply(
    connection: &Connection,
    record: &SyncRecord,
) -> Result<Vec<MissingTarget>, Error> {
    if record.kind == SyncKind::TicketTagAppearance {
        tags::ensure_name(
            connection,
            sync_files::text(&record.fields, "name").unwrap_or(""),
        )?;
        apply_appearance(connection, record)?;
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
        next.scopes
            .as_ref()
            .and_then(|scopes| scopes.get(group))
            .map(scoped_tags::scope_mask)
            .or_else(|| local_scopes.get(group).copied())
            .unwrap_or(TagCollection::Tickets.bit())
    };
    let membership = serde_json::to_string(&next.membership)?;
    let mut seen = BTreeSet::new();
    let mut overlapping = BTreeSet::new();
    let mut changed = BTreeSet::new();
    for collection in TagCollection::ALL {
        let (table, item_id) = collection.assignments();
        let mut assignments = connection.prepare_cached(&format!(
            "SELECT assignment.{item_id}, assignment.tag_name,
                    CASE WHEN (old_group.scope & ?2) <> 0 THEN definition.group_id END,
                    definition.group_id
             FROM {table} AS assignment
             JOIN ticket_tag_definitions AS definition ON definition.tag_name = assignment.tag_name
             LEFT JOIN ticket_tag_groups AS old_group ON old_group.id = definition.group_id
             WHERE definition.group_id IS NOT NULL OR assignment.tag_name IN (SELECT key FROM json_each(?1))",
        ))?;
        for row in assignments.query_map(params![&membership, collection.bit()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })? {
            let (id, tag, previous, previous_membership) = row?;
            let group = next
                .membership
                .get(&tag)
                .filter(|group| (scope_for(group) & collection.bit()) != 0);
            if let Some(group) = group
                && !seen.insert((collection, id.clone(), group))
            {
                overlapping.insert((collection, id.clone(), group.clone()));
            }
            let ticket_requires_scope = collection == TagCollection::Tickets
                && next
                    .membership
                    .get(&tag)
                    .into_iter()
                    .chain(previous_membership.as_ref())
                    .any(|group| {
                        scope_for(group) & 1 == 0
                            || local_scopes.get(group).is_some_and(|scope| scope & 1 == 0)
                    });
            if previous.as_ref() != group || ticket_requires_scope {
                changed.insert((collection, id, ticket_requires_scope));
            }
        }
    }
    if !overlapping.is_empty() {
        return Ok(overlapping
            .into_iter()
            .map(|(collection, id, group)| MissingTarget {
                field: format!("{}:{}", group_field(&group), kind(collection).name()),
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
    for (position, group) in (1i64..).zip(&next.groups) {
        connection.execute(
            "INSERT INTO ticket_tag_groups (position, id, name, name_key, look, scope) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![position, group.id, group.name, group.name.to_lowercase(), group.look.as_str(), scope_for(&group.id)],
        )?;
    }
    for (tag, group) in next.membership {
        ensure_name(connection, &tag)?;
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
    if next.scopes.is_some() {
        connection.execute("UPDATE sync_capture SET scoped_tag_layout = 1", [])?;
    } else if read(connection, record.kind, &record.id)?.as_ref() != Some(record) {
        // A legacy revision can change the layout while retaining local scopes.
        // Publish the resulting layout so new desktops also receive those scopes.
        mark_dirty(
            connection,
            super::engine::dirty_kind(record.kind),
            &record.id,
        )?;
    }
    for (collection, id, ticket_requires_scope) in changed {
        let kind = kind(collection);
        if kind == SyncKind::AttachmentTags && !managed_attachment(connection, &id)? {
            continue;
        }
        protect_format(connection, kind, &id)?;
        if ticket_requires_scope {
            protect_ticket_scope(connection, &id)?;
        }
        mark_dirty(connection, super::engine::dirty_kind(kind), &id)?;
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
fn format_protection(kind: SyncKind) -> Option<(&'static str, &'static str)> {
    match kind {
        SyncKind::Ticket => Some((
            "INSERT INTO ticket_tag_sync_format (ticket_id) VALUES (?1) ON CONFLICT(ticket_id) DO NOTHING",
            "SELECT EXISTS(SELECT 1 FROM ticket_tag_sync_format WHERE ticket_id = ?1)",
        )),
        SyncKind::Document => Some((
            "INSERT INTO document_tag_sync_format (document_id) VALUES (?1) ON CONFLICT(document_id) DO NOTHING",
            "SELECT EXISTS(SELECT 1 FROM document_tag_sync_format WHERE document_id = ?1)",
        )),
        _ => None,
    }
}

fn protect_format(connection: &Connection, kind: SyncKind, id: &str) -> Result<(), Error> {
    if let Some((insert, _)) = format_protection(kind) {
        connection.prepare_cached(insert)?.execute([id])?;
    }
    Ok(())
}

fn protect_ticket_scope(connection: &Connection, id: &str) -> Result<(), Error> {
    connection
        .prepare_cached(
            "INSERT INTO ticket_tag_sync_format (ticket_id, scoped_layout) VALUES (?1, 1)
             ON CONFLICT(ticket_id) DO UPDATE SET scoped_layout = 1",
        )?
        .execute([id])?;
    Ok(())
}

pub(crate) fn read_assignments_with_vocab(
    connection: &Connection,
    record: &mut SyncRecord,
    vocab: Option<&TagVocabulary>,
) -> Result<(), Error> {
    if record.kind == SyncKind::Ticket {
        if let Some(scoped) = connection
            .prepare_cached(
                "SELECT scoped_layout FROM ticket_tag_sync_format WHERE ticket_id = ?1",
            )?
            .query_row([&record.id], |row| row.get::<_, bool>(0))
            .optional()?
        {
            record
                .fields
                .insert(GROUP_VALUES.into(), SyncValue::Flag(true));
            if scoped {
                record
                    .fields
                    .insert(SCOPED_TICKET.into(), SyncValue::Flag(true));
            }
        }
    } else if let Some((_, exists)) = format_protection(record.kind)
        && connection
            .prepare_cached(exists)?
            .query_row([&record.id], |row| row.get::<_, bool>(0))?
    {
        record
            .fields
            .insert(GROUP_VALUES.into(), SyncValue::Flag(true));
    }
    project_with_vocab(connection, record, vocab)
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
                    "an item can have only one value from each tag group",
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
    if (matches!(field, GROUP_VALUES | SCOPED_TICKET) && *value == SyncValue::Flag(true))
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

/// Snapshot of tag groups, active memberships, and sync history loaded once
/// per sync batch to avoid per-record vocabulary SQL queries.
#[derive(Debug, Default)]
pub(crate) struct TagVocabulary {
    groups: HashMap<String, i64>,
    active_scopes_mask: i64,
    membership: HashMap<String, String>,
    known_groups: HashMap<String, i64>,
    known_memberships: HashMap<String, HashSet<String>>,
}

impl TagVocabulary {
    pub(crate) fn load(connection: &Connection) -> Result<Self, Error> {
        let mut groups = HashMap::new();
        let mut active_scopes_mask = 0;
        {
            let mut statement =
                connection.prepare_cached("SELECT id, scope FROM ticket_tag_groups")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let scope: i64 = row.get(1)?;
                active_scopes_mask |= scope;
                groups.insert(id, scope);
            }
        }
        let mut membership = HashMap::new();
        if !groups.is_empty() {
            let mut statement = connection.prepare_cached(
                "SELECT tag_name, group_id FROM ticket_tag_definitions WHERE group_id IS NOT NULL",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                membership.insert(row.get(0)?, row.get(1)?);
            }
        }
        let mut known_groups = HashMap::new();
        {
            let mut statement =
                connection.prepare_cached("SELECT id, scope FROM ticket_tag_sync_known_groups")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                known_groups.insert(row.get(0)?, row.get(1)?);
            }
        }
        let mut known_memberships: HashMap<String, HashSet<String>> = HashMap::new();
        if !groups.is_empty() {
            let mut statement = connection.prepare_cached(
                "SELECT group_id, tag_name FROM ticket_tag_sync_known_memberships",
            )?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                known_memberships
                    .entry(row.get(0)?)
                    .or_default()
                    .insert(row.get(1)?);
            }
        }
        Ok(Self {
            groups,
            active_scopes_mask,
            membership,
            known_groups,
            known_memberships,
        })
    }

    fn has_groups(&self, collection: TagCollection) -> bool {
        (self.active_scopes_mask & collection.bit()) != 0
    }

    fn group_of(&self, collection: TagCollection, tag: &str) -> Option<&str> {
        let group = self.membership.get(tag)?;
        let scope = self.groups.get(group)?;
        ((scope & collection.bit()) != 0).then_some(group.as_str())
    }

    fn is_pending_group_value(&self, collection: TagCollection, group: &str, tag: &str) -> bool {
        let bit = collection.bit();
        let Some(&known_scope) = self.known_groups.get(group) else {
            return true;
        };
        let Some(&active_scope) = self.groups.get(group) else {
            return false;
        };
        if (known_scope & bit) == 0 {
            return true;
        }
        (active_scope & bit) != 0
            && self.membership.get(tag).map(String::as_str) != Some(group)
            && !self
                .known_memberships
                .get(group)
                .is_some_and(|tags| tags.contains(tag))
    }

    fn is_historical_membership(&self, collection: TagCollection, group: &str, tag: &str) -> bool {
        let Some(&active_scope) = self.groups.get(group) else {
            return false;
        };
        let known = self
            .known_memberships
            .get(group)
            .is_some_and(|tags| tags.contains(tag));
        if !known {
            return false;
        }
        !((active_scope & collection.bit()) != 0
            && self.membership.get(tag).map(String::as_str) == Some(group))
    }
}

struct Assignments {
    ordinary: BTreeSet<String>,
    grouped: BTreeMap<String, BTreeSet<String>>,
}

fn classify(
    connection: &Connection,
    collection: TagCollection,
    names: BTreeSet<String>,
    vocab: Option<&TagVocabulary>,
) -> Result<Assignments, Error> {
    let mut ordinary = BTreeSet::new();
    let mut grouped = BTreeMap::<_, BTreeSet<_>>::new();
    if names.is_empty() {
        return Ok(Assignments { ordinary, grouped });
    }
    if let Some(vocab) = vocab {
        if !vocab.has_groups(collection) {
            return Ok(Assignments {
                ordinary: names,
                grouped,
            });
        }
        for tag in names {
            match vocab.group_of(collection, &tag) {
                Some(group) => {
                    grouped.entry(group.to_owned()).or_default().insert(tag);
                }
                None => {
                    ordinary.insert(tag);
                }
            }
        }
        return Ok(Assignments { ordinary, grouped });
    }
    let has_groups: bool = connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM ticket_tag_groups WHERE (scope & ?1) <> 0)")?
        .query_row([collection.bit()], |row| row.get(0))?;
    if !has_groups {
        return Ok(Assignments {
            ordinary: names,
            grouped,
        });
    }
    for tag in names {
        match scoped_tags::group_of(connection, collection, &tag)? {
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
    project_with_vocab(connection, record, None)
}

pub(crate) fn project_with_vocab(
    connection: &Connection,
    record: &mut SyncRecord,
    vocab: Option<&TagVocabulary>,
) -> Result<(), Error> {
    let Some(collection) = collection(record.kind) else {
        return Ok(());
    };
    let pending = pending_group_values(connection, record, collection, vocab)?;
    project_assignments(connection, record, collection, pending, vocab)
}

/// Before a layout arrives, the local database holds an encoded choice as an
/// ordinary tag. Its last remote copy identifies which group that name came from.
pub(super) fn project_local(
    connection: &Connection,
    record: &mut SyncRecord,
    base: &SyncRecord,
    vocab: Option<&TagVocabulary>,
) -> Result<(), Error> {
    let Some(collection) = collection(record.kind) else {
        return Ok(());
    };
    let Some(SyncValue::Set(ordinary)) = record.fields.get("tags") else {
        return Ok(());
    };
    let mut pending = pending_group_values(connection, base, collection, vocab)?;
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
    project_assignments(connection, record, collection, pending, vocab)
}

/// Compare a retained flat tag with its previous assignment by name while
/// keeping the group values available for scalar conflict review.
pub(super) fn align_pending_tag_aliases(
    connection: &Connection,
    base: &mut SyncRecord,
    local: &mut SyncRecord,
    incoming: &SyncRecord,
    vocab: Option<&TagVocabulary>,
) -> Result<(), Error> {
    let Some(collection) = collection(incoming.kind) else {
        return Ok(());
    };
    let Some(SyncValue::Set(ordinary)) = incoming.fields.get("tags") else {
        return Ok(());
    };
    let pending = pending_group_values(connection, incoming, collection, vocab)?;
    if pending.is_empty() {
        return Ok(());
    }
    for tag in ordinary {
        let group = match vocab {
            Some(vocab) => vocab.group_of(collection, tag).map(str::to_owned),
            None => scoped_tags::group_of(connection, collection, tag)?,
        };
        let Some(group) = group else {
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
    let applied: Option<bool> = connection
        .prepare_cached(
            "SELECT wanted IS NULL AND NOT EXISTS (
                 SELECT 1 FROM sync_conflicts WHERE kind = 'ticket_tag_layout' AND id = ?1
             )
             FROM sync_files
             WHERE kind = 'ticket_tag_layout' AND id = ?1 AND version = ?2
               AND content IS NOT NULL AND NOT newer
               AND NOT EXISTS (SELECT 1 FROM sync_notices WHERE cause = 'unreadable:ticket_tag_layout:' || ?1 || ':' || ?2)
               AND NOT EXISTS (SELECT 1 FROM sync_notices WHERE cause = 'identity-collision:ticket_tag_layout:' || ?1)",
        )?
        .query_row([LAYOUT_ID, version], |row| row.get(0))
        .optional()?;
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
    vocab: Option<&TagVocabulary>,
) -> Result<bool, Error> {
    let Some(collection) = collection(remote.kind) else {
        return Ok(false);
    };
    let previous_names = assignment_names(previous_remote, &BTreeMap::new());
    let local_names = assignment_names(local, &BTreeMap::new());
    for (group, tag) in encoded_group_values(&remote.fields) {
        let field = group_field(group);
        if previous_names.contains(tag) {
            // A prior choice in the destination makes this a replacement,
            // which a waiting layout may need the assignment record to settle.
            if previous_remote.fields.contains_key(&field) || base.fields.contains_key(&field) {
                continue;
            }
            let current_group = match vocab {
                Some(vocab) => vocab.group_of(collection, tag).map(str::to_owned),
                None => scoped_tags::group_of(connection, collection, tag)?,
            };
            // A moved choice still in its old group could disappear while
            // waiting for the layout. A cleared choice could reappear.
            // A retained ordinary tag can survive the new encoding and
            // let a reviewed scope expansion finish applying.
            if current_group.as_deref() != Some(group)
                && (current_group.is_some() || !local_names.contains(tag))
            {
                return Ok(true);
            }
            continue;
        }
        if base.fields.get(&field) == local.fields.get(&field) || local_names.contains(tag) {
            continue;
        }
        let historical: bool = match vocab {
            Some(vocab) => vocab.is_historical_membership(collection, group, tag),
            None => connection.prepare_cached(
                "SELECT EXISTS (
                    SELECT 1 FROM ticket_tag_sync_known_memberships
                    WHERE group_id = ?1 AND tag_name = ?2
                      AND EXISTS (SELECT 1 FROM ticket_tag_groups WHERE id = ?1)
                      AND NOT EXISTS (
                          SELECT 1 FROM ticket_tag_definitions AS definition
                          JOIN ticket_tag_groups AS current ON current.id = definition.group_id
                          WHERE definition.tag_name = ?2 AND current.id = ?1 AND (current.scope & ?3) <> 0
                      )
                )",
            )?.query_row(params![group, tag, collection.bit()], |row| row.get(0))?,
        };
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
    collection: TagCollection,
    vocab: Option<&TagVocabulary>,
) -> Result<BTreeMap<String, String>, Error> {
    let mut values = BTreeMap::new();
    for (group, tag) in encoded_group_values(&record.fields) {
        // The encoded pair can precede its layout. Keep a pair that is absent
        // from the current layout and that this device has never applied.
        // Previously seen pairs and removed groups follow the current layout.
        let waiting: bool = match vocab {
            Some(vocab) => vocab.is_pending_group_value(collection, group, tag),
            None => connection
                .prepare_cached(
                    "SELECT NOT EXISTS(SELECT 1 FROM ticket_tag_sync_known_groups WHERE id = ?1)
                     OR (
                         EXISTS(SELECT 1 FROM ticket_tag_groups WHERE id = ?1)
                         AND (
                             NOT EXISTS(SELECT 1 FROM ticket_tag_sync_known_groups WHERE id = ?1 AND (scope & ?3) <> 0)
                             OR (
                                 EXISTS(SELECT 1 FROM ticket_tag_groups WHERE id = ?1 AND (scope & ?3) <> 0)
                                 AND NOT EXISTS(SELECT 1 FROM ticket_tag_definitions WHERE tag_name = ?2 AND group_id = ?1)
                                 AND NOT EXISTS(SELECT 1 FROM ticket_tag_sync_known_memberships WHERE tag_name = ?2 AND group_id = ?1)
                             )
                         )
                     )",
                )?
                .query_row(params![group, tag, collection.bit()], |row| row.get(0))?,
        };
        if waiting {
            values.insert(group.to_owned(), tag.to_owned());
        }
    }
    Ok(values)
}

fn project_assignments(
    connection: &Connection,
    record: &mut SyncRecord,
    collection: TagCollection,
    pending: BTreeMap<String, String>,
    vocab: Option<&TagVocabulary>,
) -> Result<(), Error> {
    let Assignments {
        mut ordinary,
        grouped,
    } = classify(
        connection,
        collection,
        assignment_names(record, &pending),
        vocab,
    )?;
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

pub(crate) fn assignments_with_vocab(
    connection: &Connection,
    record: &SyncRecord,
    collection: TagCollection,
    missing: &mut Vec<MissingTarget>,
    vocab: Option<&TagVocabulary>,
) -> Result<BTreeSet<String>, Error> {
    let pending = pending_group_values(connection, record, collection, vocab)?;
    let Assignments {
        ordinary: mut wanted,
        grouped,
    } = classify(
        connection,
        collection,
        assignment_names(record, &pending),
        vocab,
    )?;
    if record.fields.contains_key(GROUP_VALUES) || !grouped.is_empty() {
        protect_format(connection, record.kind, &record.id)?;
    }
    if record.kind == SyncKind::Ticket && record.fields.contains_key(SCOPED_TICKET) {
        protect_ticket_scope(connection, &record.id)?;
    }
    for (group, names) in grouped {
        if names.len() > 1 {
            // A flat writer may know several values for one group. Keep the
            // device's selection and retain the competing values for retry.
            missing.push(MissingTarget {
                field: group_field(&group),
                id: record.id.clone(),
            });
            if let Some(existing) =
                scoped_tags::selected(connection, collection, &record.id, &group)?
            {
                wanted.insert(existing.name);
            }
        } else {
            wanted.extend(names);
        }
    }
    for (group, tag) in pending {
        // An unseen group can expose its tag as ordinary until the layout
        // arrives. An existing membership would set a different group.
        let in_group = match vocab {
            Some(vocab) => vocab.group_of(collection, &tag).is_some(),
            None => scoped_tags::group_of(connection, collection, &tag)?.is_some(),
        };
        if in_group {
            missing.push(MissingTarget {
                field: group_field(&group),
                id: record.id.clone(),
            });
        } else {
            wanted.insert(tag);
        }
    }
    for tag in &wanted {
        ensure_name(connection, tag)?;
    }
    Ok(wanted)
}

pub(crate) fn has_ambiguous_choices(
    connection: &Connection,
    record: &SyncRecord,
    vocab: Option<&TagVocabulary>,
) -> Result<bool, Error> {
    let Some(collection) = collection(record.kind) else {
        return Ok(false);
    };
    let tag_count = match record.fields.get("tags") {
        Some(SyncValue::Set(tags)) => tags.len(),
        _ => 0,
    } + encoded_group_values(&record.fields).count();
    if tag_count <= 1 {
        return Ok(false);
    }
    let pending = pending_group_values(connection, record, collection, vocab)?;
    let Assignments { grouped, .. } = classify(
        connection,
        collection,
        assignment_names(record, &pending),
        vocab,
    )?;
    Ok(grouped.values().any(|names| names.len() > 1))
}

pub(crate) fn supersede_waiting_choice(
    connection: &Connection,
    collection: TagCollection,
    id: &str,
    group_id: &str,
    choice: Option<&str>,
    expected_candidate: Option<&str>,
) -> Result<(), Error> {
    let kind = kind(collection);
    let pending: Option<String> = connection
        .query_row(
            // If the manifest was missing, no remote choice was visible to
            // the person. Their edit is independent of the waiting choice.
            "SELECT wanted FROM sync_files WHERE kind = ?1 AND id = ?2
             AND (kind <> 'attachment_tags' OR applied IS NOT NULL)",
            params![kind.name(), id],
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
    let pending_groups = pending_group_values(connection, &wanted, collection, None)?;
    let Assignments { grouped, .. } = classify(
        connection,
        collection,
        assignment_names(&wanted, &pending_groups),
        None,
    )?;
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
            "UPDATE sync_files SET wanted = ?3 WHERE kind = ?1 AND id = ?2",
            params![kind.name(), id, resolved],
        )?;
        mark_dirty(connection, super::engine::dirty_kind(kind), id)?;
    }
    Ok(())
}

pub(super) fn waiting_target(
    record: &SyncRecord,
    target: &MissingTarget,
) -> Option<(SyncKind, String)> {
    let (field, kind) = match target.field.split_once(':') {
        Some((field, kind)) => (field, SyncKind::parse(kind)?),
        None => (target.field.as_str(), record.kind),
    };
    group_id(field)?;
    Some((kind, target.id.clone()))
}

pub(super) fn waiting_candidates(
    connection: &Connection,
    record: &SyncRecord,
    target: &MissingTarget,
    vocab: Option<&TagVocabulary>,
) -> Result<BTreeSet<String>, Error> {
    let field = target.field.split(':').next().unwrap_or_default();
    let Some(group) = group_id(field) else {
        return Ok(BTreeSet::new());
    };
    let Some(collection) = waiting_target(record, target).and_then(|(kind, _)| collection(kind))
    else {
        return Ok(BTreeSet::new());
    };
    if record.kind == SyncKind::TicketTagLayout {
        let waiting = layout(record)?;
        return Ok(
            scoped_tags::assigned_tags(connection, collection, &target.id)?
                .into_iter()
                .filter(|name| waiting.membership.get(name).is_some_and(|id| id == group))
                .collect(),
        );
    }
    let pending = pending_group_values(connection, record, collection, vocab)?;
    let Assignments { mut grouped, .. } = classify(
        connection,
        collection,
        assignment_names(record, &pending),
        vocab,
    )?;
    Ok(grouped
        .remove(group)
        .filter(|candidates| candidates.len() > 1)
        .unwrap_or_default())
}
