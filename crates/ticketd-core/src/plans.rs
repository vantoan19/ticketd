use crate::format::{ChangeToken::Moves, Storage, Table};

pub(crate) const STORAGE: Storage = Storage::baseline(&[
    Table::exported("plan_documents", "plan_id, document_id", Moves).legacy_export_order(22),
    Table::exported(
        "plans",
        "id, name, archived, purpose, spec_document_id",
        Moves,
    )
    .legacy_export_order(21),
]);

use std::collections::BTreeMap;

use crate::plan_work::{self, PlanFlow, PlanWork, PlanWorkGroup, PlanWorkSummary};
use crate::readiness::{self, Readiness};
use crate::{
    ChatLinkKind, Error, LatestUpdate, PlanEventChange, Status, Ticket, TicketPatch, Workspace,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub archived: bool,
    #[serde(default)]
    pub spec_document_id: Option<String>,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct PlanCounts {
    pub todo: u64,
    pub in_progress: u64,
    pub in_review: u64,
    pub done: u64,
    pub canceled: u64,
    #[serde(default)]
    pub duplicate: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum PlanCountOutcome {
    Counts(PlanCounts),
    Failed { code: &'static str, message: String },
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanDocument {
    pub id: String,
    pub heading: String,
    pub trashed: bool,
}
#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanView {
    pub plan: Plan,
    pub members: Vec<Ticket>,
    pub counts: PlanCounts,
    #[serde(default)]
    pub documents: Vec<PlanDocument>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    /// Latest updates for the Overview's In progress and In review rows, by reference.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub latest_updates: BTreeMap<String, LatestUpdate>,
    #[cfg_attr(feature = "desktop-bindings", ts(as = "Option<_>", optional))]
    /// When the Overview's members entered their current status, by reference.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub status_since: BTreeMap<String, String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// URL from the newest pull request evidence on the Plan's members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Complete Plan work for the Overview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<PlanWork>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// Aggregate work for the Plans index, read without hydrating any tickets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_summary: Option<PlanWorkSummary>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// For the Overview of a Plan with a review card, so that the card is there when
    /// the page first shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<crate::PlanReview>,
}

/// What `ticketd plan context` prints. Fields serialize in this order, which is the
/// order of the printed JSON.
#[derive(Debug, Serialize)]
pub struct PlanContext {
    pub plan: PlanContextHeader,
    pub counts: PlanCounts,
    pub tickets: Vec<PlanContextTicket>,
    pub tickets_omitted: bool,
    pub dependencies: Vec<PlanContextDependency>,
    pub dependencies_omitted: bool,
    pub documents: Vec<PlanContextDocument>,
    pub documents_omitted: bool,
    pub latest_update: Option<PlanContextUpdate>,
    pub update_count: u32,
    /// Newest first, at most 20.
    pub evidence: Vec<crate::Evidence>,
    pub evidence_omitted: bool,
    /// In the order the files were registered, at most 20.
    pub files: Vec<PlanContextFile>,
    pub files_omitted: bool,
    pub fetch_more: String,
}
#[derive(Debug, Serialize)]
pub struct PlanContextUpdate {
    pub id: String,
    pub brief: crate::UpdateBrief,
    pub reported_at: String,
    pub editing_agent: Option<String>,
    pub supporting_document_id: Option<String>,
    pub fetch: String,
}
#[derive(Debug, Serialize)]
pub struct PlanContextFile {
    pub id: String,
    pub display_name: String,
    pub original_filename: String,
    pub kind: crate::AttachmentKind,
}
#[derive(Debug, Serialize)]
pub struct PlanContextHeader {
    pub id: String,
    pub name: String,
    pub purpose: String,
    pub archived: bool,
    pub spec_document_id: Option<String>,
    pub name_truncated: bool,
    pub purpose_truncated: bool,
}
#[derive(Debug, Serialize)]
pub struct PlanContextTicket {
    pub reference: String,
    pub title: String,
    pub title_truncated: bool,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_status: Option<crate::ProjectStatusRef>,
}
#[derive(Debug, Serialize)]
pub struct PlanContextDependency {
    pub blocker: String,
    pub dependent: String,
}
#[derive(Debug, Serialize)]
pub struct PlanContextDocument {
    pub id: String,
    pub heading: String,
    pub trashed: bool,
    pub body: Option<String>,
    pub body_truncated: bool,
    pub fetch: String,
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch("CREATE TABLE plans (id TEXT PRIMARY KEY, name TEXT NOT NULL, purpose TEXT NOT NULL DEFAULT '', archived INTEGER NOT NULL DEFAULT 0); ALTER TABLE tickets ADD COLUMN plan_id TEXT REFERENCES plans(id);")?;
    Ok(())
}
/// `+status` keeps SQLite on the Plan's own index. Grouping by `status` alone makes it walk every ticket.
const PLAN_COUNTS: &str =
    "SELECT status, count(*) FROM tickets WHERE plan_id = ?1 AND trashed = 0 GROUP BY +status";

// Stream statuses into one slot per requested ID instead of sorting all members by Plan and status.
const ACTIVE_PLAN_COUNTS: &str = "SELECT requested.key, t.status FROM json_each(?1) requested
     JOIN plans p ON p.id = requested.value AND p.archived = 0
     LEFT JOIN tickets t ON t.plan_id = p.id AND t.trashed = 0";

fn member_status(row: &rusqlite::Row<'_>) -> Result<Option<Status>, Error> {
    let status = row
        .get_ref(1)?
        .as_str_or_null()
        .map_err(rusqlite::Error::from)?;
    Ok(status.map(str::parse).transpose()?)
}

impl PlanCounts {
    fn add(&mut self, status: Status, count: u64) {
        match status {
            Status::Todo => self.todo += count,
            Status::InProgress => self.in_progress += count,
            Status::InReview => self.in_review += count,
            Status::Done => self.done += count,
            Status::Canceled => self.canceled += count,
            Status::Duplicate => self.duplicate += count,
        }
    }
}

/// A Plan's live tickets by status, keyed like every other count in the interface.
fn plan_counts(connection: &Connection, id: &str) -> Result<PlanCounts, Error> {
    let mut counts = PlanCounts::default();
    let mut stmt = connection.prepare_cached(PLAN_COUNTS)?;
    for row in stmt.query_map([id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?))
    })? {
        let (status, count) = row?;
        counts.add(status.parse()?, count);
    }
    Ok(counts)
}
fn work_summary_and_counts(
    connection: &Connection,
    plan: &Plan,
) -> Result<(PlanCounts, PlanWorkSummary), Error> {
    // Return aggregate facts for the Plan instead of loading ticket bodies or
    // materializing the dependency graph. Even a Plan beyond the Flow window
    // has complete counts and wrap-up eligibility.
    let mut counts = PlanCounts::default();
    let mut summary = PlanWorkSummary {
        ready: 0,
        blocked: 0,
        wrap_up: !plan.archived,
        updated_at: None,
        latest_activity_at: crate::plan_activity::latest_activity_at(connection, &plan.id)?,
    };
    let has_external_ownership: bool = connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM external_ownership LIMIT 1)")?
        .query_row([], |row| row.get(0))?;
    let has_dependencies: bool = connection
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM dependencies LIMIT 1)")?
        .query_row([], |row| row.get(0))?;
    let only_outside_sql = if has_dependencies {
        format!(
            "CASE WHEN t.status = '{}' THEN NOT EXISTS (
                 SELECT 1 FROM dependencies d JOIN tickets b ON b.id = d.blocker_id
                 WHERE d.dependent_id = t.id AND {} AND (b.trashed = 1 OR b.plan_id = ?1)
             ) ELSE 1 END",
            Status::Todo,
            readiness::unresolved_sql("b.status"),
        )
    } else {
        "1".to_owned()
    };
    let mut stmt = connection.prepare_cached(&format!(
        "WITH classified AS MATERIALIZED (
             SELECT t.status, {} AS indicator, {only_outside_sql} AS only_outside_blockers,
                    t.updated_at
             FROM tickets t WHERE t.plan_id = ?1 AND t.trashed = 0
         )
         SELECT status, indicator, only_outside_blockers, count(*), MAX(updated_at)
         FROM classified
         GROUP BY +status, indicator, only_outside_blockers",
        readiness::indicator_sql_with("t", has_external_ownership, has_dependencies),
    ))?;
    let mut rows = stmt.query([&plan.id])?;
    let mut has_members = false;
    while let Some(row) = rows.next()? {
        has_members = true;
        let status = row.get::<_, String>(0)?.parse::<Status>()?;
        let indicator: Option<String> = row.get(1)?;
        let group = PlanWorkGroup::of(status, Readiness::from_indicator(indicator.as_deref()));
        let count: u64 = row.get(3)?;
        counts.add(status, count);
        match group {
            PlanWorkGroup::Ready => summary.ready += count,
            PlanWorkGroup::Blocked => summary.blocked += count,
            _ => {}
        }
        summary.wrap_up &= !status.is_local_progress() || group.can_move(row.get(2)?);
        summary.updated_at = summary.updated_at.max(row.get(4)?);
    }
    summary.wrap_up &= has_members;
    Ok((counts, summary))
}

