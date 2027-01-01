use crate::format::{ChangeToken::Unchanged, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::omitted(
        "activity_search_fts",
        "a search index derived from Activity briefs",
        Unchanged,
    ),
    Table::omitted(
        "plan_graph_fts",
        "a search index derived from Plans",
        Unchanged,
    ),
    Table::omitted(
        "ticket_graph_fts",
        "a search index derived from tickets",
        Unchanged,
    ),
    Table::omitted(
        "ticket_search_fts",
        "a search index derived from tickets",
        Unchanged,
    ),
]);

#[derive(Debug, Serialize)]
pub struct TicketWithUpdate {
    pub ticket: crate::Ticket,
    pub latest_update: Option<crate::LatestUpdate>,
}

#[derive(Debug, Serialize)]
pub struct TicketRowPage {
    pub rows: Vec<TicketRow>,
    pub next_offset: Option<u32>,
}

use crate::{Error, Ticket, Workspace, read_scope, relationships};
use crate::{Status, StatusCounts};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Availability {
    Ready,
    Blocked,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// How a result set is ordered before paging.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TicketOrder {
    /// Descending ticket reference.
    #[default]
    Newest,
    /// Workflow order of status (In progress, In review, Todo, Done, Canceled, Duplicate), then
    /// descending reference. A list grouped by status pages through this order.
    Workflow,
    /// Ticket type in Settings order, then the chosen sort. Untyped tickets come last.
    Type,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// Match any chosen tag in this group, optionally including tickets with no value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketTagGroupFilter {
    pub group_id: String,
    pub tag_ids: Vec<String>,
    pub include_empty: bool,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TicketTypeFilter {
    pub ids: Vec<String>,
    pub include_empty: bool,
}

pub(crate) fn active_type_ids(
    connection: &Connection,
    types: &TicketTypeFilter,
) -> Result<Vec<String>, Error> {
    if types.ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids = serde_json::to_string(&types.ids)?;
    let mut statement = connection.prepare_cached(
        "SELECT id FROM ticket_types WHERE trashed = 0 AND id IN (SELECT value FROM json_each(?1))",
    )?;
    Ok(statement
        .query_map([ids], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn push_type_condition(
    sql: &mut String,
    values: &mut Vec<Value>,
    active: &[String],
    include_empty: bool,
) -> Result<(), Error> {
    match (active, include_empty) {
        ([], false) => {}
        ([], true) => sql.push_str(" AND t.type_id IS NULL"),
        ([only], false) => {
            sql.push_str(" AND t.type_id = ?");
            values.push(only.clone().into());
        }
        (_, include_empty) => {
            sql.push_str(" AND (t.type_id IN (SELECT value FROM json_each(?))");
            values.push(serde_json::to_string(active)?.into());
            if include_empty {
                sql.push_str(" OR t.type_id IS NULL");
            }
            sql.push(')');
        }
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct TicketTypeCount {
    pub ticket_type: Option<crate::TicketTypeRef>,
    pub count: u64,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TicketFilter {
    pub query: String,
    pub project: Option<String>,
    pub unlinked: bool,
    /// Limit Workflow samples to tickets using the Workspace statuses.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub workspace_status_scope: bool,
    pub plan: Option<String>,
    pub status: Option<Status>,
    /// Keep only tickets of the selected kind outside the Board's named status groups.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub board_unmapped_status: bool,
    /// Intersect the view's status filter with a Board's ordinary kind lane.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_kind: Option<Status>,
    /// Project statuses by ID; a ticket passes with the kind above or one of these.
    pub project_statuses: Vec<String>,
    pub tags: Vec<String>,
    /// Individual tag identities remain valid across membership and appearance changes.
    pub tag_ids: Vec<String>,
    pub tag_groups: Vec<TicketTagGroupFilter>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ticket_types: Option<TicketTypeFilter>,
    pub availability: Option<Availability>,
    pub family: Option<String>,
    /// Only externally owned tickets of one provider, or only local ones.
    pub source: Option<crate::source::SourceFilter>,
    /// What fields and the assigned Agent must hold; a ticket passes each entry.
    pub fields: Vec<crate::TicketFieldFilter>,
    /// The order within `order`: within each status for Workflow. None is newest first.
    pub sort: Option<crate::TicketSort>,
    pub order: TicketOrder,
    pub limit: u32,
    pub offset: u32,
}
impl Default for TicketFilter {
    fn default() -> Self {
        Self {
            query: String::new(),
            project: None,
            unlinked: false,
            workspace_status_scope: false,
            plan: None,
            status: None,
            board_unmapped_status: false,
            board_kind: None,
            project_statuses: vec![],
            tags: vec![],
            tag_ids: vec![],
            tag_groups: vec![],
            ticket_types: None,
            availability: None,
            family: None,
            source: None,
            fields: vec![],
            sort: None,
            order: TicketOrder::Newest,
            limit: 50,
            offset: 0,
        }
    }
}

/// Existing Ticket values for bounded graph/Flow reads; never a partial full Ticket.
#[derive(Debug, Serialize)]
pub struct TicketMetadata {
    pub id: String,
    pub reference: String,
    pub title: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub trashed: bool,
    pub project_id: Option<String>,
    pub plan_id: Option<String>,
    pub availability: Option<String>,
    pub updated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::source::SourceAvailability>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prerequisites: Option<Vec<relationships::Prerequisite>>,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// First local raster image attached to a ticket, for Board card previews.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BoardCardImage {
    pub id: String,
    pub display_name: String,
    pub original_filename: String,
    pub locator: String,
    pub image_count: usize,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A ticket as a list or board row shows it: its own values without the body, and
/// what the row says about its relationships. The detail pane reads the whole Ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TicketRow {
    pub id: String,
    pub local_number: i64,
    pub reference: String,
    pub title: String,
    pub status: Status,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_agent: Option<crate::AssignedAgent>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_type: Option<crate::TicketTypeRef>,
    /// The values of its fields, left out when it has none.
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<crate::TicketFieldValue>,
    pub trashed: bool,
    pub project_id: Option<String>,
    pub plan_id: Option<String>,
    pub availability: Option<String>,
    pub updated_at: Option<String>,
    pub tags: Vec<String>,
    /// The latest progress Activity, with a bounded brief.
    pub latest_update: Option<crate::LatestUpdate>,
    /// Source labels, ownership and available actions, including retained provenance.
    pub source: Option<SourcePill>,
    pub parent: Option<crate::hierarchy::RelatedTicket>,
    pub duplicate_of: Option<String>,
    pub prerequisites: PrerequisiteCounts,
    pub first_unresolved: Option<relationships::Prerequisite>,
    /// An open publication attempt needs to be resolved before another can start.
    pub publication_pending: bool,
    /// First local raster image attachment and total attached raster image count.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub cover_image: Option<BoardCardImage>,
    /// What the list is sorted by, where the row ends with it in place of the age.
    /// Choices and the Agent are named; a day is `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    pub sort_value: Option<String>,
}

/// A ticket offered to pick up or link: who it is and when it last changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActiveTicket {
    pub id: String,
    pub reference: String,
    pub title: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
    pub project_id: Option<String>,
    /// Last content or organization change; unknown for legacy tickets with no dated records.
    pub updated_at: Option<String>,
}

fn active_columns() -> String {
    format!(
        "id, reference, title, status, project_id, updated_at, {} AS project_status",
        crate::statuses::ref_sql("tickets")
    )
}

pub(crate) fn active_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ActiveTicket> {
    Ok(ActiveTicket {
        id: row.get(0)?,
        reference: row.get(1)?,
        title: row.get(2)?,
        status: row.get::<_, String>(3)?.parse().map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        project_id: row.get(4)?,
        updated_at: row.get(5)?,
        project_status: row.get("project_status")?,
    })
}

/// For New Chat's suggestions, out of the Trash, newest first and each once: for each of
/// `under_way`, the first `count` tickets with that status, the tickets of `project` first
/// and then the ones changed last; and the tickets named in the JSON array `references`.
pub(crate) fn suggestion_candidates(
    connection: &Connection,
    project: Option<&str>,
    under_way: [(Status, usize); 2],
    references: &str,
) -> Result<Vec<ActiveTicket>, Error> {
    // The first `count` in that order are among the first `count` of the Project and the
    // first `count` of all: at most as many of all's first come from the Project as it
    // has. Each reads the trashed and status index in order and stops.
    let columns = active_columns();
    let first = |status: &str, count: &str| {
        let changed_last = |project: &str| {
            format!(
                "SELECT * FROM (SELECT {columns}, number FROM tickets WHERE trashed = 0 AND status = {status}{project}
                   ORDER BY updated_at DESC, number DESC LIMIT {count})"
            )
        };
        format!(
            "{} UNION {}",
            changed_last(" AND project_id = ?1"),
            changed_last("")
        )
    };
    let mut statement = connection.prepare_cached(&format!(
        "{} UNION {} UNION SELECT {columns}, number FROM tickets WHERE trashed = 0 AND reference IN (SELECT value FROM json_each(?6))
         ORDER BY number DESC",
        first("?2", "?3"),
        first("?4", "?5"),
    ))?;
    let [(first_status, first_count), (second_status, second_count)] = under_way;
    let count = |count: usize| i64::try_from(count).unwrap_or(i64::MAX);
    Ok(statement
        .query_map(
            params![
                project,
                first_status.to_string(),
                count(first_count),
                second_status.to_string(),
                count(second_count),
                references
            ],
            active_from_row,
        )?
        .collect::<Result<_, _>>()?)
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What the row shows about an external source and which actions are available.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourcePill {
    pub provider: String,
    /// What people call the provider, such as "GitHub".
    pub provider_name: String,
    /// Where the issue lives, such as "owner/repo".
    pub place: String,
    /// The provider's short number for the issue, such as "#98".
    pub number: String,
    pub display: String,
    pub ownership: crate::source::Ownership,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_icon_svg: Option<String>,
    pub place_label: String,
    pub unavailable: bool,
    pub status_choices: Vec<Status>,
    pub duplicate_target: Option<crate::source::DuplicateTarget>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// How many blockers a ticket has, and how many of them still have to be Done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct PrerequisiteCounts {
    pub total: usize,
    pub unresolved: usize,
}

#[derive(Debug, Serialize)]
pub struct TicketMetadataPage {
    pub items: Vec<TicketMetadata>,
    pub omitted: bool,
}

/// The tickets a metadata read is limited to, among those its filter matches: at most
/// 250, by id as graphs name them, or by reference as a bulk selection does.
#[derive(Debug, Clone, Copy)]
pub enum MetadataSelection<'a> {
    Ids(&'a [String]),
    References(&'a [String]),
}

/// Format version 84: trigram indexes over what ticket search matches, a ticket's title,
/// reference and body and its Activity briefs, kept in step by triggers. A trigram index
/// finds every row holding a substring of three or more characters, folding case more
/// widely than the ASCII-only `lower` the search has always used, so it narrows the
/// candidates and the old comparison still decides.
pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS ticket_search_fts USING fts5(title, reference, body, content='tickets', content_rowid='rowid', tokenize='trigram');
         INSERT INTO ticket_search_fts(ticket_search_fts) VALUES ('rebuild');
         CREATE TRIGGER IF NOT EXISTS ticket_search_fts_insert AFTER INSERT ON tickets BEGIN
             INSERT INTO ticket_search_fts(rowid, title, reference, body) VALUES (new.rowid, new.title, new.reference, new.body);
         END;
         CREATE TRIGGER IF NOT EXISTS ticket_search_fts_delete AFTER DELETE ON tickets BEGIN
             INSERT INTO ticket_search_fts(ticket_search_fts, rowid, title, reference, body) VALUES ('delete', old.rowid, old.title, old.reference, old.body);
         END;
         CREATE TRIGGER IF NOT EXISTS ticket_search_fts_update AFTER UPDATE OF title, reference, body ON tickets
         WHEN OLD.title IS NOT NEW.title OR OLD.reference IS NOT NEW.reference OR OLD.body IS NOT NEW.body BEGIN
             INSERT INTO ticket_search_fts(ticket_search_fts, rowid, title, reference, body) VALUES ('delete', old.rowid, old.title, old.reference, old.body);
             INSERT INTO ticket_search_fts(rowid, title, reference, body) VALUES (new.rowid, new.title, new.reference, new.body);
         END;
         CREATE VIRTUAL TABLE IF NOT EXISTS activity_search_fts USING fts5(brief, content='activities', content_rowid='rowid', tokenize='trigram');
         INSERT INTO activity_search_fts(activity_search_fts) VALUES ('rebuild');
         CREATE TRIGGER IF NOT EXISTS activity_search_fts_insert AFTER INSERT ON activities BEGIN
             INSERT INTO activity_search_fts(rowid, brief) VALUES (new.rowid, new.brief);
         END;
         CREATE TRIGGER IF NOT EXISTS activity_search_fts_delete AFTER DELETE ON activities BEGIN
             INSERT INTO activity_search_fts(activity_search_fts, rowid, brief) VALUES ('delete', old.rowid, old.brief);
         END;
         CREATE TRIGGER IF NOT EXISTS activity_search_fts_update AFTER UPDATE OF brief ON activities
         WHEN OLD.brief IS NOT NEW.brief BEGIN
             INSERT INTO activity_search_fts(activity_search_fts, rowid, brief) VALUES ('delete', old.rowid, old.brief);
             INSERT INTO activity_search_fts(rowid, brief) VALUES (new.rowid, new.brief);
         END;",
    )?;
    Ok(())
}

/// The ticket numbers (`rowid`s) whose title, reference, body or an Activity brief the
/// trigram indexes say may hold the phrase bound to the parameter `phrase` names, which
/// is read twice. Every one of them is then checked with the comparison search has always made.
fn trigram_hits(phrase: &str, include_activities: bool) -> String {
    if include_activities {
        format!(
            "SELECT rowid FROM ticket_search_fts WHERE ticket_search_fts MATCH {phrase}
             UNION SELECT ht.number FROM activity_search_fts JOIN activities ha ON ha.rowid = activity_search_fts.rowid JOIN tickets ht ON ht.id = ha.ticket_id WHERE activity_search_fts MATCH {phrase}"
        )
    } else {
        format!("SELECT rowid FROM ticket_search_fts WHERE ticket_search_fts MATCH {phrase}")
    }
}

/// The `trashed` term of a page query. Newest first, a page reads tickets in number order
/// and stops at the page's end; the `+` keeps SQLite from reading the trashed and status
/// index instead, which would make it sort every ticket to find the first few.
pub(crate) fn trashed_column(order: TicketOrder) -> &'static str {
    match order {
        TicketOrder::Newest => "+t.trashed",
        TicketOrder::Workflow | TicketOrder::Type => "t.trashed",
    }
}

fn has_non_status_filters(filter: &TicketFilter) -> bool {
    !filter.query.is_empty()
        || filter.project.is_some()
        || filter.unlinked
        || filter.workspace_status_scope
        || filter.plan.is_some()
        || filter.board_unmapped_status
        || filter.board_kind.is_some()
        || !filter.project_statuses.is_empty()
        || !filter.tags.is_empty()
        || !filter.tag_ids.is_empty()
        || !filter.tag_groups.is_empty()
        || filter.ticket_types.is_some()
        || filter.availability.is_some()
        || filter.family.is_some()
        || filter.source.is_some()
        || !filter.fields.is_empty()
        || filter.sort.is_some()
}

fn is_updated_desc(filter: &TicketFilter) -> bool {
    filter
        .sort
        .as_ref()
        .is_some_and(|s| s.by == "updated" && s.descending)
}

fn effective_order(filter: &TicketFilter, has_project_statuses: bool) -> TicketOrder {
    if filter.order != TicketOrder::Type
        && !has_project_statuses
        && filter.status.is_some()
        && filter.project_statuses.is_empty()
        && ((filter.sort.is_none() && filter.fields.is_empty()) || is_updated_desc(filter))
    {
        TicketOrder::Newest
    } else {
        filter.order
    }
}

fn trashed_column_for(filter: &TicketFilter, order: TicketOrder) -> &'static str {
    if filter.plan.is_some()
        || (is_updated_desc(filter) && filter.project.is_none())
        || filter
            .ticket_types
            .as_ref()
            .is_some_and(|types| !types.include_empty && !types.ids.is_empty())
    {
        "t.trashed"
    } else {
        trashed_column(order)
    }
}

/// The `(order_sql, outer_order)` of a page when no custom status columns affect workflow rank.
fn simple_order_clauses(
    order: TicketOrder,
    sorted: &crate::field_views::Sorted,
) -> (String, String) {
    match order {
        TicketOrder::Newest | TicketOrder::Type => (
            format!(" ORDER BY {}", sorted.order),
            format!(" ORDER BY {}", rewrite_outer_order(&sorted.outer_order)),
        ),
        TicketOrder::Workflow => {
            let status_order = Status::workflow_order_sql("t.status");
            (
                format!(" ORDER BY {status_order}, {}", sorted.order),
                format!(
                    " ORDER BY {status_order}, {}",
                    rewrite_outer_order(&sorted.outer_order)
                ),
            )
        }
    }
}

struct PageOrder {
    workflow_layout: Option<crate::status_columns::BoardStatusLayout>,
    has_types: bool,
}

/// Builds the `WITH page AS MATERIALIZED (...)` prefix and the outer `ORDER BY ...` suffix,
/// appending any workflow-order bind parameters to `values` (before `LIMIT ? OFFSET ?`).
fn page_cte_sql(
    connection: &Connection,
    filter: &TicketFilter,
    sorted: &crate::field_views::Sorted,
    groups: &PageOrder,
    conditions: &str,
    include_sort_value: bool,
    values: &mut Vec<Value>,
) -> Result<(String, String), Error> {
    let order = if filter.order == TicketOrder::Type && !groups.has_types {
        TicketOrder::Newest
    } else {
        effective_order(filter, groups.workflow_layout.is_some())
    };
    let trashed = trashed_column_for(filter, order);
    let grouped_order = match (order, groups.workflow_layout.as_ref()) {
        (TicketOrder::Workflow, Some(layout)) => Some((
            crate::status_columns::workflow_order_sql(
                connection,
                filter,
                layout,
                &sorted.order,
                values,
            )?,
            "",
        )),
        (TicketOrder::Type, _) => Some((
            format!(
                " ORDER BY ty.id IS NULL, ty.position, ty.name COLLATE NOCASE, ty.id, {}",
                sorted.order
            ),
            " LEFT JOIN ticket_types ty ON ty.id = t.type_id",
        )),
        _ => None,
    };
    if let Some((order_sql, join)) = grouped_order {
        let forward = if include_sort_value {
            sorted.value_keys
        } else {
            ""
        };
        let cte = format!(
            "WITH page AS MATERIALIZED ( \
                 SELECT _rowid{forward}, ROW_NUMBER() OVER () AS _pos FROM ( \
                     SELECT t.rowid AS _rowid{} \
                       FROM tickets t{}{join} \
                      WHERE {trashed} = 0{conditions}{order_sql} LIMIT ? OFFSET ? \
                 ) \
             )",
            sorted.key_columns, sorted.join,
        );
        Ok((cte, " ORDER BY p._pos".to_owned()))
    } else {
        let (order_sql, outer_order) = simple_order_clauses(order, sorted);
        let cte = format!(
            "WITH page AS MATERIALIZED ( \
                 SELECT t.rowid AS _rowid{} \
                   FROM tickets t{} \
                  WHERE {trashed} = 0{conditions}{order_sql} LIMIT ? OFFSET ? \
             )",
            sorted.key_columns, sorted.join,
        );
        Ok((cte, outer_order))
    }
}

fn resolve_page_order(
    workspace: &Workspace,
    connection: &Connection,
    filter: &TicketFilter,
    presence: crate::hydrate::TablePresence,
) -> Result<PageOrder, Error> {
    let workflow_layout = if filter.order == TicketOrder::Workflow && presence.project_statuses {
        let layout = crate::status_columns::board_layout(
            workspace,
            connection,
            filter,
            presence.ticket_types,
        )?;
        (!layout.columns.is_empty()).then_some(layout)
    } else {
        None
    };
    Ok(PageOrder {
        workflow_layout,
        has_types: presence.ticket_types,
    })
}

const SPARSE_STATUS_PROBE_LIMIT: i64 = 512;
const SPARSE_TAG_PROBE_LIMIT: i64 = 512;

struct WorkflowBucket {
    status: Status,
    take: i64,
    skip: i64,
    use_index: bool,
}

fn probe_status_count(connection: &Connection, status: &str) -> Result<i64, Error> {
    Ok(connection
        .prepare_cached(
            "SELECT COUNT(*) FROM (SELECT 1 FROM tickets WHERE trashed = 0 AND status = ?1 LIMIT 512)",
        )?
        .query_row([status], |row| row.get(0))?)
}

fn workflow_status_counts(connection: &Connection) -> Result<[i64; 6], Error> {
    let mut counts = [0_i64; 6];
    let mut statement = connection
        .prepare_cached("SELECT status, COUNT(*) FROM tickets WHERE trashed = 0 GROUP BY status")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let status: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        if let Ok(status) = status.parse::<Status>() {
            counts[status.workflow_rank() as usize] = count;
        }
    }
    Ok(counts)
}

fn plan_workflow_buckets(counts: &[i64; 6], limit: i64, offset: i64) -> Vec<WorkflowBucket> {
    let total: i64 = counts.iter().copied().sum();
    if total == 0 || limit <= 0 || offset >= total {
        return Vec::new();
    }
    let mut buckets = Vec::new();
    let mut prior: i64 = 0;
    let mut remaining = limit;
    for (index, &status) in Status::WORKFLOW_ORDER.iter().enumerate() {
        let cur_cnt = counts[index];
        if cur_cnt <= 0 {
            continue;
        }
        let bucket_end = prior.saturating_add(cur_cnt);
        if bucket_end > offset && remaining > 0 {
            let skip = (offset - prior).max(0);
            let available = cur_cnt - skip;
            let take = remaining.min(available);
            if take > 0 {
                let use_index = cur_cnt <= SPARSE_STATUS_PROBE_LIMIT
                    || i128::from(skip + take) * i128::from(total)
                        > i128::from(cur_cnt) * i128::from(cur_cnt) / 4;
                buckets.push(WorkflowBucket {
                    status,
                    take,
                    skip,
                    use_index,
                });
                remaining -= take;
                if remaining == 0 {
                    break;
                }
            }
        }
        prior = bucket_end;
    }
    buckets
}

fn workflow_bucketed_inlined_sql(
    outer_columns: &str,
    activity_join: &str,
    buckets: &[WorkflowBucket],
) -> (String, Vec<Value>) {
    if let [only] = buckets {
        return (
            fixed_status_inlined_sql(outer_columns, activity_join, only.use_index),
            vec![
                only.status.to_string().into(),
                only.take.into(),
                only.skip.into(),
            ],
        );
    }
    let mut arms = Vec::with_capacity(buckets.len());
    let mut values = Vec::with_capacity(buckets.len() * 3);
    for (pos, bucket) in buckets.iter().enumerate() {
        let trashed = if bucket.use_index {
            "t.trashed"
        } else {
            "+t.trashed"
        };
        arms.push(format!(
            "SELECT * FROM ( \
                 SELECT t.rowid AS _rowid, {pos} AS _bucket, t.number FROM tickets t \
                  WHERE {trashed} = 0 AND t.status = ? \
                  ORDER BY t.number DESC \
                  LIMIT ? OFFSET ? \
             )"
        ));
        values.push(bucket.status.to_string().into());
        values.push(bucket.take.into());
        values.push(bucket.skip.into());
    }
    let sql = format!(
        "WITH page AS MATERIALIZED ({}) \
         SELECT {outer_columns} \
           FROM page p \
           JOIN tickets t ON t.rowid = p._rowid \
           {activity_join} \
          ORDER BY p._bucket, p.number DESC",
        arms.join(" UNION ALL ")
    );
    (sql, values)
}

fn fixed_status_inlined_sql(outer_columns: &str, activity_join: &str, use_index: bool) -> String {
    let trashed = if use_index { "t.trashed" } else { "+t.trashed" };
    format!(
        "WITH page AS MATERIALIZED ( \
             SELECT t.rowid AS _rowid, t.number FROM tickets t \
              WHERE {trashed} = 0 AND t.status = ?1 \
              ORDER BY t.number DESC \
              LIMIT ?2 OFFSET ?3 \
         ) \
         SELECT {outer_columns} \
           FROM page p \
           JOIN tickets t ON t.rowid = p._rowid \
           {activity_join} \
          ORDER BY p.number DESC"
    )
}

fn rewrite_outer_order(outer_order: &str) -> String {
    outer_order
        .replace("t._sk0", "p._sk0")
        .replace("t._sk1", "p._sk1")
}

/// Four-table presence snapshot for filter conditions so empty auxiliary tables skip
/// correlated subqueries in listing and counting queries alike.
#[derive(Debug, Clone, Copy)]
struct FilterPresence {
    activities: bool,
    external_ownership: bool,
    dependencies: bool,
    ticket_tags: bool,
    ticket_types: bool,
}

impl From<crate::hydrate::TablePresence> for FilterPresence {
    fn from(presence: crate::hydrate::TablePresence) -> Self {
        Self {
            activities: presence.activities,
            external_ownership: presence.external_ownership,
            dependencies: presence.dependencies,
            ticket_tags: presence.ticket_tags,
            ticket_types: presence.ticket_types,
        }
    }
}

impl FilterPresence {
    fn probe(connection: &Connection) -> Result<Self, Error> {
        Ok(connection
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM activities),
                        EXISTS(SELECT 1 FROM external_ownership),
                        EXISTS(SELECT 1 FROM dependencies),
                        EXISTS(SELECT 1 FROM ticket_tags),
                        EXISTS(SELECT 1 FROM ticket_types WHERE trashed = 0)",
            )?
            .query_row([], |row| {
                Ok(Self {
                    activities: row.get(0)?,
                    external_ownership: row.get(1)?,
                    dependencies: row.get(2)?,
                    ticket_tags: row.get(3)?,
                    ticket_types: row.get(4)?,
                })
            })?)
    }
}

