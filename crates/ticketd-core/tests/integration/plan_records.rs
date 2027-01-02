#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! A Plan's own updates, automatic events, Implementation evidence and files.

use ticketd_core::{
    ActivityPatch, Error, EvidenceInput, EvidenceKind, PlanEventChange, PlanFeedEntry, Status,
    TicketPatch, Workspace, WriteRequest, WriteResult,
};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

#[test]
fn local_plan_update_and_read_marker_commit_with_the_replay_receipt() {
    let (dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Story").unwrap();
    workspace.act_as_local_person().unwrap();
    let storage = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    storage
        .execute_batch(
            "CREATE TRIGGER refuse_read_marker BEFORE INSERT ON plan_update_reads
             BEGIN SELECT RAISE(ABORT, 'cannot store read marker'); END;",
        )
        .unwrap();
    let request = WriteRequest::AddPlanUpdate {
        plan_id: plan.id.clone(),
        brief: "Local update".into(),
        agent: None,
        details: Some("Details to save with the update".into()),
        existing_document_id: None,
    };
    assert!(
        workspace
            .write(Some("plan-update"), request.clone())
            .is_err()
    );
    assert_eq!(workspace.plan_record(&plan.id).unwrap().update_count, 0);

    storage
        .execute_batch("DROP TRIGGER refuse_read_marker")
        .unwrap();
    let WriteResult::PlanUpdate(saved) = workspace
        .write(Some("plan-update"), request.clone())
        .unwrap()
    else {
        panic!("expected a Plan update");
    };
    let record = workspace.plan_record(&plan.id).unwrap();
    assert_eq!(record.update_count, 1);
    assert!(!record.unread);
    assert!(saved.details.is_some());

    storage
        .execute_batch(
            "CREATE TRIGGER refuse_replayed_marker BEFORE INSERT ON plan_update_reads
             BEGIN SELECT RAISE(ABORT, 'replay must not change read state'); END;",
        )
        .unwrap();
    let WriteResult::PlanUpdate(replayed) = workspace.write(Some("plan-update"), request).unwrap()
    else {
        panic!("expected a replayed Plan update");
    };
    assert_eq!(replayed, saved);
    assert_eq!(workspace.plan_record(&plan.id).unwrap().update_count, 1);
}

#[test]
fn plan_updates_from_cli_and_automation_stay_unread() {
    let (dir, mut cli) = workspace();
    cli.act_from_command_line().unwrap();
    let plan = cli.create_plan("From the CLI").unwrap();
    let request = WriteRequest::AddPlanUpdate {
        plan_id: plan.id.clone(),
        brief: "CLI update".into(),
        agent: None,
        details: None,
        existing_document_id: None,
    };
    let WriteResult::PlanUpdate(saved) = cli
        .write_from_cli(Some("previous-cli-save"), request.clone())
        .unwrap()
    else {
        panic!("expected a Plan update");
    };
    assert!(cli.plan_record(&plan.id).unwrap().unread);

    let mut desktop = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    desktop.act_as_local_person().unwrap();
    let WriteResult::PlanUpdate(replayed) =
        desktop.write(Some("previous-cli-save"), request).unwrap()
    else {
        panic!("expected a replayed Plan update");
    };
    assert_eq!(replayed, saved);
    assert!(desktop.plan_record(&plan.id).unwrap().unread);

    let plan = desktop.create_plan("From Automation").unwrap();
    desktop.act_for_automation().unwrap();
    desktop
        .add_plan_update(&plan.id, "Automation update", None, None, None)
        .unwrap();
    assert!(desktop.plan_record(&plan.id).unwrap().unread);
}

fn evidence(kind: EvidenceKind, name: &str, value: &str) -> EvidenceInput {
    EvidenceInput {
        kind,
        name: name.into(),
        value: value.into(),
        editing_agent: Some("agent-a".into()),
    }
}

#[test]
fn adding_the_same_evidence_updates_its_identity_on_each_owner() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Launch").unwrap().id;
    let ticket = workspace.create_ticket("Ship").unwrap().reference;
    let first = evidence(EvidenceKind::Commit, "Revision", "abc");
    let second = evidence(EvidenceKind::Commit, "Revision", "def");
    let ticket_item = workspace.add_evidence(&ticket, first.clone()).unwrap();
    let plan_item = workspace.add_plan_evidence(&plan, first).unwrap();
    let updated = workspace.add_evidence(&ticket, second.clone()).unwrap();
    assert_eq!(updated.id, ticket_item.id);
    assert_eq!(updated.value, "def");
    assert_eq!(updated.versions[0].value, "abc");
    assert_eq!(
        workspace.plan_evidence(&plan, 10, 0).unwrap(),
        std::slice::from_ref(&plan_item)
    );
    let updated = workspace.add_plan_evidence(&plan, second).unwrap();
    assert_eq!(updated.id, plan_item.id);
    assert_eq!(updated.value, "def");
    assert_eq!(updated.versions[0].value, "abc");
}

