//! Retire an Undo as soon as a relevant membership or assignment changes.

use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "scoped_tag_move_guards",
        "device-local Undo checks for scoped tag changes",
        Unchanged,
    ),
    Table::omitted(
        "ticket_tag_move_guards",
        "device-local records of tag moves that are still eligible for Undo",
        Unchanged,
    ),
]);

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};

use crate::{Error, TagCollection};

use super::{AppliedTicketTagMove, SavedAssignment};

pub(super) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE ticket_tag_move_guards (
            receipt_id TEXT NOT NULL,
            scope TEXT NOT NULL CHECK (scope IN ('membership', 'group', 'tag', 'layout')),
            tag_or_group_id TEXT NOT NULL,
            ticket_id TEXT NOT NULL,
            expected_value TEXT,
            recheck INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (receipt_id, scope, tag_or_group_id, ticket_id)
         );
         CREATE INDEX ticket_tag_move_guard_scope
         ON ticket_tag_move_guards (scope, tag_or_group_id, ticket_id);
         CREATE INDEX ticket_tag_move_guard_recheck
         ON ticket_tag_move_guards (recheck) WHERE recheck = 1;",
    )?;
    for (event, row) in [("insert", "NEW"), ("delete", "OLD")] {
        connection.execute_batch(&format!(
            "CREATE TRIGGER ticket_tag_move_guard_{event} AFTER {event} ON ticket_tags
             BEGIN
                 DELETE FROM ticket_tag_move_guards WHERE receipt_id IN (
                     SELECT guard.receipt_id FROM ticket_tag_move_guards AS guard
                     JOIN ticket_tag_definitions AS tag ON tag.tag_name = {row}.tag_name
                     WHERE guard.ticket_id = {row}.ticket_id AND (
                         (guard.scope = 'tag' AND guard.tag_or_group_id = tag.id)
                         OR (guard.scope = 'group' AND guard.tag_or_group_id = tag.group_id)
                     )
                 );
             END;"
        ))?;
    }

    let affected = "(scope = 'membership' AND tag_or_group_id = NEW.id)
        OR (scope = 'group' AND tag_or_group_id IN (OLD.group_id, NEW.group_id)
            AND ticket_id IN (SELECT ticket_id FROM ticket_tags WHERE tag_name = NEW.tag_name))";
    let layout = "EXISTS (SELECT 1 FROM ticket_tag_move_guards WHERE scope = 'layout')";
    // Sync rebuilds the layout, clearing and restoring even unchanged memberships.
    // Compare only touched guards after the whole incoming transaction settles.
    connection.execute_batch(&format!(
        "CREATE TRIGGER ticket_tag_move_guard_membership AFTER UPDATE OF group_id ON ticket_tag_definitions
         WHEN OLD.group_id IS NOT NEW.group_id BEGIN
             DELETE FROM ticket_tag_move_guards WHERE NOT {layout}
             AND receipt_id IN (SELECT receipt_id FROM ticket_tag_move_guards WHERE {affected});
             UPDATE ticket_tag_move_guards SET recheck = 1
             WHERE recheck = 0 AND {layout} AND ({affected});
         END;
         CREATE TRIGGER ticket_tag_move_guard_sync AFTER DELETE ON ticket_tag_move_guards
         WHEN OLD.scope = 'layout' BEGIN
             DELETE FROM ticket_tag_move_guards WHERE receipt_id IN (
                 SELECT receipt_id FROM ticket_tag_move_guards AS guard WHERE recheck = 1
                 AND expected_value IS NOT CASE scope
                     WHEN 'membership' THEN (
                         SELECT group_id FROM ticket_tag_definitions WHERE id = guard.tag_or_group_id
                     )
                     WHEN 'group' THEN (
                         SELECT tag.id FROM ticket_tag_definitions AS tag
                         JOIN ticket_tags AS assignment ON assignment.tag_name = tag.tag_name
                         WHERE assignment.ticket_id = guard.ticket_id AND tag.group_id = guard.tag_or_group_id
                     )
                 END
             );
             UPDATE ticket_tag_move_guards SET recheck = 0 WHERE recheck = 1;
         END;"
    ))?;
    Ok(())
}

