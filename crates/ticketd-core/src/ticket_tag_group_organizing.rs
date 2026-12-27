use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[Table::omitted(
    "ticket_tag_group_removals",
    "device-local receipts for undoing a tag group removal",
    Unchanged,
)]);

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    Error, TagCollection, TicketTagGroup, Workspace, scoped_tags,
    ticket_tag_groups::{group_by_id, validate_group_name},
    ticket_tag_moves, write_scope,
};

/// The group and the part of the vocabulary a removal affected. Undo checks
/// the current vocabulary against this receipt before writing anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedTicketTagGroup {
    pub group: TicketTagGroup,
    removal_id: String,
    previous_order: Vec<String>,
    tags: Vec<RemovedGroupTag>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RemovedGroupTag {
    id: String,
    name: String,
}

pub(crate) fn migrate_removal_receipts(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS ticket_tag_group_removals (
            group_id TEXT PRIMARY KEY,
            receipt TEXT NOT NULL
        );",
    )?;
    Ok(())
}

impl Workspace {
    /// Rename the same group after checking the name the editor started with.
    pub fn rename_ticket_tag_group(
        &mut self,
        group_id: &str,
        expected_name: &str,
        name: &str,
    ) -> Result<(), Error> {
        let name = validate_group_name(name)?;
        write_scope::run(&self.connection, |scope| {
            let current_name: String = scope
                .query_row(
                    "SELECT name FROM ticket_tag_groups WHERE id = ?1",
                    [group_id],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or(Error::TicketTagGroupNotFound)?;
            if current_name == name {
                return Ok(());
            }
            if current_name != expected_name {
                return Err(Error::TicketTagGroupRenamed(current_name));
            }
            let name_key = name.to_lowercase();
            if group_name_exists(scope, &name_key, group_id)? {
                return Err(Error::TicketTagGroupNameTaken(name.to_owned()));
            }
            scope.execute(
                "UPDATE ticket_tag_groups SET name = ?1, name_key = ?2 WHERE id = ?3",
                params![name, name_key, group_id],
            )?;
            Ok(())
        })
    }

    /// Move a group to the position of another group in the order the editor saw.
    pub fn move_ticket_tag_group(
        &mut self,
        group_id: &str,
        target_id: &str,
        expected_order: &[String],
    ) -> Result<(), Error> {
        write_scope::run(&self.connection, |scope| {
            let groups = group_positions(scope)?;
            let mut order: Vec<_> = groups.iter().map(|(_, id)| id.as_str()).collect();
            if !order
                .iter()
                .copied()
                .eq(expected_order.iter().map(String::as_str))
            {
                return Err(Error::TicketTagGroupOrderChanged);
            }
            let from = group_index(&order, group_id)?;
            let to = group_index(&order, target_id)?;
            if from != to {
                let moved = order.remove(from);
                order.insert(to, moved);
                save_order(scope, &groups, &order)?;
            }
            Ok(())
        })
    }

    /// Return every member to Other tags without changing ticket assignments.
    pub fn remove_ticket_tag_group(
        &mut self,
        group_id: &str,
    ) -> Result<RemovedTicketTagGroup, Error> {
        write_scope::run(&self.connection, |scope| {
            let group = group_by_id(scope, group_id)?.ok_or(Error::TicketTagGroupNotFound)?;
            let previous_order = group_positions(scope)?
                .into_iter()
                .map(|(_, id)| id)
                .collect();
            let tags = scope
                .prepare_cached(
                    "SELECT id, tag_name FROM ticket_tag_definitions WHERE group_id = ?1 ORDER BY tag_name",
                )?
                .query_map([group_id], |row| {
                    Ok(RemovedGroupTag { id: row.get(0)?, name: row.get(1)? })
                })?
                .collect::<Result<_, _>>()?;
            scope.execute(
                "UPDATE ticket_tag_definitions SET group_id = NULL WHERE group_id = ?1",
                [group_id],
            )?;
            scope.execute("DELETE FROM ticket_tag_groups WHERE id = ?1", [group_id])?;
            let removal = RemovedTicketTagGroup {
                group,
                removal_id: uuid::Uuid::new_v4().to_string(),
                previous_order,
                tags,
            };
            scope.execute(
                "INSERT INTO ticket_tag_group_removals (group_id, receipt) VALUES (?1, ?2)
                 ON CONFLICT(group_id) DO UPDATE SET receipt = excluded.receipt",
                params![group_id, serde_json::to_string(&removal)?],
            )?;
            Ok(removal)
        })
    }

    /// Restore a group only while its name, position and memberships can be restored safely.
    pub fn undo_ticket_tag_group_removal(
        &mut self,
        removal: &RemovedTicketTagGroup,
    ) -> Result<(), Error> {
        let group = &removal.group;
        if !crate::sync_files::is_guid(&group.id) {
            return Err(restore_conflict("the removed group has an invalid ID"));
        }
        write_scope::run(&self.connection, |scope| {
            let name = validate_group_name(&group.name)?;
            // The Desktop sends the receipt back. Match the whole receipt before
            // using its values, and roll this deletion back if restoration fails.
            let receipt: Option<String> = scope
                .query_row(
                    "DELETE FROM ticket_tag_group_removals WHERE group_id = ?1 RETURNING receipt",
                    [&group.id],
                    |row| row.get(0),
                )
                .optional()?;
            let saved: Option<RemovedTicketTagGroup> =
                receipt.as_deref().map(serde_json::from_str).transpose()?;
            if saved.as_ref() != Some(removal) {
                return Err(restore_conflict(
                    "this group removal is no longer available to undo",
                ));
            }
            let name_key = name.to_lowercase();
            let mut groups = group_positions(scope)?;
            if groups.iter().any(|(_, id)| id == &group.id) {
                return Err(restore_conflict(format!(
                    "the group '{name}' already exists"
                )));
            }
            if group_name_exists(scope, &name_key, &group.id)? {
                return Err(restore_conflict(format!(
                    "another group uses the name '{name}'; review its name before restoring this group"
                )));
            }
            let position = restored_position(&removal.previous_order, &groups, &group.id)?;
            let tag_ids = restorable_tag_ids(scope, &removal.tags, &group.scope)?;
            let new_position = scope.query_row(
                "INSERT INTO ticket_tag_groups (id, name, name_key, look, scope) VALUES (?1, ?2, ?3, ?4, ?5)
                 RETURNING position",
                params![group.id, name, name_key, group.look.as_str(), scoped_tags::scope_mask(&group.scope)],
                |row| row.get(0),
            )?;
            groups.push((new_position, group.id.clone()));
            let mut order: Vec<_> = groups[..groups.len() - 1]
                .iter()
                .map(|(_, id)| id.as_str())
                .collect();
            order.insert(position, &group.id);
            save_order(scope, &groups, &order)?;
            scope.execute(
                "UPDATE ticket_tag_definitions SET group_id = ?1 WHERE id IN (SELECT value FROM json_each(?2))",
                params![group.id, tag_ids],
            )?;
            Ok(())
        })
    }
}

fn group_name_exists(
    connection: &Connection,
    name_key: &str,
    group_id: &str,
) -> Result<bool, Error> {
    Ok(connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM ticket_tag_groups WHERE name_key = ?1 AND id <> ?2)",
        params![name_key, group_id],
        |row| row.get(0),
    )?)
}

