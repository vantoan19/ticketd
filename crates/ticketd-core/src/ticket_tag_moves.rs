use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    Error, TicketTagGroup, Workspace, WriteRequest, WriteResult, history, read_scope, tags,
    ticket_tag_groups::{self, TagMembership},
    write_scope,
};

mod undo_guards;
pub(crate) use undo_guards::track_layout_write;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMoveTag {
    pub id: String,
    /// The membership that the caller last saw.
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TicketTagMoveDestination {
    NewGroup { name: String, new_tags: Vec<String> },
    Group { id: String },
    OtherTags,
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
    pub trashed: bool,
    pub candidates: Vec<TicketTagMoveCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTagMovePreview {
    pub basis: String,
    pub destination_name: String,
    pub affected_tickets: usize,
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
    // Retained with the successful write outcome, and read by Undo from that outcome.
    group_id: Option<String>,
    created_group: Option<TicketTagGroup>,
    moved_tags: Vec<TicketTagMoveTag>,
    created_tags: Vec<TicketTagMoveTag>,
    assignments: Vec<SavedAssignment>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    receipt_id: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SavedAssignment {
    ticket_id: String,
    reference: String,
    kept: String,
    removed: Vec<String>,
}

struct Assignment {
    ticket_id: String,
    ticket: TicketTagMoveConflict,
}

struct Plan {
    destination_name: String,
    tags: Vec<TagMembership>,
    assignments: Vec<Assignment>,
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
            .map(|row| (&row.ticket_id, row.ticket.trashed, &row.ticket.candidates))
            .collect();
        let tags: Vec<_> = self.tags.iter().map(|tag| (&tag.id, &tag.name)).collect();
        let reviewed = serde_json::to_vec(&(change, &self.destination_name, tags, assignments))?;
        Ok(format!("{:x}", Sha256::digest(reviewed)))
    }

    fn preview(self, change: &TicketTagMove) -> Result<TicketTagMovePreview, Error> {
        let basis = self.basis(change)?;
        Ok(TicketTagMovePreview {
            basis,
            destination_name: self.destination_name,
            affected_tickets: self.assignments.len(),
            conflicts: self
                .assignments
                .into_iter()
                .map(|row| row.ticket)
                .filter(|ticket| ticket.candidates.len() > 1)
                .collect(),
        })
    }
}

fn plan(connection: &Connection, change: &TicketTagMove) -> Result<Plan, Error> {
    let (destination_name, destination_id) = match &change.destination {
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
            (name.to_owned(), None)
        }
        TicketTagMoveDestination::Group { id } => (
            ticket_tag_groups::group_by_id(connection, id)?
                .ok_or(Error::TicketTagGroupNotFound)?
                .name,
            Some(id.as_str()),
        ),
        TicketTagMoveDestination::OtherTags => ("Other tags".to_owned(), None),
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
            Ok(current)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let tag_ids: BTreeSet<_> = tags.iter().map(|tag| tag.id.as_str()).collect();
    let valid_tag_count = match &change.destination {
        TicketTagMoveDestination::NewGroup { .. } => true,
        TicketTagMoveDestination::Group { .. } => !tag_ids.is_empty(),
        TicketTagMoveDestination::OtherTags => tag_ids.len() == 1,
    };
    if !valid_tag_count || tag_ids.len() != tags.len() {
        return Err(Error::InvalidTicketTagMove);
    }
    let assignments = assignments(connection, &tag_ids, destination_id, &[])?;
    Ok(Plan {
        destination_name,
        tags,
        assignments,
    })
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

/// Read the relevant values on tickets carrying a moving tag, including Trash. For Undo,
/// also consider tickets that used to carry one and now only have a destination value.
fn assignments(
    connection: &Connection,
    tag_ids: &BTreeSet<&str>,
    group_id: Option<&str>,
    previous_tickets: &[&str],
) -> Result<Vec<Assignment>, Error> {
    let mut query = connection.prepare_cached(
        "WITH moving_tags AS (
             SELECT id, tag_name FROM ticket_tag_definitions
             WHERE id IN (SELECT value FROM json_each(?1))
         ), affected AS (
             SELECT ticket_id FROM ticket_tags JOIN moving_tags USING (tag_name)
             UNION SELECT value FROM json_each(?3)
         )
         SELECT ticket.id, ticket.reference, ticket.title, ticket.trashed,
                definition.id, definition.tag_name
         FROM affected JOIN tickets AS ticket ON ticket.id = affected.ticket_id
         JOIN ticket_tags AS assignment ON assignment.ticket_id = ticket.id
         JOIN ticket_tag_definitions AS definition ON definition.tag_name = assignment.tag_name
         WHERE definition.id IN (SELECT id FROM moving_tags) OR definition.group_id = ?2
         ORDER BY ticket.reference, definition.tag_name",
    )?;
    let mut rows = query.query(params![
        serde_json::to_string(tag_ids)?,
        group_id,
        serde_json::to_string(previous_tickets)?,
    ])?;
    let mut assignments: Vec<Assignment> = Vec::new();
    while let Some(row) = rows.next()? {
        let ticket_id: String = row.get(0)?;
        let candidate = TicketTagMoveCandidate {
            id: row.get(4)?,
            name: row.get(5)?,
        };
        if let Some(last) = assignments
            .last_mut()
            .filter(|last| last.ticket_id == ticket_id)
        {
            last.ticket.candidates.push(candidate);
        } else {
            assignments.push(Assignment {
                ticket_id,
                ticket: TicketTagMoveConflict {
                    reference: row.get(1)?,
                    title: row.get(2)?,
                    trashed: row.get(3)?,
                    candidates: vec![candidate],
                },
            });
        }
    }
    Ok(assignments)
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
            TicketTagMoveDestination::Group { id } => (Some(id.clone()), None),
            TicketTagMoveDestination::OtherTags => (None, None),
        };
        // Taxonomy can change the classification of tickets in Trash as well. Review
        // includes them, so restoring a ticket cannot reveal two values in one group.
        for assignment in &assignments {
            if !assignment.removed.is_empty() {
                let kept = tag_by_id(scope, &assignment.kept)?
                    .ok_or(Error::TicketTagMoveMembershipChanged)?;
                for id in &assignment.removed {
                    let removed =
                        tag_by_id(scope, id)?.ok_or(Error::TicketTagMoveMembershipChanged)?;
                    scope.execute(
                        "DELETE FROM ticket_tags WHERE ticket_id = ?1 AND tag_name = ?2",
                        params![assignment.ticket_id, removed.name],
                    )?;
                    history::record(
                        scope,
                        &assignment.ticket_id,
                        "tag",
                        &removed.name,
                        &kept.name,
                        None,
                    )?;
                }
            }
        }
        for tag in &change.tags {
            set_group(scope, &tag.id, group_id.as_deref())?;
        }
        let saved = AppliedTicketTagMove {
            destination_name: plan.destination_name,
            affected_tickets: assignments.len(),
            changed_tickets: assignments
                .iter()
                .filter(|entry| !entry.removed.is_empty())
                .count(),
            group_id,
            created_group,
            moved_tags: change.tags.clone(),
            created_tags,
            assignments,
            receipt_id: uuid::Uuid::new_v4().to_string(),
        };
        undo_guards::register(scope, &saved)?;
        Ok(saved)
    })
}

