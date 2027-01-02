use super::*;
use crate::document_links::query_plan_tests::inspect_query_plans;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

// The same legacy fixture took 3,648 SQLite instructions before Ticket types.
const LEGACY_FIRST_PAGE_COST: usize = 3_648;
const FIRST_PAGE_CEILING: usize = LEGACY_FIRST_PAGE_COST + LEGACY_FIRST_PAGE_COST / 10;

/// Bulk-load a disposable read workload that includes tickets stored by kind alone
/// as well as exact steps. Definitions match the same migration and pair triggers as a real write.
fn fill_board(workspace: &Workspace, first: u32, last: u32, typed: bool) {
    let types = i32::from(typed);
    workspace.connection.execute_batch(&format!(
        "BEGIN;
         WITH RECURSIVE sequence(n) AS (VALUES ({first}) UNION ALL SELECT n + 1 FROM sequence WHERE n < {last}),
         place AS (
             SELECT n, n % 20 AS project, CASE WHEN {types} THEN (n % 20 + n / 20) % 9 ELSE 8 END AS type,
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
         INSERT INTO tickets (number, id, reference, title, status, project_id, chosen_type, type_id, project_status_id)
         SELECT n, 'board-ticket-' || n, 'T-WP' || n, 'Board work ' || n, kind,
                'board-p' || project,
                CASE WHEN type <> 8 THEN 'board-type-' || type END,
                CASE WHEN type <> 8 THEN 'board-type-' || type END,
                CASE WHEN n % 3 <> 0 THEN owner || '-' || step END
         FROM locations;
         COMMIT;"
    )).unwrap();
}

fn board_fixture(workspace: &Workspace, typed: bool) {
    let types = i32::from(typed);
    workspace.connection.execute_batch(&format!(
        "BEGIN;
         WITH RECURSIVE indexes(n) AS (VALUES (0) UNION ALL SELECT n + 1 FROM indexes WHERE n < 19)
         INSERT INTO projects (id, name, path, status_source)
         SELECT 'board-p' || n, 'Board Project ' || n, '/board/perf/' || n,
                CASE WHEN n < 3 THEN 'private' WHEN n < 6 THEN 'built_in' ELSE 'workspace' END
         FROM indexes;
         WITH RECURSIVE indexes(n) AS (VALUES (0) UNION ALL SELECT n + 1 FROM indexes WHERE n < 9)
         INSERT INTO workflows (id, name) SELECT 'board-w' || n, 'Board Workflow ' || n FROM indexes WHERE {types};
         WITH RECURSIVE indexes(n) AS (VALUES (0) UNION ALL SELECT n + 1 FROM indexes WHERE n < 7)
         INSERT INTO ticket_types (id, key, name, workflow_id)
         SELECT 'board-type-' || n, 'board-type-' || n, 'Board type ' || n, 'board-w' || n FROM indexes WHERE {types};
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
    )).unwrap();
}

#[test]
fn a_large_typed_board_groups_once_and_direct_moves_have_bounded_sql_work() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("board.sqlite3")).unwrap();
    board_fixture(&workspace, true);
    fill_board(&workspace, 1, 100, true);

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
    fill_board(&workspace, 101, 10_000, true);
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
fn ordinary_row_page_stays_within_legacy_sql_budget_across_projects() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("board.sqlite3")).unwrap();
    board_fixture(&workspace, false);
    fill_board(&workspace, 1, 10_000, false);

    let filter = TicketFilter::default();
    workspace.find_ticket_row_page(&filter).unwrap();
    let (page, cost) = super::tests::instructions(&workspace, || {
        workspace.find_ticket_row_page(&filter).unwrap()
    });
    assert_eq!(page.next_offset, Some(50));
    assert_eq!(
        page.rows
            .iter()
            .map(|row| row.reference.clone())
            .collect::<Vec<_>>(),
        (9_951..=10_000)
            .rev()
            .map(|n| format!("T-WP{n}"))
            .collect::<Vec<_>>()
    );
    let status_id = |index: usize| {
        page.rows[index]
            .project_status
            .as_ref()
            .map(|step| step.id.as_str())
    };
    assert_eq!(status_id(0), Some("board-p0-1")); // Stored private step.
    assert_eq!(status_id(19), Some("board-p1-0")); // Default private step.
    assert_eq!(status_id(17), None); // Built-in Project has no named step.
    assert!(page.rows.iter().all(|row| row.ticket_type.is_none()));

    assert!(
        cost <= FIRST_PAGE_CEILING,
        "a 50-row page used {cost} SQLite instructions, limit {FIRST_PAGE_CEILING}"
    );
}