fn member_status_times(
    connection: &Connection,
    id: &str,
) -> Result<BTreeMap<String, String>, Error> {
    // Creation is recorded for recent tickets. For older ones the oldest
    // surviving history gives the earliest time we can associate with them.
    let mut stmt = connection.prepare_cached(
        "WITH status_times AS MATERIALIZED (
            SELECT m.id, m.reference,
                (SELECT timestamp FROM ticket_history
                 WHERE ticket_id = m.id AND kind = 'status' AND to_value = m.status
                   AND from_value <> to_value
                 ORDER BY timestamp DESC, number DESC LIMIT 1) AS status_at
            FROM tickets m WHERE m.plan_id = ?1 AND m.trashed = 0
        ),
        needs_creation AS MATERIALIZED (
            SELECT id FROM status_times WHERE status_at IS NULL
        ),
        creation AS MATERIALIZED (
            SELECT ticket_id, MIN(at) AS created_at
            FROM workspace_events
            WHERE EXISTS (SELECT 1 FROM needs_creation)
              AND type = 'ticket.created'
              AND ticket_id IN (SELECT id FROM needs_creation)
            GROUP BY ticket_id
        )
        SELECT st.reference, COALESCE(
            st.status_at,
            creation.created_at,
            (SELECT timestamp FROM ticket_history WHERE ticket_id = st.id
             ORDER BY timestamp, number LIMIT 1)
        )
        FROM status_times st LEFT JOIN creation ON creation.ticket_id = st.id",
    )?;
    let rows = stmt.query_map([id], |row| {
        let timestamp = row.get::<_, Option<String>>(1)?;
        timestamp
            .map(|timestamp| Ok((row.get(0)?, timestamp)))
            .transpose()
    })?;
    Ok(rows
        .filter_map(Result::transpose)
        .collect::<Result<_, _>>()?)
}

