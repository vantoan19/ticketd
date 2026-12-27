use std::cell::RefCell;

use rusqlite::{
    Connection,
    backup::{Backup, StepResult},
    trace::{TraceEvent, TraceEventCodes},
};

use crate::{Error, Workspace};

pub(crate) const TICKET_DOCUMENTS_TARGET_SEARCH: &str =
    "SEARCH td USING COVERING INDEX ticket_documents_by_document (document_id=?)";
pub(crate) const CONTEXT_MENTIONS_TARGET_SEARCHES: &[&str] = &[
    "SEARCH m USING COVERING INDEX context_mentions_target (target_id=?)",
    "SEARCH m USING COVERING INDEX context_mentions_reverse_full (target_id=?)",
];
pub(crate) const TICKETS_PK_SEARCH: &str = "SEARCH t USING INDEX sqlite_autoindex_tickets_1 (id=?)";
pub(crate) const PLANS_PK_SEARCH: &str = "SEARCH p USING INDEX sqlite_autoindex_plans_1 (id=?)";
/// Forbidden `EXPLAIN QUERY PLAN` substrings for attachment/current-work statements whose
/// unrelated CTEs still use `tickets_recent` (`attachment_home`) and `SCAN t`
/// (`attachment_retention`).
pub(crate) const FORBIDDEN_ATTACHMENT_LINK_PLAN_DETAILS: &[&str] = &[
    "numeric_mentions",
    "tickets_reference",
    "tickets_trashed_status",
    "SCAN context_mentions",
    "SCAN ticket_documents",
    "SCAN m USING",
    "SCAN td",
];
/// Forbidden `EXPLAIN QUERY PLAN` substrings for target-first Document link statements.
pub(crate) const FORBIDDEN_LINK_PLAN_DETAILS: &[&str] = &[
    "numeric_mentions",
    "tickets_reference",
    "tickets_trashed_status",
    "tickets_recent",
    "SCAN context_mentions",
    "SCAN ticket_documents",
    "SCAN m USING",
    "SCAN td",
];

thread_local! {
    static TRACED_SELECTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

fn record_select_sql(event: TraceEvent<'_>) {
    if let TraceEvent::Stmt(stmt, _) = event {
        let raw = stmt.sql();
        let trimmed = raw.trim_start();
        let is_select = trimmed
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("SELECT"))
            || trimmed
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("WITH"));
        if is_select {
            let sql = stmt.expanded_sql().unwrap_or_else(|| raw.into_owned());
            // Skip SQLite internal/nested statements (e.g. FTS5 shadow-table probes) whose
            // expanded SQL is commented with `-- `.
            if sql.trim_start().starts_with("--") {
                return;
            }
            TRACED_SELECTS.with(|cell| {
                if let Some(statements) = cell.borrow_mut().as_mut() {
                    statements.push(sql);
                }
            });
        }
    }
}

struct TraceGuard<'a> {
    connection: &'a Connection,
    active: bool,
}

impl<'a> TraceGuard<'a> {
    fn new(connection: &'a Connection) -> Self {
        TRACED_SELECTS.with(|cell| {
            let mut slot = cell.borrow_mut();
            assert!(
                slot.is_none(),
                "nested query-plan tracing is not supported on one thread"
            );
            *slot = Some(Vec::new());
        });
        connection.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(record_select_sql));
        Self {
            connection,
            active: true,
        }
    }

    fn finish(mut self) -> Vec<String> {
        self.connection.trace_v2(TraceEventCodes::empty(), None);
        self.active = false;
        TRACED_SELECTS.with(|cell| cell.borrow_mut().take().unwrap_or_default())
    }
}

impl Drop for TraceGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        self.connection.trace_v2(TraceEventCodes::empty(), None);
        TRACED_SELECTS.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

fn explain_query_plan(connection: &Connection, sql: &str) -> Result<Vec<String>, Error> {
    let mut statement = connection.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
    let details = statement
        .query_map([], |row| row.get::<_, String>(3))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(details)
}