fn needs_filter_presence(filter: &TicketFilter) -> bool {
    matches!(SearchQuery::of(&filter.query), SearchQuery::Long { .. })
        || filter.availability.is_some()
        || filter.source.is_some()
        || !filter.tags.is_empty()
        || !filter.tag_ids.is_empty()
        || !filter.tag_groups.is_empty()
}

/// What a search for some text reads. A trigram index can only narrow a search for three
/// or more characters; a shorter one matches only what every row shows, the title (and
/// for `search_tickets` the reference), instead of reading every body.
enum SearchQuery<'a> {
    Empty,
    Short(&'a str),
    Long {
        text: &'a str,
        /// The text as one FTS5 phrase: quoted, its quotes doubled, so no character in
        /// it is read as query syntax.
        phrase: String,
    },
}

impl<'a> SearchQuery<'a> {
    fn of(text: &'a str) -> Self {
        match text.chars().count() {
            0 => Self::Empty,
            1 | 2 => Self::Short(text),
            _ => Self::Long {
                text,
                phrase: format!("\"{}\"", text.replace('"', "\"\"")),
            },
        }
    }
}

/// Columns projected for [`TicketMetadata`] queries; matches [`ticket_metadata_from_row`].
pub(crate) fn metadata_columns() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "t.id, t.reference, t.title, t.status, t.trashed, t.project_id, t.plan_id, t.updated_at, {}, {}",
            crate::readiness::indicator_sql("t"),
            crate::statuses::ref_sql("t")
        )
    })
}