/// Inside the layout write scope, defer membership checks until the layout is complete.
pub(crate) fn track_layout_write<T>(
    connection: &Connection,
    apply: impl FnOnce() -> Result<T, Error>,
) -> Result<T, Error> {
    connection.execute(
        "INSERT INTO ticket_tag_move_guards (receipt_id, scope, tag_or_group_id, ticket_id)
         VALUES ('', 'layout', '', '')",
        [],
    )?;
    let result = apply()?;
    connection.execute(
        "DELETE FROM ticket_tag_move_guards WHERE scope = 'layout'",
        [],
    )?;
    Ok(result)
}

fn moved_sources(saved: &AppliedTicketTagMove) -> BTreeMap<&str, &str> {
    saved
        .moved_tags
        .iter()
        .filter_map(|tag| Some((tag.id.as_str(), tag.group_id.as_deref()?)))
        .collect()
}

fn assignment_tags(row: &SavedAssignment) -> impl Iterator<Item = &str> {
    std::iter::once(row.kept.as_str())
        .chain(row.removed.iter().map(String::as_str))
        .chain(row.retained.iter().map(String::as_str))
}

fn applies_to(saved: &AppliedTicketTagMove, group: &str, collection: TagCollection) -> bool {
    saved
        .group_scopes
        .get(group)
        .map_or(collection == TagCollection::Tickets, |scope| {
            scope.contains(&collection)
        })
}

fn guarded_sources<'a>(
    saved: &AppliedTicketTagMove,
    sources: &BTreeMap<&str, &'a str>,
    row: &SavedAssignment,
) -> BTreeSet<&'a str> {
    assignment_tags(row)
        .filter_map(|tag| sources.get(tag).copied())
        .filter(|group| applies_to(saved, group, row.collection))
        .collect()
}

pub(super) fn register(connection: &Connection, saved: &AppliedTicketTagMove) -> Result<(), Error> {
    let source_groups = moved_sources(saved);
    let mut insert = connection.prepare_cached(
        "INSERT INTO ticket_tag_move_guards (receipt_id, scope, tag_or_group_id, ticket_id, expected_value)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut memberships: BTreeSet<_> = saved
        .moved_tags
        .iter()
        .chain(&saved.created_tags)
        .map(|tag| tag.id.as_str())
        .collect();
    for assignment in &saved.assignments {
        memberships.extend(assignment_tags(assignment));
        if assignment.collection != TagCollection::Tickets {
            continue;
        }
        if let Some(group) = saved
            .group_id
            .as_deref()
            .filter(|group| applies_to(saved, group, assignment.collection))
        {
            insert.execute(params![
                saved.receipt_id,
                "group",
                group,
                assignment.item_id,
                assignment.kept
            ])?;
        } else {
            for tag in assignment_tags(assignment) {
                insert.execute(params![
                    saved.receipt_id,
                    "tag",
                    tag,
                    assignment.item_id,
                    None::<&str>
                ])?;
            }
        }
        // A value moved out of each relevant source group, leaving that slot empty.
        for group in guarded_sources(saved, &source_groups, assignment) {
            insert.execute(params![
                saved.receipt_id,
                "group",
                group,
                assignment.item_id,
                None::<&str>
            ])?;
        }
    }
    connection.execute(
        "INSERT INTO ticket_tag_move_guards (receipt_id, scope, tag_or_group_id, ticket_id, expected_value)
         SELECT ?1, 'membership', id, '', group_id FROM ticket_tag_definitions
         WHERE id IN (SELECT value FROM json_each(?2))",
        params![saved.receipt_id, serde_json::to_string(&memberships)?],
    )?;
    Ok(())
}

pub(super) fn require_current(connection: &Connection, receipt_id: &str) -> Result<(), Error> {
    let current: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM ticket_tag_move_guards WHERE receipt_id = ?1 AND scope = 'membership')",
        [receipt_id],
        |row| row.get(0),
    )?;
    if !current {
        return Err(Error::TicketTagMoveUndoChanged(
            "a relevant tag membership or assignment changed since the original move".into(),
        ));
    }
    Ok(())
}