fn analyzed_copy(source: &Connection) -> Result<Connection, Error> {
    let mut copy = Connection::open_in_memory()?;
    {
        let backup = Backup::new(source, &mut copy)?;
        let step = backup.step(-1)?;
        if step != StepResult::Done {
            return Err(Error::Backup(format!(
                "expected completed SQLite backup before ANALYZE, got {step:?}"
            )));
        }
    }
    crate::workspace_storage::configure(&copy)?;
    copy.execute_batch("ANALYZE;")?;
    Ok(copy)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlanPhase {
    BeforeAnalyze,
    AfterAnalyze,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TracedStatementPlan {
    sql: String,
    before_analyze: Vec<String>,
    after_analyze: Vec<String>,
}

impl TracedStatementPlan {
    fn details(&self, phase: PlanPhase) -> &[String] {
        match phase {
            PlanPhase::BeforeAnalyze => &self.before_analyze,
            PlanPhase::AfterAnalyze => &self.after_analyze,
        }
    }

    fn has_detail(&self, phase: PlanPhase, needle: &str) -> bool {
        self.details(phase)
            .iter()
            .any(|detail| detail.contains(needle))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QueryPlanReport {
    statements: Vec<TracedStatementPlan>,
}

impl QueryPlanReport {
    pub(crate) fn statement_count(&self) -> usize {
        self.statements.len()
    }

    fn contains_sql(&self, needle: &str) -> bool {
        self.statements
            .iter()
            .any(|statement| statement.sql.contains(needle))
    }

    fn contains_detail(&self, phase: PlanPhase, needle: &str) -> bool {
        self.statements
            .iter()
            .any(|statement| statement.has_detail(phase, needle))
    }

    fn formatted_plans(&self, phase: PlanPhase) -> String {
        self.statements
            .iter()
            .enumerate()
            .map(|(index, statement)| {
                let details = statement
                    .details(phase)
                    .iter()
                    .map(|detail| format!("  - {detail}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("[{index}] {}\n{details}", statement.sql)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn assert_non_empty(&self) {
        assert!(
            !self.statements.is_empty(),
            "expected at least one traced SELECT/WITH statement"
        );
    }

    fn assert_sql_contains(&self, needle: &str) {
        self.assert_non_empty();
        assert!(
            self.contains_sql(needle),
            "expected captured SQL to contain `{needle}`:\n{}",
            self.formatted_plans(PlanPhase::BeforeAnalyze)
        );
    }

    pub(crate) fn assert_sql_absent(&self, forbidden: &str) {
        self.assert_non_empty();
        assert!(
            !self.contains_sql(forbidden),
            "expected captured SQL NOT to contain `{forbidden}`:\n{}",
            self.formatted_plans(PlanPhase::BeforeAnalyze)
        );
    }

    fn assert_detail_present_in_both_phases(&self, needle: &str) {
        self.assert_non_empty();
        for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
            assert!(
                self.contains_detail(phase, needle),
                "expected EXPLAIN QUERY PLAN ({phase:?}) to contain `{needle}`:\n{}",
                self.formatted_plans(phase)
            );
        }
    }

    pub(crate) fn assert_detail_absent_in_both_phases(&self, forbidden: &str) {
        self.assert_non_empty();
        for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
            assert!(
                !self.contains_detail(phase, forbidden),
                "expected EXPLAIN QUERY PLAN ({phase:?}) NOT to contain `{forbidden}`:\n{}",
                self.formatted_plans(phase)
            );
        }
    }

    fn matching_statements<'a>(
        &'a self,
        label: &str,
        predicate: &impl Fn(&str) -> bool,
    ) -> Vec<&'a TracedStatementPlan> {
        let matched: Vec<_> = self
            .statements
            .iter()
            .filter(|statement| predicate(&statement.sql))
            .collect();
        assert!(
            !matched.is_empty(),
            "expected at least one traced statement matching `{label}`; traced:\n{}",
            self.formatted_plans(PlanPhase::BeforeAnalyze)
        );
        matched
    }

    /// Assert that every statement matching `sql_predicate` uses `required_details` and avoids
    /// `forbidden_details` in both un-analyzed and `ANALYZE`-collected plans, and avoids `forbidden_sql`.
    pub(crate) fn assert_matching_statements(
        &self,
        label: &str,
        sql_predicate: impl Fn(&str) -> bool,
        required_details: &[&str],
        forbidden_details: &[&str],
        forbidden_sql: &[&str],
    ) {
        for statement in self.matching_statements(label, &sql_predicate) {
            for forbidden in forbidden_sql {
                assert!(
                    !statement.sql.contains(forbidden),
                    "expected `{label}` SQL NOT to contain `{forbidden}`:\nSQL: {}",
                    statement.sql
                );
            }
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                for required in required_details {
                    assert!(
                        statement.has_detail(phase, required),
                        "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) to contain `{required}`:\nSQL: {}\nPlan:\n{}",
                        statement.sql,
                        statement.details(phase).join("\n")
                    );
                }
                for forbidden in forbidden_details {
                    assert!(
                        !statement.has_detail(phase, forbidden),
                        "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) NOT to contain `{forbidden}`:\nSQL: {}\nPlan:\n{}",
                        statement.sql,
                        statement.details(phase).join("\n")
                    );
                }
            }
        }
    }

    pub(crate) fn assert_matching_statements_use_any_detail(
        &self,
        label: &str,
        sql_predicate: impl Fn(&str) -> bool,
        any_of: &[&str],
    ) {
        for statement in self.matching_statements(label, &sql_predicate) {
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                assert!(
                    any_of
                        .iter()
                        .any(|needle| statement.has_detail(phase, needle)),
                    "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) to contain one of {any_of:?}:\nSQL: {}\nPlan:\n{}",
                    statement.sql,
                    statement.details(phase).join("\n")
                );
            }
        }
    }

    /// Assert that no statement matching `sql_predicate` performs a full `tickets` (`t`) scan
    /// in either `BeforeAnalyze` or `AfterAnalyze` (avoiding false positives like `SCAN totals`).
    pub(crate) fn assert_no_ticket_scan(&self, label: &str, sql_predicate: impl Fn(&str) -> bool) {
        for statement in self.matching_statements(label, &sql_predicate) {
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                let has_scan = statement.details(phase).iter().any(|detail| {
                    detail == "SCAN t"
                        || detail.starts_with("SCAN t ")
                        || detail.contains("SCAN tickets")
                });
                assert!(
                    !has_scan,
                    "expected `{label}` EXPLAIN QUERY PLAN ({phase:?}) NOT to scan `tickets`:\nSQL: {}\nPlan:\n{}",
                    statement.sql,
                    statement.details(phase).join("\n")
                );
            }
        }
    }

    /// Assert that every `document_linked_tickets_from` subquery (`SCAN m` followed by its
    /// `CROSS JOIN tickets` lookup) probes `tickets` via `sqlite_autoindex_tickets_1 (id=?)`
    /// rather than driving `tickets` first via `SCAN t` or `tickets_recent` in either phase.
    pub(crate) fn assert_target_first_subquery_join(
        &self,
        label: &str,
        sql_predicate: impl Fn(&str) -> bool,
    ) {
        for statement in self.matching_statements(label, &sql_predicate) {
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                let details = statement.details(phase);
                let mut m_joins = 0usize;
                for pair in details.windows(2) {
                    if pair[0] == "SCAN m" {
                        m_joins += 1;
                        assert!(
                            pair[1].contains(TICKETS_PK_SEARCH),
                            "expected `{label}` ({phase:?}) `SCAN m` to join `tickets` via `{TICKETS_PK_SEARCH}`, got `{}`:\nSQL: {}\n{}",
                            pair[1],
                            statement.sql,
                            details.join("\n")
                        );
                    }
                }
                assert!(
                    m_joins > 0,
                    "expected `{label}` ({phase:?}) to contain at least one `SCAN m` -> `{TICKETS_PK_SEARCH}` lookup:\nSQL: {}\n{}",
                    statement.sql,
                    details.join("\n")
                );
            }
        }
    }

    /// Assert that every statement matching `sql_predicate` resolves Document-linked tickets
    /// via indexed target-equality searches on the covering link indexes
    /// (`context_mentions_target` / `context_mentions_reverse_full` and
    /// `ticket_documents_by_document`) plus keyed `tickets` lookups (`sqlite_autoindex_tickets_1`),
    /// without `numeric_mentions` or broad scans in either phase.
    pub(crate) fn assert_target_first_document_tickets_plan(
        &self,
        label: &str,
        sql_predicate: impl Fn(&str) -> bool,
    ) {
        self.assert_matching_statements(
            label,
            &sql_predicate,
            &[TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH],
            FORBIDDEN_LINK_PLAN_DETAILS,
            &["numeric_mentions"],
        );
        self.assert_no_ticket_scan(label, &sql_predicate);
        self.assert_target_first_subquery_join(label, &sql_predicate);
        self.assert_matching_statements_use_any_detail(
            label,
            &sql_predicate,
            CONTEXT_MENTIONS_TARGET_SEARCHES,
        );
    }

    /// Assert that every statement matching `sql_predicate` resolves at least `min_branches`
    /// target-first document-link branches (e.g., each `UNION ALL` branch in `search_documents`)
    /// using indexed target-equality searches on the covering link indexes and primary-key
    /// `tickets` lookups in both analyze phases.
    pub(crate) fn assert_target_first_branches(
        &self,
        label: &str,
        sql_predicate: impl Fn(&str) -> bool,
        min_branches: usize,
    ) {
        self.assert_target_first_document_tickets_plan(label, &sql_predicate);
        for statement in self.matching_statements(label, &sql_predicate) {
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                let details = statement.details(phase);
                let checks: [(&str, &[&str]); 3] = [
                    (
                        "`ticket_documents_by_document` target search",
                        &[TICKET_DOCUMENTS_TARGET_SEARCH],
                    ),
                    (
                        "covering `context_mentions` target search",
                        CONTEXT_MENTIONS_TARGET_SEARCHES,
                    ),
                    ("`sqlite_autoindex_tickets_1` search", &[TICKETS_PK_SEARCH]),
                ];
                for (desc, needles) in checks {
                    let count = details
                        .iter()
                        .filter(|detail| needles.iter().any(|needle| detail.contains(needle)))
                        .count();
                    assert!(
                        count >= min_branches,
                        "expected at least {min_branches} target-first branches in `{label}` ({phase:?}) using {desc} (found {count}):\nSQL: {}\n{}",
                        statement.sql,
                        details.join("\n")
                    );
                }
            }
        }
    }
}