fn resolve(
    assignments: Vec<Assignment>,
    choices: Vec<TicketTagMoveChoice>,
) -> Result<Vec<SavedAssignment>, Error> {
    let mut by_ticket = BTreeMap::new();
    for choice in choices {
        if by_ticket.insert(choice.reference, choice.tag_id).is_some() {
            return Err(Error::InvalidTicketTagMoveChoices);
        }
    }
    let mut resolved = Vec::with_capacity(assignments.len());
    for Assignment { ticket_id, ticket } in assignments {
        let kept = if ticket.candidates.len() == 1 {
            ticket.candidates[0].id.clone()
        } else {
            by_ticket
                .remove(&ticket.reference)
                .filter(|chosen| {
                    ticket
                        .candidates
                        .iter()
                        .any(|candidate| candidate.id == *chosen)
                })
                .ok_or(Error::InvalidTicketTagMoveChoices)?
        };
        let removed = ticket
            .candidates
            .into_iter()
            .filter_map(|candidate| (candidate.id != kept).then_some(candidate.id))
            .collect();
        resolved.push(SavedAssignment {
            ticket_id,
            reference: ticket.reference,
            kept,
            removed,
        });
    }
    if !by_ticket.is_empty() {
        return Err(Error::InvalidTicketTagMoveChoices);
    }
    Ok(resolved)
}

fn set_group(connection: &Connection, id: &str, group_id: Option<&str>) -> Result<(), Error> {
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
        undo_move(scope, saved)
    })
}

fn undo_move(connection: &Connection, saved: AppliedTicketTagMove) -> Result<(), Error> {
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

    let previous_tickets: Vec<_> = saved
        .assignments
        .iter()
        .map(|row| row.ticket_id.as_str())
        .collect();
    let expected: BTreeMap<_, _> = saved
        .assignments
        .iter()
        .map(|row| (row.ticket_id.as_str(), row))
        .collect();
    let current = assignments(
        connection,
        &tag_ids,
        saved.group_id.as_deref(),
        &previous_tickets,
    )?;
    let mut matched = BTreeSet::new();
    for assignment in &current {
        let expected = expected.get(assignment.ticket_id.as_str());
        if !expected.is_some_and(|row| {
            assignment.ticket.candidates.len() == 1
                && assignment.ticket.candidates[0].id == row.kept
        }) {
            return Err(assignment_changed(&assignment.ticket.reference));
        }
        matched.insert(assignment.ticket_id.as_str());
    }
    for row in &saved.assignments {
        if !matched.contains(row.ticket_id.as_str()) {
            return Err(assignment_changed(&row.reference));
        }
        // A previously empty source group may have received a value while the tag was away.
        for id in std::iter::once(&row.kept).chain(&row.removed) {
            if let Some(Some(source_group)) = moving.get(id.as_str())
                && ticket_tag_groups::selected(connection, &row.ticket_id, source_group)?.is_some()
            {
                return Err(assignment_changed(&row.reference));
            }
            if !moving.contains_key(id.as_str()) {
                tag_by_id(connection, id)?
                    .filter(|tag| tag.group_id == saved.group_id)
                    .ok_or_else(|| assignment_changed(&row.reference))?;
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
        if row.removed.is_empty() {
            continue;
        }
        let kept =
            tag_by_id(connection, &row.kept)?.ok_or_else(|| assignment_changed(&row.reference))?;
        for id in &row.removed {
            let restored =
                tag_by_id(connection, id)?.ok_or_else(|| assignment_changed(&row.reference))?;
            connection.execute(
                "INSERT INTO ticket_tags (ticket_id, tag_name) VALUES (?1, ?2)",
                params![row.ticket_id, restored.name],
            )?;
            history::record(
                connection,
                &row.ticket_id,
                "tag",
                &kept.name,
                &restored.name,
                None,
            )?;
        }
    }
    if let Some(group) = &saved.created_group {
        connection.execute("DELETE FROM ticket_tag_groups WHERE id = ?1", [&group.id])?;
    }
    Ok(())
}

fn assignment_changed(reference: &str) -> Error {
    Error::TicketTagMoveUndoChanged(format!("the tag assignment on {reference} changed"))
}
