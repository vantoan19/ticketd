use ticketd_core::{Error, Workspace, WriteRequest, WriteResult};

fn move_tickets(
    references: &[&str],
    from_plan_id: Option<&str>,
    to_plan_id: Option<&str>,
    skip_conflicts: bool,
) -> WriteRequest {
    WriteRequest::MovePlanTickets {
        references: references.iter().copied().map(str::to_owned).collect(),
        from_plan_id: from_plan_id.map(str::to_owned),
        to_plan_id: to_plan_id.map(str::to_owned),
        skip_conflicts,
    }
}

#[test]
fn retry_of_a_failed_move_preserves_a_newer_assignment_and_rolls_back_the_batch() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let source = workspace.create_plan("Launch").unwrap().id;
    let destination = workspace.create_plan("Follow-up").unwrap().id;
    let newer = workspace.create_plan("Newer assignment").unwrap().id;
    let first = workspace.create_ticket("First").unwrap().reference;
    let second = workspace.create_ticket("Second").unwrap().reference;
    for reference in [&first, &second] {
        workspace.set_plan(reference, Some(&source), None).unwrap();
    }
    let request = || move_tickets(&[&first, &second], Some(&source), Some(&destination), false);
    let history = workspace.ticket_history(&first).unwrap();

    let faults = rusqlite::Connection::open(path).unwrap();
    faults
        .execute_batch(
            "CREATE TRIGGER fail_move BEFORE INSERT ON request_outcomes
             WHEN new.id = 'move'
             BEGIN SELECT RAISE(ABORT, 'failed to save move receipt'); END;",
        )
        .unwrap();
    assert!(matches!(
        workspace.write(Some("move"), request()),
        Err(Error::Database(_))
    ));
    faults.execute_batch("DROP TRIGGER fail_move").unwrap();
    for reference in [&first, &second] {
        assert_eq!(
            workspace.show_ticket(reference).unwrap().plan_id.as_deref(),
            Some(source.as_str())
        );
    }

    workspace.set_plan(&second, Some(&newer), None).unwrap();
    assert!(matches!(
        workspace.write(Some("move"), request()),
        Err(Error::TicketChanged(reference)) if reference == second
    ));
    assert_eq!(workspace.show_ticket(&first).unwrap().plan_id, Some(source));
    assert_eq!(workspace.show_ticket(&second).unwrap().plan_id, Some(newer));
    assert_eq!(workspace.ticket_history(&first).unwrap(), history);
}

#[test]
fn committed_move_replays_and_undo_only_restores_tickets_still_without_a_plan() {
    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let source = workspace.create_plan("Launch").unwrap().id;
    let newer = workspace.create_plan("Newer assignment").unwrap().id;
    let first = workspace.create_ticket("First").unwrap().reference;
    let second = workspace.create_ticket("Second").unwrap().reference;
    for reference in [&first, &second] {
        workspace.set_plan(reference, Some(&source), None).unwrap();
    }
    let references = [first.as_str(), second.as_str()];
    let request = || move_tickets(&references, Some(&source), None, false);

    let committed = workspace.write(Some("move"), request()).unwrap();
    workspace.set_plan(&second, Some(&newer), None).unwrap();
    assert_eq!(workspace.write(Some("move"), request()).unwrap(), committed);
    assert_eq!(
        workspace.show_ticket(&second).unwrap().plan_id.as_deref(),
        Some(newer.as_str())
    );

    let undo = || move_tickets(&references, None, Some(&source), true);
    let restored = workspace.write(Some("undo"), undo()).unwrap();
    let WriteResult::PlanTicketMove(outcome) = &restored else {
        panic!("expected a Plan move result");
    };
    assert_eq!(outcome.skipped.as_slice(), std::slice::from_ref(&second));
    assert_eq!(outcome.tickets, [workspace.show_ticket(&first).unwrap()]);
    assert_eq!(outcome.tickets[0].plan_id.as_deref(), Some(source.as_str()));
    assert_eq!(workspace.show_ticket(&second).unwrap().plan_id, Some(newer));
    assert_eq!(workspace.write(Some("undo"), undo()).unwrap(), restored);
}
