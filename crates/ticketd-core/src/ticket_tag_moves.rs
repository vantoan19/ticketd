use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    Error, TagCollection, TicketTagGroup, Workspace, WriteRequest, WriteResult, history,
    read_scope, scoped_tags, tags,
    ticket_tag_groups::{self, TagMembership},
    write_scope,
};

pub(crate) mod undo_guards;
pub(crate) use undo_guards::{migrate_scoped as migrate_scoped_undo_guards, track_layout_write};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMoveTag {
    pub id: String,
    /// The membership that the caller last saw.
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TicketTagMoveDestination {
    NewGroup {
        name: String,
        new_tags: Vec<String>,
    },
    Group {
        id: String,
    },
    OtherTags,
    Scope {
        id: String,
        scope: BTreeSet<TagCollection>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMove {
    pub destination: TicketTagMoveDestination,
    pub tags: Vec<TicketTagMoveTag>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMoveCandidate {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMoveConflict {
    pub reference: String,
    pub title: String,
    #[serde(default)]
    pub collection: TagCollection,
    pub trashed: bool,
    pub candidates: Vec<TicketTagMoveCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMovePreview {
    pub basis: String,
    pub destination_name: String,
    pub affected_tickets: usize,
    pub affected_documents: usize,
    pub affected_files: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope_before: Option<BTreeSet<TagCollection>>,
    pub conflicts: Vec<TicketTagMoveConflict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMoveChoice {
    pub reference: String,
    pub tag_id: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedTicketTagMove {
    pub destination_name: String,
    pub affected_tickets: usize,
    pub changed_tickets: usize,
    #[serde(default)]
    pub affected_documents: usize,
    #[serde(default)]
    pub changed_documents: usize,
    #[serde(default)]
    pub affected_files: usize,
    #[serde(default)]
    pub changed_files: usize,
    // Retained with the successful write outcome, and read by Undo from that outcome.
    group_id: Option<String>,
    created_group: Option<TicketTagGroup>,
    moved_tags: Vec<TicketTagMoveTag>,
    created_tags: Vec<TicketTagMoveTag>,
    assignments: Vec<SavedAssignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope_change: Option<ScopeChange>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    group_scopes: BTreeMap<String, BTreeSet<TagCollection>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    receipt_id: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ScopeChange {
    previous: BTreeSet<TagCollection>,
    next: BTreeSet<TagCollection>,
    members: BTreeSet<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SavedAssignment {
    #[serde(rename = "ticket_id")]
    item_id: String,
    #[serde(default)]
    collection: TagCollection,
    reference: String,
    kept: String,
    removed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retained: Vec<String>,
}

struct Assignment {
    item_id: String,
    item: TicketTagMoveConflict,
    enforce: bool,
}

struct Plan {
    destination_name: String,
    tags: Vec<TagMembership>,
    assignments: Vec<Assignment>,
    scope_change: Option<ScopeChange>,
    group_scopes: BTreeMap<String, BTreeSet<TagCollection>>,
}

impl Workspace {
    /// Count distinct tickets and show the choices needed before changing tag membership.
    pub fn preview_ticket_tag_move(
        &self,
        change: &TicketTagMove,
    ) -> Result<TicketTagMovePreview, Error> {
        read_scope::run(&self.connection, |connection| {
            plan(connection, change)?.preview(change)
        })
    }
}

impl Plan {
    fn basis(&self, change: &TicketTagMove) -> Result<String, Error> {
        // Ignore changes outside this review, including a ticket's title and ordinary tags.
        let assignments: Vec<_> = self
            .assignments
            .iter()
            .map(|row| {
                (
                    &row.item_id,
                    row.item.collection,
                    row.item.trashed,
                    &row.item.candidates,
                )
            })
            .collect();
        let tags: Vec<_> = self.tags.iter().map(|tag| (&tag.id, &tag.name)).collect();
        let reviewed = serde_json::to_vec(&(
            change,
            &self.destination_name,
            tags,
            assignments,
            &self.scope_change,
            &self.group_scopes,
        ))?;
        Ok(format!("{:x}", Sha256::digest(reviewed)))
    }

    fn preview(self, change: &TicketTagMove) -> Result<TicketTagMovePreview, Error> {
        let basis = self.basis(change)?;
        Ok(TicketTagMovePreview {
            basis,
            affected_tickets: self.count(TagCollection::Tickets),
            affected_documents: self.count(TagCollection::Documents),
            affected_files: self.count(TagCollection::Files),
            destination_name: self.destination_name,
            scope_before: self.scope_change.map(|change| change.previous),
            conflicts: self
                .assignments
                .into_iter()
                .filter(|row| row.enforce && row.item.candidates.len() > 1)
                .map(|row| row.item)
                .collect(),
        })
    }
    fn count(&self, collection: TagCollection) -> usize {
        self.assignments
            .iter()
            .filter(|row| row.item.collection == collection)
            .count()
    }
}

fn plan(connection: &Connection, change: &TicketTagMove) -> Result<Plan, Error> {
    let mut scope_change = None;
    let mut group_scopes = BTreeMap::new();
    let (destination_name, destination_id, destination_scope) = match &change.destination {
        TicketTagMoveDestination::NewGroup { name, new_tags } => {
            let name = ticket_tag_groups::validate_group_name(name)?;
            let taken: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM ticket_tag_groups WHERE name_key = ?1)",
                [name.to_lowercase()],
                |row| row.get(0),
            )?;
            if taken {
                return Err(Error::TicketTagGroupNameTaken(name.to_owned()));
            }
            validate_new_tags(connection, new_tags)?;
            (name.to_owned(), None, TagCollection::default_scope())
        }
        TicketTagMoveDestination::Group { id } | TicketTagMoveDestination::Scope { id, .. } => {
            let group = ticket_tag_groups::group_by_id(connection, id)?
                .ok_or(Error::TicketTagGroupNotFound)?;
            group_scopes.insert(id.clone(), group.scope.clone());
            if let TicketTagMoveDestination::Scope { scope, .. } = &change.destination {
                scope_change = Some(ScopeChange {
                    previous: group.scope,
                    next: scope.clone(),
                    members: group_members(connection, id)?,
                });
                (group.name, Some(id.as_str()), scope.clone())
            } else {
                (group.name, Some(id.as_str()), group.scope)
            }
        }
        TicketTagMoveDestination::OtherTags => ("Other tags".to_owned(), None, BTreeSet::new()),
    };
    let tags = change
        .tags
        .iter()
        .map(|tag| {
            let current = tag_by_id(connection, &tag.id)?
                .filter(|current| current.group_id == tag.group_id)
                .ok_or(Error::TicketTagMoveMembershipChanged)?;
            let same_destination = match &change.destination {
                TicketTagMoveDestination::NewGroup { .. } => false,
                _ => current.group_id.as_deref() == destination_id,
            };
            if same_destination {
                return Err(Error::InvalidTicketTagMove);
            }
            if let Some(id) = &current.group_id {
                let group = ticket_tag_groups::group_by_id(connection, id)?
                    .ok_or(Error::TicketTagGroupNotFound)?;
                group_scopes.insert(id.clone(), group.scope);
            }
            Ok(current)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let tag_ids: BTreeSet<_> = tags.iter().map(|tag| tag.id.as_str()).collect();
    let valid_tag_count = match &change.destination {
        TicketTagMoveDestination::NewGroup { .. } => true,
        TicketTagMoveDestination::Group { .. } => !tag_ids.is_empty(),
        TicketTagMoveDestination::OtherTags => tag_ids.len() == 1,
        TicketTagMoveDestination::Scope { .. } => tag_ids.is_empty(),
    };
    if !valid_tag_count || tag_ids.len() != tags.len() {
        return Err(Error::InvalidTicketTagMove);
    }
    let mut affected = Vec::new();
    for collection in TagCollection::ALL {
        let enforce = destination_scope.contains(&collection);
        let (ids, group_id) = if let Some(scope) = &scope_change {
            if scope.previous.contains(&collection) == enforce {
                continue;
            }
            (
                scope.members.iter().map(String::as_str).collect(),
                destination_id,
            )
        } else {
            if !enforce
                && !group_scopes
                    .values()
                    .any(|scope| scope.contains(&collection))
                && collection != TagCollection::Tickets
            {
                continue;
            }
            (tag_ids.clone(), destination_id.filter(|_| enforce))
        };
        affected.extend(assignments(
            connection,
            collection,
            &ids,
            group_id,
            &[],
            enforce,
        )?);
    }
    Ok(Plan {
        destination_name,
        tags,
        assignments: affected,
        scope_change,
        group_scopes,
    })
}

fn group_members(connection: &Connection, id: &str) -> Result<BTreeSet<String>, Error> {
    Ok(connection
        .prepare_cached("SELECT id FROM ticket_tag_definitions WHERE group_id = ?1")?
        .query_map([id], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn validate_new_tags(connection: &Connection, new_tags: &[String]) -> Result<(), Error> {
    let mut names = BTreeSet::new();
    for name in new_tags {
        let name = tags::normalize_new(name)?;
        let taken: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM tags WHERE name = ?1)",
            [&name],
            |row| row.get(0),
        )?;
        if taken || !names.insert(name.clone()) {
            return Err(Error::TicketTagNameTaken(name));
        }
    }
    Ok(())
}

fn tag_by_id(connection: &Connection, id: &str) -> Result<Option<TagMembership>, Error> {
    Ok(connection
        .prepare_cached("SELECT id, tag_name, group_id FROM ticket_tag_definitions WHERE id = ?1")?
        .query_row([id], ticket_tag_groups::membership_from_row)
        .optional()?)
}

/// Read the relevant values on affected items, including Trash and quarantine.
fn assignments(
    connection: &Connection,
    collection: TagCollection,
    tag_ids: &BTreeSet<&str>,
    group_id: Option<&str>,
    previous_items: &[&str],
    enforce: bool,
) -> Result<Vec<Assignment>, Error> {
    let (table, key) = collection.assignments();
    let (records, reference, title, retained) = match collection {
        TagCollection::Tickets => ("tickets", "item.reference", "item.title", "item.trashed"),
        TagCollection::Documents => (
            "documents",
            "'document:' || item.id",
            "COALESCE(NULLIF(trim(item.title), ''), 'Untitled document')",
            "item.trashed",
        ),
        TagCollection::Files => (
            "attachments",
            "'file:' || item.id",
            "item.display_name",
            "item.quarantined",
        ),
    };
    let mut query = connection.prepare_cached(&format!(
        "WITH moving_tags AS (
             SELECT id, tag_name FROM ticket_tag_definitions
             WHERE id IN (SELECT value FROM json_each(?1))
         ), affected AS (
             SELECT {key} AS id FROM {table} JOIN moving_tags USING (tag_name)
             UNION SELECT value FROM json_each(?3)
         )
         SELECT item.id, {reference}, {title}, {retained}, definition.id, definition.tag_name
         FROM affected JOIN {records} AS item ON item.id = affected.id
         JOIN {table} AS assignment ON assignment.{key} = item.id
         JOIN ticket_tag_definitions AS definition ON definition.tag_name = assignment.tag_name
         WHERE definition.id IN (SELECT id FROM moving_tags) OR definition.group_id = ?2
         ORDER BY 2, definition.tag_name",
    ))?;
    let mut rows = query.query(params![
        serde_json::to_string(tag_ids)?,
        group_id,
        serde_json::to_string(previous_items)?,
    ])?;
    let mut assignments: Vec<Assignment> = Vec::new();
    while let Some(row) = rows.next()? {
        let item_id: String = row.get(0)?;
        let candidate = TicketTagMoveCandidate {
            id: row.get(4)?,
            name: row.get(5)?,
        };
        if let Some(last) = assignments
            .last_mut()
            .filter(|last| last.item_id == item_id)
        {
            last.item.candidates.push(candidate);
        } else {
            assignments.push(Assignment {
                item_id,
                item: TicketTagMoveConflict {
                    reference: row.get(1)?,
                    title: row.get(2)?,
                    collection,
                    trashed: row.get(3)?,
                    candidates: vec![candidate],
                },
                enforce,
            });
        }
    }
    Ok(assignments)
}

pub(crate) fn first_overlap(
    connection: &Connection,
    tag_ids: &BTreeSet<&str>,
    scope: &BTreeSet<TagCollection>,
) -> Result<Option<TicketTagMoveConflict>, Error> {
    for &collection in scope {
        if let Some(assignment) = assignments(connection, collection, tag_ids, None, &[], true)?
            .into_iter()
            .find(|row| row.item.candidates.len() > 1)
        {
            return Ok(Some(assignment.item));
        }
    }
    Ok(None)
}

pub(crate) fn apply(
    connection: &Connection,
    change: &TicketTagMove,
    basis: &str,
    choices: Vec<TicketTagMoveChoice>,
) -> Result<AppliedTicketTagMove, Error> {
    write_scope::run(connection, |scope| {
        let plan = plan(scope, change)?;
        if plan.basis(change)? != basis {
            return Err(Error::TicketTagMoveReviewChanged);
        }
        let assignments = resolve(plan.assignments, choices)?;
        let mut created_tags = Vec::new();
        let (group_id, created_group) = match &change.destination {
            TicketTagMoveDestination::NewGroup { new_tags, .. } => {
                let group = ticket_tag_groups::insert_group(scope, &plan.destination_name)?;
                for name in new_tags {
                    let tag = ticket_tag_groups::create_tag(
                        scope,
                        &group.id,
                        &tags::normalize_new(name)?,
                    )?;
                    created_tags.push(TicketTagMoveTag {
                        id: tag.id,
                        group_id: None,
                    });
                }
                (Some(group.id.clone()), Some(group))
            }
            TicketTagMoveDestination::Group { id } | TicketTagMoveDestination::Scope { id, .. } => {
                (Some(id.clone()), None)
            }
            TicketTagMoveDestination::OtherTags => (None, None),
        };
        for assignment in &assignments {
            save_assignments(scope, assignment, false)?;
        }
        if let (Some(group_id), Some(change)) = (&group_id, &plan.scope_change) {
            set_scope(scope, group_id, &change.next)?;
        }
        for tag in &change.tags {
            set_group(scope, &tag.id, group_id.as_deref())?;
        }
        let count = |collection, changed: bool| {
            assignments
                .iter()
                .filter(|row| row.collection == collection && (!changed || !row.removed.is_empty()))
                .count()
        };
        let saved = AppliedTicketTagMove {
            destination_name: plan.destination_name,
            affected_tickets: count(TagCollection::Tickets, false),
            changed_tickets: count(TagCollection::Tickets, true),
            affected_documents: count(TagCollection::Documents, false),
            changed_documents: count(TagCollection::Documents, true),
            affected_files: count(TagCollection::Files, false),
            changed_files: count(TagCollection::Files, true),
            group_id,
            created_group,
            moved_tags: change.tags.clone(),
            created_tags,
            assignments,
            scope_change: plan.scope_change,
            group_scopes: plan.group_scopes,
            receipt_id: uuid::Uuid::new_v4().to_string(),
        };
        if saved.scope_change.is_none() {
            undo_guards::register(scope, &saved)?;
        }
        undo_guards::register_scoped(scope, &saved)?;
        Ok(saved)
    })
}

fn save_assignments(
    connection: &Connection,
    row: &SavedAssignment,
    restore: bool,
) -> Result<(), Error> {
    if row.removed.is_empty() {
        return Ok(());
    }
    let kept = tag_by_id(connection, &row.kept)?.ok_or(Error::TicketTagMoveMembershipChanged)?;
    for id in &row.removed {
        let tag = tag_by_id(connection, id)?.ok_or(Error::TicketTagMoveMembershipChanged)?;
        scoped_tags::set_assignment(connection, row.collection, &row.item_id, &tag.name, restore)?;
        if row.collection == TagCollection::Tickets {
            let (from, to) = if restore {
                (&kept.name, &tag.name)
            } else {
                (&tag.name, &kept.name)
            };
            history::record(connection, &row.item_id, "tag", from, to, None)?;
        }
    }
    Ok(())
}

fn resolve(
    assignments: Vec<Assignment>,
    choices: Vec<TicketTagMoveChoice>,
) -> Result<Vec<SavedAssignment>, Error> {
    let mut by_item = BTreeMap::new();
    for choice in choices {
        if by_item.insert(choice.reference, choice.tag_id).is_some() {
            return Err(Error::InvalidTicketTagMoveChoices);
        }
    }
    let mut resolved = Vec::with_capacity(assignments.len());
    for Assignment {
        item_id,
        item,
        enforce,
    } in assignments
    {
        let kept = if !enforce || item.candidates.len() == 1 {
            item.candidates[0].id.clone()
        } else {
            by_item
                .remove(&item.reference)
                .filter(|chosen| {
                    item.candidates
                        .iter()
                        .any(|candidate| candidate.id == *chosen)
                })
                .ok_or(Error::InvalidTicketTagMoveChoices)?
        };
        let rest: Vec<_> = item
            .candidates
            .into_iter()
            .filter_map(|candidate| (candidate.id != kept).then_some(candidate.id))
            .collect();
        let (removed, retained) = if enforce {
            (rest, Vec::new())
        } else {
            (Vec::new(), rest)
        };
        resolved.push(SavedAssignment {
            item_id,
            collection: item.collection,
            reference: item.reference,
            kept,
            removed,
            retained,
        });
    }
    if !by_item.is_empty() {
        return Err(Error::InvalidTicketTagMoveChoices);
    }
    Ok(resolved)
}

fn set_scope(
    connection: &Connection,
    group_id: &str,
    scope: &BTreeSet<TagCollection>,
) -> Result<(), Error> {
    connection.execute(
        "UPDATE ticket_tag_groups SET scope = ?1 WHERE id = ?2",
        params![scoped_tags::scope_mask(scope), group_id],
    )?;
    Ok(())
}

pub(crate) fn set_group(
    connection: &Connection,
    id: &str,
    group_id: Option<&str>,
) -> Result<(), Error> {
    connection
        .prepare_cached("UPDATE ticket_tag_definitions SET group_id = ?1 WHERE id = ?2")?
        .execute(params![group_id, id])?;
    Ok(())
}

// request_outcomes retains the canonical WriteRequest JSON, with the operation first.
// Index only these small receipts, which let a new Undo detect an earlier successful one.
const UNDO_REQUEST_FILTER: &str = r#"request GLOB '{"operation":"undo_ticket_tag_move",*'"#;

pub(crate) fn migrate_undo_receipts(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(&format!(
        "CREATE INDEX IF NOT EXISTS ticket_tag_move_undo_receipts ON request_outcomes (request)
         WHERE {UNDO_REQUEST_FILTER};"
    ))?;
    undo_guards::migrate(connection)
}

pub(crate) fn undo(connection: &Connection, move_request_id: &str) -> Result<(), Error> {
    write_scope::run(connection, |scope| {
        let outcome: Option<String> = scope
            .query_row(
                "SELECT outcome FROM request_outcomes WHERE id = ?1",
                [move_request_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(WriteResult::TicketTagMove(saved)) =
            outcome.as_deref().map(serde_json::from_str).transpose()?
        else {
            return Err(Error::TicketTagMoveUndoChanged(
                "the original move is missing".into(),
            ));
        };
        // Workspace::write has already handled replay of the same request ID. It holds
        // the write lock until both the restoration and its successful receipt commit.
        let request = serde_json::to_string(&WriteRequest::UndoTicketTagMove {
            move_request_id: move_request_id.to_owned(),
        })?;
        let undone = scope.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM request_outcomes WHERE request = ?1
                 AND {UNDO_REQUEST_FILTER})"
            ),
            [request],
            |row| row.get::<_, bool>(0),
        )?;
        if undone {
            return Err(Error::TicketTagMoveUndoChanged(
                "the original move was already undone".into(),
            ));
        }
        if let Some(row) = undo_guards::changed_scoped_assignment(scope, &saved)? {
            return Err(saved_assignment_changed(scope, row)?);
        }
        // Retire these guards in the same transaction as the restore.
        undo_guards::forget_scoped(scope, &saved.receipt_id)?;
        undo_move(scope, saved)
    })
}

fn undo_move(connection: &Connection, mut saved: AppliedTicketTagMove) -> Result<(), Error> {
    if let (Some(group_id), Some(change)) = (&saved.group_id, &saved.scope_change) {
        return undo_scope(connection, group_id, change, &saved.assignments);
    }
    if saved.group_scopes.is_empty() {
        // Before format 117, the move only reviewed Tickets even if other
        // collections carried both values. Protect its former groups from Undo
        // reopening that overlap after someone expands their scope.
        let groups = saved.group_id.iter().chain(
            saved
                .moved_tags
                .iter()
                .filter_map(|tag| tag.group_id.as_ref()),
        );
        saved
            .group_scopes
            .extend(groups.map(|id| (id.clone(), TagCollection::default_scope())));
    }
    for (id, expected) in &saved.group_scopes {
        if !ticket_tag_groups::group_by_id(connection, id)?
            .is_some_and(|group| group.scope == *expected)
        {
            return Err(Error::TicketTagMoveUndoChanged(
                "an affected group's scope changed".into(),
            ));
        }
    }
    let tags = saved.moved_tags.iter().chain(&saved.created_tags);
    let mut moving = BTreeMap::new();
    for tag in tags {
        tag_by_id(connection, &tag.id)?
            .filter(|current| current.group_id == saved.group_id)
            .ok_or_else(|| Error::TicketTagMoveUndoChanged("a moved tag changed groups".into()))?;
        if let Some(group_id) = &tag.group_id
            && ticket_tag_groups::group_by_id(connection, group_id)?.is_none()
        {
            return Err(Error::TicketTagMoveUndoChanged(
                "a previous group was removed".into(),
            ));
        }
        moving.insert(tag.id.as_str(), tag.group_id.as_deref());
    }

    let tag_ids: BTreeSet<_> = moving.keys().copied().collect();
    if let Some(group) = &saved.created_group {
        let members: BTreeSet<String> = connection
            .prepare_cached("SELECT id FROM ticket_tag_definitions WHERE group_id = ?1")?
            .query_map([&group.id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        if ticket_tag_groups::group_by_id(connection, &group.id)?.as_ref() != Some(group)
            || !members
                .iter()
                .map(String::as_str)
                .eq(tag_ids.iter().copied())
        {
            return Err(Error::TicketTagMoveUndoChanged(
                "the new group has been edited".into(),
            ));
        }
    }

    for collection in TagCollection::ALL {
        let destination_applies = saved.group_id.as_ref().is_some_and(|id| {
            saved
                .created_group
                .as_ref()
                .is_some_and(|group| group.applies_to(collection))
                || saved
                    .group_scopes
                    .get(id)
                    .map_or(collection == TagCollection::Tickets, |scope| {
                        scope.contains(&collection)
                    })
        });
        let source_applies = saved
            .group_scopes
            .values()
            .any(|scope| scope.contains(&collection));
        if !destination_applies && !source_applies && collection != TagCollection::Tickets {
            continue;
        }
        let previous: Vec<_> = saved
            .assignments
            .iter()
            .filter(|row| row.collection == collection)
            .collect();
        let previous_ids: Vec<_> = previous.iter().map(|row| row.item_id.as_str()).collect();
        let current = assignments(
            connection,
            collection,
            &tag_ids,
            saved.group_id.as_deref().filter(|_| destination_applies),
            &previous_ids,
            destination_applies,
        )?;
        let expected: BTreeMap<_, _> = previous
            .iter()
            .map(|row| (row.item_id.as_str(), *row))
            .collect();
        let mut matched = BTreeSet::new();
        for assignment in &current {
            let values: BTreeSet<_> = assignment
                .item
                .candidates
                .iter()
                .map(|tag| tag.id.as_str())
                .collect();
            if !expected
                .get(assignment.item_id.as_str())
                .is_some_and(|row| {
                    values.len() == 1 + row.retained.len()
                        && values.contains(row.kept.as_str())
                        && row.retained.iter().all(|id| values.contains(id.as_str()))
                })
            {
                return Err(assignment_changed(&assignment.item));
            }
            matched.insert(assignment.item_id.as_str());
        }
        for row in previous {
            if !matched.contains(row.item_id.as_str()) {
                return Err(saved_assignment_changed(connection, row)?);
            }
            // A previously empty source group may have received a value while the tag was away.
            for id in std::iter::once(&row.kept)
                .chain(&row.removed)
                .chain(&row.retained)
            {
                if let Some(Some(source_group)) = moving.get(id.as_str())
                    && scoped_tags::selected(connection, collection, &row.item_id, source_group)?
                        .is_some()
                {
                    return Err(saved_assignment_changed(connection, row)?);
                }
                if !moving.contains_key(id.as_str())
                    && !tag_by_id(connection, id)?.is_some_and(|tag| tag.group_id == saved.group_id)
                {
                    return Err(saved_assignment_changed(connection, row)?);
                }
            }
        }
    }

    // An originally empty group has no tag memberships to guard. Its group
    // identity, properties and membership were checked above.
    if saved.created_group.is_none() || !moving.is_empty() {
        undo_guards::require_current(connection, &saved.receipt_id)?;
    }
    for (id, group_id) in &moving {
        set_group(connection, id, *group_id)?;
    }
    for row in &saved.assignments {
        save_assignments(connection, row, true)?;
    }
    if let Some(group) = &saved.created_group {
        connection.execute("DELETE FROM ticket_tag_groups WHERE id = ?1", [&group.id])?;
    }
    Ok(())
}

fn undo_scope(
    connection: &Connection,
    group_id: &str,
    change: &ScopeChange,
    previous: &[SavedAssignment],
) -> Result<(), Error> {
    let group = ticket_tag_groups::group_by_id(connection, group_id)?
        .ok_or_else(|| Error::TicketTagMoveUndoChanged("the group was removed".into()))?;
    if group.scope != change.next || group_members(connection, group_id)? != change.members {
        return Err(Error::TicketTagMoveUndoChanged(
            "the group's scope or membership changed".into(),
        ));
    }
    let reinstated: BTreeSet<_> = change.previous.difference(&change.next).copied().collect();
    let member_ids = change.members.iter().map(String::as_str).collect();
    if let Some(item) = first_overlap(connection, &member_ids, &reinstated)? {
        return Err(assignment_changed(&item));
    }
    for row in previous.iter().filter(|row| !row.removed.is_empty()) {
        let current = scoped_tags::selected(connection, row.collection, &row.item_id, group_id)?;
        if !current.is_some_and(|tag| tag.id == row.kept) {
            return Err(saved_assignment_changed(connection, row)?);
        }
    }
    set_scope(connection, group_id, &change.previous)?;
    for row in previous {
        save_assignments(connection, row, true)?;
    }
    Ok(())
}

fn assignment_changed(item: &TicketTagMoveConflict) -> Error {
    let label = if item.collection == TagCollection::Tickets {
        &item.reference
    } else {
        &item.title
    };
    Error::TicketTagMoveUndoChanged(format!("the tag assignment on {label} changed"))
}

/// Look up the item's current display name even if all its reviewed tags have been cleared.
fn saved_assignment_changed(
    connection: &Connection,
    row: &SavedAssignment,
) -> Result<Error, Error> {
    let label: Option<String> = match row.collection {
        TagCollection::Tickets => Some(row.reference.clone()),
        TagCollection::Documents => connection.query_row(
            "SELECT COALESCE(NULLIF(trim(title), ''), 'Untitled document') FROM documents WHERE id = ?1",
            [&row.item_id], |row| row.get(0),
        ).optional()?,
        TagCollection::Files => connection.query_row(
            "SELECT display_name FROM attachments WHERE id = ?1",
            [&row.item_id], |row| row.get(0),
        ).optional()?,
    };
    let label = label.as_deref().unwrap_or(&row.reference);
    Ok(Error::TicketTagMoveUndoChanged(format!(
        "the tag assignment on {label} changed"
    )))
}
