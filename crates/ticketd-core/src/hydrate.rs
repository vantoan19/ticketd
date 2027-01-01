//! What a list shows about its tickets beyond their own rows, read for the whole page at
//! once: each relationship is one query over the page's ticket ids, not one per ticket.
//!
//! The ids go in as one JSON array (`json_each`), so every statement has fixed text and
//! stays in the connection's statement cache however long the page is.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use rusqlite::{Connection, OptionalExtension};

use crate::activities::{LatestUpdate, ReportedUpdate, UpdateBrief};
use crate::hierarchy::RelatedTicket;
use crate::relationships::Prerequisite;
use crate::search::{BoardCardImage, PrerequisiteCounts, SourcePill, TicketRow};
use crate::source::{self, Ownership, StateCategory};
use crate::{Error, Status, Ticket};

/// O(1) presence snapshot of auxiliary ticket tables, read once per page or single-ticket
/// query so empty tables skip both correlated SQL expressions and batch hydration queries.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TablePresence {
    pub(crate) project_statuses: bool,
    pub(crate) ticket_field_values: bool,
    pub(crate) ticket_parents: bool,
    pub(crate) duplicate_tickets: bool,
    pub(crate) dependencies: bool,
    pub(crate) external_identities: bool,
    pub(crate) external_ownership: bool,
    pub(crate) publication_attempts: bool,
    pub(crate) ticket_tags: bool,
    pub(crate) ticket_attachments: bool,
    pub(crate) activities: bool,
    pub(crate) ticket_types: bool,
}

impl TablePresence {
    pub(crate) fn probe(connection: &Connection) -> Result<Self, Error> {
        Ok(connection
            .prepare_cached(&format!(
                "SELECT EXISTS(SELECT 1 FROM project_statuses WHERE project_id IS NOT char(1))
                       OR EXISTS(SELECT 1 FROM tickets WHERE project_status_id = '{}'),
                        EXISTS(SELECT 1 FROM ticket_field_values),
                        EXISTS(SELECT 1 FROM ticket_parents),
                        EXISTS(SELECT 1 FROM duplicate_tickets),
                        EXISTS(SELECT 1 FROM dependencies),
                        EXISTS(SELECT 1 FROM external_identities),
                        EXISTS(SELECT 1 FROM external_ownership),
                        EXISTS(SELECT 1 FROM publication_attempts),
                        EXISTS(SELECT 1 FROM ticket_tags),
                        EXISTS(SELECT 1 FROM ticket_attachments),
                        EXISTS(SELECT 1 FROM activities),
                        EXISTS(SELECT 1 FROM ticket_types WHERE trashed = 0)",
                crate::statuses::NEEDS_INFO_STATUS_ID
            ))?
            .query_row([], |row| {
                Ok(Self {
                    project_statuses: row.get(0)?,
                    ticket_field_values: row.get(1)?,
                    ticket_parents: row.get(2)?,
                    duplicate_tickets: row.get(3)?,
                    dependencies: row.get(4)?,
                    external_identities: row.get(5)?,
                    external_ownership: row.get(6)?,
                    publication_attempts: row.get(7)?,
                    ticket_tags: row.get(8)?,
                    ticket_attachments: row.get(9)?,
                    activities: row.get(10)?,
                    ticket_types: row.get(11)?,
                })
            })?)
    }

    fn any_row_hydration(self) -> bool {
        self.ticket_tags
            || self.dependencies
            || self.ticket_parents
            || self.duplicate_tickets
            || self.activities
            || self.ticket_attachments
            || self.publication_attempts
            || (self.external_identities && self.external_ownership)
    }

    fn any_ticket_relations(self) -> bool {
        self.ticket_tags
            || self.ticket_field_values
            || self.dependencies
            || self.ticket_parents
            || self.duplicate_tickets
    }
}

/// The ids of a page, as the JSON array the statements below read.
pub(crate) struct Ids(String);

impl Ids {
    pub(crate) fn of<'a>(ids: impl IntoIterator<Item = &'a str>) -> Result<Self, Error> {
        Ok(Self(serde_json::to_string(
            &ids.into_iter().collect::<Vec<_>>(),
        )?))
    }
}

