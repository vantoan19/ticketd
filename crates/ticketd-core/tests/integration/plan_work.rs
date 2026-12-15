use ticketd_core::{Error, PlanWorkGroup, Status, Ticket, TicketPatch, Workspace};

fn create(
    workspace: &mut Workspace,
    title: &str,
    plan: Option<&str>,
    status: Status,
) -> Result<Ticket, Error> {
    let ticket = workspace.create_ticket_in_context(title, None, plan)?;
    workspace.change_ticket(
        &ticket.reference,
        TicketPatch {
            status: Some(status),
            ..Default::default()
        },
    )
}

#[test]
fn index_and_overview_agree_on_wrap_up_for_external_internal_and_trashed_blockers() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Launch").unwrap();
    let assert_work = |workspace: &Workspace, ready, blocked, remaining: Option<Vec<String>>| {
        let view = workspace.show_plan_overview(&plan.id).unwrap();
        let index = workspace.show_plan_index(&plan.id).unwrap();
        assert!(index.members.is_empty());
        assert!(index.documents.is_empty());
        assert!(index.work.is_none());
        let summary = index.work_summary.unwrap();
        assert_eq!(
            (summary.ready, summary.blocked, summary.wrap_up),
            (ready, blocked, remaining.is_some())
        );
        assert_eq!(view.work.unwrap().wrap_up, remaining);
    };

    assert_work(&workspace, 0, 0, None);
    let inside = create(&mut workspace, "Canceled", Some(&plan.id), Status::Canceled).unwrap();
    assert_work(&workspace, 0, 0, Some(vec![]));
    let waiting = create(&mut workspace, "Waiting", Some(&plan.id), Status::Todo).unwrap();
    assert_work(&workspace, 1, 0, None);
    let outside = create(&mut workspace, "Outside", None, Status::Todo).unwrap();
    workspace
        .add_dependency(&outside.reference, &waiting.reference, None)
        .unwrap();
    assert_work(&workspace, 0, 1, Some(vec![waiting.reference.clone()]));
    workspace
        .add_dependency(&inside.reference, &waiting.reference, None)
        .unwrap();
    assert_work(&workspace, 0, 1, None);

    let view = workspace.show_plan_overview(&plan.id).unwrap();
    let work = view.work.unwrap();
    assert_eq!(
        work.members[&inside.reference].group,
        PlanWorkGroup::NotCounted
    );
    let blockers = &work.members[&waiting.reference].waits_on;
    assert!(
        blockers
            .iter()
            .any(|blocker| blocker.ticket.reference == inside.reference && blocker.inside_plan)
    );
    assert!(
        blockers
            .iter()
            .any(|blocker| blocker.ticket.reference == outside.reference && !blocker.inside_plan)
    );

    workspace
        .remove_dependency(&inside.reference, &waiting.reference, None)
        .unwrap();
    workspace
        .set_trashed(&outside.reference, true, None)
        .unwrap();
    assert_work(&workspace, 0, 1, None);
    workspace
        .set_trashed(&outside.reference, false, None)
        .unwrap();
    workspace.change_plan(&plan.id, None, Some(true)).unwrap();
    assert_work(&workspace, 0, 1, None);
}