#[test]
fn typed_row_page_reads_only_the_statuses_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("board.sqlite3")).unwrap();
    board_fixture(&workspace, true);
    fill_board(&workspace, 9_901, 10_000, true);

    let filter = TicketFilter::default();
    let read_page = || workspace.find_ticket_row_page(&filter).unwrap();
    read_page();
    let (small, small_cost) = super::tests::instructions(&workspace, read_page);
    fill_board(&workspace, 1, 9_900, true);
    workspace
        .connection
        .execute_batch(
            "INSERT INTO project_statuses (id, project_id, name, kind, color, position, is_default)
         SELECT 'unused-' || position, project_id, 'Unused ' || name, kind, color, position + 9, 0
           FROM project_statuses WHERE project_id = 'board-w9';",
        )
        .unwrap();
    let (large, large_cost) = super::tests::instructions(&workspace, read_page);

    for page in [&small, &large] {
        assert_eq!(page.next_offset, Some(50));
        assert_eq!(page.rows.len(), 50);
        assert_eq!(page.rows[0].reference, "T-WP10000");
        assert_eq!(page.rows[49].reference, "T-WP9951");
        let values_at = |index: usize| {
            let row = &page.rows[index];
            (
                row.ticket_type.as_ref().map(|ty| ty.id.as_str()),
                row.project_status
                    .as_ref()
                    .map(|step| (step.id.as_str(), step.name.as_str(), step.color)),
            )
        };
        use crate::TicketTagColor::Teal;
        assert_eq!(
            values_at(0),
            (Some("board-type-5"), Some(("board-p0-1", "Queued", Teal)))
        );
        assert_eq!(
            values_at(1),
            (Some("board-type-5"), Some(("board-w5-0", "Triage", Teal)))
        );
        assert_eq!(values_at(17), (Some("board-type-7"), None));
        assert_eq!(
            values_at(19),
            (Some("board-type-5"), Some(("board-p1-0", "Triage", Teal)))
        );
    }
    assert!(
        large_cost <= FIRST_PAGE_CEILING,
        "a typed 50-row page used {large_cost} SQLite instructions, limit {FIRST_PAGE_CEILING}"
    );
    assert_eq!(
        small_cost, large_cost,
        "the same 50 rows used {small_cost} SQLite instructions at 100 tickets and {large_cost} at 10,000 with extra steps in an unused Workflow",
    );
}

#[test]
fn typed_row_page_uses_a_project_override_for_an_implicit_step() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("board.sqlite3")).unwrap();
    board_fixture(&workspace, true);
    workspace
        .connection
        .execute_batch(
            "UPDATE ticket_types SET projects = json_object('board-p19', 'board-w9')
          WHERE id = 'board-type-5';",
        )
        .unwrap();
    fill_board(&workspace, 9_999, 9_999, true);

    let page = workspace
        .find_ticket_row_page(&TicketFilter::default())
        .unwrap();
    assert_eq!(page.rows.len(), 1);
    let row = &page.rows[0];
    assert_eq!(row.reference, "T-WP9999");
    assert_eq!(row.project_status.as_ref().unwrap().id, "board-w9-0");
}