/// A later choice in any guarded group invalidates that item's restoration,
/// even if the person changes the choice back.
pub(crate) fn migrate_scoped(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE scoped_tag_move_guards (
             receipt_id TEXT NOT NULL,
             group_id TEXT NOT NULL,
             collection INTEGER NOT NULL CHECK(collection IN (1, 2, 4)),
             item_id TEXT NOT NULL,
             PRIMARY KEY (receipt_id, collection, item_id, group_id)
         );
         CREATE INDEX scoped_tag_move_guard_assignments
             ON scoped_tag_move_guards (collection, item_id, group_id);",
    )?;
    for collection in TagCollection::ALL {
        let (table, key) = collection.assignments();
        let bit = collection.bit();
        for (event, row) in [("insert", "NEW"), ("delete", "OLD")] {
            connection.execute_batch(&format!(
                "CREATE TRIGGER scoped_tag_move_guard_{table}_{event} AFTER {event} ON {table}
                 BEGIN
                     DELETE FROM scoped_tag_move_guards
                     WHERE collection = {bit} AND item_id = {row}.{key}
                       AND receipt_id IN (
                           SELECT receipt_id FROM scoped_tag_move_guards
                           WHERE collection = {bit} AND item_id = {row}.{key}
                             AND group_id = (SELECT group_id FROM ticket_tag_definitions WHERE tag_name = {row}.tag_name)
                       );
                 END;"
            ))?;
        }
    }
    Ok(())
}

fn scoped_guards(
    saved: &AppliedTicketTagMove,
) -> impl Iterator<Item = (&SavedAssignment, BTreeSet<&str>)> {
    let sources = moved_sources(saved);
    saved.assignments.iter().filter_map(move |row| {
        if saved.scope_change.is_some() {
            // Changing scope back leaves ordinary assignments intact unless Undo restores a removed choice.
            return saved
                .group_id
                .as_deref()
                .filter(|_| !row.removed.is_empty())
                .map(|group| (row, BTreeSet::from([group])));
        }
        if row.collection == TagCollection::Tickets {
            return None;
        }
        // Moving membership back can reselect a source value even if no tag was removed.
        let mut groups = guarded_sources(saved, &sources, row);
        groups.extend(
            saved
                .group_id
                .as_deref()
                .filter(|group| applies_to(saved, group, row.collection)),
        );
        (!groups.is_empty()).then_some((row, groups))
    })
}

pub(super) fn register_scoped(
    connection: &Connection,
    saved: &AppliedTicketTagMove,
) -> Result<(), Error> {
    let mut insert = connection.prepare_cached(
        "INSERT INTO scoped_tag_move_guards (receipt_id, group_id, collection, item_id) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (row, groups) in scoped_guards(saved) {
        for group in groups {
            insert.execute(params![
                saved.receipt_id,
                group,
                row.collection.bit(),
                row.item_id
            ])?;
        }
    }
    Ok(())
}

pub(super) fn changed_scoped_assignment<'a>(
    connection: &Connection,
    saved: &'a AppliedTicketTagMove,
) -> Result<Option<&'a SavedAssignment>, Error> {
    let mut read = connection.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM scoped_tag_move_guards WHERE receipt_id = ?1 AND collection = ?2 AND item_id = ?3)",
    )?;
    for (row, _) in scoped_guards(saved) {
        if !read.query_row(
            params![saved.receipt_id, row.collection.bit(), row.item_id],
            |row| row.get::<_, bool>(0),
        )? {
            return Ok(Some(row));
        }
    }
    Ok(None)
}

pub(super) fn forget_scoped(connection: &Connection, receipt_id: &str) -> Result<(), Error> {
    connection.execute(
        "DELETE FROM scoped_tag_move_guards WHERE receipt_id = ?1",
        [receipt_id],
    )?;
    Ok(())
}