#[test]
fn undoing_an_evidence_removal_restores_history_and_preserves_other_matches() {
    let (_dir, mut workspace) = workspace();
    let plan = workspace.create_plan("Launch").unwrap().id;
    let input = |value| evidence(EvidenceKind::Verification, "Checks", value);
    let older = workspace
        .add_plan_evidence(&plan, input("failure"))
        .unwrap();
    let separate = workspace
        .record_plan_evidence(&plan, input("separate"), true)
        .unwrap();
    let updated = workspace.add_plan_evidence(&plan, input("passed")).unwrap();
    assert_eq!(older.id, updated.id);
    let delete = WriteRequest::DeletePlanEvidence {
        plan_id: plan.clone(),
        id: older.id,
        retain_for_undo: true,
    };
    let first = workspace.write(Some("remove"), delete.clone()).unwrap();
    assert_eq!(workspace.write(Some("remove"), delete).unwrap(), first);
    assert_eq!(
        workspace.plan_evidence(&plan, 10, 0).unwrap(),
        std::slice::from_ref(&separate)
    );
    let undo = WriteRequest::UndoEvidenceRemoval {
        deletion_request_id: "remove".into(),
    };
    workspace.write(Some("undo"), undo.clone()).unwrap();
    workspace.write(Some("undo"), undo).unwrap();
    let items = workspace.plan_evidence(&plan, 10, 0).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.contains(&updated));
    assert!(items.contains(&separate));
}

#[test]
fn portable_backup_restores_evidence_versions_on_both_owners() {
    let (directory, mut workspace) = workspace();
    let plan = workspace.create_plan("Launch").unwrap().id;
    let ticket = workspace.create_ticket("Ship").unwrap().reference;
    let input = |value| evidence(EvidenceKind::Commit, "Revision", value);
    workspace.add_evidence(&ticket, input("abc")).unwrap();
    workspace.add_plan_evidence(&plan, input("123")).unwrap();
    let ticket_item = workspace.add_evidence(&ticket, input("def")).unwrap();
    let plan_item = workspace.add_plan_evidence(&plan, input("456")).unwrap();
    let backup = directory.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let path = directory.path().join("restored.sqlite3");
    Workspace::restore(&path, &backup).unwrap();
    let restored = Workspace::open(&path).unwrap();
    assert_eq!(restored.evidence(&ticket, 10, 0).unwrap(), [ticket_item]);
    assert_eq!(restored.plan_evidence(&plan, 10, 0).unwrap(), [plan_item]);
}

fn changes(workspace: &Workspace, plan: &str) -> Vec<PlanEventChange> {
    workspace
        .plan_record_feed(plan, 100, 0, false)
        .unwrap()
        .into_iter()
        .rev()
        .filter_map(|entry| match entry {
            PlanFeedEntry::Automatic { event } => Some(event.change),
            PlanFeedEntry::Authored { .. } => None,
        })
        .collect()
}