fn latest_pull_request(connection: &Connection, id: &str) -> Result<Option<String>, Error> {
    Ok(connection
        .query_row(
            "SELECT e.value FROM tickets t JOIN evidence e ON e.ticket_id = t.id
             WHERE t.plan_id = ?1 AND t.trashed = 0 AND e.kind = 'pull_request'
             ORDER BY e.created_at DESC, e.number DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn get(connection: &Connection, id: &str) -> Result<Plan, Error> {
    connection
        .query_row(
            "SELECT id, name, archived, purpose, spec_document_id FROM plans WHERE id = ?1",
            [id],
            |r| {
                Ok(Plan {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    archived: r.get(2)?,
                    purpose: r.get(3)?,
                    spec_document_id: r.get(4)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| Error::PlanNotFound(id.into()))
}
/// Writes to an archived Plan are refused; reactivating it is the one change allowed.
pub(crate) fn ensure_active(connection: &Connection, id: &str) -> Result<Plan, Error> {
    let plan = get(connection, id)?;
    if plan.archived {
        return Err(Error::PlanArchived);
    }
    Ok(plan)
}
/// The longest Plan name accepted for a new or renamed Plan. Existing longer names stay.
const MAX_NAME: usize = 1000;
fn valid_name(name: &str) -> Result<&str, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::EmptyPlanName);
    }
    if name.chars().count() > MAX_NAME {
        return Err(Error::PlanNameTooLong(MAX_NAME));
    }
    Ok(name)
}
impl Workspace {
    pub fn create_plan(&mut self, name: &str) -> Result<Plan, Error> {
        let name = valid_name(name)?;
        let id = Uuid::new_v4().to_string();
        crate::write_scope::run(&self.connection, |scope| {
            scope.execute(
                "INSERT INTO plans (id, name) VALUES (?1, ?2)",
                params![id, name],
            )?;
            crate::chats::auto_link::record_write(
                scope,
                ChatLinkKind::Plan,
                &id,
                None,
                crate::chats::auto_link::AutoWriteOp::Plan,
                false,
                None,
            )?;
            get(scope, &id)
        })
    }
    pub fn change_plan(
        &mut self,
        id: &str,
        name: Option<&str>,
        archived: Option<bool>,
    ) -> Result<Plan, Error> {
        let name = name.map(valid_name).transpose()?;
        // The archived check and the write share one locked transaction.
        crate::write_scope::run(&self.connection, |scope| {
            let current = get(scope, id)?;
            // Archiving an archived Plan, like reactivating an active one, changes nothing.
            if current.archived && archived == Some(true) && name.is_none() {
                return Ok(current);
            }
            if current.archived && archived != Some(false) {
                return Err(Error::PlanArchived);
            }
            scope.execute("UPDATE plans SET name = COALESCE(?1, name), archived = COALESCE(?2, archived) WHERE id = ?3", params![name, archived, id])?;
            if let Some(new_name) = name.filter(|new_name| *new_name != current.name) {
                crate::plan_records::record_event(
                    scope,
                    id,
                    PlanEventChange::PlanRenamed {
                        from: current.name.clone(),
                        to: new_name.to_owned(),
                    },
                    None,
                )?;
            }
            if let Some(archived) = archived.filter(|archived| *archived != current.archived) {
                crate::plan_records::record_event(
                    scope,
                    id,
                    PlanEventChange::PlanArchivedOrReactivated { archived },
                    None,
                )?;
            }
            if name.is_some_and(|new_name| new_name != current.name) {
                crate::chats::auto_link::record_write(
                    scope,
                    ChatLinkKind::Plan,
                    id,
                    None,
                    crate::chats::auto_link::AutoWriteOp::Plan,
                    false,
                    None,
                )?;
            }
            get(scope, id)
        })
    }
    pub fn set_plan_purpose(&mut self, id: &str, purpose: &str) -> Result<Plan, Error> {
        crate::write_scope::run(&self.connection, |scope| {
            let current = ensure_active(scope, id)?;
            scope.execute(
                "UPDATE plans SET purpose = ?1 WHERE id = ?2",
                params![purpose, id],
            )?;
            if purpose != current.purpose {
                crate::plan_records::record_event(
                    scope,
                    id,
                    PlanEventChange::PlanPurposeChanged,
                    None,
                )?;
                crate::chats::auto_link::record_write(
                    scope,
                    ChatLinkKind::Plan,
                    id,
                    None,
                    crate::chats::auto_link::AutoWriteOp::Plan,
                    false,
                    None,
                )?;
            }
            get(scope, id)
        })
    }
    pub fn list_plans(&self, include_archived: bool) -> Result<Vec<Plan>, Error> {
        self.list_plans_bounded(include_archived, None, 0)
    }
    /// Existing Plan metadata, with an optional caller-owned read budget.
    pub fn list_plans_bounded(
        &self,
        include_archived: bool,
        limit: Option<u32>,
        offset: u32,
    ) -> Result<Vec<Plan>, Error> {
        let mut stmt = self.connection.prepare(
            "SELECT id, name, archived, purpose, spec_document_id FROM plans WHERE ?1 OR archived = 0 ORDER BY name, id LIMIT ?2 OFFSET ?3",
        )?;
        Ok(stmt
            .query_map(
                params![include_archived, limit.map(i64::from).unwrap_or(-1), offset],
                |r| {
                    Ok(Plan {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        archived: r.get(2)?,
                        purpose: r.get(3)?,
                        spec_document_id: r.get(4)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?)
    }
    /// Live ticket counts for the requested active Plans, including empty Plans.
    pub fn active_plan_counts(
        &self,
        ids: &[String],
    ) -> Result<BTreeMap<String, PlanCountOutcome>, Error> {
        if ids.len() > 500 || ids.iter().any(|id| id.is_empty() || id.len() > 128) {
            return Err(Error::InvalidBatch(
                "supply at most 500 nonempty Plan IDs of at most 128 bytes each".into(),
            ));
        }
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut progress = vec![None; ids.len()];
        let mut statement = self.connection.prepare_cached(ACTIVE_PLAN_COUNTS)?;
        let mut rows = statement.query([serde_json::to_string(&ids)?])?;
        while let Some(row) = rows.next()? {
            let index = row.get::<_, usize>(0)?;
            let outcome = progress[index]
                .get_or_insert_with(|| PlanCountOutcome::Counts(PlanCounts::default()));
            if let PlanCountOutcome::Counts(counts) = outcome {
                match member_status(row) {
                    Ok(Some(status)) => counts.add(status, 1),
                    Ok(None) => {}
                    Err(error) => {
                        *outcome = PlanCountOutcome::Failed {
                            code: error.bridge_code(),
                            message: error.to_string(),
                        }
                    }
                }
            }
        }
        Ok(ids
            .into_iter()
            .zip(progress)
            .filter_map(|(id, counts)| Some((id, counts?)))
            .collect())
    }
    /// Active Plans a Document is attached to, with whether it is that Plan's designated spec.
    pub fn document_plans(&self, document_id: &str) -> Result<Vec<(Plan, bool)>, Error> {
        let mut stmt = self.connection.prepare(
            "SELECT p.id, p.name, p.archived, p.purpose, p.spec_document_id FROM plan_documents pd JOIN plans p ON p.id = pd.plan_id WHERE pd.document_id = ?1 AND p.archived = 0 ORDER BY p.name, p.id",
        )?;
        Ok(stmt
            .query_map([document_id], |r| {
                let spec: Option<String> = r.get(4)?;
                Ok((
                    Plan {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        archived: r.get(2)?,
                        purpose: r.get(3)?,
                        spec_document_id: spec.clone(),
                    },
                    spec.as_deref() == Some(document_id),
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }
    pub fn show_plan(&self, id: &str) -> Result<PlanView, Error> {
        self.show_plan_bounded(id, None, 0, true)
    }
    /// Read the Desktop Overview's members, update briefs and newest Documents.
    pub fn show_plan_overview(&self, id: &str) -> Result<PlanView, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let mut view = self.read_plan(id, None, 0, true, true, false)?;
            view.work = Some(plan_work::overview(
                view.plan.archived,
                &view.members,
                &view.status_since,
                &view.latest_updates,
            ));
            view.review = crate::plan_reviews::for_page(tx, id)?;
            Ok(view)
        })
    }
    /// Read a Plans index row from one snapshot, with no member or document payloads.
    pub fn show_plan_index(&self, id: &str) -> Result<PlanView, Error> {
        self.read_plan(id, Some(0), 0, false, false, true)
    }
    /// Read the bounded Flow membership and work from one snapshot. A partial graph
    /// cannot establish dependency depth, so omissions return no work projection.
    pub fn plan_flow(&self, id: &str) -> Result<PlanFlow, Error> {
        const LIMIT: usize = 500;
        let tickets = crate::read_scope::run(&self.connection, |tx| {
            get(tx, id)?;
            let mut statement = tx.prepare_cached(&format!(
                "WITH page AS MATERIALIZED (
                    SELECT t.id, t.reference, t.title, t.status, t.trashed, t.project_id,
                           t.plan_id, t.updated_at, t.number, t.project_status_id, t.type_id
                      FROM tickets t
                     WHERE t.plan_id = ?1 AND t.trashed = 0
                     ORDER BY t.number DESC LIMIT 501
                 )
                 SELECT {} FROM page t ORDER BY t.number DESC",
                crate::search::metadata_columns()
            ))?;
            let mut items = statement
                .query_map([id], crate::search::ticket_metadata_from_row)?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            if items.len() > LIMIT {
                return Ok(None);
            }
            let omitted = crate::search::hydrate_metadata_details(tx, &mut items)?;
            if omitted {
                return Ok(None);
            }
            Ok(Some(items))
        })?;
        Ok(tickets.map_or_else(PlanFlow::omitted, plan_work::flow))
    }
    /// Re-read the current Overview link without hydrating the Plan's members.
    pub fn plan_pull_request(&self, id: &str) -> Result<Option<String>, Error> {
        latest_pull_request(&self.connection, id)
    }
    /// Preserve the Plan view and full counts while bounding member/document reads.
    pub fn show_plan_bounded(
        &self,
        id: &str,
        limit: Option<u32>,
        offset: u32,
        include_members: bool,
    ) -> Result<PlanView, Error> {
        self.read_plan(id, limit, offset, include_members, false, false)
    }
    fn read_plan(
        &self,
        id: &str,
        limit: Option<u32>,
        offset: u32,
        include_members: bool,
        overview: bool,
        index: bool,
    ) -> Result<PlanView, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let plan = get(tx, id)?;
            let bound = limit.map(i64::from).unwrap_or(-1);
            let members = if include_members {
                let presence = crate::hydrate::TablePresence::probe(tx)?;
                let (meta_cols, activity_join) = crate::hydrate::inlined_meta_sql("t", presence);
                let mut stmt = tx.prepare_cached(&format!(
                    "SELECT t.id, t.reference, t.title, t.status, t.body, t.project_id, t.plan_id, t.trashed, {}, t.number AS local_number, {meta_cols}
                     FROM tickets t {activity_join}
                     WHERE t.plan_id = ?1 AND t.trashed = 0
                     ORDER BY t.number LIMIT ?2 OFFSET ?3",
                    crate::readiness::indicator_sql_with(
                        "t",
                        presence.external_ownership,
                        presence.dependencies,
                    )
                ))?;
                let pairs = stmt
                    .query_map(
                        params![id, bound, offset],
                        crate::hydrate::listed_ticket_with_meta_from_row,
                    )?
                    .collect::<Result<Vec<_>, _>>()?;
                drop(stmt);
                let mut rows = Vec::with_capacity(pairs.len());
                let mut flags = Vec::with_capacity(pairs.len());
                for (ticket, meta_flags) in pairs {
                    rows.push(ticket);
                    flags.push(meta_flags);
                }
                crate::hydrate::hydrate_inlined_with_presence(tx, &mut rows, &flags, presence)?;
                rows
            } else {
                Vec::new()
            };
            let (counts, work_summary) = if index {
                let (counts, summary) = work_summary_and_counts(tx, &plan)?;
                (counts, Some(summary))
            } else if include_members && limit.is_none() && offset == 0 {
                let mut counts = PlanCounts::default();
                for ticket in &members {
                    counts.add(ticket.status, 1);
                }
                (counts, None)
            } else {
                (plan_counts(tx, id)?, None)
            };
            let latest_updates = if overview {
                let reporting = members.iter().filter(|ticket| {
                    ticket.latest_update.is_some()
                        && matches!(ticket.status, Status::InProgress | Status::InReview)
                });
                let ids =
                    crate::hydrate::Ids::of(reporting.clone().map(|ticket| ticket.id.as_str()))?;
                let mut updates = crate::hydrate::latest_updates(tx, &ids)?;
                reporting
                    .filter_map(|ticket| {
                        let latest = updates.remove(&ticket.id)?.pop()?;
                        Some((ticket.reference.clone(), latest))
                    })
                    .collect()
            } else {
                BTreeMap::new()
            };
            let documents = if limit == Some(0) {
                Vec::new()
            } else {
                let sort = if overview {
                    "d.updated_at DESC, d.id"
                } else {
                    "d.id"
                };
                let mut stmt = tx.prepare_cached(&format!(
                    "SELECT d.id, {}, d.trashed FROM plan_documents pd JOIN documents d ON d.id = pd.document_id WHERE pd.plan_id = ?1 ORDER BY {sort} LIMIT ?2 OFFSET ?3",
                    crate::documents::HEADING
                ))?;
                stmt.query_map(params![id, bound, offset], |row| {
                    Ok(PlanDocument {
                        id: row.get(0)?,
                        heading: row.get(1)?,
                        trashed: row.get(2)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            };
            let (status_since, pull_request) = if overview {
                (member_status_times(tx, id)?, latest_pull_request(tx, id)?)
            } else {
                (BTreeMap::new(), None)
            };
            Ok(PlanView {
                review: None,
                plan,
                members,
                counts,
                documents,
                latest_updates,
                status_since,
                pull_request,
                work: None,
                work_summary,
            })
        })
    }
    /// Bounded, snapshot-consistent Plan context for agents. Bodies are opt-in.
    pub fn plan_context(&self, id: &str, bodies: bool) -> Result<PlanContext, Error> {
        crate::read_scope::run(&self.connection, |tx| {
            let plan = get(tx, id)?;
            let counts = plan_counts(tx, id)?;
            let mut tickets = {
                let mut stmt = tx.prepare_cached(&format!("SELECT reference, substr(title, 1, 256), status, length(title) > 256, {} FROM tickets t WHERE plan_id = ?1 AND trashed = 0 ORDER BY number LIMIT 21", crate::statuses::ref_sql("t")))?;
                stmt.query_map([id], |r| {
                    Ok(PlanContextTicket {
                        reference: r.get(0)?,
                        title: r.get(1)?,
                        title_truncated: r.get(3)?,
                        status: r.get(2)?,
                        project_status: r.get(4)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            };
            let mut dependencies = {
                let mut stmt = tx.prepare_cached(
                    "SELECT blocker_ref, dependent_ref
                     FROM (
                         SELECT b.reference AS blocker_ref, d.reference AS dependent_ref,
                                b.number AS b_num, d.number AS d_num
                         FROM tickets b
                         JOIN dependencies x ON x.blocker_id = b.id
                         JOIN tickets d ON d.id = x.dependent_id
                         WHERE b.plan_id = ?1
                           AND (b.trashed = 0 OR d.trashed = 0)
                         UNION ALL
                         SELECT b.reference AS blocker_ref, d.reference AS dependent_ref,
                                b.number AS b_num, d.number AS d_num
                         FROM tickets d
                         JOIN dependencies x ON x.dependent_id = d.id
                         JOIN tickets b ON b.id = x.blocker_id
                         WHERE d.plan_id = ?1
                           AND b.plan_id IS NOT ?1
                           AND (b.trashed = 0 OR d.trashed = 0)
                     )
                     ORDER BY b_num, d_num
                     LIMIT 21",
                )?;
                stmt.query_map([id], |r| {
                    Ok(PlanContextDependency {
                        blocker: r.get(0)?,
                        dependent: r.get(1)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            };
            let mut documents = {
                let mut stmt = tx.prepare_cached(&format!("SELECT d.id, {}, d.trashed, CASE WHEN ?2 AND d.trashed = 0 THEN substr(d.body, 1, 4096) ELSE NULL END, ?2 AND d.trashed = 0 AND length(d.body) > 4096 FROM plan_documents pd JOIN documents d ON d.id = pd.document_id WHERE pd.plan_id = ?1 ORDER BY d.id LIMIT 21", crate::documents::HEADING))?;
                stmt.query_map(params![id, bodies], |r| {
                    let doc_id: String = r.get(0)?;
                    Ok(PlanContextDocument {
                        fetch: format!("ticketd document read {doc_id}"),
                        id: doc_id,
                        heading: r.get(1)?,
                        trashed: r.get(2)?,
                        body: r.get(3)?,
                        body_truncated: r.get(4)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?
            };
            let tickets_omitted = tickets.len() > 20;
            let dependencies_omitted = dependencies.len() > 20;
            let documents_omitted = documents.len() > 20;
            tickets.truncate(20);
            dependencies.truncate(20);
            documents.truncate(20);
            let (latest, update_count) = crate::plan_records::context_latest(tx, id)?;
            let mut evidence = crate::plan_records::context_evidence(tx, id)?;
            let mut files = crate::plan_records::context_files(tx, id)?;
            let evidence_omitted = evidence.len() > 20;
            let files_omitted = files.len() > 20;
            evidence.truncate(20);
            files.truncate(20);
            Ok(PlanContext {
                plan: PlanContextHeader {
                    id: plan.id,
                    name: plan.name.chars().take(256).collect(),
                    purpose: plan.purpose.chars().take(4096).collect(),
                    archived: plan.archived,
                    spec_document_id: plan.spec_document_id,
                    name_truncated: plan.name.chars().count() > 256,
                    purpose_truncated: plan.purpose.chars().count() > 4096,
                },
                counts,
                tickets,
                tickets_omitted,
                dependencies,
                dependencies_omitted,
                documents,
                documents_omitted,
                latest_update: latest.map(|update| PlanContextUpdate {
                    fetch: format!("ticketd activity show --plan {id} {}", update.activity_id),
                    id: update.activity_id,
                    brief: update.brief,
                    reported_at: update.reported_at,
                    editing_agent: update.editing_agent,
                    supporting_document_id: update.supporting_document_id,
                }),
                update_count,
                evidence,
                evidence_omitted,
                files: files
                    .into_iter()
                    .map(|file| PlanContextFile {
                        id: file.id,
                        display_name: file.display_name,
                        original_filename: file.original_filename,
                        kind: file.kind,
                    })
                    .collect(),
                files_omitted,
                fetch_more: format!("ticketd plan show {id}"),
            })
        })
    }
    pub fn set_plan_document(
        &mut self,
        plan_id: &str,
        document_id: &str,
        present: bool,
    ) -> Result<Plan, Error> {
        self.in_write_scope(|workspace| {
            ensure_active(&workspace.connection, plan_id)?;
            let document = workspace.show_document(document_id)?;
            if present && document.trashed {
                return Err(Error::DocumentTrashed(document_id.to_owned()));
            }
            if present {
                let inserted = workspace.connection.execute(
                    "INSERT OR IGNORE INTO plan_documents(plan_id, document_id) VALUES (?1, ?2)",
                    params![plan_id, document_id],
                )?;
                if inserted > 0 {
                    crate::chats::auto_link::record_write(
                        &workspace.connection,
                        ChatLinkKind::Plan,
                        plan_id,
                        None,
                        crate::chats::auto_link::AutoWriteOp::Plan,
                        false,
                        None,
                    )?;
                }
            } else {
                let cleared = workspace.connection.execute("UPDATE plans SET spec_document_id = NULL WHERE id = ?1 AND spec_document_id = ?2", params![plan_id, document_id])?;
                if cleared > 0 {
                    crate::plan_records::record_event(
                        &workspace.connection,
                        plan_id,
                        PlanEventChange::PlanSpecChanged {
                            from: Some(document_id.to_owned()),
                            to: None,
                            to_heading: None,
                        },
                        None,
                    )?;
                }
                workspace.connection.execute(
                    "DELETE FROM plan_documents WHERE plan_id = ?1 AND document_id = ?2",
                    params![plan_id, document_id],
                )?;
            }
            get(&workspace.connection, plan_id)
        })
    }
    pub fn set_plan_spec(
        &mut self,
        plan_id: &str,
        document_id: Option<&str>,
    ) -> Result<Plan, Error> {
        self.in_write_scope(|workspace| {
            let current = ensure_active(&workspace.connection, plan_id)?;
            let mut changed = current.spec_document_id.as_deref() != document_id;
            if let Some(id) = document_id {
                workspace.keep_document(id)?;
                let inserted = workspace.connection.execute(
                    "INSERT OR IGNORE INTO plan_documents(plan_id, document_id) VALUES (?1, ?2)",
                    params![plan_id, id],
                )?;
                changed |= inserted > 0;
            }
            workspace.connection.execute(
                "UPDATE plans SET spec_document_id = ?2 WHERE id = ?1",
                params![plan_id, document_id],
            )?;
            if current.spec_document_id.as_deref() != document_id {
                crate::plan_records::record_event(
                    &workspace.connection,
                    plan_id,
                    PlanEventChange::PlanSpecChanged {
                        from: current.spec_document_id.clone(),
                        to: document_id.map(str::to_owned),
                        to_heading: None,
                    },
                    None,
                )?;
            }
            if changed {
                crate::chats::auto_link::record_write(
                    &workspace.connection,
                    ChatLinkKind::Plan,
                    plan_id,
                    None,
                    crate::chats::auto_link::AutoWriteOp::Plan,
                    false,
                    None,
                )?;
            }
            get(&workspace.connection, plan_id)
        })
    }
    pub fn set_plan(
        &mut self,
        reference: &str,
        plan: Option<&str>,
        agent: Option<&str>,
    ) -> Result<Ticket, Error> {
        self.change_ticket(
            reference,
            TicketPatch {
                plan_id: Some(plan.map(str::to_owned)),
                editing_agent: agent.map(str::to_owned),
                ..Default::default()
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_progress_uses_the_plan_membership_index() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        for query in [PLAN_COUNTS, ACTIVE_PLAN_COUNTS] {
            let steps = workspace
                .connection
                .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
                .unwrap()
                .query_map([r#"["any Plan"]"#], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert!(
                steps
                    .iter()
                    .any(|step| step.contains("tickets_plan_scope (plan_id=? AND trashed=?)")),
                "expected {query} to use tickets_plan_scope: {steps:#?}"
            );
            assert!(
                !steps.iter().any(|step| {
                    step.contains("SCAN tickets")
                        || step.contains("SCAN t ")
                        || step.contains("tickets_trashed_status")
                        || step.contains("tickets_recent")
                }),
                "expected {query} not to scan all tickets: {steps:#?}"
            );
            if query == ACTIVE_PLAN_COUNTS {
                assert!(
                    !steps.iter().any(|step| step.contains("USE TEMP B-TREE")),
                    "{steps:#?}"
                );
            }
        }
    }

    #[test]
    fn plan_counts_match_live_tickets_by_status_across_multiple_plans() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let plan_a = workspace.create_plan("Plan A").unwrap();
        let plan_b = workspace.create_plan("Plan B").unwrap();
        let empty_plan = workspace.create_plan("Empty Plan").unwrap();

        let add =
            |ws: &mut Workspace, title: &str, plan: Option<&str>, status: Status, trashed: bool| {
                let ticket = ws.create_ticket(title).unwrap();
                ws.change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        status: Some(status),
                        plan_id: plan.map(|id| Some(id.to_owned())),
                        ..Default::default()
                    },
                )
                .unwrap();
                if trashed {
                    ws.set_trashed(&ticket.reference, true, None).unwrap();
                }
                ticket
            };

        // Plan A: 2 Todo, 1 InProgress, 1 InReview, 3 Done, 1 Canceled, 1 Duplicate (+ trashed)
        let canonical = add(
            &mut workspace,
            "A todo 1",
            Some(&plan_a.id),
            Status::Todo,
            false,
        );
        let child = add(
            &mut workspace,
            "A todo 2",
            Some(&plan_a.id),
            Status::Todo,
            false,
        );
        workspace
            .set_parent(&child.reference, Some(&canonical.reference), None)
            .unwrap();
        add(
            &mut workspace,
            "A todo trashed",
            Some(&plan_a.id),
            Status::Todo,
            true,
        );
        add(
            &mut workspace,
            "A ip",
            Some(&plan_a.id),
            Status::InProgress,
            false,
        );
        add(
            &mut workspace,
            "A review",
            Some(&plan_a.id),
            Status::InReview,
            false,
        );
        add(
            &mut workspace,
            "A done 1",
            Some(&plan_a.id),
            Status::Done,
            false,
        );
        add(
            &mut workspace,
            "A done 2",
            Some(&plan_a.id),
            Status::Done,
            false,
        );
        add(
            &mut workspace,
            "A done 3",
            Some(&plan_a.id),
            Status::Done,
            false,
        );
        add(
            &mut workspace,
            "A done trashed",
            Some(&plan_a.id),
            Status::Done,
            true,
        );
        add(
            &mut workspace,
            "A canceled",
            Some(&plan_a.id),
            Status::Canceled,
            false,
        );
        let duplicate = add(
            &mut workspace,
            "A duplicate",
            Some(&plan_a.id),
            Status::Todo,
            false,
        );
        workspace
            .mark_duplicate(&duplicate.reference, &canonical.reference, None)
            .unwrap();

        // Plan B: 1 InProgress, 2 Canceled (+ trashed)
        add(
            &mut workspace,
            "B ip",
            Some(&plan_b.id),
            Status::InProgress,
            false,
        );
        add(
            &mut workspace,
            "B canceled 1",
            Some(&plan_b.id),
            Status::Canceled,
            false,
        );
        add(
            &mut workspace,
            "B canceled 2",
            Some(&plan_b.id),
            Status::Canceled,
            false,
        );
        add(
            &mut workspace,
            "B review trashed",
            Some(&plan_b.id),
            Status::InReview,
            true,
        );

        // Unassigned tickets should not affect either Plan's counts.
        add(&mut workspace, "Unassigned todo", None, Status::Todo, false);
        add(&mut workspace, "Unassigned done", None, Status::Done, false);

        let counts_a = workspace.show_plan(&plan_a.id).unwrap().counts;
        assert_eq!(
            (
                counts_a.todo,
                counts_a.in_progress,
                counts_a.in_review,
                counts_a.done,
                counts_a.canceled,
                counts_a.duplicate,
            ),
            (2, 1, 1, 3, 1, 1)
        );

        let counts_b = workspace.show_plan(&plan_b.id).unwrap().counts;
        assert_eq!(
            (
                counts_b.todo,
                counts_b.in_progress,
                counts_b.in_review,
                counts_b.done,
                counts_b.canceled,
                counts_b.duplicate,
            ),
            (0, 1, 0, 0, 2, 0)
        );

        let counts_empty = workspace.show_plan(&empty_plan.id).unwrap().counts;
        assert_eq!(
            (
                counts_empty.todo,
                counts_empty.in_progress,
                counts_empty.in_review,
                counts_empty.done,
                counts_empty.canceled,
                counts_empty.duplicate,
            ),
            (0, 0, 0, 0, 0, 0)
        );

        let archived = workspace.create_plan("Archived Plan").unwrap();
        workspace
            .change_plan(&archived.id, None, Some(true))
            .unwrap();
        let token = workspace.change_token().unwrap();
        let progress = workspace
            .active_plan_counts(&[
                plan_a.id.clone(),
                plan_b.id.clone(),
                plan_a.id.clone(),
                empty_plan.id.clone(),
                archived.id,
                "missing".into(),
            ])
            .unwrap();
        assert_eq!(
            serde_json::to_value(progress).unwrap(),
            serde_json::json!({
                plan_a.id: counts_a,
                plan_b.id: counts_b,
                empty_plan.id: counts_empty,
            })
        );
        assert_eq!(workspace.change_token().unwrap(), token);
    }

    #[test]
    fn a_bad_status_fails_only_its_plan_until_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let broken = workspace.create_plan("Broken").unwrap().id;
        let healthy = workspace.create_plan("Healthy").unwrap().id;
        let mut add_member = |plan: &str| {
            let ticket = workspace.create_ticket("Member").unwrap();
            workspace
                .set_plan(&ticket.reference, Some(plan), None)
                .unwrap()
                .id
        };
        let ticket = add_member(&broken);
        add_member(&broken);
        add_member(&healthy);
        let ids = [broken.clone(), healthy.clone()];
        // Store even invalid UTF-8 as TEXT because the event triggers reject BLOBs.
        let set_status = |status: &[u8]| {
            workspace
                .connection
                .execute(
                    "UPDATE tickets SET status = CAST(?1 AS TEXT) WHERE id = ?2",
                    params![status, ticket],
                )
                .unwrap();
        };
        for status in [b"unknown".as_slice(), &[0xff]] {
            set_status(status);
            let result = serde_json::to_value(workspace.active_plan_counts(&ids).unwrap()).unwrap();
            assert_eq!(result[&healthy]["todo"], 1);
            assert_eq!(result[&broken]["code"], "failed");
            assert!(
                result[&broken]["message"]
                    .as_str()
                    .is_some_and(|message| !message.is_empty())
            );
            assert!(result[&broken].get("todo").is_none());
        }
        set_status(b"In review");
        let result = serde_json::to_value(
            workspace
                .active_plan_counts(std::slice::from_ref(&broken))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(result[&broken]["in_review"], 1);
        assert_eq!(result[&broken]["todo"], 1);
    }

    #[test]
    fn active_plan_counts_are_bounded_by_the_requested_ids() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let plan = workspace.create_plan("Requested").unwrap();
        workspace.create_plan("Other").unwrap();
        assert!(workspace.active_plan_counts(&[]).unwrap().is_empty());
        let ids = vec![plan.id.clone(); 500];
        let counts = workspace.active_plan_counts(&ids).unwrap();
        assert_eq!(counts.keys().collect::<Vec<_>>(), [&plan.id]);
        for invalid in [
            vec![plan.id; 501],
            vec![String::new()],
            vec!["x".repeat(129)],
        ] {
            assert!(matches!(
                workspace.active_plan_counts(&invalid),
                Err(Error::InvalidBatch(_))
            ));
        }
    }
}