fn metadata_columns_with(presence: crate::hydrate::TablePresence) -> String {
    let status_col = if presence.project_statuses {
        "t.project_status_id"
    } else {
        "NULL"
    };
    let type_col = if presence.ticket_types {
        "t.type_id"
    } else {
        "NULL"
    };
    format!(
        "t.id, t.reference, t.title, t.status, t.trashed, t.project_id, t.plan_id, t.updated_at, {}, {status_col}, {type_col}",
        crate::readiness::indicator_sql_with(
            "t",
            presence.external_ownership,
            presence.dependencies,
        ),
    )
}

type MetadataRow = (TicketMetadata, Option<String>, Option<String>);

fn ticket_metadata_raw_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MetadataRow> {
    let status: String = row.get(3)?;
    Ok((
        TicketMetadata {
            id: row.get(0)?,
            reference: row.get(1)?,
            title: row.get(2)?,
            status: status.parse().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    3,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
            trashed: row.get(4)?,
            project_id: row.get(5)?,
            plan_id: row.get(6)?,
            availability: row.get(8)?,
            updated_at: row.get(7)?,
            project_status: None,
            source: None,
            prerequisites: None,
        },
        row.get(9)?,
        row.get(10)?,
    ))
}

pub(crate) fn ticket_metadata_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<TicketMetadata> {
    let status: String = row.get(3)?;
    Ok(TicketMetadata {
        id: row.get(0)?,
        reference: row.get(1)?,
        title: row.get(2)?,
        status: status.parse().map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        trashed: row.get(4)?,
        project_id: row.get(5)?,
        plan_id: row.get(6)?,
        availability: row.get(8)?,
        updated_at: row.get(7)?,
        project_status: row.get(9)?,
        source: None,
        prerequisites: None,
    })
}

/// Hydrates bounded prerequisites (up to 50 per ticket) and source availability projections
/// onto `items`. Returns `true` if any ticket had more than 50 prerequisites (omitted).
pub(crate) fn hydrate_metadata_details(
    tx: &Connection,
    items: &mut [TicketMetadata],
) -> Result<bool, Error> {
    if items.is_empty() {
        return Ok(false);
    }
    let presence = crate::hydrate::TablePresence::probe(tx)?;
    hydrate_metadata_details_with(tx, items, presence)
}