#[test]
fn updates_are_added_edited_and_deleted_on_the_plan_only() {
    let (_dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    let other = w.create_plan("Other").unwrap();
    let update = w
        .add_plan_update(&plan.id, "Started", Some("agent-a"), None, None)
        .unwrap();
    assert_eq!(update.editing_agent.as_deref(), Some("agent-a"));
    assert!(update.details.is_none());
    assert!(matches!(
        w.add_plan_update(&plan.id, " \u{200b} ", None, None, None),
        Err(Error::EmptyActivityBrief)
    ));
    assert!(matches!(
        w.add_plan_update("missing", "x", None, None, None),
        Err(Error::PlanNotFound(_))
    ));
    // An update of another Plan is not found through this one.
    assert!(matches!(
        w.plan_update(&other.id, &update.id),
        Err(Error::ActivityNotFound(_))
    ));
    assert!(matches!(
        w.edit_plan_update(&other.id, &update.id, ActivityPatch::default()),
        Err(Error::ActivityNotFound(_))
    ));
    assert!(matches!(
        w.delete_plan_update(&other.id, &update.id),
        Err(Error::ActivityNotFound(_))
    ));

    // Saving what is stored changes nothing, `updated_at` included.
    let same = w
        .edit_plan_update(
            &plan.id,
            &update.id,
            ActivityPatch {
                brief: Some("Started".into()),
                editing_agent: Some("agent-a".into()),
            },
        )
        .unwrap();
    assert_eq!(same, update);
    let edited = w
        .edit_plan_update(
            &plan.id,
            &update.id,
            ActivityPatch {
                brief: Some("Started the wave".into()),
                editing_agent: None,
            },
        )
        .unwrap();
    assert_eq!(edited.brief, "Started the wave");
    assert_eq!(edited.reported_at, update.reported_at);
    assert_eq!(w.plan_update(&plan.id, &update.id).unwrap(), edited);
    assert_eq!(
        w.latest_plan_update(&plan.id).unwrap().unwrap().activity_id,
        update.id
    );
    w.delete_plan_update(&plan.id, &update.id).unwrap();
    assert!(w.latest_plan_update(&plan.id).unwrap().is_none());
    assert!(w.plan_record(&plan.id).unwrap().update_count == 0);
}

#[test]
fn details_documents_are_hidden_until_kept_and_survive_their_update() {
    let (_dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    assert!(matches!(
        w.add_plan_update(&plan.id, "x", None, Some("body"), Some("whatever")),
        Err(Error::ConflictingActivitySupport)
    ));
    // Blank details are none.
    let blank = w
        .add_plan_update(&plan.id, "Blank", None, Some("  \n"), None)
        .unwrap();
    assert!(blank.supporting_document_id.is_none());

    let update = w
        .add_plan_update(
            &plan.id,
            "Handoff",
            None,
            Some("# Handoff report\nAll done."),
            None,
        )
        .unwrap();
    let document = update.supporting_document_id.clone().unwrap();
    let details = update.details.clone().unwrap();
    assert_eq!(details.heading, "Handoff");
    assert!(!details.attached && !details.trashed);
    let shown = w.show_document(&document).unwrap();
    assert!(shown.origin_ticket.is_none());
    // The reader can offer Keep in Documents: the update's brief names the origin.
    assert!(shown.origin_brief.is_some() && !shown.kept);
    // Hidden from the Library like a ticket's details Document, shown with support included.
    assert!(
        w.recent_documents_page(100, 0)
            .unwrap()
            .iter()
            .all(|d| d.id != document)
    );
    assert!(
        w.recent_documents_including_support(100, 0, true)
            .unwrap()
            .iter()
            .any(|d| d.id == document)
    );
    w.keep_document(&document).unwrap();
    assert!(
        w.recent_documents_page(100, 0)
            .unwrap()
            .iter()
            .any(|d| d.id == document)
    );
    // The Document outlives its update.
    w.delete_plan_update(&plan.id, &update.id).unwrap();
    assert!(w.show_document(&document).is_ok());

    // An existing Document can be linked; it is "attached" and trash is refused.
    let spec = w.create_document(Some("Spec"), "Spec body").unwrap();
    let linked = w
        .add_plan_update(&plan.id, "See spec", None, None, Some(&spec.id))
        .unwrap();
    assert!(linked.details.unwrap().attached);
    let trashed = w.create_document(Some("Old"), "x").unwrap();
    w.set_document_trashed(&trashed.id, true).unwrap();
    assert!(matches!(
        w.add_plan_update(&plan.id, "x", None, None, Some(&trashed.id)),
        Err(Error::DocumentTrashed(_))
    ));
    assert!(matches!(
        w.add_plan_update(&plan.id, "x", None, None, Some("nope")),
        Err(Error::DocumentNotFound(_))
    ));
}

#[test]
fn the_five_automatic_events_come_from_real_changes_only() {
    let (_dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    assert!(
        changes(&w, &plan.id).is_empty(),
        "creating a Plan is not an event"
    );

    w.change_plan(&plan.id, Some("Launch v2"), None).unwrap();
    w.change_plan(&plan.id, Some("Launch v2"), None).unwrap();
    w.set_plan_purpose(&plan.id, "Ship it").unwrap();
    w.set_plan_purpose(&plan.id, "Ship it").unwrap();
    let spec = w.create_document(Some("Spec"), "Spec body").unwrap();
    let supporting = w.create_document(Some("Notes"), "Notes").unwrap();
    // Adding a supporting Document is not an event.
    w.set_plan_document(&plan.id, &supporting.id, true).unwrap();
    w.set_plan_document(&plan.id, &supporting.id, false)
        .unwrap();
    w.set_plan_spec(&plan.id, Some(&spec.id)).unwrap();
    w.set_plan_spec(&plan.id, Some(&spec.id)).unwrap();
    w.set_plan_document(&plan.id, &spec.id, false).unwrap();
    // Members joining and leaving are not events either.
    let ticket = w.create_ticket("Member").unwrap();
    w.set_plan(&ticket.reference, Some(&plan.id), None).unwrap();
    w.change_ticket(
        &ticket.reference,
        TicketPatch {
            status: Some(Status::InProgress),
            ..Default::default()
        },
    )
    .unwrap();
    w.set_plan(&ticket.reference, None, None).unwrap();
    let added = w
        .add_plan_evidence(&plan.id, evidence(EvidenceKind::Branch, "branch", "feat/x"))
        .unwrap();
    // Editing evidence emits nothing.
    w.edit_plan_evidence(
        &plan.id,
        &added.id,
        evidence(EvidenceKind::Branch, "branch", "feat/y"),
    )
    .unwrap();
    w.delete_plan_evidence(&plan.id, &added.id).unwrap();
    w.change_plan(&plan.id, None, Some(true)).unwrap();
    w.change_plan(&plan.id, None, Some(true)).unwrap();
    w.change_plan(&plan.id, None, Some(false)).unwrap();
    // Updates and files are not events.
    w.add_plan_update(&plan.id, "Update", None, None, None)
        .unwrap();

    let spec_changed = |from: Option<&str>, to: Option<&str>, heading: Option<&str>| {
        PlanEventChange::PlanSpecChanged {
            from: from.map(str::to_owned),
            to: to.map(str::to_owned),
            to_heading: heading.map(str::to_owned),
        }
    };
    assert_eq!(
        changes(&w, &plan.id),
        vec![
            PlanEventChange::PlanRenamed {
                from: "Launch".into(),
                to: "Launch v2".into()
            },
            PlanEventChange::PlanPurposeChanged,
            spec_changed(None, Some(&spec.id), Some("Spec")),
            spec_changed(Some(&spec.id), None, None),
            PlanEventChange::PlanEvidenceChanged {
                evidence_kind: EvidenceKind::Branch,
                name: "branch".into(),
                added: true
            },
            PlanEventChange::PlanEvidenceChanged {
                evidence_kind: EvidenceKind::Branch,
                name: "branch".into(),
                added: false
            },
            PlanEventChange::PlanArchivedOrReactivated { archived: true },
            PlanEventChange::PlanArchivedOrReactivated { archived: false },
        ]
    );
    let feed = w.plan_record_feed(&plan.id, 100, 0, false).unwrap();
    let updates_only = w.plan_record_feed(&plan.id, 100, 0, true).unwrap();
    assert_eq!(feed.len(), 9);
    assert_eq!(updates_only.len(), 1);
    assert_eq!(w.plan_record(&plan.id).unwrap().event_count, 8);
    // Paging works over both kinds.
    assert_eq!(w.plan_record_feed(&plan.id, 3, 7, false).unwrap().len(), 2);
}

#[test]
fn archived_plans_stay_writable_for_their_own_records() {
    let (dir, mut w) = workspace();
    let plan = w.create_plan("Done").unwrap();
    w.change_plan(&plan.id, None, Some(true)).unwrap();
    w.add_plan_update(&plan.id, "Late note", None, None, None)
        .unwrap();
    let ev = w
        .add_plan_evidence(
            &plan.id,
            evidence(EvidenceKind::Verification, "tests", "green"),
        )
        .unwrap();
    w.delete_plan_evidence(&plan.id, &ev.id).unwrap();
    let source = dir.path().join("report.txt");
    std::fs::write(&source, b"report").unwrap();
    let file = w.import_attachment("report", &source, None).unwrap();
    w.set_plan_attachment(&plan.id, &file.id, true).unwrap();
    assert_eq!(w.plan_attachments(&plan.id).unwrap().len(), 1);
    // The Plan's own fields still refuse.
    assert!(matches!(
        w.set_plan_purpose(&plan.id, "x"),
        Err(Error::PlanArchived)
    ));
}

#[test]
fn unread_is_device_local_and_leaves_inbox_and_index_alone() {
    let (_dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    let record = w.plan_record(&plan.id).unwrap();
    assert!(!record.unread && record.latest_update.is_none());
    let token = w.change_token().unwrap();
    let inbox = w.inbox(100, 0).unwrap().len();
    let index_before = w.show_plan_index(&plan.id).unwrap().work_summary.unwrap();

    let first = w
        .add_plan_update(&plan.id, "One", None, None, None)
        .unwrap();
    let record = w.plan_record(&plan.id).unwrap();
    assert!(record.unread && record.seen_through.is_none());
    assert_eq!(record.latest_update.unwrap().activity_id, first.id);
    assert_eq!(w.inbox(100, 0).unwrap().len(), inbox);
    assert_eq!(
        w.show_plan_index(&plan.id)
            .unwrap()
            .work_summary
            .unwrap()
            .latest_activity_at,
        index_before.latest_activity_at
    );

    let token_before_read = w.change_token().unwrap();
    assert!(token_before_read > token);
    w.mark_plan_updates_read(&plan.id, &first.reported_at)
        .unwrap();
    assert_eq!(
        w.change_token().unwrap(),
        token_before_read,
        "reads do not move the token"
    );
    assert!(!w.plan_record(&plan.id).unwrap().unread);
    // Marking never moves back.
    w.mark_plan_updates_read(&plan.id, "2000-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(
        w.plan_record(&plan.id).unwrap().seen_through.as_deref(),
        Some(first.reported_at.as_str())
    );
    // Only marking unread moves it back, and marking read restores it.
    w.mark_plan_updates_unread(&plan.id, &first.reported_at)
        .unwrap();
    assert!(w.plan_record(&plan.id).unwrap().unread);
    w.mark_plan_updates_read(&plan.id, &first.reported_at)
        .unwrap();
    // An edit is not new; a newer update is.
    w.edit_plan_update(
        &plan.id,
        &first.id,
        ActivityPatch {
            brief: Some("One, edited".into()),
            editing_agent: None,
        },
    )
    .unwrap();
    assert!(!w.plan_record(&plan.id).unwrap().unread);
    std::thread::sleep(std::time::Duration::from_millis(5));
    w.add_plan_update(&plan.id, "Two", None, None, None)
        .unwrap();
    assert!(w.plan_record(&plan.id).unwrap().unread);
    assert!(matches!(
        w.mark_plan_updates_read("missing", "x"),
        Err(Error::PlanNotFound(_))
    ));
}

#[test]
fn plan_records_never_mix_with_member_ticket_records() {
    let (_dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    let ticket = w.create_ticket("Member").unwrap();
    w.set_plan(&ticket.reference, Some(&plan.id), None).unwrap();
    w.add_activity_with_details(&ticket.reference, "Ticket progress", None, None, None)
        .unwrap();
    w.add_evidence(
        &ticket.reference,
        evidence(
            EvidenceKind::PullRequest,
            "PR",
            "https://github.com/o/r/pull/1",
        ),
    )
    .unwrap();
    let record = w.plan_record(&plan.id).unwrap();
    assert_eq!(record.update_count, 0);
    assert!(record.evidence.items.is_empty() && record.evidence.pull_requests.is_empty());
    assert!(w.plan_evidence(&plan.id, 100, 0).unwrap().is_empty());

    w.add_plan_update(&plan.id, "Plan progress", None, None, None)
        .unwrap();
    w.add_plan_evidence(&plan.id, evidence(EvidenceKind::Commit, "commit", "abc123"))
        .unwrap();
    assert_eq!(w.activity_update_count(&ticket.reference).unwrap(), 1);
    assert_eq!(w.evidence(&ticket.reference, 100, 0).unwrap().len(), 1);
    assert_eq!(w.plan_evidence(&plan.id, 100, 0).unwrap().len(), 1);
    assert_eq!(w.plan_record(&plan.id).unwrap().update_count, 1);
}

#[test]
fn plan_evidence_validates_groups_pull_requests_and_ranks_proof() {
    let (_dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    for (kind, name, value) in [
        (EvidenceKind::PullRequest, "PR", "not a link"),
        (EvidenceKind::Commit, " ", "abc"),
        (EvidenceKind::Verification, "tests", ""),
    ] {
        assert!(matches!(
            w.add_plan_evidence(&plan.id, evidence(kind, name, value)),
            Err(Error::InvalidEvidence(_))
        ));
    }
    for (kind, name, value) in [
        (EvidenceKind::Branch, "branch", "feat/x"),
        (EvidenceKind::Commit, "commit", "abc123"),
        (EvidenceKind::Worktree, "worktree", "/tmp/wt"),
        (EvidenceKind::Verification, "tests", "green"),
        (
            EvidenceKind::PullRequest,
            "PR",
            "https://github.com/o/r/pull/7",
        ),
    ] {
        w.add_plan_evidence(&plan.id, evidence(kind, name, value))
            .unwrap();
    }
    assert!(matches!(
        w.delete_plan_evidence(&plan.id, "nope"),
        Err(Error::EvidenceNotFound(_))
    ));
    let page = w.plan_evidence_view_page(&plan.id, 100, 0).unwrap();
    assert_eq!(page.total, 5);
    assert_eq!(page.ordinary_total, 4);
    assert_eq!(page.pull_requests.len(), 1);
    assert_eq!(page.proof[0].kind, EvidenceKind::PullRequest);
    assert_eq!(page.proof[1].kind, EvidenceKind::Verification);
    let listed = w.plan_evidence(&plan.id, 100, 0).unwrap();
    assert_eq!(listed[0].name, "branch", "oldest first");
    assert!(listed.iter().all(|item| item.origin.is_none()));
}

#[test]
fn plan_files_are_protected_from_cleanup_and_count_as_used() {
    let (dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    let source = dir.path().join("qa.txt");
    std::fs::write(&source, b"qa").unwrap();
    let file = w.import_attachment("qa", &source, None).unwrap();
    assert!(w.attachment_usage(&file.id).unwrap().eligible);
    let plan_after = w.set_plan_attachment(&plan.id, &file.id, true).unwrap();
    assert_eq!(plan_after.id, plan.id);
    w.set_plan_attachment(&plan.id, &file.id, true).unwrap();
    assert_eq!(w.plan_attachments(&plan.id).unwrap(), vec![file.clone()]);
    assert_eq!(w.plan_record(&plan.id).unwrap().files, vec![file.clone()]);
    let usage = w.attachment_usage(&file.id).unwrap();
    assert!(!usage.eligible);
    assert_eq!(usage.protections[0].kind, "plan_attachment");
    assert!(w.quarantine_attachment(&file.id).is_err());
    // A file linked from a Plan update's brief is protected too.
    let embedded = dir.path().join("shot.png");
    std::fs::write(&embedded, b"png").unwrap();
    let shot = w.import_attachment("shot", &embedded, None).unwrap();
    let uri = w.attachment_uri(&shot.id).unwrap();
    let update = w
        .add_plan_update(&plan.id, &format!("![shot]({uri})"), None, None, None)
        .unwrap();
    assert_eq!(
        w.attachment_usage(&shot.id).unwrap().protections[0].kind,
        "plan_update_brief"
    );
    w.delete_plan_update(&plan.id, &update.id).unwrap();
    assert!(w.attachment_usage(&shot.id).unwrap().eligible);

    w.set_plan_attachment(&plan.id, &file.id, false).unwrap();
    assert!(w.plan_attachments(&plan.id).unwrap().is_empty());
    assert!(w.attachment_usage(&file.id).unwrap().eligible);
    assert!(matches!(
        w.set_plan_attachment("missing", &file.id, true),
        Err(Error::PlanNotFound(_))
    ));
}

#[test]
fn a_quarantined_file_stays_put_when_the_plan_is_missing() {
    let (dir, mut w) = workspace();
    let source = dir.path().join("qa.txt");
    std::fs::write(&source, b"qa").unwrap();
    let file = w.import_attachment("qa", &source, None).unwrap();
    w.quarantine_attachment(&file.id).unwrap();
    assert!(w.set_plan_attachment("missing", &file.id, true).is_err());
    assert!(w.attachment(&file.id).unwrap().quarantined);
}

#[test]
fn retryable_requests_replay_plan_writes() {
    let (_dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    let add = || WriteRequest::AddPlanUpdate {
        plan_id: plan.id.clone(),
        brief: "Started".into(),
        agent: Some("agent-a".into()),
        details: None,
        existing_document_id: None,
    };
    let WriteResult::PlanUpdate(first) = w.write(Some("req-1"), add()).unwrap() else {
        panic!("expected a Plan update");
    };
    let WriteResult::PlanUpdate(replayed) = w.write(Some("req-1"), add()).unwrap() else {
        panic!("expected a Plan update");
    };
    assert_eq!(first, replayed);
    assert_eq!(w.plan_record(&plan.id).unwrap().update_count, 1);
    let WriteResult::PlanUpdate(edited) = w
        .write(
            None,
            WriteRequest::EditPlanUpdate {
                plan_id: plan.id.clone(),
                id: first.id.clone(),
                patch: ActivityPatch {
                    brief: Some("Changed".into()),
                    editing_agent: None,
                },
            },
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(edited.brief, "Changed");
    let WriteResult::Evidence(item) = w
        .write(
            None,
            WriteRequest::AddPlanEvidence {
                force_new: false,
                plan_id: plan.id.clone(),
                input: evidence(EvidenceKind::Commit, "commit", "abc"),
            },
        )
        .unwrap()
    else {
        panic!()
    };
    let WriteResult::Evidence(item) = w
        .write(
            None,
            WriteRequest::EditPlanEvidence {
                plan_id: plan.id.clone(),
                id: item.id,
                input: evidence(EvidenceKind::Commit, "commit", "def"),
            },
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(item.value, "def");
    assert!(matches!(
        w.write(
            None,
            WriteRequest::DeletePlanEvidence {
                retain_for_undo: false,
                plan_id: plan.id.clone(),
                id: item.id
            }
        )
        .unwrap(),
        WriteResult::Deleted
    ));
    assert!(matches!(
        w.write(
            None,
            WriteRequest::DeletePlanUpdate {
                plan_id: plan.id.clone(),
                id: first.id
            }
        )
        .unwrap(),
        WriteResult::Deleted
    ));
}

#[test]
fn plan_context_carries_the_plans_own_story() {
    let (dir, mut w) = workspace();
    let plan = w.create_plan("Launch").unwrap();
    let empty = w.plan_context(&plan.id, false).unwrap();
    assert!(empty.latest_update.is_none() && empty.update_count == 0);
    assert!(empty.evidence.is_empty() && empty.files.is_empty());
    let first = w
        .add_plan_update(&plan.id, "First", None, None, None)
        .unwrap();
    let second = w
        .add_plan_update(&plan.id, "Second", None, None, None)
        .unwrap();
    for n in 0..21 {
        w.add_plan_evidence(
            &plan.id,
            evidence(EvidenceKind::Commit, &format!("c{n}"), &format!("sha{n}")),
        )
        .unwrap();
    }
    let source = dir.path().join("a.txt");
    std::fs::write(&source, b"a").unwrap();
    let file = w.import_attachment("a", &source, None).unwrap();
    w.set_plan_attachment(&plan.id, &file.id, true).unwrap();
    let context = w.plan_context(&plan.id, false).unwrap();
    let latest = context.latest_update.as_ref().unwrap();
    assert_eq!(latest.id, second.id);
    assert_ne!(latest.id, first.id);
    assert_eq!(
        latest.fetch,
        format!("ticketd activity show --plan {} {}", plan.id, second.id)
    );
    assert_eq!(context.update_count, 2);
    assert_eq!(context.evidence.len(), 20);
    assert!(context.evidence_omitted);
    assert_eq!(context.evidence[0].name, "c20", "newest first");
    assert_eq!(context.files.len(), 1);
    assert!(!context.files_omitted);
    let json = serde_json::to_string(&context).unwrap();
    assert!(json.find("documents_omitted") < json.find("latest_update"));
    assert!(json.find("files_omitted") < json.find("fetch_more"));
}

#[test]
fn backup_restore_and_export_carry_every_plan_record() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut w = Workspace::open(&path).unwrap();
    let plan = w.create_plan("Launch").unwrap();
    let update = w
        .add_plan_update(
            &plan.id,
            "Handoff",
            Some("agent-a"),
            Some("Details body"),
            None,
        )
        .unwrap();
    w.add_plan_evidence(&plan.id, evidence(EvidenceKind::Branch, "branch", "feat/x"))
        .unwrap();
    w.set_plan_purpose(&plan.id, "Ship").unwrap();
    let source = dir.path().join("qa.txt");
    std::fs::write(&source, b"qa").unwrap();
    let file = w.import_attachment("qa", &source, None).unwrap();
    w.set_plan_attachment(&plan.id, &file.id, true).unwrap();
    w.mark_plan_updates_read(&plan.id, &update.reported_at)
        .unwrap();
    let record = w.plan_record(&plan.id).unwrap();
    let feed = w.plan_record_feed(&plan.id, 100, 0, false).unwrap();

    let export = w.export().unwrap();
    for table in [
        "plan_updates",
        "plan_evidence",
        "plan_events",
        "plan_attachments",
        "plan_update_reads",
    ] {
        assert_eq!(
            export[table].as_array().map(Vec::len),
            Some(if table == "plan_events" { 2 } else { 1 }),
            "{table}"
        );
    }
    let backup = dir.path().join("backup.sqlite3");
    w.backup(&backup).unwrap();
    drop(w);
    let target = dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(&target).unwrap();
    let after = restored.plan_record(&plan.id).unwrap();
    assert_eq!(after.latest_update, record.latest_update);
    assert_eq!(after.evidence.items, record.evidence.items);
    assert_eq!(after.files, record.files);
    assert_eq!(after.seen_through, record.seen_through);
    assert_eq!(after.unread, record.unread);
    assert_eq!(
        restored.plan_record_feed(&plan.id, 100, 0, false).unwrap(),
        feed
    );
    let details = restored
        .show_document(update.supporting_document_id.as_deref().unwrap())
        .unwrap();
    assert_eq!(details.body, "Details body");
}
