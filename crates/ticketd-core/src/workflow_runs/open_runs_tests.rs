//! The runner and the Inbox ask which runs are open every few seconds and after every
//! write, while ended runs stay for 90 days.
#![allow(clippy::unwrap_used)] // Disposable fixtures and assertions.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::Workspace;

use super::start;

/// The database steps it takes to ask everything about open runs while there are none.
fn cost(workspace: &mut Workspace) -> usize {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    workspace.connection.progress_handler(
        1,
        Some(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            false
        }),
    );
    workspace.automations_need_the_runner().unwrap();
    assert!(workspace.settle_step_runs(None).unwrap().is_empty());
    assert!(workspace.today_non_chat_work().unwrap().is_empty());
    assert!(
        start::at_work_here(&workspace.connection)
            .unwrap()
            .is_empty()
    );
    start::note_stopped(&workspace.connection, &["ended-1"]).unwrap();
    workspace
        .connection
        .progress_handler(0, None::<fn() -> bool>);
    count.load(Ordering::Relaxed)
}

#[test]
fn asking_for_open_runs_reads_no_ended_run_and_walks_no_ticket() {
    let temp = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    for _ in 0..100 {
        workspace.create_ticket("Ticket").unwrap();
    }
    let before = cost(&mut workspace);

    workspace
        .connection
        .execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
             INSERT INTO automation_runs
                    (id, event_id, event, ticket_id, definition, status, attention_cleared, step_id)
             SELECT 'ended-' || i, i, '{}', t.id, '{}',
                    CASE WHEN i % 10 = 0 THEN 'needs_attention' ELSE 'succeeded' END, 1, 'step'
               FROM n JOIN (SELECT id, ROW_NUMBER() OVER () AS k FROM tickets) t ON t.k = 1 + i % 100;
             INSERT INTO workflow_step_runs (run_id, agent_id, access)
             SELECT id, 'agent', '\"read\"' FROM automation_runs;",
        )
        .unwrap();
    let after = cost(&mut workspace);

    assert!(
        after <= before + 100,
        "{before} steps without ended runs, {after} with 2,000"
    );
}