pub(crate) fn inspect_query_plans<T>(
    workspace: &Workspace,
    read: impl FnOnce(&Workspace) -> Result<T, Error>,
) -> Result<(T, QueryPlanReport), Error> {
    let guard = TraceGuard::new(&workspace.connection);
    let value = read(workspace)?;
    let captured = guard.finish();
    let analyzed = analyzed_copy(&workspace.connection)?;
    let mut statements = Vec::with_capacity(captured.len());
    for sql in captured {
        let before_analyze = explain_query_plan(&workspace.connection, &sql)?;
        let after_analyze = explain_query_plan(&analyzed, &sql)?;
        statements.push(TracedStatementPlan {
            sql,
            before_analyze,
            after_analyze,
        });
    }
    Ok((value, QueryPlanReport { statements }))
}

pub(crate) struct QueryPlanFixture {
    _dir: tempfile::TempDir,
    pub(crate) workspace: Workspace,
    pub(crate) open_doc_id: String,
    pub(crate) finished_doc_id: String,
    pub(crate) unlinked_doc_id: String,
    forward_source_ticket_ref: String,
    forward_target_ticket_ref: String,
}

/// Import bytes as an Attachment and append `[label](uri)` to an existing Document's body.
pub(crate) fn append_embedded_file(
    workspace: &mut Workspace,
    doc_id: &str,
    filename: &str,
    bytes: &[u8],
    label: &str,
) -> crate::Document {
    let file = workspace
        .import_attachment_bytes(filename, filename, bytes, |_, _| true)
        .unwrap();
    let uri = workspace.attachment_uri(&file.id).unwrap();
    let body = workspace.show_document(doc_id).unwrap().body;
    workspace
        .change_document(
            doc_id,
            crate::DocumentPatch {
                body: Some(format!("{body}\n\n[{label}]({uri})")),
                ..Default::default()
            },
        )
        .unwrap()
}