fn hydrate_metadata_details_with(
    tx: &Connection,
    items: &mut [TicketMetadata],
    presence: crate::hydrate::TablePresence,
) -> Result<bool, Error> {
    if items.is_empty() {
        return Ok(false);
    }
    let ids_json = if presence.external_identities || presence.dependencies {
        Some(serde_json::to_string(
            &items
                .iter()
                .map(|ticket| ticket.id.as_str())
                .collect::<Vec<_>>(),
        )?)
    } else {
        None
    };
    let sourced: std::collections::HashSet<String> = if presence.external_identities
        && let Some(ids_json) = ids_json.as_deref()
    {
        let mut sourced_stmt = tx.prepare_cached(
            "SELECT ticket_id FROM external_identities WHERE ticket_id IN (SELECT value FROM json_each(?1))",
        )?;
        sourced_stmt
            .query_map([ids_json], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    } else {
        std::collections::HashSet::new()
    };
    let mut by_ticket: std::collections::HashMap<String, Vec<crate::relationships::Prerequisite>> =
        std::collections::HashMap::new();
    if presence.dependencies
        && let Some(ids_json) = ids_json.as_deref()
    {
        let (project_col, status_col) = if presence.project_statuses {
            ("t.project_id", "t.project_status_id")
        } else {
            ("NULL", "NULL")
        };
        let mut prereq_stmt = tx.prepare_cached(&format!(
            "SELECT dependent_id, reference, title, status, trashed, project_id, project_status_id
             FROM (
                 SELECT d.dependent_id, t.reference, t.title, t.status, t.trashed, t.number,
                        {project_col} AS project_id,
                        {status_col} AS project_status_id,
                        ROW_NUMBER() OVER (PARTITION BY d.dependent_id ORDER BY d.blocker_id) AS rn
                 FROM dependencies d
                 JOIN tickets t ON t.id = d.blocker_id
                 WHERE d.dependent_id IN (SELECT value FROM json_each(?1))
             )
             WHERE rn <= 51
             ORDER BY dependent_id, number",
        ))?;
        let mut raw: Vec<(
            String,
            crate::relationships::Prerequisite,
            Option<String>,
            Option<String>,
        )> = prereq_stmt
            .query_map([ids_json], |row| {
                let status: String = row.get(3)?;
                let status: Status = status.parse().map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        3,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
                Ok((
                    row.get::<_, String>(0)?,
                    crate::relationships::Prerequisite {
                        reference: row.get(1)?,
                        title: row.get(2)?,
                        trashed: row.get(4)?,
                        project_status: None,
                        unresolved: crate::readiness::unresolved(status),
                        status,
                    },
                    row.get(5)?,
                    row.get(6)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        drop(prereq_stmt);
        if presence.project_statuses && !raw.is_empty() {
            let keys: Vec<_> = raw
                .iter()
                .map(|(_, blocker, project_id, stored)| {
                    (project_id.as_deref(), blocker.status, stored.as_deref())
                })
                .collect();
            let refs = crate::statuses::hydrate_refs(tx, &keys)?;
            for ((_, blocker, _, _), status_ref) in raw.iter_mut().zip(refs) {
                blocker.project_status = status_ref;
            }
        }
        for (ticket_id, blocker, _, _) in raw {
            by_ticket.entry(ticket_id).or_default().push(blocker);
        }
    }
    let sourced_ids: Vec<&str> = if sourced.is_empty() {
        Vec::new()
    } else {
        items
            .iter()
            .filter(|ticket| sourced.contains(&ticket.id))
            .map(|ticket| ticket.id.as_str())
            .collect()
    };
    let mut availability = if sourced_ids.is_empty() {
        std::collections::HashMap::new()
    } else {
        crate::source::availability_projections(tx, &sourced_ids)?
    };
    let mut omitted = false;
    for ticket in items {
        ticket.source = availability.remove(&ticket.id);
        let mut blockers = by_ticket.remove(&ticket.id).unwrap_or_default();
        omitted |= blockers.len() > 50;
        blockers.truncate(50);
        ticket.prerequisites = Some(blockers);
    }
    Ok(omitted)
}

impl Workspace {
    /// The conditions a filter adds to `tickets t WHERE t.trashed = 0`, as `" AND ..."` clauses.
    /// Listing and counting share them, so a count always describes the tickets the list pages
    /// through.
    pub(crate) fn filter_conditions(
        &self,
        filter: &TicketFilter,
    ) -> Result<(String, Vec<Value>), Error> {
        let presence = if needs_filter_presence(filter) {
            Some(FilterPresence::probe(&self.connection)?)
        } else {
            None
        };
        self.filter_conditions_with(filter, presence, true)
    }

    fn filter_conditions_with(
        &self,
        filter: &TicketFilter,
        presence: Option<FilterPresence>,
        drive_tags_always: bool,
    ) -> Result<(String, Vec<Value>), Error> {
        if let Some(project) = &filter.project {
            crate::projects::exists(&self.connection, project)?;
        }
        if let Some(plan) = &filter.plan {
            crate::plans::get(&self.connection, plan)?;
        }
        let family = filter
            .family
            .as_ref()
            .map(|reference| relationships::id(&self.connection, reference))
            .transpose()?;
        let mut sql = String::new();
        let mut values: Vec<Value> = Vec::new();
        match SearchQuery::of(&filter.query) {
            SearchQuery::Empty => {}
            SearchQuery::Short(query) => {
                sql.push_str(" AND instr(lower(t.title), ?) > 0");
                values.push(query.to_ascii_lowercase().into());
            }
            SearchQuery::Long { text, phrase } => {
                let lower = text.to_ascii_lowercase();
                let include_activities = presence.is_none_or(|p| p.activities);
                if include_activities {
                    sql.push_str(&format!(
                        " AND t.number IN ({}) AND (instr(lower(t.title), ?) > 0 OR instr(lower(t.body), ?) > 0 OR EXISTS (SELECT 1 FROM activities n WHERE n.ticket_id = t.id AND instr(lower(n.brief), ?) > 0))",
                        trigram_hits("?", true)
                    ));
                    values.push(phrase.clone().into());
                    values.push(phrase.into());
                    values.push(lower.clone().into());
                    values.push(lower.clone().into());
                    values.push(lower.into());
                } else {
                    sql.push_str(&format!(
                        " AND t.number IN ({}) AND (instr(lower(t.title), ?) > 0 OR instr(lower(t.body), ?) > 0)",
                        trigram_hits("?", false)
                    ));
                    values.push(phrase.into());
                    values.push(lower.clone().into());
                    values.push(lower.into());
                }
            }
        }
        if let Some(project) = &filter.project {
            sql.push_str(" AND t.project_id = ?");
            values.push(project.clone().into());
        }
        if filter.unlinked {
            sql.push_str(" AND t.project_id IS NULL");
        }
        if filter.workspace_status_scope {
            sql.push_str(&crate::status_columns::workspace_scope_condition(
                self,
                &self.connection,
                filter,
                &mut values,
            )?);
        }
        if let Some(plan) = &filter.plan {
            sql.push_str(" AND t.plan_id = ?");
            values.push(plan.clone().into());
        }
        if let Some(kind) = filter.board_kind {
            sql.push_str(&crate::status_columns::board_kind_condition());
            values.push(kind.to_string().into());
        }
        if filter.status.is_some() || !filter.project_statuses.is_empty() {
            let (any, more) = crate::status_columns::condition(self, &self.connection, filter)?;
            sql.push_str(&any);
            values.extend(more);
        }
        if let Some(types) = &filter.ticket_types {
            let active = active_type_ids(&self.connection, types)?;
            push_type_condition(&mut sql, &mut values, &active, types.include_empty)?;
        }
        let aliases = if presence.is_none_or(|p| p.ticket_types)
            && (!filter.tags.is_empty()
                || !filter.tag_ids.is_empty()
                || !filter.tag_groups.is_empty())
        {
            crate::workflows::tag_conversion::aliases(&self.connection)?
        } else {
            Default::default()
        };
        let has_ticket_tags = !aliases.is_empty() || presence.is_none_or(|p| p.ticket_tags);
        let mut required_tags: Vec<String> = Vec::new();
        let mut positive_groups: Vec<Vec<String>> = Vec::new();
        let mut tags_impossible = false;
        if !filter.tags.is_empty() {
            let mut normalized = Vec::with_capacity(filter.tags.len());
            for tag in &filter.tags {
                let tag = tag.trim().to_lowercase();
                if tag.is_empty() {
                    return Err(Error::EmptyTag);
                }
                normalized.push(tag);
            }
            if has_ticket_tags {
                for tag in normalized {
                    if !required_tags.contains(&tag) {
                        required_tags.push(tag);
                    }
                }
            } else {
                tags_impossible = true;
            }
        }
        if !filter.tag_ids.is_empty() {
            if has_ticket_tags && !tags_impossible {
                let mut lookup = self
                    .connection
                    .prepare_cached("SELECT tag_name FROM ticket_tag_definitions WHERE id = ?1")?;
                for tag_id in &filter.tag_ids {
                    let tag_name: Option<String> =
                        lookup.query_row([tag_id], |row| row.get(0)).optional()?;
                    match tag_name {
                        Some(tag_name) => {
                            if !required_tags.contains(&tag_name) {
                                required_tags.push(tag_name);
                            }
                        }
                        None => {
                            tags_impossible = true;
                            break;
                        }
                    }
                }
            } else {
                tags_impossible = true;
            }
        }
        if !filter.tag_groups.is_empty() {
            let mut group_exists_stmt = self.connection.prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM ticket_tag_groups WHERE id = ?1 AND (scope & 1) <> 0)",
            )?;
            let mut group_tags_stmt = self.connection.prepare_cached(
                "SELECT id, tag_name FROM ticket_tag_definitions WHERE group_id = ?1",
            )?;
            for group in &filter.tag_groups {
                if group.tag_ids.is_empty() && !group.include_empty {
                    continue;
                }
                let active: bool =
                    group_exists_stmt.query_row([&group.group_id], |row| row.get(0))?;
                if !active {
                    // A removed or out-of-scope group cannot match even an empty choice.
                    tags_impossible = true;
                    continue;
                }
                if !has_ticket_tags {
                    if !group.include_empty {
                        tags_impossible = true;
                    }
                    continue;
                }
                let mut wanted = Vec::new();
                let mut excluded = Vec::new();
                let mut rows = group_tags_stmt.query([&group.group_id])?;
                while let Some(row) = rows.next()? {
                    let id: String = row.get(0)?;
                    let tag_name: String = row.get(1)?;
                    if group.tag_ids.iter().any(|choice| choice == &id) {
                        wanted.push(tag_name);
                    } else {
                        excluded.push(tag_name);
                    }
                }
                if wanted
                    .iter()
                    .chain(&excluded)
                    .any(|name| aliases.contains_key(name))
                {
                    let wanted_types = wanted
                        .iter()
                        .filter_map(|name| aliases.get(name))
                        .collect::<Vec<_>>();
                    let all_types = wanted
                        .iter()
                        .chain(&excluded)
                        .filter_map(|name| aliases.get(name))
                        .collect::<Vec<_>>();
                    sql.push_str(
                        " AND (COALESCE(t.type_id IN (SELECT value FROM json_each(?)), 0)
                        OR EXISTS (SELECT 1 FROM ticket_tags tt WHERE tt.ticket_id = t.id
                                   AND tt.tag_name IN (SELECT value FROM json_each(?)))",
                    );
                    values.push(serde_json::to_string(&wanted_types)?.into());
                    values.push(serde_json::to_string(&wanted)?.into());
                    if group.include_empty {
                        let all_tags = wanted.iter().chain(&excluded).collect::<Vec<_>>();
                        sql.push_str(
                            " OR (NOT COALESCE(t.type_id IN (SELECT value FROM json_each(?)), 0)
                            AND NOT EXISTS (SELECT 1 FROM ticket_tags tt WHERE tt.ticket_id = t.id
                                            AND tt.tag_name IN (SELECT value FROM json_each(?))))",
                        );
                        values.push(serde_json::to_string(&all_types)?.into());
                        values.push(serde_json::to_string(&all_tags)?.into());
                    }
                    sql.push(')');
                } else if group.include_empty {
                    // Each ticket holds at most one tag per group, so matching `wanted` or empty
                    // is equivalent to holding none of the remaining tags in this group.
                    match excluded.as_slice() {
                        [] => {}
                        [only] => {
                            sql.push_str(" AND NOT EXISTS (SELECT 1 FROM ticket_tags tt WHERE tt.ticket_id = t.id AND tt.tag_name = ?)");
                            values.push(only.clone().into());
                        }
                        _ => {
                            sql.push_str(" AND NOT EXISTS (SELECT 1 FROM ticket_tags tt WHERE tt.ticket_id = t.id AND tt.tag_name IN (SELECT value FROM json_each(?)))");
                            values.push(serde_json::to_string(&excluded)?.into());
                        }
                    }
                } else {
                    match wanted.as_slice() {
                        [] => tags_impossible = true,
                        [only] => {
                            if !required_tags.contains(only) {
                                required_tags.push(only.clone());
                            }
                        }
                        _ => positive_groups.push(wanted),
                    }
                }
            }
        }
        required_tags.retain(|name| {
            if let Some(id) = aliases.get(name) {
                sql.push_str(" AND t.type_id = ?");
                values.push(id.clone().into());
                false
            } else {
                true
            }
        });
        if tags_impossible {
            sql.push_str(" AND 0");
        } else if !required_tags.is_empty() || !positive_groups.is_empty() {
            let mut tag_counts: std::collections::HashMap<String, i64> =
                std::collections::HashMap::new();
            let mut empty_match = false;
            let mut live_groups: Vec<(Vec<String>, i64)> = Vec::new();
            {
                let mut probe_stmt = self.connection.prepare_cached(
                    "SELECT COUNT(*) FROM (SELECT 1 FROM ticket_tags WHERE tag_name = ?1 LIMIT 512)",
                )?;
                let mut probe_tag = |tag: &str| -> Result<i64, Error> {
                    if let Some(&count) = tag_counts.get(tag) {
                        return Ok(count);
                    }
                    let count: i64 = probe_stmt.query_row([tag], |row| row.get(0))?;
                    tag_counts.insert(tag.to_owned(), count);
                    Ok(count)
                };
                for tag in &required_tags {
                    if probe_tag(tag)? == 0 {
                        empty_match = true;
                        break;
                    }
                }
                if !empty_match {
                    for wanted in positive_groups {
                        let mut live = Vec::with_capacity(wanted.len());
                        let mut sum_count: i64 = 0;
                        for tag in wanted {
                            let count = probe_tag(&tag)?;
                            if count > 0 {
                                sum_count = sum_count.saturating_add(count);
                                live.push(tag);
                            }
                        }
                        match live.len() {
                            0 => {
                                empty_match = true;
                                break;
                            }
                            1 => {
                                if let Some(only) = live.into_iter().next()
                                    && !required_tags.contains(&only)
                                {
                                    required_tags.push(only);
                                }
                            }
                            _ => live_groups.push((live, sum_count)),
                        }
                    }
                }
            }
            if empty_match {
                sql.push_str(" AND 0");
            } else {
                let best_req = required_tags
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, tag)| tag_counts.get(tag).copied().map(|cnt| (idx, cnt)))
                    .min_by_key(|&(_, cnt)| cnt);
                let best_grp = live_groups
                    .iter()
                    .enumerate()
                    .map(|(idx, (_, cnt))| (idx, *cnt))
                    .min_by_key(|&(_, cnt)| cnt);
                let mut drive_req: Option<usize> = None;
                let mut drive_grp: Option<usize> = None;
                match (best_req, best_grp) {
                    (Some((req_idx, req_cnt)), Some((grp_idx, grp_cnt))) => {
                        if req_cnt <= grp_cnt {
                            if drive_tags_always || req_cnt < SPARSE_TAG_PROBE_LIMIT {
                                drive_req = Some(req_idx);
                            }
                        } else if drive_tags_always || grp_cnt < SPARSE_TAG_PROBE_LIMIT {
                            drive_grp = Some(grp_idx);
                        }
                    }
                    (Some((req_idx, req_cnt)), None) => {
                        if drive_tags_always || req_cnt < SPARSE_TAG_PROBE_LIMIT {
                            drive_req = Some(req_idx);
                        }
                    }
                    (None, Some((grp_idx, grp_cnt))) => {
                        if drive_tags_always || grp_cnt < SPARSE_TAG_PROBE_LIMIT {
                            drive_grp = Some(grp_idx);
                        }
                    }
                    (None, None) => {}
                }
                for (idx, tag) in required_tags.into_iter().enumerate() {
                    if drive_req == Some(idx) {
                        sql.push_str(" AND t.id IN (SELECT tt.ticket_id FROM ticket_tags tt WHERE tt.tag_name = ?)");
                    } else {
                        sql.push_str(" AND EXISTS (SELECT 1 FROM ticket_tags tt WHERE tt.ticket_id = t.id AND tt.tag_name = ?)");
                    }
                    values.push(tag.into());
                }
                for (idx, (wanted, _)) in live_groups.into_iter().enumerate() {
                    if drive_grp == Some(idx) {
                        sql.push_str(" AND t.id IN (SELECT tt.ticket_id FROM ticket_tags tt WHERE tt.tag_name IN (SELECT value FROM json_each(?)))");
                    } else {
                        sql.push_str(" AND EXISTS (SELECT 1 FROM ticket_tags tt WHERE tt.ticket_id = t.id AND tt.tag_name IN (SELECT value FROM json_each(?)))");
                    }
                    values.push(serde_json::to_string(&wanted)?.into());
                }
            }
        }
        if let Some(availability) = filter.availability {
            let has_external_ownership = presence.is_none_or(|p| p.external_ownership);
            let has_dependencies = presence.is_none_or(|p| p.dependencies);
            sql.push_str(" AND ");
            sql.push_str(&match availability {
                Availability::Ready => {
                    crate::readiness::ready_sql_with("t", has_external_ownership, has_dependencies)
                }
                Availability::Blocked => crate::readiness::blocked_sql_with(
                    "t",
                    has_external_ownership,
                    has_dependencies,
                ),
            });
        }
        if let Some(family) = family {
            sql.push_str(
                " AND t.id IN (SELECT ? UNION SELECT p.child_id FROM ticket_parents p WHERE p.parent_id = ?)",
            );
            values.push(family.clone().into());
            values.push(family.into());
        }
        let has_external_ownership = presence.is_none_or(|p| p.external_ownership);
        match &filter.source {
            None => {}
            Some(crate::source::SourceFilter::Local) => {
                if has_external_ownership {
                    sql.push_str(
                        " AND NOT EXISTS (SELECT 1 FROM external_ownership o WHERE o.ticket_id = t.id AND o.authority = 'external')",
                    );
                }
            }
            Some(crate::source::SourceFilter::Provider(provider)) => {
                if has_external_ownership {
                    sql.push_str(" AND EXISTS (SELECT 1 FROM external_ownership o JOIN external_identities i ON i.ticket_id = o.ticket_id WHERE o.ticket_id = t.id AND o.authority = 'external' AND i.provider = ?)");
                    values.push(provider.clone().into());
                } else {
                    sql.push_str(" AND 0");
                }
            }
        }
        let (by_field, more) = crate::field_views::conditions(&self.connection, filter)?;
        sql.push_str(&by_field);
        values.extend(more);
        Ok((sql, values))
    }

    /// Find non-trashed tickets, newest first unless the filter asks for workflow order.
    /// Each individual tag and every active group must match.
    pub fn find_tickets(&self, filter: &TicketFilter) -> Result<Vec<Ticket>, Error> {
        read_scope::run(&self.connection, |connection| {
            let presence = crate::hydrate::TablePresence::probe(connection)?;
            self.find_tickets_on(connection, filter, presence)
        })
    }

    fn find_tickets_on(
        &self,
        connection: &Connection,
        filter: &TicketFilter,
        presence: crate::hydrate::TablePresence,
    ) -> Result<Vec<Ticket>, Error> {
        let indicator = crate::readiness::indicator_sql_with(
            "t",
            presence.external_ownership,
            presence.dependencies,
        );
        let (meta_cols, activity_join) = crate::hydrate::inlined_meta_sql("t", presence);
        let outer_columns = format!(
            "t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, \
             {indicator}, t.number AS local_number, {meta_cols}"
        );
        let page_order = resolve_page_order(self, connection, filter, presence)?;
        let has_workflow_columns = page_order.workflow_layout.is_some();
        let limit = i64::from(filter.limit.clamp(1, 100));
        let offset = i64::from(filter.offset);
        let (sql, values): (String, Vec<Value>) = if filter.order == TicketOrder::Workflow
            && filter.status.is_none()
            && !has_non_status_filters(filter)
            && !has_workflow_columns
        {
            let counts = workflow_status_counts(connection)?;
            let buckets = plan_workflow_buckets(&counts, limit, offset);
            if buckets.is_empty() {
                return Ok(Vec::new());
            }
            workflow_bucketed_inlined_sql(&outer_columns, &activity_join, &buckets)
        } else if let Some(status) = filter.status
            && !has_non_status_filters(filter)
            && (filter.order == TicketOrder::Newest
                || (filter.order == TicketOrder::Workflow && !has_workflow_columns))
        {
            let status_name = status.to_string();
            let probe = probe_status_count(connection, &status_name)?;
            if probe == 0 || (probe < SPARSE_STATUS_PROBE_LIMIT && probe <= offset) {
                return Ok(Vec::new());
            }
            let use_index =
                probe < SPARSE_STATUS_PROBE_LIMIT || offset >= SPARSE_STATUS_PROBE_LIMIT;
            (
                fixed_status_inlined_sql(&outer_columns, &activity_join, use_index),
                vec![status_name.into(), limit.into(), offset.into()],
            )
        } else {
            let (conditions, mut values) =
                self.filter_conditions_with(filter, Some(presence.into()), false)?;
            let sorted = crate::field_views::sorted(connection, filter)?;
            let (page_cte, outer_order) = page_cte_sql(
                connection,
                filter,
                &sorted,
                &page_order,
                &conditions,
                false,
                &mut values,
            )?;
            let sql = format!(
                "{page_cte} \
                 SELECT {outer_columns} \
                   FROM page p \
                   JOIN tickets t ON t.rowid = p._rowid \
                   {activity_join}{outer_order}"
            );
            values.splice(0..0, sorted.join_values);
            values.push(limit.into());
            values.push(offset.into());
            (sql, values)
        };
        let mut statement = connection.prepare_cached(&sql)?;
        let pairs = statement
            .query_map(
                params_from_iter(values),
                crate::hydrate::listed_ticket_with_meta_from_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let mut tickets = Vec::with_capacity(pairs.len());
        let mut flags = Vec::with_capacity(pairs.len());
        for (ticket, meta_flags) in pairs {
            tickets.push(ticket);
            flags.push(meta_flags);
        }
        crate::hydrate::hydrate_inlined_with_presence(connection, &mut tickets, &flags, presence)?;
        Ok(tickets)
    }

    /// The `limit` tickets out of the Trash whose content or organization changed last,
    /// most recent first.
    pub fn active_tickets(&self, limit: usize) -> Result<Vec<ActiveTicket>, Error> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {} FROM tickets WHERE trashed = 0 ORDER BY updated_at DESC, number DESC LIMIT ?1",
            active_columns()
        ))?;
        Ok(statement
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], active_from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// The page [`Workspace::find_tickets`] finds, as the rows of a list or board: no
    /// bodies, and each relationship read once for the page.
    pub fn find_ticket_rows(&self, filter: &TicketFilter) -> Result<Vec<TicketRow>, Error> {
        Ok(self.ticket_row_page(filter, false)?.rows)
    }

    /// Read at most the requested number of compact rows and say whether more match.
    pub fn find_ticket_row_page(&self, filter: &TicketFilter) -> Result<TicketRowPage, Error> {
        self.ticket_row_page(filter, true)
    }

    fn ticket_row_page(
        &self,
        filter: &TicketFilter,
        look_ahead: bool,
    ) -> Result<TicketRowPage, Error> {
        let limit = filter.limit.clamp(1, 100);
        let fetch_limit = i64::from(limit) + i64::from(look_ahead);
        let offset = i64::from(filter.offset);
        read_scope::run(&self.connection, |connection| {
            let presence = crate::hydrate::TablePresence::probe(connection)?;
            let page_order = resolve_page_order(self, connection, filter, presence)?;
            let has_workflow_columns = page_order.workflow_layout.is_some();
            let status_col = if presence.project_statuses {
                "t.project_status_id"
            } else {
                "NULL"
            };
            let base_columns = format!(
                "t.id, t.reference, t.title, t.status, t.trashed, t.project_id, t.plan_id, t.updated_at, {}, t.number, {status_col}, {}, {}",
                crate::readiness::indicator_sql_with(
                    "t",
                    presence.external_ownership,
                    presence.dependencies,
                ),
                crate::assigned_agent::ref_sql("t"),
                crate::workflows::list_ref_sql("t", presence.ticket_types),
            );
            let (sql, values): (String, Vec<Value>) = if filter.order == TicketOrder::Workflow
                && filter.status.is_none()
                && !has_non_status_filters(filter)
                && !has_workflow_columns
            {
                let counts = workflow_status_counts(connection)?;
                let buckets = plan_workflow_buckets(&counts, fetch_limit, offset);
                if buckets.is_empty() {
                    return Ok(TicketRowPage {
                        rows: Vec::new(),
                        next_offset: None,
                    });
                }
                let columns = format!("{base_columns}, NULL");
                workflow_bucketed_inlined_sql(&columns, "", &buckets)
            } else if let Some(status) = filter.status
                && !has_non_status_filters(filter)
                && (filter.order == TicketOrder::Newest
                    || (filter.order == TicketOrder::Workflow && !has_workflow_columns))
            {
                let status_name = status.to_string();
                let probe = probe_status_count(connection, &status_name)?;
                if probe == 0 || (probe < SPARSE_STATUS_PROBE_LIMIT && probe <= offset) {
                    return Ok(TicketRowPage {
                        rows: Vec::new(),
                        next_offset: None,
                    });
                }
                let use_index =
                    probe < SPARSE_STATUS_PROBE_LIMIT || offset >= SPARSE_STATUS_PROBE_LIMIT;
                let columns = format!("{base_columns}, NULL");
                (
                    fixed_status_inlined_sql(&columns, "", use_index),
                    vec![status_name.into(), fetch_limit.into(), offset.into()],
                )
            } else {
                let (conditions, mut values) =
                    self.filter_conditions_with(filter, Some(presence.into()), false)?;
                let sorted = crate::field_views::sorted(connection, filter)?;
                let (page_cte, outer_order) = page_cte_sql(
                    connection,
                    filter,
                    &sorted,
                    &page_order,
                    &conditions,
                    true,
                    &mut values,
                )?;
                let sql = format!(
                    "{page_cte} \
                     SELECT {base_columns}, {} \
                       FROM page p \
                       JOIN tickets t ON t.rowid = p._rowid{outer_order}",
                    sorted.value,
                );
                values.splice(0..0, sorted.join_values);
                values.push(fetch_limit.into());
                values.push(offset.into());
                values.extend(sorted.value_values);
                (sql, values)
            };
            let mut statement = connection.prepare_cached(&sql)?;
            let pairs = statement
                .query_map(params_from_iter(values), |row| {
                    Ok((
                        TicketRow {
                            id: row.get(0)?,
                            reference: row.get(1)?,
                            title: row.get(2)?,
                            status: row.get::<_, String>(3)?.parse().map_err(|error| {
                                rusqlite::Error::FromSqlConversionFailure(
                                    3,
                                    rusqlite::types::Type::Text,
                                    Box::new(error),
                                )
                            })?,
                            trashed: row.get(4)?,
                            project_id: row.get(5)?,
                            plan_id: row.get(6)?,
                            updated_at: row.get(7)?,
                            availability: row.get(8)?,
                            local_number: row.get(9)?,
                            project_status: None,
                            assigned_agent: row.get(11)?,
                            ticket_type: row.get(12)?,
                            fields: Vec::new(),
                            tags: Vec::new(),
                            latest_update: None,
                            source: None,
                            parent: None,
                            duplicate_of: None,
                            prerequisites: PrerequisiteCounts::default(),
                            first_unresolved: None,
                            publication_pending: false,
                            cover_image: None,
                            sort_value: row.get(13)?,
                        },
                        row.get::<_, Option<String>>(10)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let next_offset =
                (pairs.len() > limit as usize).then(|| filter.offset.saturating_add(limit));
            let take = pairs.len().min(limit as usize);
            let mut rows = Vec::with_capacity(take);
            let mut stored_status_ids = if presence.project_statuses {
                Vec::with_capacity(take)
            } else {
                Vec::new()
            };
            for (row, stored_status_id) in pairs.into_iter().take(take) {
                rows.push(row);
                if presence.project_statuses {
                    stored_status_ids.push(stored_status_id);
                }
            }
            if !rows.is_empty() && presence.project_statuses {
                let keys: Vec<_> = rows
                    .iter()
                    .zip(&stored_status_ids)
                    .map(|(row, stored)| {
                        (
                            row.project_id.as_deref(),
                            row.ticket_type
                                .as_ref()
                                .map(|ticket_type| ticket_type.id.as_str()),
                            row.status,
                            stored.as_deref(),
                        )
                    })
                    .collect();
                let refs = crate::statuses::hydrate_typed_refs(connection, &keys)?;
                for (row, status_ref) in rows.iter_mut().zip(refs) {
                    row.project_status = status_ref;
                }
            }
            if !rows.is_empty() && presence.ticket_field_values {
                let ids = serde_json::to_string(
                    &rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
                )?;
                let mut fields_by_ticket = crate::fields::of_tickets(connection, &ids)?;
                for row in &mut rows {
                    if let Some(fields) = fields_by_ticket.remove(&row.id) {
                        row.fields = fields;
                    }
                }
            }
            crate::hydrate::rows_with_presence(connection, &mut rows, presence)?;
            Ok(TicketRowPage { rows, next_offset })
        })
    }

    /// Metadata projection of the existing filtered page, limited to `selection` when
    /// given. Body, activity, parent, child and unrelated source payloads are never
    /// selected or hydrated. Flow may request at most 50 prerequisite values per Ticket;
    /// omissions are explicit.
    pub fn find_ticket_metadata(
        &self,
        filter: &TicketFilter,
        selection: Option<MetadataSelection<'_>>,
        prerequisites: bool,
    ) -> Result<TicketMetadataPage, Error> {
        read_scope::run(&self.connection, |tx| {
            let presence = crate::hydrate::TablePresence::probe(tx)?;
            let page_order = resolve_page_order(self, tx, filter, presence)?;
            let has_workflow_columns = page_order.workflow_layout.is_some();
            let columns = metadata_columns_with(presence);
            let limit = i64::from(filter.limit.clamp(1, 100));
            let offset = i64::from(filter.offset);
            let (sql, values): (String, Vec<Value>) = if selection.is_none()
                && filter.order == TicketOrder::Workflow
                && filter.status.is_none()
                && !has_non_status_filters(filter)
                && !has_workflow_columns
            {
                let counts = workflow_status_counts(tx)?;
                let buckets = plan_workflow_buckets(&counts, limit, offset);
                if buckets.is_empty() {
                    return Ok(TicketMetadataPage {
                        items: Vec::new(),
                        omitted: false,
                    });
                }
                workflow_bucketed_inlined_sql(&columns, "", &buckets)
            } else if selection.is_none()
                && let Some(status) = filter.status
                && !has_non_status_filters(filter)
                && (filter.order == TicketOrder::Newest
                    || (filter.order == TicketOrder::Workflow && !has_workflow_columns))
            {
                let status_name = status.to_string();
                let probe = probe_status_count(tx, &status_name)?;
                if probe == 0 || (probe < SPARSE_STATUS_PROBE_LIMIT && probe <= offset) {
                    return Ok(TicketMetadataPage {
                        items: Vec::new(),
                        omitted: false,
                    });
                }
                let use_index =
                    probe < SPARSE_STATUS_PROBE_LIMIT || offset >= SPARSE_STATUS_PROBE_LIMIT;
                (
                    fixed_status_inlined_sql(&columns, "", use_index),
                    vec![status_name.into(), limit.into(), offset.into()],
                )
            } else {
                let (mut conditions, mut values) =
                    self.filter_conditions_with(filter, Some(presence.into()), false)?;
                if let Some(selection) = selection {
                    let (column, named) = match selection {
                        MetadataSelection::Ids(ids) => ("id", ids),
                        MetadataSelection::References(references) => ("reference", references),
                    };
                    if named.len() > 250 {
                        return Err(Error::InvalidBatch(
                            "Metadata selection exceeds 250 identities".into(),
                        ));
                    }
                    values.push(serde_json::to_string(named)?.into());
                    conditions.push_str(&format!(
                        " AND t.{column} IN (SELECT value FROM json_each(?))"
                    ));
                }
                let sorted = crate::field_views::sorted(tx, filter)?;
                let (page_cte, outer_order) = page_cte_sql(
                    tx,
                    filter,
                    &sorted,
                    &page_order,
                    &conditions,
                    false,
                    &mut values,
                )?;
                let sql = format!(
                    "{page_cte} \
                     SELECT {columns} \
                       FROM page p \
                       JOIN tickets t ON t.rowid = p._rowid{outer_order}"
                );
                values.splice(0..0, sorted.join_values);
                values.push(limit.into());
                values.push(offset.into());
                (sql, values)
            };
            let mut statement = tx.prepare_cached(&sql)?;
            let pairs = statement
                .query_map(params_from_iter(values), ticket_metadata_raw_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let mut items = Vec::with_capacity(pairs.len());
            let mut stored_status_ids = if presence.project_statuses {
                Vec::with_capacity(pairs.len())
            } else {
                Vec::new()
            };
            for (item, stored_status_id, type_id) in pairs {
                items.push(item);
                if presence.project_statuses {
                    stored_status_ids.push((stored_status_id, type_id));
                }
            }
            if !items.is_empty() && presence.project_statuses {
                let keys: Vec<_> = items
                    .iter()
                    .zip(&stored_status_ids)
                    .map(|(item, (stored, type_id))| {
                        (
                            item.project_id.as_deref(),
                            type_id.as_deref(),
                            item.status,
                            stored.as_deref(),
                        )
                    })
                    .collect();
                let refs = crate::statuses::hydrate_typed_refs(tx, &keys)?;
                for (item, status_ref) in items.iter_mut().zip(refs) {
                    item.project_status = status_ref;
                }
            }
            let omitted = if prerequisites {
                hydrate_metadata_details_with(tx, &mut items, presence)?
            } else {
                false
            };
            Ok(TicketMetadataPage { items, omitted })
        })
    }

    /// Return the same filtered ticket page with bounded authored progress.
    pub fn find_tickets_with_updates(
        &self,
        filter: &TicketFilter,
    ) -> Result<Vec<TicketWithUpdate>, Error> {
        read_scope::run(&self.connection, |tx| {
            let presence = crate::hydrate::TablePresence::probe(tx)?;
            let tickets = self.find_tickets_on(tx, filter, presence)?;
            if tickets.is_empty() {
                return Ok(Vec::new());
            }
            let mut updates = if presence.activities {
                let with_activity: Vec<&str> = tickets
                    .iter()
                    .filter(|ticket| ticket.latest_update.is_some())
                    .map(|ticket| ticket.id.as_str())
                    .collect();
                if with_activity.is_empty() {
                    std::collections::HashMap::new()
                } else {
                    let ids = crate::hydrate::Ids::of(with_activity)?;
                    crate::hydrate::latest_eligible_updates(tx, &ids)?
                }
            } else {
                std::collections::HashMap::new()
            };
            Ok(tickets
                .into_iter()
                .map(|ticket| {
                    let latest_update = updates.remove(&ticket.id).and_then(|mut list| list.pop());
                    TicketWithUpdate {
                        ticket,
                        latest_update,
                    }
                })
                .collect())
        })
    }

    /// Count the tickets of the whole filtered result set by status, ignoring its paging.
    /// Uses the same conditions as [`Workspace::find_tickets`].
    pub fn count_tickets(&self, filter: &TicketFilter) -> Result<StatusCounts, Error> {
        read_scope::run(&self.connection, |connection| {
            let (conditions, values) = self.filter_conditions(filter)?;
            let sql = format!(
                "SELECT t.status, COUNT(*) FROM tickets t WHERE t.trashed = 0{conditions} GROUP BY t.status"
            );
            let mut statement = connection.prepare_cached(&sql)?;
            let rows = statement
                .query_map(params_from_iter(values), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut counts = StatusCounts::default();
            for (status, count) in rows {
                counts.add(status.parse()?, count);
            }
            Ok(counts)
        })
    }

    /// Counts over the same filter as the rows, in their group order.
    pub fn count_ticket_types(&self, filter: &TicketFilter) -> Result<Vec<TicketTypeCount>, Error> {
        read_scope::run(&self.connection, |connection| {
            let (conditions, values) = self.filter_conditions(filter)?;
            let mut statement = connection.prepare_cached(&format!(
                "WITH grouped AS (
                    SELECT t.type_id, COUNT(*) AS count FROM tickets t
                     WHERE t.trashed = 0{conditions} GROUP BY t.type_id
                )
                SELECT CASE WHEN ty.id IS NOT NULL THEN
                    json_object('id', ty.id, 'name', ty.name, 'icon', ty.icon, 'color', ty.color)
                END, grouped.count FROM grouped
                LEFT JOIN ticket_types ty ON ty.id = grouped.type_id
                ORDER BY ty.id IS NULL, ty.position, ty.name COLLATE NOCASE, ty.id"
            ))?;
            Ok(statement
                .query_map(params_from_iter(values), |row| {
                    Ok(TicketTypeCount {
                        ticket_type: row.get(0)?,
                        count: row.get(1)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?)
        })
    }

    /// Search saved content using a literal, ASCII case-insensitive substring.
    /// Exact references lead, then reference matches, then saved content matches.
    /// Each group is ordered by descending ticket reference; at most 100 per page.
    pub fn search_tickets(
        &self,
        query: &str,
        project: Option<&str>,
        unlinked: bool,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<Ticket>, Error> {
        let search = SearchQuery::of(query);
        let phrase = match search {
            SearchQuery::Empty => return Ok(Vec::new()),
            SearchQuery::Short(_) => None,
            SearchQuery::Long { phrase, .. } => Some(phrase),
        };
        let lower_query = query.to_ascii_lowercase();
        read_scope::run(&self.connection, |connection| {
            if let Some(id) = project {
                crate::projects::exists(connection, id)?;
            }
            let (project_clause, phrase_param) = match (project, unlinked) {
                (Some(_), true) => return Ok(Vec::new()),
                (Some(_), false) => (" AND t.project_id = ?4", "?5"),
                (None, true) => (" AND t.project_id IS NULL", "?4"),
                (None, false) => ("", "?4"),
            };
            let presence = crate::hydrate::TablePresence::probe(connection)?;
            let matched = if phrase.is_none() {
                "(instr(lower(t.reference), ?1) > 0 OR instr(lower(t.title), ?1) > 0)".to_owned()
            } else if presence.activities {
                format!(
                    "t.number IN ({}) AND (instr(lower(t.reference), ?1) > 0 OR instr(lower(t.title), ?1) > 0 OR instr(lower(t.body), ?1) > 0 OR EXISTS (SELECT 1 FROM activities n WHERE n.ticket_id = t.id AND instr(lower(n.brief), ?1) > 0))",
                    trigram_hits(phrase_param, true)
                )
            } else {
                format!(
                    "t.number IN ({}) AND (instr(lower(t.reference), ?1) > 0 OR instr(lower(t.title), ?1) > 0 OR instr(lower(t.body), ?1) > 0)",
                    trigram_hits(phrase_param, false)
                )
            };
            let (meta_cols, activity_join) = crate::hydrate::inlined_meta_sql("t", presence);
            let mut statement = connection.prepare_cached(&format!(
                "WITH page AS MATERIALIZED ( \
                     SELECT t.rowid AS _rowid, t.number, \
                            CASE WHEN lower(t.reference) = ?1 OR lower(substr(t.reference, 3)) = ?1 THEN 0 \
                                 WHEN instr(lower(t.reference), ?1) > 0 THEN 1 \
                                 ELSE 2 END AS _rank \
                       FROM tickets t \
                      WHERE t.trashed = 0{project_clause} AND {matched} \
                      ORDER BY _rank, t.number DESC \
                      LIMIT ?2 OFFSET ?3 \
                 ) \
                 SELECT t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, {}, t.number AS local_number, {meta_cols} \
                   FROM page p \
                   JOIN tickets t ON t.rowid = p._rowid \
                   {activity_join} \
                  ORDER BY p._rank, p.number DESC",
                crate::readiness::indicator_sql_with(
                    "t",
                    presence.external_ownership,
                    presence.dependencies,
                )
            ))?;
            let limit = i64::from(limit.clamp(1, 100));
            let offset = i64::from(offset);
            let mut values: Vec<Value> = vec![lower_query.into(), limit.into(), offset.into()];
            if let Some(id) = project {
                values.push(id.to_owned().into());
            }
            if let Some(phrase) = phrase {
                values.push(phrase.into());
            }
            let pairs = statement
                .query_map(
                    params_from_iter(values),
                    crate::hydrate::listed_ticket_with_meta_from_row,
                )?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let mut tickets = Vec::with_capacity(pairs.len());
            let mut flags = Vec::with_capacity(pairs.len());
            for (ticket, meta_flags) in pairs {
                tickets.push(ticket);
                flags.push(meta_flags);
            }
            crate::hydrate::hydrate_inlined_with_presence(
                connection,
                &mut tickets,
                &flags,
                presence,
            )?;
            Ok(tickets)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document_links::query_plan_tests::inspect_query_plans;

    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn instructions<T>(workspace: &Workspace, query: impl FnOnce() -> T) -> (T, usize) {
        let instructions = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&instructions);
        workspace.connection.progress_handler(
            1,
            Some(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        );
        let result = query();
        workspace
            .connection
            .progress_handler(0, None::<fn() -> bool>);
        (result, instructions.load(Ordering::Relaxed))
    }

    #[test]
    fn a_workspace_with_no_types_uses_the_same_page_queries_for_type_grouping() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("rows.sqlite3")).unwrap();
        workspace.create_ticket("No type yet").unwrap();
        let base = TicketFilter::default();
        let grouped = TicketFilter {
            order: TicketOrder::Type,
            ..base.clone()
        };
        let (rows, existing_queries) =
            inspect_query_plans(&workspace, |workspace| workspace.find_ticket_rows(&base)).unwrap();
        let (grouped_rows, grouped_queries) =
            inspect_query_plans(&workspace, |workspace| workspace.find_ticket_rows(&grouped))
                .unwrap();

        assert_eq!(rows[0].reference, grouped_rows[0].reference);
        assert_eq!(existing_queries, grouped_queries);
    }

    #[test]
    fn workspace_workflow_counts_use_the_kind_index_when_every_project_follows_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("counts.sqlite3")).unwrap();
        let project = workspace
            .create_project("Press kit", dir.path().to_str().unwrap())
            .unwrap();
        workspace.create_ticket("A Workspace ticket").unwrap();
        workspace
            .create_ticket_in_project("A Project ticket", Some(&project.id))
            .unwrap();
        let filter = TicketFilter {
            workspace_status_scope: true,
            ..Default::default()
        };

        let (summary, trace) =
            inspect_query_plans(&workspace, |w| w.count_board_with_layout(&filter)).unwrap();
        assert_eq!(summary.counts.total(), 2);
        trace.assert_matching_statements(
            "Workspace workflow counts",
            |sql| sql.contains("GROUP BY t.status"),
            &["COVERING INDEX tickets_trashed_status"],
            &["CORRELATED SCALAR SUBQUERY"],
            &[],
        );

        workspace
            .add_project_status(
                &project.id,
                "Drafting",
                Status::InProgress,
                crate::TicketTagColor::Teal,
                None,
            )
            .unwrap();
        assert_eq!(
            workspace
                .count_board_with_layout(&filter)
                .unwrap()
                .counts
                .total(),
            1
        );
    }

    #[test]
    fn ordinary_ticket_pages_use_less_database_work_without_statuses_or_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("rows.sqlite3")).unwrap();
        for index in 0..50 {
            workspace.create_ticket(&format!("Ticket {index}")).unwrap();
        }
        let everyday = workspace.workflow_setup().unwrap().workflows.remove(0).id;
        let rename = crate::SetupRequest {
            changes: vec![crate::SetupChange::SaveWorkflow {
                id: Some(everyday),
                from: None,
                name: Some("Office".into()),
                about: None,
            }],
            basis: None,
            moves: Default::default(),
        };
        let measurements = |workspace: &Workspace| {
            let (page, page_cost) = instructions(workspace, || {
                workspace
                    .find_ticket_row_page(&TicketFilter::default())
                    .unwrap()
            });
            let (setup, setup_cost) =
                instructions(workspace, || workspace.workflow_setup().unwrap());
            let (preview, preview_cost) =
                instructions(workspace, || workspace.preview_setup(&rename).unwrap());
            assert_eq!(setup.workflows.len(), 1);
            assert_eq!(preview.affected_tickets, 0);
            assert_eq!(page.rows.len(), 50);
            assert!(
                page.rows
                    .iter()
                    .all(|row| row.project_status.is_none() && row.fields.is_empty())
            );
            (page_cost, setup_cost, preview_cost)
        };
        let (small_page, small_setup, small_preview) = measurements(&workspace);
        workspace.connection.execute_batch(
            "WITH RECURSIVE series(n) AS (VALUES (51) UNION ALL SELECT n + 1 FROM series WHERE n < 10000)
             INSERT INTO tickets (id, reference, title, status)
             SELECT printf('perf-fixture-%05d', n), printf('T-VP%d', n), 'Scale fixture', 'Todo'
             FROM series",
        ).unwrap();
        let (page, setup, preview) = measurements(&workspace);
        let (_, trace) = inspect_query_plans(&workspace, |workspace| {
            workspace.find_ticket_row_page(&TicketFilter::default())
        })
        .unwrap();
        trace.assert_sql_absent("FROM workflows");
        trace.assert_sql_absent("JOIN workflows");
        trace.assert_sql_absent("workflow_steps");
        let (_, rename_trace) =
            inspect_query_plans(&workspace, |workspace| workspace.preview_setup(&rename)).unwrap();
        rename_trace.assert_sql_absent("FROM tickets");
        rename_trace.assert_sql_absent("JOIN tickets");
        assert!(
            page < 9_000 && page <= small_page + small_page / 10,
            "a 50-row page used {small_page} SQLite instructions at 50 tickets and {page} at 10,000"
        );
        assert_eq!(
            setup, small_setup,
            "setup definitions must not scale with tickets"
        );
        assert_eq!(
            preview, small_preview,
            "a rename preview must not scale with tickets"
        );
    }

    /// Bulk-load a disposable read workload that includes tickets stored by kind alone
    /// as well as exact steps. Definitions match the same migration and pair triggers as a real write.
    fn fill_typed_board(workspace: &Workspace, first: u32, last: u32) {
        workspace.connection.execute_batch(&format!(
            "BEGIN;
             WITH RECURSIVE sequence(n) AS (VALUES ({first}) UNION ALL SELECT n + 1 FROM sequence WHERE n < {last}),
             place AS (
                 SELECT n, n % 20 AS project, (n % 20 + n / 20) % 9 AS type,
                        n % 9 AS step FROM sequence
             ),
             locations AS (
                 SELECT n, project, type, step,
                     CASE WHEN project < 3 THEN 'board-p' || project
                          WHEN project < 6 OR type = 8 THEN NULL
                          ELSE 'board-w' || type END AS owner,
                     CASE step WHEN 0 THEN 'Todo' WHEN 1 THEN 'Todo'
                         WHEN 2 THEN 'In progress' WHEN 3 THEN 'In progress'
                         WHEN 4 THEN 'In progress' WHEN 5 THEN 'In review'
                         WHEN 6 THEN 'In review' WHEN 7 THEN 'Done'
                         ELSE 'Canceled' END AS kind
                 FROM place
             )
             INSERT INTO tickets (id, reference, title, status, project_id, chosen_type, type_id, project_status_id)
             SELECT 'board-ticket-' || n, 'T-WP' || n, 'Board work ' || n, kind,
                    'board-p' || project,
                    CASE WHEN type <> 8 THEN 'board-type-' || type END,
                    CASE WHEN type <> 8 THEN 'board-type-' || type END,
                    CASE WHEN n % 3 <> 0 THEN owner || '-' || step END
             FROM locations;
             COMMIT;"
        )).unwrap();
    }

    fn typed_board_fixture(workspace: &Workspace) {
        workspace.connection.execute_batch(
            "BEGIN;
             WITH RECURSIVE indexes(n) AS (VALUES (0) UNION ALL SELECT n + 1 FROM indexes WHERE n < 19)
             INSERT INTO projects (id, name, path, status_source)
             SELECT 'board-p' || n, 'Board Project ' || n, '/board/perf/' || n,
                    CASE WHEN n < 3 THEN 'private' WHEN n < 6 THEN 'built_in' ELSE 'workspace' END
             FROM indexes;
             WITH RECURSIVE indexes(n) AS (VALUES (0) UNION ALL SELECT n + 1 FROM indexes WHERE n < 9)
             INSERT INTO workflows (id, name) SELECT 'board-w' || n, 'Board Workflow ' || n FROM indexes;
             WITH RECURSIVE indexes(n) AS (VALUES (0) UNION ALL SELECT n + 1 FROM indexes WHERE n < 7)
             INSERT INTO ticket_types (id, key, name, workflow_id)
             SELECT 'board-type-' || n, 'board-type-' || n, 'Board type ' || n, 'board-w' || n FROM indexes;
             WITH steps(position, label, kind) AS (
                 VALUES (0, 'Triage', 'Todo'), (1, 'Queued', 'Todo'),
                        (2, 'Fix', 'In progress'), (3, 'Reproduce', 'In progress'),
                        (4, 'Verify', 'In progress'), (5, 'Review', 'In review'),
                        (6, 'Check', 'In review'), (7, 'Done', 'Done'), (8, 'Canceled', 'Canceled')
             ), owners(id) AS (
                 SELECT id FROM workflows UNION ALL SELECT id FROM projects WHERE status_source = 'private'
             )
             INSERT INTO project_statuses (id, project_id, name, kind, color, position, is_default)
             SELECT id || '-' || position, id, label, kind, 'teal', position, position IN (0, 2, 5, 7, 8)
             FROM owners CROSS JOIN steps;
             INSERT INTO workflow_steps (status_id, start)
             SELECT id, position = 0 FROM project_statuses WHERE project_id IN (SELECT id FROM workflows);
             COMMIT;"
        ).unwrap();
    }

    #[test]
    fn a_large_typed_board_groups_once_and_direct_moves_have_bounded_sql_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("board.sqlite3")).unwrap();
        typed_board_fixture(&workspace);
        fill_typed_board(&workspace, 1, 100);

        let work_to_move = |workspace: &mut Workspace| {
            let path = workspace.connection.path().unwrap().to_owned();
            let ticket = workspace.show_ticket("T-WP9").unwrap();
            assert_eq!(ticket.project_status.unwrap().id, "board-w0-0");
            // Measure writes on this Workspace's own connection.
            let counter = Arc::new(AtomicUsize::new(0));
            let sink = Arc::clone(&counter);
            workspace.connection.progress_handler(
                1,
                Some(move || {
                    sink.fetch_add(1, Ordering::Relaxed);
                    false
                }),
            );
            let moved = workspace
                .change_ticket(
                    "T-WP9",
                    crate::TicketPatch {
                        status: Some(Status::Done),
                        ..Default::default()
                    },
                )
                .unwrap();
            workspace
                .connection
                .progress_handler(0, None::<fn() -> bool>);
            assert_eq!(moved.project_status.unwrap().id, "board-w0-7", "{path}");
            counter.load(Ordering::Relaxed)
        };
        let short_move = work_to_move(&mut workspace);
        workspace
            .change_ticket(
                "T-WP9",
                crate::TicketPatch {
                    status: Some(Status::Todo),
                    ..Default::default()
                },
            )
            .unwrap();
        fill_typed_board(&workspace, 101, 10_000);
        let large_move = work_to_move(&mut workspace);
        assert!(
            large_move <= 2 * short_move,
            "direct change used {short_move} SQLite instructions at 100 tickets and {large_move} at 10,000"
        );

        let all = TicketFilter::default();
        let (summary, trace) =
            inspect_query_plans(&workspace, |w| w.count_board_with_layout(&all)).unwrap();
        assert_eq!(summary.counts.total(), 10_000);
        assert_eq!(summary.layout.scope, crate::BoardStatusScope::Kinds);
        trace.assert_matching_statements(
            "Board totals",
            |sql| sql.contains("GROUP BY t.project_id, t.type_id, t.status"),
            &["COVERING INDEX tickets_place"],
            &["CORRELATED SCALAR SUBQUERY"],
            &[],
        );

        let mut fixing = TicketFilter {
            ticket_types: Some(TicketTypeFilter {
                ids: vec!["board-type-0".into()],
                include_empty: false,
            }),
            ..all
        };
        workspace.filter_status(&mut fixing, "Triage").unwrap();
        let (page, trace) =
            inspect_query_plans(&workspace, |w| w.find_ticket_row_page(&fixing)).unwrap();
        assert_eq!(page.rows.len(), 50);
        assert!(page.rows.iter().all(|row| {
            row.project_status
                .as_ref()
                .is_some_and(|step| step.name == "Triage")
        }));
        trace.assert_matching_statements(
            "Status names and implicit steps",
            |sql| sql.contains("SELECT placed.rowid"),
            &["COVERING INDEX tickets_place"],
            &[],
            &[],
        );
    }

    #[test]
    fn compact_source_reads_do_not_grow_with_duplicate_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("sources.sqlite3")).unwrap();
        let mut ids = Vec::new();
        let mut canonical = String::new();
        for index in 0..51 {
            let ticket = workspace.create_ticket(&format!("Issue {index}")).unwrap();
            if index == 0 {
                canonical = ticket.reference;
            }
            let display = format!("sample/repo#{index}");
            workspace.connection.execute(
                "INSERT INTO external_identities (ticket_id, provider, external_id, locator, display, url, origin)
                 VALUES (?1, 'github', ?2, ?3, ?3, '', 'imported')",
                params![ticket.id, index.to_string(), display],
            ).unwrap();
            workspace
                .connection
                .execute(
                    "INSERT INTO external_ownership (ticket_id, authority) VALUES (?1, 'external')",
                    [&ticket.id],
                )
                .unwrap();
            workspace
                .connection
                .execute(
                    "INSERT INTO source_sync (ticket_id, state_category) VALUES (?1, ?2)",
                    params![ticket.id, if index == 0 { "open" } else { "duplicate" }],
                )
                .unwrap();
            ids.push(ticket.id);
        }
        for id in &ids[1..] {
            workspace
                .connection
                .execute(
                    "UPDATE tickets SET status = 'Duplicate' WHERE id = ?1",
                    [id],
                )
                .unwrap();
            workspace.connection.execute(
                "INSERT INTO external_duplicate_targets (ticket_id, provider, external_id, display, locator)
                 VALUES (?1, 'github', '0', 'sample/repo#0', 'sample/repo#0')",
                [id],
            ).unwrap();
        }
        workspace
            .connection
            .execute(
                "INSERT INTO github_repository_rules (repository,host,labels,revision,saved_at)
             VALUES ('github.com/sample/repo','github.com','[]','','')",
                [],
            )
            .unwrap();
        workspace.connection.execute(
            "INSERT INTO source_connection_removals (ticket_id, removed_at) VALUES (?1, '2026-12-01')",
            [&ids[1]],
        ).unwrap();
        workspace
            .connection
            .execute(
                "UPDATE external_duplicate_targets SET external_id = '5' WHERE ticket_id = ?1",
                [&ids[4]],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE external_duplicate_targets SET external_id = '4' WHERE ticket_id = ?1",
                [&ids[5]],
            )
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE external_duplicate_targets SET external_id = '2' WHERE ticket_id = ?1",
                [&ids[6]],
            )
            .unwrap();
        let filter = TicketFilter {
            status: Some(Status::Duplicate),
            ..Default::default()
        };
        let (one, one_trace) = inspect_query_plans(&workspace, |w| {
            w.find_ticket_rows(&TicketFilter {
                limit: 1,
                ..filter.clone()
            })
        })
        .unwrap();
        let (rows, trace) =
            inspect_query_plans(&workspace, |w| w.find_ticket_rows(&filter)).unwrap();
        let full = workspace.find_tickets(&filter).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(rows.len(), 50);
        use crate::source::{DuplicateTarget, TargetProblem};
        let by_id = |index: usize| {
            rows.iter()
                .find(|row| row.id == ids[index])
                .unwrap()
                .source
                .as_ref()
                .unwrap()
        };
        assert!(by_id(1).unavailable);
        assert!(!by_id(2).unavailable);
        assert!(matches!(
            by_id(4).duplicate_target,
            Some(DuplicateTarget::External {
                ticket: None,
                problem: Some(TargetProblem::Cycle),
                ..
            })
        ));
        assert!(matches!(
            &by_id(6).duplicate_target,
            Some(DuplicateTarget::External { ticket: Some(reference), problem: None, .. })
                if reference == &canonical
        ));
        for (row, ticket) in rows.iter().zip(full) {
            let source = row.source.as_ref().unwrap();
            let full = ticket.source.as_ref().unwrap();
            assert_eq!(source.provider_name, full.provider_name);
            assert_eq!(source.place, full.place);
            assert_eq!(source.place_label, full.place_label);
            assert_eq!(source.number, full.number);
            assert_eq!(source.status_choices, full.status_choices);
            assert_eq!(source.unavailable, full.unavailable.is_some());
            assert_eq!(source.duplicate_target, full.duplicate_target);
        }
        assert_eq!(
            trace.statement_count(),
            one_trace.statement_count(),
            "a 50-row page should issue the same number of SELECTs as a one-row page"
        );
    }

    #[test]
    fn fifty_browse_rows_keep_progress_and_use_bounded_reads_and_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("rows.sqlite3")).unwrap();
        let filters =
            [None, Some(Status::Todo), Some(Status::InReview)].map(|status| TicketFilter {
                status,
                order: TicketOrder::Workflow,
                ..Default::default()
            });
        for index in 0..100 {
            let ticket = workspace.create_ticket(&format!("Ticket {index}")).unwrap();
            if index % 2 == 0 {
                workspace
                    .change_ticket(
                        &ticket.reference,
                        crate::TicketPatch {
                            status: Some(Status::InReview),
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }
            workspace
                .add_activity(&ticket.reference, "Saved a result", Some("codex"))
                .unwrap();
        }
        for filter in &filters {
            let page = workspace.find_ticket_row_page(filter).unwrap();
            assert_eq!(page.rows.len(), 50);
            assert_eq!(page.next_offset, filter.status.is_none().then_some(50));
        }
        let last_page = workspace
            .find_ticket_row_page(&TicketFilter {
                offset: 50,
                ..filters[0].clone()
            })
            .unwrap();
        assert_eq!(last_page.rows.len(), 50);
        assert_eq!(last_page.next_offset, None);
        for bytes in [0, 8 * 1024, 32 * 1024] {
            let body = "Body of a ticket. ".repeat(bytes / 18) + &"x".repeat(bytes % 18);
            if bytes > 0 {
                for ticket in workspace.list_tickets().unwrap() {
                    workspace
                        .change_ticket(
                            &ticket.reference,
                            crate::TicketPatch {
                                body: Some(body.clone()),
                                ..Default::default()
                            },
                        )
                        .unwrap();
                }
            }
            for filter in &filters {
                let (full, full_trace) =
                    inspect_query_plans(&workspace, |w| w.find_tickets_with_updates(filter))
                        .unwrap();
                let (rows, rows_trace) =
                    inspect_query_plans(&workspace, |w| w.find_ticket_rows(filter)).unwrap();
                assert_eq!(full.len(), 50);
                assert_eq!(rows.len(), 50);
                for (full, row) in full.iter().zip(&rows) {
                    assert_eq!(row.reference, full.ticket.reference);
                    assert_eq!(row.latest_update, full.latest_update);
                    assert_eq!(row.local_number, full.ticket.local_number.unwrap());
                }
                assert!(
                    full_trace.statement_count() < 15 && rows_trace.statement_count() < 10,
                    "{:?}, {bytes} description bytes: {} full SELECTs, {} compact SELECTs",
                    filter.status,
                    full_trace.statement_count(),
                    rows_trace.statement_count(),
                );

                let full_bytes = serde_json::to_vec(&full).unwrap().len();
                let row_bytes = serde_json::to_vec(&rows).unwrap().len();
                if bytes > 0 {
                    assert!(
                        row_bytes * 5 <= full_bytes,
                        "{:?}, {bytes} description bytes: {full_bytes} full bytes, {row_bytes} compact bytes",
                        filter.status,
                    );
                }
                let opened = workspace.show_ticket(&rows[0].reference).unwrap();
                assert_eq!(opened.body, body);
            }
        }
    }

    #[test]
    fn find_ticket_rows_hydrates_first_raster_cover_image_and_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("covers.sqlite3")).unwrap();
        let ticket = workspace.create_ticket("Check retries").unwrap();
        let other = workspace.create_ticket("No images").unwrap();
        let png = dir.path().join("checkout.png");
        let jpg = dir.path().join("confirm.jpg");
        let svg = dir.path().join("diagram.svg");
        let quarantined = dir.path().join("quarantined.png");
        std::fs::write(&png, b"png").unwrap();
        std::fs::write(&jpg, b"jpg").unwrap();
        std::fs::write(&svg, b"<svg/>").unwrap();
        std::fs::write(&quarantined, b"bad").unwrap();

        let svg_att = workspace
            .import_attachment("req-svg", &svg, Some("diagram.svg"))
            .unwrap();
        workspace
            .set_ticket_attachment(&ticket.reference, &svg_att.id, true)
            .unwrap();
        let first = workspace
            .import_attachment("req-png", &png, Some("Checkout.png"))
            .unwrap();
        workspace
            .set_ticket_attachment(&ticket.reference, &first.id, true)
            .unwrap();
        let jpg_att = workspace
            .import_attachment("req-jpg", &jpg, Some("Confirm.jpg"))
            .unwrap();
        workspace
            .set_ticket_attachment(&ticket.reference, &jpg_att.id, true)
            .unwrap();
        let bad = workspace
            .import_attachment("req-bad", &quarantined, Some("Quarantined.png"))
            .unwrap();
        workspace
            .set_ticket_attachment(&ticket.reference, &bad.id, true)
            .unwrap();
        workspace
            .connection
            .execute(
                "UPDATE attachments SET quarantined = 1 WHERE id = ?1",
                [&bad.id],
            )
            .unwrap();

        let rows = workspace
            .find_ticket_rows(&TicketFilter::default())
            .unwrap();
        let with_cover = rows.iter().find(|row| row.id == ticket.id).unwrap();
        let without_cover = rows.iter().find(|row| row.id == other.id).unwrap();
        assert_eq!(
            with_cover.cover_image,
            Some(BoardCardImage {
                id: first.id,
                display_name: "Checkout.png".into(),
                original_filename: "checkout.png".into(),
                locator: first.locator,
                image_count: 2,
            })
        );
        assert_eq!(without_cover.cover_image, None);
    }
}