fn group_positions(connection: &Connection) -> Result<Vec<(i64, String)>, Error> {
    Ok(connection
        .prepare_cached("SELECT position, id FROM ticket_tag_groups ORDER BY position")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

fn group_index(order: &[&str], id: &str) -> Result<usize, Error> {
    order
        .iter()
        .position(|item| *item == id)
        .ok_or(Error::TicketTagGroupNotFound)
}

fn save_order(
    connection: &Connection,
    groups: &[(i64, String)],
    order: &[&str],
) -> Result<(), Error> {
    let changed: Vec<_> = groups
        .iter()
        .zip(order.iter().copied())
        .filter(|((_, previous), next)| previous.as_str() != *next)
        .collect();
    // The positions are unique positive rowids. Move changed rows out of the
    // way before filling those positions in the new order.
    let mut park = connection
        .prepare_cached("UPDATE ticket_tag_groups SET position = -position WHERE position = ?1")?;
    for ((position, _), _) in &changed {
        park.execute([position])?;
    }
    let mut place =
        connection.prepare_cached("UPDATE ticket_tag_groups SET position = ?1 WHERE id = ?2")?;
    for ((position, _), id) in changed {
        place.execute(params![position, id])?;
    }
    Ok(())
}

fn restored_position(
    previous_order: &[String],
    groups: &[(i64, String)],
    group_id: &str,
) -> Result<usize, Error> {
    let index = previous_order
        .iter()
        .position(|id| id == group_id)
        .ok_or(Error::TicketTagGroupNotFound)?;
    let before = &previous_order[..index];
    let after = &previous_order[index + 1..];
    let position = groups
        .iter()
        .rposition(|(_, id)| before.contains(id))
        .map_or(0, |index| index + 1);
    if groups[..position].iter().any(|(_, id)| after.contains(id)) {
        return Err(restore_conflict(
            "the tag group order changed; review the position of the removed group",
        ));
    }
    Ok(position)
}

fn restorable_tag_ids(
    connection: &Connection,
    tags: &[RemovedGroupTag],
    scope: &BTreeSet<TagCollection>,
) -> Result<String, Error> {
    let mut membership = connection.prepare_cached(
        "SELECT groups.name FROM ticket_tag_definitions AS definition
         LEFT JOIN ticket_tag_groups AS groups ON groups.id = definition.group_id WHERE definition.id = ?1",
    )?;
    for tag in tags {
        match membership
            .query_row([&tag.id], |row| row.get::<_, Option<String>>(0))
            .optional()?
        {
            Some(None) => {}
            Some(Some(group)) => {
                return Err(restore_conflict(format!(
                    "'{tag_name}' now belongs to '{group}'; review where that tag belongs",
                    tag_name = tag.name
                )));
            }
            None => {
                return Err(restore_conflict(format!(
                    "'{tag_name}' is missing from the workspace; review that tag before restoring the group",
                    tag_name = tag.name
                )));
            }
        }
    }
    let ids = tags.iter().map(|tag| tag.id.as_str()).collect();
    if let Some(conflict) = ticket_tag_moves::first_overlap(connection, &ids, scope)? {
        let label = if conflict.collection == TagCollection::Tickets {
            conflict.reference
        } else {
            conflict.title
        };
        return Err(restore_conflict(format!(
            "{label} now has more than one of the group's tags; review its assignments before restoring the group"
        )));
    }
    Ok(serde_json::to_string(&ids)?)
}

fn restore_conflict(message: impl Into<String>) -> Error {
    Error::TicketTagGroupRestoreConflict(message.into())
}