pub(crate) fn seed_query_plan_fixture() -> QueryPlanFixture {
    use crate::{Status, TicketPatch};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Launch").unwrap();
    let spec_doc = workspace
        .create_document(Some("Spec"), "Architecture notes.")
        .unwrap();
    workspace
        .set_plan_document(&plan.id, &spec_doc.id, true)
        .unwrap();
    workspace
        .set_plan_spec(&plan.id, Some(&spec_doc.id))
        .unwrap();
    let spec_doc = append_embedded_file(
        &mut workspace,
        &spec_doc.id,
        "diagram.png",
        b"png",
        "Diagram",
    );

    let forward_target_ticket_ref = "T-KQ25".to_owned();
    let open_doc = workspace
        .create_document(
            Some("Open mention doc"),
            &format!("Open work notes waiting on {forward_target_ticket_ref}."),
        )
        .unwrap();
    let explicit_doc = workspace
        .create_document(Some("Explicit doc"), "Explicitly linked notes.")
        .unwrap();

    let finished_doc = workspace
        .create_document(Some("Finished doc"), "Closed ticket notes.")
        .unwrap();
    let finished_doc = append_embedded_file(
        &mut workspace,
        &finished_doc.id,
        "done.png",
        b"done",
        "Done",
    );

    let unlinked_doc = workspace
        .create_document(Some("Unlinked doc"), "Standalone notes.")
        .unwrap();

    // Seed additional distinct targets/references so ANALYZE records multi-key selectivity
    // across context_mentions, ticket_documents, and numeric_mentions (mirroring real Workspaces).
    let extra_docs: Vec<_> = (0..10)
        .map(|i| {
            workspace
                .create_document(Some(&format!("Archived ref {i}")), "Done reference doc.")
                .unwrap()
        })
        .collect();

    let mut forward_source_ticket_ref = String::new();
    let mut last_ticket_ref = String::new();
    for idx in 0..25 {
        let ticket = workspace.create_ticket(&format!("Work {idx}")).unwrap();
        last_ticket_ref = ticket.reference.clone();
        let (status, body, plan_id, explicit_doc_id) = match idx {
            0 => (
                Status::Todo,
                Some(format!(
                    "See [Spec](ticketd://document/{}) and [Open](ticketd://document/{})",
                    spec_doc.id, open_doc.id
                )),
                Some(plan.id.as_str()),
                Some(explicit_doc.id.as_str()),
            ),
            1 => {
                forward_source_ticket_ref = ticket.reference.clone();
                (
                    Status::InProgress,
                    Some(format!(
                        "Also [Open](ticketd://document/{}) and {forward_target_ticket_ref}",
                        open_doc.id
                    )),
                    None,
                    None,
                )
            }
            2 => (
                Status::InReview,
                Some(format!("Review [Spec](ticketd://document/{})", spec_doc.id)),
                None,
                None,
            ),
            3 => (
                Status::Done,
                Some(format!(
                    "Closed [Finished](ticketd://document/{})",
                    finished_doc.id
                )),
                None,
                Some(finished_doc.id.as_str()),
            ),
            4..=13 => {
                let extra = &extra_docs[idx - 4];
                (
                    Status::Done,
                    Some(format!(
                        "Cross ref [Extra](ticketd://document/{}) and T-KQ{}",
                        extra.id,
                        idx + 10
                    )),
                    None,
                    Some(extra.id.as_str()),
                )
            }
            _ => (
                [
                    Status::Todo,
                    Status::InProgress,
                    Status::InReview,
                    Status::Done,
                ][idx % 4],
                None,
                None,
                None,
            ),
        };
        workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(status),
                    body,
                    ..Default::default()
                },
            )
            .unwrap();
        if let Some(plan_id) = plan_id {
            workspace
                .set_plan(&ticket.reference, Some(plan_id), None)
                .unwrap();
        }
        if let Some(doc_id) = explicit_doc_id {
            workspace
                .set_ticket_document(&ticket.reference, doc_id, true)
                .unwrap();
        }
    }
    assert_eq!(last_ticket_ref, forward_target_ticket_ref);

    QueryPlanFixture {
        _dir: dir,
        workspace,
        open_doc_id: open_doc.id,
        finished_doc_id: finished_doc.id,
        unlinked_doc_id: unlinked_doc.id,
        forward_source_ticket_ref,
        forward_target_ticket_ref,
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use crate::{Error, Workspace};

    use super::{
        CONTEXT_MENTIONS_TARGET_SEARCHES, PlanPhase, QueryPlanReport,
        TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH, TracedStatementPlan, analyzed_copy,
        inspect_query_plans, seed_query_plan_fixture,
    };

    fn workspace_has_sqlite_stat1(workspace: &Workspace) -> bool {
        workspace
            .connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sqlite_stat1')",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn query_plan_inspector_captures_sql_and_both_analyze_phases_across_document_reads() {
        let fixture = seed_query_plan_fixture();
        let workspace = &fixture.workspace;
        assert!(!workspace_has_sqlite_stat1(workspace));

        let (work, work_plan) =
            inspect_query_plans(workspace, |ws| ws.current_work(false)).unwrap();
        assert_eq!(work.groups.len(), 1);
        assert!(!workspace_has_sqlite_stat1(workspace));
        work_plan.assert_non_empty();
        work_plan.assert_sql_absent("numeric_mentions");
        work_plan.assert_detail_absent_in_both_phases("numeric_mentions");
        work_plan.assert_detail_absent_in_both_phases("tickets_reference");
        work_plan.assert_detail_absent_in_both_phases("tickets_trashed_status");
        work_plan.assert_detail_absent_in_both_phases("tickets_recent");
        work_plan.assert_no_ticket_scan("current_work all statements", |_| true);
        work_plan.assert_matching_statements(
            "current_work classified",
            |sql| sql.contains("open_ticket"),
            &[TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH],
            &["SCAN td", "SCAN m USING", "NONEXISTENT_PLAN_TOKEN"],
            &["numeric_mentions", "NONEXISTENT_SQL_TOKEN"],
        );
        work_plan.assert_matching_statements(
            "current_work hydration",
            |sql| sql.contains("FROM documents d") && sql.contains("json_group_array"),
            &[TICKET_DOCUMENTS_TARGET_SEARCH, TICKETS_PK_SEARCH],
            &[
                "numeric_mentions",
                "tickets_reference",
                "SCAN td",
                "SCAN m USING",
                "NONEXISTENT_PLAN_TOKEN",
            ],
            &["numeric_mentions", "NONEXISTENT_SQL_TOKEN"],
        );

        let (recent, recent_plan) =
            inspect_query_plans(workspace, |ws| ws.recent_documents()).unwrap();
        assert_eq!(recent.len(), 15);
        recent_plan.assert_sql_absent("numeric_mentions");
        recent_plan.assert_detail_absent_in_both_phases("numeric_mentions");
        recent_plan.assert_detail_absent_in_both_phases("tickets_reference");
        recent_plan.assert_detail_absent_in_both_phases("tickets_trashed_status");
        recent_plan.assert_detail_absent_in_both_phases("tickets_recent");
        recent_plan.assert_detail_absent_in_both_phases("SCAN td");
        recent_plan.assert_detail_absent_in_both_phases("SCAN m USING");
        recent_plan.assert_no_ticket_scan("recent_documents", |_| true);
        recent_plan.assert_detail_present_in_both_phases(TICKETS_PK_SEARCH);
        recent_plan.assert_detail_present_in_both_phases(TICKET_DOCUMENTS_TARGET_SEARCH);
        recent_plan.assert_matching_statements_use_any_detail(
            "recent_documents covering context_mentions",
            |_| true,
            CONTEXT_MENTIONS_TARGET_SEARCHES,
        );

        let (backlinks, backlinks_plan) = inspect_query_plans(workspace, |ws| {
            ws.document_backlinks(&fixture.open_doc_id, 50, 0)
        })
        .unwrap();
        assert_eq!(backlinks.len(), 2);
        backlinks_plan.assert_sql_absent("numeric_mentions");
        backlinks_plan.assert_sql_absent("ticket_documents");
        backlinks_plan.assert_detail_present_in_both_phases(TICKETS_PK_SEARCH);
        backlinks_plan.assert_matching_statements_use_any_detail(
            "document_backlinks covering context_mentions",
            |sql| sql.contains("ORDER BY t.number, m.passage"),
            CONTEXT_MENTIONS_TARGET_SEARCHES,
        );

        let (attachments, attachments_plan) =
            inspect_query_plans(workspace, |ws| ws.current_work_attachments()).unwrap();
        assert_eq!(
            (
                attachments.current,
                attachments.finished,
                attachments.unused
            ),
            (1, 1, 0)
        );
        attachments_plan.assert_sql_absent("numeric_mentions");
        attachments_plan.assert_sql_absent("open_ticket_documents");
        attachments_plan.assert_detail_present_in_both_phases(TICKETS_PK_SEARCH);

        // Negative assertions must actually reject mismatches rather than passing vacuously.
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                work_plan.assert_sql_absent("documents");
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                work_plan.assert_detail_absent_in_both_phases("sqlite_autoindex_tickets_1");
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                work_plan.assert_detail_present_in_both_phases("NONEXISTENT_INDEX");
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                work_plan.assert_matching_statements(
                    "no match",
                    |sql| sql.contains("table_that_does_not_exist"),
                    &[],
                    &[],
                    &[],
                );
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                work_plan.assert_matching_statements_use_any_detail(
                    "current_work hydration missing alternatives",
                    |sql| sql.contains("FROM documents d") && sql.contains("json_group_array"),
                    &["NONEXISTENT_A", "NONEXISTENT_B"],
                );
            }))
            .is_err()
        );
        let bad_scan_report = QueryPlanReport {
            statements: vec![TracedStatementPlan {
                sql: "SELECT 1 FROM documents d".into(),
                before_analyze: vec![
                    "SCAN d".into(),
                    "SCAN td USING COVERING INDEX ticket_documents_by_document".into(),
                    "SCAN m USING COVERING INDEX context_mentions_target".into(),
                    "SCAN m".into(),
                    TICKETS_PK_SEARCH.into(),
                ],
                after_analyze: vec![
                    "SCAN d".into(),
                    "SCAN td USING COVERING INDEX ticket_documents_by_document".into(),
                    "SCAN m USING COVERING INDEX context_mentions_target".into(),
                    "SCAN m".into(),
                    TICKETS_PK_SEARCH.into(),
                ],
            }],
        };
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                bad_scan_report
                    .assert_target_first_document_tickets_plan("aliased index scan", |_| true);
            }))
            .is_err()
        );
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                bad_scan_report.assert_target_first_branches(
                    "aliased index scan branches",
                    |_| true,
                    1,
                );
            }))
            .is_err()
        );

        // Both phases contain real non-empty EXPLAIN QUERY PLAN detail lines, and the disposable
        // copy actually ran ANALYZE without mutating `workspace`.
        let analyzed = super::analyzed_copy(&workspace.connection).unwrap();
        let analyzed_stat1: bool = analyzed
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sqlite_stat1') AND (SELECT count(*) FROM sqlite_stat1) > 0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(analyzed_stat1);
        assert!(!workspace_has_sqlite_stat1(workspace));

        for plan in [&work_plan, &recent_plan, &backlinks_plan, &attachments_plan] {
            for phase in [PlanPhase::BeforeAnalyze, PlanPhase::AfterAnalyze] {
                assert!(
                    plan.statements
                        .iter()
                        .all(|stmt| !stmt.details(phase).is_empty())
                );
            }
        }

        // RAII trace_v2 guard cleans up cleanly after both Err and panic unwind.
        let err = inspect_query_plans(workspace, |_| -> Result<(), Error> {
            Err(Error::NotFound("probe".into()))
        })
        .unwrap_err();
        assert!(matches!(err, Error::NotFound(_)));
        assert!(
            catch_unwind(AssertUnwindSafe(|| {
                let _ = inspect_query_plans(workspace, |_| -> Result<(), Error> {
                    panic!("simulated panic during traced read");
                });
            }))
            .is_err()
        );

        // Tracing still works cleanly after error and unwind.
        let (_after, after_plan) =
            inspect_query_plans(workspace, |ws| ws.recent_documents()).unwrap();
        after_plan.assert_sql_absent("numeric_mentions");
        after_plan.assert_detail_absent_in_both_phases("numeric_mentions");
        after_plan.assert_detail_present_in_both_phases("sqlite_autoindex_tickets_1");
        assert!(!workspace_has_sqlite_stat1(workspace));
    }

    #[test]
    fn document_backlinks_and_recent_use_covering_indexes_while_ticket_context_keeps_numeric_mentions()
     {
        let fixture = seed_query_plan_fixture();

        let (recent, recent_plan) =
            inspect_query_plans(&fixture.workspace, |ws| ws.recent_documents()).unwrap();
        assert!(!recent.is_empty());
        recent_plan.assert_target_first_document_tickets_plan("recent_documents", |sql| {
            sql.contains("json_group_array")
        });

        let (backlinks, backlinks_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.document_backlinks(&fixture.open_doc_id, 50, 0)
        })
        .unwrap();
        assert_eq!(backlinks.len(), 2);
        backlinks_plan.assert_matching_statements(
            "document_backlinks",
            |sql| sql.contains("ORDER BY t.number, m.passage"),
            &[TICKETS_PK_SEARCH],
            &[
                "SCAN m",
                "SCAN context_mentions",
                "numeric_mentions",
                "ticket_documents",
                "tickets_trashed_status",
            ],
            &["numeric_mentions", "ticket_documents"],
        );
        backlinks_plan.assert_no_ticket_scan("document_backlinks", |sql| {
            sql.contains("ORDER BY t.number, m.passage")
        });
        backlinks_plan.assert_matching_statements_use_any_detail(
            "document_backlinks covering context_mentions",
            |sql| sql.contains("ORDER BY t.number, m.passage"),
            CONTEXT_MENTIONS_TARGET_SEARCHES,
        );

        let (ticket_links, ticket_links_plan) = inspect_query_plans(&fixture.workspace, |ws| {
            ws.context_links(&fixture.forward_source_ticket_ref, 50, 0)
        })
        .unwrap();
        assert!(
            ticket_links
                .iter()
                .any(|link| link.target_label == fixture.forward_target_ticket_ref)
        );
        ticket_links_plan.assert_sql_contains("numeric_mentions");
        ticket_links_plan.assert_matching_statements_use_any_detail(
            "ticket context_links numeric_mentions",
            |sql| sql.contains("ORDER BY m.source_id, m.target_id, m.passage"),
            &["numeric_mentions", "tickets_reference"],
        );

        let (ticket_backlinks, ticket_backlinks_plan) =
            inspect_query_plans(&fixture.workspace, |ws| {
                ws.context_backlinks(&fixture.forward_target_ticket_ref, 50, 0)
            })
            .unwrap();
        assert_eq!(ticket_backlinks.len(), 2);
        ticket_backlinks_plan.assert_sql_contains("numeric_mentions");
        ticket_backlinks_plan.assert_matching_statements_use_any_detail(
            "ticket context_backlinks numeric_mentions",
            |sql| sql.contains("ORDER BY m.source_id, m.target_id, m.passage"),
            &["numeric_mentions_number", "tickets_reference"],
        );
    }

    #[test]
    fn analyzed_copy_requires_completed_backup_before_analyze() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("locked.sqlite3");
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);")
            .unwrap();

        // Hold an uncommitted write lock on `conn`; `Backup::step(-1)` returns Busy/Locked.
        let tx = crate::write_scope::begin_immediate(&conn).unwrap();
        tx.execute("INSERT INTO items (name) VALUES ('pending')", [])
            .unwrap();
        let err = analyzed_copy(&conn).unwrap_err();
        assert!(
            matches!(err, Error::Backup(_)),
            "expected Error::Backup on incomplete backup, got {err:?}"
        );

        tx.commit().unwrap();
        let copy = analyzed_copy(&conn).unwrap();
        let copied_count: i64 = copy
            .query_row("SELECT count(*) FROM items", [], |row| row.get(0))
            .unwrap();
        assert_eq!(copied_count, 1);
    }
}