#[test]
fn overview_ranks_review_and_ready_work_by_distinct_open_dependents() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let plan = workspace.create_plan("Launch").unwrap();
    let scope = Some(plan.id.as_str());
    let quiet_review = create(&mut workspace, "Quiet review", scope, Status::InReview).unwrap();
    let review = create(&mut workspace, "Important review", scope, Status::InReview).unwrap();
    let quiet_ready = create(&mut workspace, "Quiet Todo", scope, Status::Todo).unwrap();
    let ready = create(&mut workspace, "Important Todo", scope, Status::Todo).unwrap();
    let first = create(&mut workspace, "First dependent", scope, Status::Todo).unwrap();
    let second = create(&mut workspace, "Second dependent", scope, Status::Todo).unwrap();
    let outside = create(&mut workspace, "Outside", None, Status::Todo).unwrap();
    let finished = create(&mut workspace, "Done", scope, Status::Done).unwrap();
    for (blocker, dependent) in [
        (&review, &first),
        (&review, &second),
        (&ready, &first),
        (&first, &second),
        (&first, &outside),
        (&review, &finished),
    ] {
        workspace
            .add_dependency(&blocker.reference, &dependent.reference, None)
            .unwrap();
    }
    let overview = workspace
        .show_plan_overview(&plan.id)
        .unwrap()
        .work
        .unwrap();
    let member = |ticket: &Ticket| &overview.members[&ticket.reference];
    assert_eq!(member(&review).group, PlanWorkGroup::InReview);
    assert_eq!(member(&review).unblocks, 2);
    assert!(member(&review).section_order < member(&quiet_review).section_order);
    assert_eq!(member(&ready).group, PlanWorkGroup::Ready);
    assert_eq!(member(&ready).unblocks, 2);
    assert!(member(&ready).section_order < member(&quiet_ready).section_order);
    assert_eq!(member(&first).group, PlanWorkGroup::Blocked);
    assert!(member(&first).section_order < member(&second).section_order);
    assert_eq!(member(&finished).strip_order, Some(0));
    assert!(member(&review).strip_order < member(&ready).strip_order);
}

#[test]
fn flow_refuses_excess_prerequisites_or_members_while_index_stays_complete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let plan = workspace.create_plan("Launch").unwrap();
    let scope = Some(plan.id.as_str());
    let waiting = workspace
        .create_ticket_in_context("Waiting", None, scope)
        .unwrap();
    // Batch the bulk setup, then cross each limit through the public API.
    let mut db = rusqlite::Connection::open(path).unwrap();
    let tx = db.transaction().unwrap();
    for index in 1..=50 {
        let id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO tickets (id, reference, title, status) VALUES (?1, ?2, 'Outside blocker', 'Todo')",
            [&id, &format!("T-AB{index}")],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO dependencies (blocker_id, dependent_id) VALUES (?1, ?2)",
            [&id, &waiting.id],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    let blocker = workspace.create_ticket("One more blocker").unwrap();
    workspace
        .add_dependency(&blocker.reference, &waiting.reference, None)
        .unwrap();
    let flow = workspace.plan_flow(&plan.id).unwrap();
    assert!(flow.omitted);
    assert!(flow.work.is_none());
    let index = workspace
        .show_plan_index(&plan.id)
        .unwrap()
        .work_summary
        .unwrap();
    assert_eq!((index.blocked, index.wrap_up), (1, true));
    workspace
        .remove_dependency(&blocker.reference, &waiting.reference, None)
        .unwrap();
    let flow = workspace.plan_flow(&plan.id).unwrap();
    assert!(!flow.omitted);
    assert_eq!(flow.work.unwrap().lanes[1], [waiting.reference]);

    let tx = db.transaction().unwrap();
    for index in 1..500 {
        tx.execute(
            "INSERT INTO tickets (id, reference, title, status, plan_id) VALUES (?1, ?2, 'Ready', 'Todo', ?3)",
            [&uuid::Uuid::new_v4().to_string(), &format!("T-CD{index}"), &plan.id],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    assert_eq!(workspace.plan_flow(&plan.id).unwrap().members.len(), 500);
    workspace
        .create_ticket_in_context("Overflow", None, scope)
        .unwrap();
    let flow = workspace.plan_flow(&plan.id).unwrap();
    assert!(flow.omitted);
    assert!(flow.work.is_none());
    let index = workspace.show_plan_index(&plan.id).unwrap();
    assert_eq!(index.counts.todo, 501);
    let summary = index.work_summary.unwrap();
    assert_eq!(
        (summary.ready, summary.blocked, summary.wrap_up),
        (500, 1, false)
    );
}
