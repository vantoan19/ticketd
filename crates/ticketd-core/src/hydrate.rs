//! What a list shows about its tickets beyond their own rows, read for the whole page at
//! once: each relationship is one query over the page's ticket ids, not one per ticket.
//!
//! The ids go in as one JSON array (`json_each`), so every statement has fixed text and
//! stays in the connection's statement cache however long the page is.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension};

use crate::activities::{LatestUpdate, ReportedUpdate, UpdateBrief};
use crate::hierarchy::RelatedTicket;
use crate::relationships::Prerequisite;
use crate::search::{BoardCardImage, PrerequisiteCounts, SourcePill, TicketRow};
use crate::source::{self, Ownership, StateCategory};
use crate::{Error, Status, Ticket};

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

pub(crate) fn tags(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, Vec<String>>, Error> {
    grouped(
        connection,
        "SELECT ticket_id, tag_name FROM ticket_tags WHERE ticket_id IN (SELECT value FROM json_each(?1)) ORDER BY ticket_id, tag_name",
        ids,
        |row| row.get(1),
    )
}

/// Each ticket's blockers, by ticket number.
pub(crate) fn prerequisites(
    connection: &Connection,
    ids: &Ids,
) -> Result<HashMap<String, Vec<Prerequisite>>, Error> {
    grouped(
        connection,
        &format!("SELECT d.dependent_id, t.reference, t.title, t.status, t.trashed, {} FROM dependencies d JOIN tickets t ON t.id = d.blocker_id
          WHERE d.dependent_id IN (SELECT value FROM json_each(?1)) ORDER BY t.number", crate::statuses::ref_sql("t")),
        ids,
        |row| {
            let status = status_at(row, 3)?;
            Ok(Prerequisite {
                reference: row.get(1)?,
                title: row.get(2)?,
                trashed: row.get(4)?,
                unresolved: crate::readiness::unresolved(status),
                status,
                project_status: row.get(5)?,
            })
        },
    )
}

fn related(row: &rusqlite::Row<'_>) -> rusqlite::Result<RelatedTicket> {
    Ok(RelatedTicket {
        reference: row.get(1)?,
        title: row.get(2)?,
        trashed: row.get(3)?,
    })
}

pub(crate) fn parents(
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
pub(crate) fn duplicate_of(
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

#[derive(Default)]
struct LatestMeta {
    updated_at: Option<String>,
    latest_update: Option<ReportedUpdate>,
    status_history_number: Option<i64>,
    project_status: Option<crate::ProjectStatusRef>,
    assigned_agent: Option<crate::AssignedAgent>,
    sourced: bool,
    publishing: bool,
}

/// Fills in everything shown about `tickets` beyond their own rows and availability.
pub(crate) fn hydrate(connection: &Connection, tickets: &mut [Ticket]) -> Result<(), Error> {
    if tickets.is_empty() {
        return Ok(());
    }
    let ids = Ids::of(tickets.iter().map(|ticket| ticket.id.as_str()))?;
    let mut tags = tags(connection, &ids)?;
    let mut fields = crate::fields::of_tickets(connection, &ids.0)?;
    let mut prerequisites = prerequisites(connection, &ids)?;
    let (mut parents, mut children) = parents_and_children(connection, &ids)?;
    let (mut duplicate_of, mut duplicates) = duplicate_links(connection, &ids)?;
    let redirects = if duplicate_of.is_empty() {
        HashMap::new()
    } else {
        let canonical_ids: Vec<&str> = duplicate_of
            .values()
            .map(|(canonical_id, _)| canonical_id.as_str())
            .collect();
        crate::duplicates::redirects_batch(connection, &canonical_ids)?
    };
    let mut latest = grouped(
        connection,
        &format!(
            "SELECT j.value, t.updated_at, a.id, a.reported_at, a.editing_agent,
                    (SELECT MAX(h.number) FROM ticket_history h WHERE h.ticket_id = t.id AND h.kind = 'status'),
                    {}, {},
                    EXISTS (SELECT 1 FROM external_identities ei WHERE ei.ticket_id = t.id),
                    EXISTS (SELECT 1 FROM publication_attempts pa WHERE pa.ticket_id = t.id AND pa.status IN ('in_flight', 'unresolved'))
               FROM json_each(?1) j JOIN tickets t ON t.id = j.value
               LEFT JOIN activities a ON a.number = (SELECT number FROM activities WHERE ticket_id = j.value ORDER BY number DESC LIMIT 1)",
            crate::statuses::ref_sql("t"),
            crate::assigned_agent::ref_sql("t"),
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
                project_status: row.get(6)?,
                assigned_agent: row.get(7)?,
                sourced: row.get(8)?,
                publishing: row.get(9)?,
            })
        },
    )?;
    let mut sourced_indices = Vec::new();
    let mut publishing_indices = Vec::new();
    for (index, ticket) in tickets.iter_mut().enumerate() {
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
        let meta = first(&mut latest, id).unwrap_or_default();
        ticket.updated_at = meta.updated_at;
        ticket.latest_update = meta.latest_update;
        ticket.status_history_number = meta.status_history_number;
        ticket.project_status = meta.project_status;
        ticket.assigned_agent = meta.assigned_agent;
        ticket.source = None;
        if meta.sourced {
            sourced_indices.push(index);
        }
        ticket.publication = None;
        if meta.publishing {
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
pub(crate) fn rows(connection: &Connection, rows: &mut [TicketRow]) -> Result<(), Error> {
    if rows.is_empty() {
        return Ok(());
    }
    let ids = Ids::of(rows.iter().map(|row| row.id.as_str()))?;
    let mut tags = tags(connection, &ids)?;
    let mut prerequisites = prerequisites(connection, &ids)?;
    let mut parents = parents(connection, &ids)?;
    let mut duplicate_of = duplicate_of(connection, &ids)?;
    let mut latest = updates(connection, &ids, crate::activities::PROGRESS_ELIGIBILITY)?;
    let mut covers = cover_images(connection, &ids)?;
    let publishing = having(connection, PUBLISHING_TICKETS, &ids)?;
    let mut pills = grouped(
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
    )?;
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
    let mut targets = source::tracking::duplicate_targets(connection, &duplicate_ids)?;
    let descriptions = source::cached_descriptions(
        connection,
        pills
            .values()
            .filter_map(|values| values.first().map(|value| value.provider.as_str())),
    )?;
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
                provider_icon_svg: cached_icon
                    .or_else(|| description.and_then(|value| value.presentation.icon_svg.clone())),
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
    crate::assigned_agent::derive_handles(
        connection,
        rows.iter_mut()
            .filter_map(|row| row.assigned_agent.as_mut()),
    )
}

/// The one ticket `reference`, with everything shown about it.
pub(crate) fn one(connection: &Connection, reference: &str) -> Result<Ticket, Error> {
    let found = connection
        .prepare_cached(&format!(
            "SELECT id, reference, title, status, body, project_id, plan_id, trashed, {}, number AS local_number FROM tickets WHERE reference = ?1",
            crate::source::held_sql("tickets.id")
        ))?
        .query_row([reference], |row| {
            Ok((crate::ticket_from_row(row)?, row.get::<_, bool>(8)?))
        })
        .optional()?;
    let (ticket, held) = found.ok_or_else(|| Error::NotFound(reference.to_owned()))?;
    let mut tickets = [ticket];
    hydrate(connection, &mut tickets)?;
    let [mut ticket] = tickets;
    // The prerequisites are already read: readiness is judged from them.
    ticket.availability = crate::readiness::judge(
        ticket.status,
        ticket.trashed,
        held,
        ticket.prerequisites.iter().map(|blocker| blocker.status),
    )
    .indicator();
    Ok(ticket)
}