/// Rows of `sql`, which selects a ticket id first, grouped by that id in the order read.
fn grouped<T>(
    connection: &Connection,
    sql: &str,
    ids: &Ids,
    row: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<HashMap<String, Vec<T>>, Error> {
    let mut statement = connection.prepare_cached(sql)?;
    let mut rows = statement.query([&ids.0])?;
    let mut grouped: HashMap<String, Vec<T>> = HashMap::new();
    while let Some(found) = rows.next()? {
        grouped.entry(found.get(0)?).or_default().push(row(found)?);
    }
    Ok(grouped)
}

fn status_at(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Status> {
    row.get::<_, String>(index)?.parse().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

fn tags(connection: &Connection, ids: &Ids) -> Result<HashMap<String, Vec<String>>, Error> {
    grouped(
        connection,
        "SELECT ticket_id, tag_name FROM ticket_tags WHERE ticket_id IN (SELECT value FROM json_each(?1)) ORDER BY ticket_id, tag_name",
        ids,
        |row| row.get(1),
    )
}

/// Each ticket's blockers, by ticket number.
fn prerequisites(
    connection: &Connection,
    ids: &Ids,
    has_project_statuses: bool,
) -> Result<HashMap<String, Vec<Prerequisite>>, Error> {
    let (project_col, status_col) = if has_project_statuses {
        ("t.project_id", "t.project_status_id")
    } else {
        ("NULL", "NULL")
    };
    let mut statement = connection.prepare_cached(&format!(
        "SELECT d.dependent_id, t.reference, t.title, t.status, t.trashed, {project_col}, {status_col} \
           FROM dependencies d JOIN tickets t ON t.id = d.blocker_id \
          WHERE d.dependent_id IN (SELECT value FROM json_each(?1)) ORDER BY t.number"
    ))?;
    let mut raw: Vec<(String, Prerequisite, Option<String>, Option<String>)> = statement
        .query_map([&ids.0], |row| {
            let status = status_at(row, 3)?;
            Ok((
                row.get(0)?,
                Prerequisite {
                    reference: row.get(1)?,
                    title: row.get(2)?,
                    trashed: row.get(4)?,
                    unresolved: crate::readiness::unresolved(status),
                    status,
                    project_status: None,
                },
                row.get(5)?,
                row.get(6)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    drop(statement);
    if has_project_statuses && !raw.is_empty() {
        let keys: Vec<_> = raw
            .iter()
            .map(|(_, blocker, project_id, stored)| {
                (project_id.as_deref(), blocker.status, stored.as_deref())
            })
            .collect();
        let refs = crate::statuses::hydrate_refs(connection, &keys)?;
        for ((_, blocker, _, _), status_ref) in raw.iter_mut().zip(refs) {
            blocker.project_status = status_ref;
        }
    }
    let mut grouped: HashMap<String, Vec<Prerequisite>> = HashMap::new();
    for (dependent_id, blocker, _, _) in raw {
        grouped.entry(dependent_id).or_default().push(blocker);
    }
    Ok(grouped)
}

fn related(row: &rusqlite::Row<'_>) -> rusqlite::Result<RelatedTicket> {
    Ok(RelatedTicket {
        reference: row.get(1)?,
        title: row.get(2)?,
        trashed: row.get(3)?,
    })
}

fn parents(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, Vec<RelatedTicket>>, Error> {
    grouped(
        connection,
        "SELECT p.child_id, t.reference, t.title, t.trashed FROM ticket_parents p JOIN tickets t ON t.id = p.parent_id
          WHERE p.child_id IN (SELECT value FROM json_each(?1))",
        ids,
        related,
    )
}

type ParentsAndChildren = (
    HashMap<String, RelatedTicket>,
    HashMap<String, Vec<RelatedTicket>>,
);

fn parents_and_children(connection: &Connection, ids: &Ids) -> Result<ParentsAndChildren, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT 0 AS is_child, p.child_id AS ticket_id, t.reference, t.title, t.trashed, t.number
           FROM ticket_parents p JOIN tickets t ON t.id = p.parent_id
          WHERE p.child_id IN (SELECT value FROM json_each(?1))
         UNION ALL
         SELECT 1 AS is_child, p.parent_id AS ticket_id, t.reference, t.title, t.trashed, t.number
           FROM ticket_parents p JOIN tickets t ON t.id = p.child_id
          WHERE p.parent_id IN (SELECT value FROM json_each(?1))
         ORDER BY is_child, number",
    )?;
    let mut rows = statement.query([&ids.0])?;
    let mut parents: HashMap<String, RelatedTicket> = HashMap::new();
    let mut children: HashMap<String, Vec<RelatedTicket>> = HashMap::new();
    while let Some(found) = rows.next()? {
        let is_child: i64 = found.get(0)?;
        let ticket_id: String = found.get(1)?;
        let item = RelatedTicket {
            reference: found.get(2)?,
            title: found.get(3)?,
            trashed: found.get(4)?,
        };
        if is_child == 0 {
            parents.entry(ticket_id).or_insert(item);
        } else {
            children.entry(ticket_id).or_default().push(item);
        }
    }
    Ok((parents, children))
}

/// The ticket each duplicate duplicates: its id and its reference.
fn duplicate_of(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, Vec<(String, String)>>, Error> {
    grouped(
        connection,
        "SELECT d.source_id, d.canonical_id, t.reference FROM duplicate_tickets d JOIN tickets t ON t.id = d.canonical_id
          WHERE d.source_id IN (SELECT value FROM json_each(?1))",
        ids,
        |row| Ok((row.get(1)?, row.get(2)?)),
    )
}

type DuplicateLinks = (
    HashMap<String, (String, String)>,
    HashMap<String, Vec<String>>,
);

fn duplicate_links(connection: &Connection, ids: &Ids) -> Result<DuplicateLinks, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT 0 AS is_dup, d.source_id AS ticket_id, d.canonical_id, t.reference, t.number
           FROM duplicate_tickets d JOIN tickets t ON t.id = d.canonical_id
          WHERE d.source_id IN (SELECT value FROM json_each(?1))
         UNION ALL
         SELECT 1 AS is_dup, d.canonical_id AS ticket_id, NULL, t.reference, t.number
           FROM duplicate_tickets d JOIN tickets t ON t.id = d.source_id
          WHERE d.canonical_id IN (SELECT value FROM json_each(?1))
         ORDER BY is_dup, number",
    )?;
    let mut rows = statement.query([&ids.0])?;
    let mut duplicate_of: HashMap<String, (String, String)> = HashMap::new();
    let mut duplicates: HashMap<String, Vec<String>> = HashMap::new();
    while let Some(found) = rows.next()? {
        let is_dup: i64 = found.get(0)?;
        let ticket_id: String = found.get(1)?;
        let reference: String = found.get(3)?;
        if is_dup == 0 {
            let canonical_id: String = found.get(2)?;
            duplicate_of
                .entry(ticket_id)
                .or_insert((canonical_id, reference));
        } else {
            duplicates.entry(ticket_id).or_default().push(reference);
        }
    }
    Ok((duplicate_of, duplicates))
}

/// The tickets of the page that have the record a query looks for.
fn having(connection: &Connection, sql: &str, ids: &Ids) -> Result<HashSet<String>, Error> {
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement
        .query_map([&ids.0], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

const PUBLISHING_TICKETS: &str = "SELECT DISTINCT ticket_id FROM publication_attempts WHERE status IN ('in_flight', 'unresolved') AND ticket_id IN (SELECT value FROM json_each(?1))";

/// The latest Activity of each ticket for the Plan overview.
pub(crate) fn latest_updates(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, Vec<LatestUpdate>>, Error> {
    updates(connection, ids, "")
}

/// The latest progress-eligible Activity of each ticket (matching `activities::latest`).
pub(crate) fn latest_eligible_updates(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, Vec<LatestUpdate>>, Error> {
    updates(connection, ids, crate::activities::PROGRESS_ELIGIBILITY)
}

fn updates(
    connection: &Connection,
    ids: &Ids,
    eligibility: &str,
) -> Result<HashMap<String, Vec<LatestUpdate>>, Error> {
    let origin =
        crate::provenance::projection(crate::provenance::Kind::Activity, "a.id", "a.ticket_id");
    grouped(
        connection,
        &format!("SELECT j.value, a.id, a.brief, a.reported_at, a.updated_at, a.editing_agent, a.supporting_document_id, {origin}
           FROM json_each(?1) j JOIN activities a ON a.number = (SELECT number FROM activities a WHERE a.ticket_id = j.value {eligibility} ORDER BY number DESC LIMIT 1)"),
        ids,
        |row| {
            Ok(LatestUpdate {
                activity_id: row.get(1)?,
                brief: UpdateBrief::of(&row.get::<_, String>(2)?),
                reported_at: row.get(3)?,
                updated_at: row.get(4)?,
                editing_agent: row.get(5)?,
                supporting_document_id: row.get(6)?,
                origin: crate::provenance::projected(row, 7)?,
            })
        },
    )
}

fn first<T>(map: &mut HashMap<String, Vec<T>>, id: &str) -> Option<T> {
    map.remove(id).and_then(|mut values| {
        if values.is_empty() {
            None
        } else {
            Some(values.swap_remove(0))
        }
    })
}

fn all<T>(map: &mut HashMap<String, Vec<T>>, id: &str) -> Vec<T> {
    map.remove(id).unwrap_or_default()
}

/// Flags read alongside a ticket row so [`hydrate_inlined_with_presence`] can skip
/// the second `tickets` join and batch-resolve Project statuses and source/publication details.
#[derive(Debug, Clone, Default)]
pub(crate) struct RowMetaFlags {
    pub(crate) sourced: bool,
    pub(crate) publishing: bool,
    pub(crate) project_status_id: Option<String>,
}

/// Additional `SELECT` columns and optional `LEFT JOIN` clause that project `LatestMeta`
/// directly on a ticket query for table alias `alias` (9 columns starting at `start_col`).
pub(crate) fn inlined_meta_sql(alias: &str, presence: TablePresence) -> (String, String) {
    let (activity_cols, activity_join) = if presence.activities {
        (
            "a.id, a.reported_at, a.editing_agent",
            format!(
                "LEFT JOIN activities a ON a.number = (SELECT number FROM activities WHERE ticket_id = {alias}.id ORDER BY number DESC LIMIT 1)"
            ),
        )
    } else {
        ("NULL, NULL, NULL", String::new())
    };
    let status_col = if presence.project_statuses {
        format!("{alias}.project_status_id")
    } else {
        "NULL".to_owned()
    };
    let sourced_sql = if presence.external_identities {
        format!("EXISTS (SELECT 1 FROM external_identities ei WHERE ei.ticket_id = {alias}.id)")
    } else {
        "0".to_owned()
    };
    let publishing_sql = if presence.publication_attempts {
        format!(
            "EXISTS (SELECT 1 FROM publication_attempts pa WHERE pa.ticket_id = {alias}.id AND pa.status IN ('in_flight', 'unresolved'))"
        )
    } else {
        "0".to_owned()
    };
    let cols = format!(
        "{alias}.updated_at, {activity_cols}, \
         (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = {alias}.id AND h.kind = 'status'), \
         {status_col}, {}, {sourced_sql}, {publishing_sql}, {}",
        crate::assigned_agent::ref_sql(alias),
        crate::workflows::list_ref_sql(alias, presence.ticket_types),
    );
    (cols, activity_join)
}

/// Decodes the 10 columns produced by [`inlined_meta_sql`] starting at `start_col`.
pub(crate) fn apply_inlined_meta(
    ticket: &mut Ticket,
    row: &rusqlite::Row<'_>,
    start_col: usize,
) -> rusqlite::Result<RowMetaFlags> {
    ticket.updated_at = row.get(start_col)?;
    ticket.latest_update = match row.get::<_, Option<String>>(start_col + 1)? {
        Some(activity_id) => Some(ReportedUpdate {
            activity_id,
            reported_at: row.get(start_col + 2)?,
            editing_agent: row.get(start_col + 3)?,
        }),
        None => None,
    };
    ticket.status_history_number = row.get(start_col + 4)?;
    ticket.project_status = None;
    let project_status_id = row.get(start_col + 5)?;
    ticket.assigned_agent = row.get(start_col + 6)?;
    ticket.ticket_type = row.get(start_col + 9)?;
    Ok(RowMetaFlags {
        sourced: row.get(start_col + 7)?,
        publishing: row.get(start_col + 8)?,
        project_status_id,
    })
}

/// Reads a listed ticket row whose columns 0..=9 match [`crate::listed_ticket_from_row`]
/// followed by the 10 columns of [`inlined_meta_sql`].
pub(crate) fn listed_ticket_with_meta_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(Ticket, RowMetaFlags)> {
    let mut ticket = crate::listed_ticket_from_row(row)?;
    let flags = apply_inlined_meta(&mut ticket, row, 10)?;
    Ok((ticket, flags))
}

#[derive(Default)]
struct LatestMeta {
    updated_at: Option<String>,
    latest_update: Option<ReportedUpdate>,
    status_history_number: Option<i64>,
    project_status_id: Option<String>,
    assigned_agent: Option<crate::AssignedAgent>,
    ticket_type: Option<crate::TicketTypeRef>,
    sourced: bool,
    publishing: bool,
}

fn hydrate_relations_with_ids(
    connection: &Connection,
    tickets: &mut [Ticket],
    ids: &Ids,
    presence: TablePresence,
) -> Result<(), Error> {
    let mut tags = if presence.ticket_tags {
        tags(connection, ids)?
    } else {
        HashMap::new()
    };
    let mut fields = if presence.ticket_field_values {
        crate::fields::of_tickets(connection, &ids.0)?
    } else {
        HashMap::new()
    };
    let mut prerequisites = if presence.dependencies {
        prerequisites(connection, ids, presence.project_statuses)?
    } else {
        HashMap::new()
    };
    let (mut parents, mut children) = if presence.ticket_parents {
        parents_and_children(connection, ids)?
    } else {
        (HashMap::new(), HashMap::new())
    };
    let (mut duplicate_of, mut duplicates) = if presence.duplicate_tickets {
        duplicate_links(connection, ids)?
    } else {
        (HashMap::new(), HashMap::new())
    };
    let redirects = if duplicate_of.is_empty() {
        HashMap::new()
    } else {
        let canonical_ids: Vec<&str> = duplicate_of
            .values()
            .map(|(canonical_id, _)| canonical_id.as_str())
            .collect();
        crate::duplicates::redirects_batch(connection, &canonical_ids)?
    };
    for ticket in tickets.iter_mut() {
        let id = ticket.id.as_str();
        ticket.tags = all(&mut tags, id);
        ticket.fields = all(&mut fields, id);
        ticket.prerequisites = all(&mut prerequisites, id);
        ticket.parent = parents.remove(id);
        ticket.children = all(&mut children, id);
        ticket.duplicates = all(&mut duplicates, id);
        let direct = duplicate_of.remove(id);
        ticket.duplicate_redirect = direct
            .as_ref()
            .and_then(|(canonical_id, _)| redirects.get(canonical_id).cloned().flatten());
        ticket.duplicate_of = direct.map(|(_, reference)| reference);
    }
    Ok(())
}

/// Fills in everything shown about `tickets` beyond their own rows and availability.
pub(crate) fn hydrate(connection: &Connection, tickets: &mut [Ticket]) -> Result<(), Error> {
    if tickets.is_empty() {
        return Ok(());
    }
    let presence = TablePresence::probe(connection)?;
    hydrate_with_presence(connection, tickets, presence)
}

/// Hydrates relation tables, source/publication details, and derived Agent handles for
/// tickets whose `LatestMeta` columns were already projected by [`inlined_meta_sql`].
pub(crate) fn hydrate_inlined_with_presence(
    connection: &Connection,
    tickets: &mut [Ticket],
    flags: &[RowMetaFlags],
    presence: TablePresence,
) -> Result<(), Error> {
    if tickets.is_empty() {
        return Ok(());
    }
    if presence.any_ticket_relations() {
        let ids = Ids::of(tickets.iter().map(|ticket| ticket.id.as_str()))?;
        hydrate_relations_with_ids(connection, tickets, &ids, presence)?;
    } else {
        for ticket in tickets.iter_mut() {
            ticket.tags.clear();
            ticket.fields.clear();
            ticket.prerequisites.clear();
            ticket.parent = None;
            ticket.children.clear();
            ticket.duplicates.clear();
            ticket.duplicate_of = None;
            ticket.duplicate_redirect = None;
        }
    }
    if presence.project_statuses {
        let keys: Vec<_> = tickets
            .iter()
            .zip(flags)
            .map(|(ticket, flag)| {
                (
                    ticket.project_id.as_deref(),
                    ticket
                        .ticket_type
                        .as_ref()
                        .map(|ticket_type| ticket_type.id.as_str()),
                    ticket.status,
                    flag.project_status_id.as_deref(),
                )
            })
            .collect();
        let refs = crate::statuses::hydrate_typed_refs(connection, &keys)?;
        for (ticket, status_ref) in tickets.iter_mut().zip(refs) {
            ticket.project_status = status_ref;
        }
    }
    let mut sourced_indices = Vec::new();
    let mut publishing_indices = Vec::new();
    for (index, (ticket, flag)) in tickets.iter_mut().zip(flags).enumerate() {
        ticket.source = None;
        if flag.sourced {
            sourced_indices.push(index);
        }
        ticket.publication = None;
        if flag.publishing {
            publishing_indices.push(index);
        }
    }
    // Few tickets have a source or a publication under way: only those read theirs.
    if !sourced_indices.is_empty() {
        crate::source::populate_tracking_batch(connection, tickets, &sourced_indices)?;
    }
    if !publishing_indices.is_empty() {
        crate::source::populate_publication_batch(connection, tickets, &publishing_indices)?;
    }
    crate::assigned_agent::derive_handles(
        connection,
        tickets
            .iter_mut()
            .filter_map(|ticket| ticket.assigned_agent.as_mut()),
    )
}

/// Like [`hydrate`], reusing a [`TablePresence`] already probed in the same read scope.
pub(crate) fn hydrate_with_presence(
    connection: &Connection,
    tickets: &mut [Ticket],
    presence: TablePresence,
) -> Result<(), Error> {
    if tickets.is_empty() {
        return Ok(());
    }
    let ids = Ids::of(tickets.iter().map(|ticket| ticket.id.as_str()))?;
    if presence.any_ticket_relations() {
        hydrate_relations_with_ids(connection, tickets, &ids, presence)?;
    } else {
        for ticket in tickets.iter_mut() {
            ticket.tags.clear();
            ticket.fields.clear();
            ticket.prerequisites.clear();
            ticket.parent = None;
            ticket.children.clear();
            ticket.duplicates.clear();
            ticket.duplicate_of = None;
            ticket.duplicate_redirect = None;
        }
    }
    let (meta_cols, activity_join) = inlined_meta_sql("t", presence);
    let mut latest = grouped(
        connection,
        &format!(
            "SELECT j.value, {meta_cols}
               FROM json_each(?1) j JOIN tickets t ON t.id = j.value
               {activity_join}"
        ),
        &ids,
        |row| {
            let update = match row.get::<_, Option<String>>(2)? {
                Some(activity_id) => Some(ReportedUpdate {
                    activity_id,
                    reported_at: row.get(3)?,
                    editing_agent: row.get(4)?,
                }),
                None => None,
            };
            Ok(LatestMeta {
                updated_at: row.get(1)?,
                latest_update: update,
                status_history_number: row.get(5)?,
                project_status_id: row.get(6)?,
                assigned_agent: row.get(7)?,
                sourced: row.get(8)?,
                publishing: row.get(9)?,
                ticket_type: row.get(10)?,
            })
        },
    )?;
    let mut sourced_indices = Vec::new();
    let mut publishing_indices = Vec::new();
    let mut stored_status_ids = if presence.project_statuses {
        Vec::with_capacity(tickets.len())
    } else {
        Vec::new()
    };
    for (index, ticket) in tickets.iter_mut().enumerate() {
        let id = ticket.id.as_str();
        let meta = first(&mut latest, id).unwrap_or_default();
        ticket.updated_at = meta.updated_at;
        ticket.latest_update = meta.latest_update;
        ticket.status_history_number = meta.status_history_number;
        ticket.project_status = None;
        if presence.project_statuses {
            stored_status_ids.push(meta.project_status_id);
        }
        ticket.assigned_agent = meta.assigned_agent;
        ticket.ticket_type = meta.ticket_type;
        ticket.source = None;
        if meta.sourced {
            sourced_indices.push(index);
        }
        ticket.publication = None;
        if meta.publishing {
            publishing_indices.push(index);
        }
    }
    if presence.project_statuses {
        let keys: Vec<_> = tickets
            .iter()
            .zip(&stored_status_ids)
            .map(|(ticket, stored)| {
                (
                    ticket.project_id.as_deref(),
                    ticket
                        .ticket_type
                        .as_ref()
                        .map(|ticket_type| ticket_type.id.as_str()),
                    ticket.status,
                    stored.as_deref(),
                )
            })
            .collect();
        let refs = crate::statuses::hydrate_typed_refs(connection, &keys)?;
        for (ticket, status_ref) in tickets.iter_mut().zip(refs) {
            ticket.project_status = status_ref;
        }
    }
    // Few tickets have a source or a publication under way: only those read theirs.
    if !sourced_indices.is_empty() {
        crate::source::populate_tracking_batch(connection, tickets, &sourced_indices)?;
    }
    if !publishing_indices.is_empty() {
        crate::source::populate_publication_batch(connection, tickets, &publishing_indices)?;
    }
    crate::assigned_agent::derive_handles(
        connection,
        tickets
            .iter_mut()
            .filter_map(|ticket| ticket.assigned_agent.as_mut()),
    )
}

struct RowSource {
    provider: String,
    locator: String,
    display: String,
    cached_name: Option<String>,
    cached_icon: Option<String>,
    ownership: Ownership,
    category: StateCategory,
}

fn cover_images(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, BoardCardImage>, Error> {
    let mut statement = connection.prepare_cached(
        "SELECT ta.ticket_id, a.id, a.display_name, a.original_filename, a.locator
           FROM ticket_attachments ta
           JOIN attachments a ON a.id = ta.attachment_id
          WHERE ta.ticket_id IN (SELECT value FROM json_each(?1))
            AND a.kind = 'local_snapshot'
            AND a.quarantined = 0
            AND a.purge_state = 'retained'
            AND a.size_bytes <= 5242880
            AND NOT EXISTS (
                SELECT 1
                  FROM active_attachment_merges m
                  JOIN ticket_attachments other
                    ON other.attachment_id = m.target_id
                   AND other.ticket_id = ta.ticket_id
                 WHERE m.source_id = a.id
            )
            AND (
                LOWER(a.original_filename) LIKE '%.png'
                OR LOWER(a.original_filename) LIKE '%.jpg'
                OR LOWER(a.original_filename) LIKE '%.jpeg'
                OR LOWER(a.original_filename) LIKE '%.gif'
                OR LOWER(a.original_filename) LIKE '%.webp'
                OR LOWER(a.original_filename) LIKE '%.bmp'
            )
          ORDER BY ta.ticket_id, a.rowid",
    )?;
    let mut rows = statement.query([&ids.0])?;
    let mut grouped: HashMap<String, BoardCardImage> = HashMap::new();
    while let Some(found) = rows.next()? {
        let ticket_id: String = found.get(0)?;
        if let Some(entry) = grouped.get_mut(&ticket_id) {
            entry.image_count += 1;
        } else {
            grouped.insert(
                ticket_id,
                BoardCardImage {
                    id: found.get(1)?,
                    display_name: found.get(2)?,
                    original_filename: found.get(3)?,
                    locator: found.get(4)?,
                    image_count: 1,
                },
            );
        }
    }
    Ok(grouped)
}

/// Fills in what list and board rows show about their relationships.
pub(crate) fn rows_with_presence(
    connection: &Connection,
    rows: &mut [TicketRow],
    presence: TablePresence,
) -> Result<(), Error> {
    if rows.is_empty() {
        return Ok(());
    }
    if presence.any_row_hydration() {
        let ids = Ids::of(rows.iter().map(|row| row.id.as_str()))?;
        let mut tags = if presence.ticket_tags {
            tags(connection, &ids)?
        } else {
            HashMap::new()
        };
        let mut prerequisites = if presence.dependencies {
            prerequisites(connection, &ids, presence.project_statuses)?
        } else {
            HashMap::new()
        };
        let mut parents = if presence.ticket_parents {
            parents(connection, &ids)?
        } else {
            HashMap::new()
        };
        let mut duplicate_of = if presence.duplicate_tickets {
            duplicate_of(connection, &ids)?
        } else {
            HashMap::new()
        };
        let mut latest = if presence.activities {
            updates(connection, &ids, crate::activities::PROGRESS_ELIGIBILITY)?
        } else {
            HashMap::new()
        };
        let mut covers = if presence.ticket_attachments {
            cover_images(connection, &ids)?
        } else {
            HashMap::new()
        };
        let publishing = if presence.publication_attempts {
            having(connection, PUBLISHING_TICKETS, &ids)?
        } else {
            HashSet::new()
        };
        let mut pills = if presence.external_identities && presence.external_ownership {
            grouped(
                connection,
                "SELECT i.ticket_id, i.provider, i.locator, i.display, i.provider_name,
                        i.provider_icon_svg, o.authority, s.state_category
                   FROM external_identities i
                   JOIN external_ownership o ON o.ticket_id = i.ticket_id JOIN source_sync s ON s.ticket_id = i.ticket_id
                  WHERE i.ticket_id IN (SELECT value FROM json_each(?1))",
                &ids,
                |row| {
                    let (provider, locator, display): (String, String, String) =
                        (row.get(1)?, row.get(2)?, row.get(3)?);
                    let ownership = if row.get::<_, String>(6)? == "external" {
                        Ownership::External
                    } else {
                        Ownership::Local
                    };
                    Ok(RowSource {
                        provider,
                        locator,
                        display,
                        cached_name: row.get(4)?,
                        cached_icon: row.get(5)?,
                        ownership,
                        category: StateCategory::parse(&row.get::<_, String>(7)?),
                    })
                },
            )?
        } else {
            HashMap::new()
        };
        let (unavailable, mut targets, descriptions) = if pills.is_empty() {
            (HashSet::new(), HashMap::new(), HashMap::new())
        } else {
            let external_ids: Vec<_> = pills
                .iter()
                .filter(|(_, values)| {
                    values
                        .first()
                        .is_some_and(|value| value.ownership == Ownership::External)
                })
                .map(|(id, _)| id.as_str())
                .collect();
            let unavailable = source::tracking::unavailable_ticket_ids(connection, &external_ids)?;
            let duplicate_ids: Vec<_> = rows
                .iter()
                .filter(|row| {
                    row.status == Status::Duplicate
                        && pills.contains_key(&row.id)
                        && !duplicate_of.contains_key(&row.id)
                })
                .map(|row| row.id.as_str())
                .collect();
            let targets = source::tracking::duplicate_targets(connection, &duplicate_ids)?;
            let descriptions = source::cached_descriptions(
                connection,
                pills
                    .values()
                    .filter_map(|values| values.first().map(|value| value.provider.as_str())),
            )?;
            (unavailable, targets, descriptions)
        };
        for row in rows.iter_mut() {
            let id = row.id.as_str();
            row.tags = all(&mut tags, id);
            let blockers = all(&mut prerequisites, id);
            row.prerequisites = PrerequisiteCounts {
                total: blockers.len(),
                unresolved: blockers.iter().filter(|blocker| blocker.unresolved).count(),
            };
            row.first_unresolved = blockers.into_iter().find(|blocker| blocker.unresolved);
            row.parent = first(&mut parents, id);
            row.duplicate_of = first(&mut duplicate_of, id).map(|(_, reference)| reference);
            row.latest_update = first(&mut latest, id);
            row.publication_pending = publishing.contains(id);
            row.cover_image = covers.remove(id);
            row.source = if let Some(RowSource {
                provider,
                locator,
                display,
                cached_name,
                cached_icon,
                ownership,
                category,
            }) = first(&mut pills, id)
            {
                let description = descriptions.get(&provider).map(std::ops::Deref::deref);
                let (provider_name, place, number, place_label) =
                    crate::source::display_parts(description, &provider, &locator, &display);
                Some(SourcePill {
                    provider,
                    provider_name: cached_name.unwrap_or(provider_name),
                    provider_icon_svg: cached_icon.or_else(|| {
                        description.and_then(|value| value.presentation.icon_svg.clone())
                    }),
                    place,
                    place_label,
                    number,
                    display,
                    ownership,
                    unavailable: unavailable.contains(id),
                    status_choices: source::tracking::status_choices(ownership, category),
                    duplicate_target: targets.remove(id),
                })
            } else {
                None
            };
        }
    }
    crate::assigned_agent::derive_handles(
        connection,
        rows.iter_mut()
            .filter_map(|row| row.assigned_agent.as_mut()),
    )
}

struct OneFlags {
    held: bool,
    sourced: bool,
    publishing: bool,
    has_tags: bool,
    has_prerequisites: bool,
    has_parents_or_children: bool,
    has_duplicates: bool,
}

/// The one ticket `reference`, with everything shown about it.
pub(crate) fn one(connection: &Connection, reference: &str) -> Result<Ticket, Error> {
    static ONE_SQL: OnceLock<String> = OnceLock::new();
    let sql = ONE_SQL.get_or_init(|| {
        format!(
            "SELECT t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, \
                    t.number AS local_number, {}, t.updated_at, a.id, a.reported_at, a.editing_agent, \
                    (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'status'), \
                    {}, {}, \
                    CASE WHEN EXISTS (SELECT 1 FROM ticket_field_values WHERE ticket_id = t.id) THEN {} END, \
                    EXISTS (SELECT 1 FROM external_identities ei WHERE ei.ticket_id = t.id), \
                    EXISTS (SELECT 1 FROM publication_attempts pa WHERE pa.ticket_id = t.id AND pa.status IN ('in_flight', 'unresolved')), \
                    EXISTS (SELECT 1 FROM ticket_tags WHERE ticket_id = t.id), \
                    EXISTS (SELECT 1 FROM dependencies WHERE dependent_id = t.id), \
                    (EXISTS (SELECT 1 FROM ticket_parents WHERE child_id = t.id) \
                     OR EXISTS (SELECT 1 FROM ticket_parents WHERE parent_id = t.id)), \
                    (EXISTS (SELECT 1 FROM duplicate_tickets WHERE source_id = t.id) \
                     OR EXISTS (SELECT 1 FROM duplicate_tickets WHERE canonical_id = t.id)), {}, {} \
               FROM tickets t \
               LEFT JOIN activities a ON a.number = (SELECT number FROM activities WHERE ticket_id = t.id ORDER BY number DESC LIMIT 1) \
              WHERE t.reference = ?1",
            crate::source::held_sql("t.id"),
            crate::statuses::ref_sql("t"),
            crate::assigned_agent::ref_sql("t"),
            crate::fields::row_sql("t"),
            crate::workflows::ref_sql("t"),
            crate::workflows::instructions_sql("t"),
        )
    });
    let found = connection
        .prepare_cached(sql)?
        .query_row([reference], |row| {
            let mut ticket = crate::ticket_from_row(row)?;
            let held: bool = row.get(9)?;
            ticket.updated_at = row.get(10)?;
            ticket.latest_update = match row.get::<_, Option<String>>(11)? {
                Some(activity_id) => Some(ReportedUpdate {
                    activity_id,
                    reported_at: row.get(12)?,
                    editing_agent: row.get(13)?,
                }),
                None => None,
            };
            ticket.status_history_number = row.get(14)?;
            ticket.project_status = row.get(15)?;
            ticket.assigned_agent = row.get(16)?;
            ticket.fields = row
                .get::<_, Option<crate::fields::RowFields>>(17)?
                .map(|fields| fields.0)
                .unwrap_or_default();
            let flags = OneFlags {
                held,
                sourced: row.get(18)?,
                publishing: row.get(19)?,
                has_tags: row.get(20)?,
                has_prerequisites: row.get(21)?,
                has_parents_or_children: row.get(22)?,
                has_duplicates: row.get(23)?,
            };
            ticket.ticket_type = row.get(24)?;
            ticket.type_instructions = row.get(25)?;
            Ok((ticket, flags))
        })
        .optional()?;
    let (mut ticket, flags) = found.ok_or_else(|| Error::NotFound(reference.to_owned()))?;
    ticket.place = crate::workflows::ticket_place(connection, &ticket)?;
    if flags.has_tags {
        let mut stmt = connection.prepare_cached(
            "SELECT tag_name FROM ticket_tags WHERE ticket_id = ?1 ORDER BY tag_name",
        )?;
        ticket.tags = stmt
            .query_map([&ticket.id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
    }
    if flags.has_prerequisites {
        static PREREQ_SQL: OnceLock<String> = OnceLock::new();
        let prereq_sql = PREREQ_SQL.get_or_init(|| {
            format!(
                "SELECT t.reference, t.title, t.status, t.trashed, {} \
                   FROM dependencies d JOIN tickets t ON t.id = d.blocker_id \
                  WHERE d.dependent_id = ?1 ORDER BY t.number",
                crate::statuses::ref_sql("t"),
            )
        });
        let mut stmt = connection.prepare_cached(prereq_sql)?;
        ticket.prerequisites = stmt
            .query_map([&ticket.id], |row| {
                let status = status_at(row, 2)?;
                Ok(Prerequisite {
                    reference: row.get(0)?,
                    title: row.get(1)?,
                    trashed: row.get(3)?,
                    unresolved: crate::readiness::unresolved(status),
                    status,
                    project_status: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
    }
    if flags.has_parents_or_children {
        let mut stmt = connection.prepare_cached(
            "SELECT 0 AS is_child, t.reference, t.title, t.trashed, t.number
               FROM ticket_parents p JOIN tickets t ON t.id = p.parent_id
              WHERE p.child_id = ?1
             UNION ALL
             SELECT 1 AS is_child, t.reference, t.title, t.trashed, t.number
               FROM ticket_parents p JOIN tickets t ON t.id = p.child_id
              WHERE p.parent_id = ?1
             ORDER BY is_child, number",
        )?;
        let mut rows = stmt.query([&ticket.id])?;
        while let Some(found) = rows.next()? {
            let is_child: i64 = found.get(0)?;
            let item = RelatedTicket {
                reference: found.get(1)?,
                title: found.get(2)?,
                trashed: found.get(3)?,
            };
            if is_child == 0 {
                ticket.parent.get_or_insert(item);
            } else {
                ticket.children.push(item);
            }
        }
    }
    if flags.has_duplicates {
        let mut stmt = connection.prepare_cached(
            "SELECT 0 AS is_dup, d.canonical_id, t.reference, t.number
               FROM duplicate_tickets d JOIN tickets t ON t.id = d.canonical_id
              WHERE d.source_id = ?1
             UNION ALL
             SELECT 1 AS is_dup, NULL, t.reference, t.number
               FROM duplicate_tickets d JOIN tickets t ON t.id = d.source_id
              WHERE d.canonical_id = ?1
             ORDER BY is_dup, number",
        )?;
        let mut rows = stmt.query([&ticket.id])?;
        let mut canonical_id: Option<String> = None;
        while let Some(found) = rows.next()? {
            let is_dup: i64 = found.get(0)?;
            let reference: String = found.get(2)?;
            if is_dup == 0 {
                if canonical_id.is_none() {
                    canonical_id = Some(found.get(1)?);
                    ticket.duplicate_of = Some(reference);
                }
            } else {
                ticket.duplicates.push(reference);
            }
        }
        drop(rows);
        drop(stmt);
        if let Some(canonical_id) = canonical_id {
            let mut redirects =
                crate::duplicates::redirects_batch(connection, &[canonical_id.as_str()])?;
            ticket.duplicate_redirect = redirects.remove(&canonical_id).flatten();
        }
    }
    if flags.sourced || flags.publishing {
        let mut tickets = [ticket];
        if flags.sourced {
            crate::source::populate_tracking_batch(connection, &mut tickets, &[0])?;
        }
        if flags.publishing {
            crate::source::populate_publication_batch(connection, &mut tickets, &[0])?;
        }
        let [hydrated] = tickets;
        ticket = hydrated;
    }
    crate::assigned_agent::derive_handles(connection, ticket.assigned_agent.as_mut().into_iter())?;
    // The prerequisites are already read: readiness is judged from them.
    ticket.availability = crate::readiness::judge(
        ticket.status,
        ticket.trashed,
        flags.held
            || ticket
                .project_status
                .as_ref()
                .is_some_and(|status| status.id == crate::statuses::NEEDS_INFO_STATUS_ID),
        ticket.prerequisites.iter().map(|blocker| blocker.status),
    )
    .indicator();
    Ok(ticket)
}
