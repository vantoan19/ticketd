//! Retire an Undo as soon as a relevant membership or assignment changes.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};

use crate::{Error, TagCollection};

use super::AppliedTicketTagMove;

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

pub(super) fn register(connection: &Connection, saved: &AppliedTicketTagMove) -> Result<(), Error> {
    let source_groups: BTreeMap<_, _> = saved
        .moved_tags
        .iter()
        .filter_map(|tag| Some((tag.id.as_str(), tag.group_id.as_deref()?)))
        .collect();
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
        let tags = || {
            std::iter::once(assignment.kept.as_str())
                .chain(assignment.removed.iter().map(String::as_str))
        };
        memberships.extend(tags());
        if assignment.collection != TagCollection::Tickets {
            continue;
        }
        if let Some(group) = &saved.group_id {
            insert.execute(params![
                saved.receipt_id,
                "group",
                group,
                assignment.item_id,
                assignment.kept
            ])?;
        } else {
            insert.execute(params![
                saved.receipt_id,
                "tag",
                assignment.kept,
                assignment.item_id,
                None::<&str>
            ])?;
        }
        // A value moved out of each relevant source group, leaving that slot empty.
        let sources: BTreeSet<_> = tags().filter_map(|tag| source_groups.get(tag)).collect();
        for group in sources {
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
