#![allow(clippy::unwrap_used)]

use chrono::{FixedOffset, NaiveDate, TimeZone};
use ticketd_core::today::{TodayAction, TodayBucket, TodayTarget};
use ticketd_core::{Workspace, WriteRequest, WriteResult};

fn date(s: &str) -> TodayBucket {
    TodayBucket::Date(s.parse().unwrap())
}

fn change(
    workspace: &mut Workspace,
    request_id: &str,
    action: TodayAction,
) -> ticketd_core::today::TodayChange {
    let WriteResult::Today(result) = workspace
        .write(Some(request_id), WriteRequest::Today { action })
        .unwrap()
    else {
        unreachable!();
    };
    result
}

#[test]
fn a_day_crosses_at_four_and_never_rewinds_even_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let workspace = Workspace::open(&path).unwrap();
    let east = FixedOffset::east_opt(7 * 3600).unwrap();
    let west = FixedOffset::west_opt(8 * 3600).unwrap();
    let day = |instant| NaiveDate::from_ymd_opt(2026, 12, instant).unwrap();

    for (hour, minute) in [(0, 0), (3, 59)] {
        assert_eq!(
            workspace
                .today_day(
                    east.with_ymd_and_hms(2026, 12, 29, hour, minute, 0)
                        .unwrap()
                )
                .unwrap(),
            day(28)
        );
    }
    assert_eq!(
        workspace
            .today_day(east.with_ymd_and_hms(2026, 12, 29, 4, 0, 0).unwrap())
            .unwrap(),
        day(29)
    );
    drop(workspace);
    let workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace
            .today_day(west.with_ymd_and_hms(2026, 12, 28, 18, 0, 0).unwrap())
            .unwrap(),
        day(29)
    );
    assert_eq!(
        workspace
            .today_day(east.with_ymd_and_hms(2026, 12, 30, 9, 0, 0).unwrap())
            .unwrap(),
        day(30)
    );
    assert_eq!(
        workspace
            .today_day(east.with_ymd_and_hms(2026, 12, 30, 1, 0, 0).unwrap())
            .unwrap(),
        day(30)
    );
}

#[test]
fn a_ticket_has_one_todo_and_the_reminder_and_ticks_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Replace the camera").unwrap();
    let reminder = "2026-12-27T10:00:00Z";
    workspace
        .set_reminder(&ticket.reference, Some(reminder))
        .unwrap();
    let add = |day| TodayAction::Add {
        target: TodayTarget::ticket(ticket.reference.clone()),
        note: None,
        day: Some(date(day)),
        tomorrow: false,
    };
    let first = change(&mut workspace, "first", add("2026-12-27"));
    let duplicate = change(&mut workspace, "duplicate", add("2026-12-27"));
    assert_eq!(first.todo, duplicate.todo);
    let moved = change(&mut workspace, "move", add("2026-12-28"));
    assert_eq!(moved.todo.id, first.todo.id);
    assert_eq!(moved.todo.bucket, date("2026-12-28"));
    assert_eq!(change(&mut workspace, "first", add("2026-12-27")), first);
    assert!(workspace.today_list(date("2026-12-27")).unwrap().is_empty());
    assert_eq!(workspace.today_list(date("2026-12-28")).unwrap().len(), 1);
    assert_eq!(
        workspace.reminder(&ticket.reference).unwrap().as_deref(),
        Some(reminder)
    );

    let done = TodayAction::Done {
        row: ticket.reference.clone(),
        day: Some(date("2026-12-28")),
        undo: false,
    };
    assert!(change(&mut workspace, "tick", done).tick.unwrap().done);
    let undo = TodayAction::Done {
        row: ticket.reference.clone(),
        day: Some(date("2026-12-28")),
        undo: true,
    };
    assert!(!change(&mut workspace, "untick", undo).tick.unwrap().done);
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().status,
        ticket.status
    );
}
#[test]
fn reordered_items_stay_in_order_and_undo_refuses_newer_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let day = date("2026-12-28");
    let add = |words: &str| TodayAction::Add {
        target: TodayTarget::Text {
            words: words.into(),
        },
        note: None,
        day: Some(day),
        tomorrow: false,
    };
    let first = change(&mut workspace, "first", add("First"));
    let second = change(&mut workspace, "second", add("Second"));
    change(
        &mut workspace,
        "reorder",
        TodayAction::Change {
            row: second.todo.id.clone(),
            words: None,
            note: Some("Bring the charger".into()),
            day: None,
            tomorrow: false,
            before: Some(first.todo.id.clone()),
            after: None,
        },
    );
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    let rows = workspace.today_list(day).unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row.source.title.as_str())
            .collect::<Vec<_>>(),
        ["Second", "First"]
    );
    assert_eq!(rows[0].todo.note.as_deref(), Some("Bring the charger"));
    assert!(matches!(
        workspace.write(
            Some("undo-add"),
            WriteRequest::Today {
                action: TodayAction::Undo {
                    request_id: "second".into()
                },
            }
        ),
        Err(ticketd_core::Error::TodayUndoChanged),
    ));
    change(
        &mut workspace,
        "delete",
        TodayAction::Remove {
            row: second.todo.id.clone(),
        },
    );
    assert_eq!(workspace.today_list(day).unwrap().len(), 1);
    change(
        &mut workspace,
        "restore",
        TodayAction::Undo {
            request_id: "delete".into(),
        },
    );
    let restored = workspace.today_list(day).unwrap();
    assert_eq!(restored.len(), 2);
    assert_eq!(restored[0].todo.id, second.todo.id);
    assert_eq!(restored[0].todo.note.as_deref(), Some("Bring the charger"));
}

#[test]
fn readding_a_finished_todo_keeps_its_earlier_tick() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Pack cables").unwrap();
    let monday = date("2026-12-28");
    let wednesday = date("2026-12-30");
    let add = |target, day| TodayAction::Add {
        target,
        note: None,
        day: Some(day),
        tomorrow: false,
    };
    let original = change(
        &mut workspace,
        "add",
        add(TodayTarget::ticket(&ticket.reference), monday),
    );
    change(
        &mut workspace,
        "tick",
        TodayAction::Done {
            row: original.todo.id.clone(),
            day: Some(monday),
            undo: false,
        },
    );
    assert!(
        workspace
            .today_list_through("2026-12-29".parse().unwrap())
            .unwrap()
            .is_empty()
    );
    let added_again = change(
        &mut workspace,
        "again",
        add(TodayTarget::ticket(&ticket.id), wednesday),
    );
    assert_eq!(added_again.todo.id, original.todo.id);
    let monday = workspace.today_list(monday).unwrap();
    assert!(monday[0].tick.as_ref().unwrap().done);
    let wednesday = workspace.today_list(wednesday).unwrap();
    assert!(wednesday[0].tick.is_none());
}

#[test]
fn sync_preserves_a_move_and_a_tick_made_on_different_computers() {
    let mut devices = super::support::sync_desks::Devices::new(&["Studio", "Laptop"]);
    let ticket = devices.workspaces[0]
        .create_ticket("Check the light")
        .unwrap();
    let monday = date("2026-12-28");
    let tuesday = date("2026-12-29");
    let original = change(
        &mut devices.workspaces[0],
        "add",
        TodayAction::Add {
            target: TodayTarget::ticket(&ticket.reference),
            note: None,
            day: Some(monday),
            tomorrow: false,
        },
    );
    devices.sync(0);
    devices.sync(1);
    change(
        &mut devices.workspaces[0],
        "move",
        TodayAction::Change {
            row: original.todo.id.clone(),
            words: None,
            note: None,
            day: Some(tuesday),
            tomorrow: false,
            before: None,
            after: None,
        },
    );
    change(
        &mut devices.workspaces[1],
        "tick",
        TodayAction::Done {
            row: original.todo.id.clone(),
            day: Some(monday),
            undo: false,
        },
    );
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 0);
    devices.sync(0);
    for desk in &devices.workspaces {
        let on_monday = desk.today_list(monday).unwrap();
        assert_eq!(on_monday.len(), 1);
        assert!(on_monday[0].tick.as_ref().unwrap().done);
        let on_tuesday = desk.today_list(tuesday).unwrap();
        assert_eq!(on_tuesday.len(), 1);
        assert_eq!(on_tuesday[0].todo.id, original.todo.id);
        assert!(on_tuesday[0].tick.is_none());
    }
}

#[test]
fn two_additions_of_the_same_ticket_and_competing_edits_converge() {
    let mut devices = super::support::sync_desks::Devices::new(&["Studio", "Laptop"]);
    let ticket = devices.workspaces[0]
        .create_ticket("Check the light")
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    let add = |day| TodayAction::Add {
        target: TodayTarget::ticket(&ticket.reference),
        note: None,
        day: Some(date(day)),
        tomorrow: false,
    };
    let first = change(&mut devices.workspaces[0], "add", add("2026-12-28"));
    std::thread::sleep(std::time::Duration::from_millis(20));
    let later = change(&mut devices.workspaces[1], "add", add("2026-12-29"));
    assert_eq!(first.todo.id, later.todo.id);
    assert!(later.todo.updated_at > first.todo.updated_at);
    devices.sync(1);
    assert_eq!(devices.sync(0).conflicts, 0);
    devices.sync(1);
    for desk in &devices.workspaces {
        assert!(desk.today_list(date("2026-12-28")).unwrap().is_empty());
        let rows = desk.today_list(date("2026-12-29")).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].todo, later.todo);
    }

    let edited = change(
        &mut devices.workspaces[1],
        "edit",
        TodayAction::Change {
            row: later.todo.id.clone(),
            words: None,
            note: Some("Keep the extra bulb".into()),
            day: None,
            tomorrow: false,
            before: None,
            after: None,
        },
    );
    change(
        &mut devices.workspaces[0],
        "remove",
        TodayAction::Remove {
            row: later.todo.id.clone(),
        },
    );
    devices.sync(0);
    assert_eq!(devices.sync(1).conflicts, 0);
    devices.sync(0);
    for desk in &devices.workspaces {
        assert_eq!(
            desk.today_list(date("2026-12-29")).unwrap()[0].todo,
            edited.todo
        );
    }
    change(
        &mut devices.workspaces[0],
        "remove-after-edit",
        TodayAction::Remove { row: later.todo.id },
    );
    devices.sync(0);
    devices.sync(1);
    assert!(
        devices.workspaces[1]
            .today_list(date("2026-12-29"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn review_deferrals_and_dismissals_travel_with_the_current_review_only() {
    use ticketd_core::{Status, TicketPatch};

    let mut devices = super::support::sync_desks::Devices::new(&["Studio", "Laptop"]);
    let ticket = devices.workspaces[0]
        .create_ticket("Review the lighting")
        .unwrap();
    let review = |desk: &Workspace| {
        desk.inbox_attention()
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.reference == ticket.reference)
            .and_then(|entry| entry.review_cycle)
    };
    let set_status = |desk: &mut Workspace, status| {
        desk.change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(status),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    };
    devices.workspaces[0].act_from_command_line().unwrap();
    set_status(&mut devices.workspaces[0], Status::InReview);
    let cycle = review(&devices.workspaces[0]).unwrap();
    devices.sync(0);
    devices.sync(1);
    assert_eq!(review(&devices.workspaces[1]).unwrap().id, cycle.id);

    let tomorrow = "2026-12-30";
    devices.workspaces[1]
        .set_reviews_deferred(
            std::slice::from_ref(&cycle.id),
            Some(tomorrow.parse().unwrap()),
        )
        .unwrap();
    devices.sync(1);
    devices.sync(0);
    assert_eq!(
        review(&devices.workspaces[0])
            .unwrap()
            .deferred_until
            .as_deref(),
        Some(tomorrow)
    );
    assert!(matches!(
        devices.workspaces[0].set_reviews_dismissed(std::slice::from_ref(&cycle.id), false),
        Err(ticketd_core::Error::TodayUndoChanged)
    ));
    assert!(matches!(
        devices.workspaces[0].undo_reviews_deferred(
            std::slice::from_ref(&cycle.id),
            "2026-12-31".parse().unwrap(),
        ),
        Err(ticketd_core::Error::TodayUndoChanged)
    ));
    assert_eq!(
        review(&devices.workspaces[0])
            .unwrap()
            .deferred_until
            .as_deref(),
        Some(tomorrow)
    );

    devices.workspaces[0]
        .set_reviews_dismissed(std::slice::from_ref(&cycle.id), true)
        .unwrap();
    devices.sync(0);
    devices.sync(1);
    assert!(review(&devices.workspaces[1]).is_none());
    set_status(&mut devices.workspaces[0], Status::InProgress);
    set_status(&mut devices.workspaces[0], Status::InReview);
    devices.sync(0);
    devices.sync(1);
    let next = review(&devices.workspaces[1]).unwrap();
    assert_ne!(next.id, cycle.id);
    assert_eq!(next.deferred_until, None);
}

#[test]
fn a_chat_todo_shows_its_title_without_copying_the_chat_to_another_computer() {
    use ticketd_core::NewChat;
    use ticketd_core::today::TodayRecordKind;

    let mut devices = super::support::sync_desks::Devices::new(&["Studio", "Laptop"]);
    let folder = devices.desks.directory.path().display().to_string();
    let chat = devices.workspaces[0]
        .create_chat(
            None,
            NewChat {
                title: Some("Lighting research".into()),
                harness: "codex".into(),
                execution_folder: folder,
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let day = date("2026-12-29");
    change(
        &mut devices.workspaces[0],
        "add-chat",
        TodayAction::Add {
            target: TodayTarget::Record {
                kind: TodayRecordKind::Chat,
                id: chat.id.clone(),
            },
            note: None,
            day: Some(day),
            tomorrow: false,
        },
    );
    devices.sync(0);
    devices.sync(1);
    let rows = devices.workspaces[1].today_list(day).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source.title, "Lighting research");
    assert!(rows[0].source.missing);
    assert!(devices.workspaces[1].chat(&chat.id).is_err());
}

#[test]
fn today_survives_a_workspace_backup_restore_and_is_in_json_exports() {
    use ticketd_core::{Status, TicketPatch};

    let directory = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(directory.path().join("studio.sqlite3")).unwrap();
    let review = workspace.create_ticket("Review the light").unwrap();
    workspace.act_from_command_line().unwrap();
    workspace
        .change_ticket(
            &review.reference,
            TicketPatch {
                status: Some(Status::InReview),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    let review_id = workspace
        .inbox_attention()
        .unwrap()
        .entries
        .into_iter()
        .find_map(|entry| entry.review_cycle.map(|cycle| cycle.id))
        .unwrap();
    workspace.set_reviews_dismissed(&[review_id], true).unwrap();

    let day = date("2026-12-29");
    let item = change(
        &mut workspace,
        "add",
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "Change the bulb".into(),
            },
            note: Some("Use the spare".into()),
            day: Some(day),
            tomorrow: false,
        },
    );
    change(
        &mut workspace,
        "tick",
        TodayAction::Done {
            row: item.todo.id,
            day: Some(day),
            undo: false,
        },
    );

    let backup = directory.path().join("saved.backup");
    let copy = directory.path().join("laptop.sqlite3");
    workspace.backup(&backup).unwrap();
    Workspace::restore(&copy, &backup).unwrap();
    let restored = Workspace::open(copy).unwrap();
    assert_eq!(
        restored.today_list(day).unwrap(),
        workspace.today_list(day).unwrap()
    );
    assert!(
        restored
            .inbox_attention()
            .unwrap()
            .entries
            .iter()
            .all(|entry| entry.review_cycle.is_none())
    );
    let exported = restored.export().unwrap();
    for table in ["today_todos", "today_ticks", "inbox_review_decisions"] {
        assert_eq!(exported[table].as_array().unwrap().len(), 1, "{table}");
    }
    assert!(exported.get("today_clock").is_none());
}

#[test]
fn today_appends_after_carried_work_and_reorders_it_without_changing_its_day() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let mut add = |words: &str, day| {
        change(
            &mut workspace,
            words,
            TodayAction::Add {
                target: TodayTarget::Text {
                    words: words.into(),
                },
                note: None,
                day: Some(date(day)),
                tomorrow: false,
            },
        )
        .todo
        .id
    };
    let prior = add("Carried", "2026-12-27");
    let current = add("Today", "2026-12-28");
    let day = "2026-12-28".parse().unwrap();
    let assert_order = |workspace: &Workspace, expected: [&str; 2]| {
        let rows = workspace.today_list_through(day).unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| row.source.title.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        let carried = rows.iter().find(|row| row.todo.id == prior).unwrap();
        assert_eq!(carried.todo.bucket, date("2026-12-27"));
    };
    assert_order(&workspace, ["Carried", "Today"]);
    change(
        &mut workspace,
        "move",
        TodayAction::Reorder {
            row: prior.clone(),
            day,
            before: None,
            after: Some(current),
        },
    );
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    assert_order(&workspace, ["Today", "Carried"]);
    change(
        &mut workspace,
        "undo",
        TodayAction::Undo {
            request_id: "move".into(),
        },
    );
    assert_order(&workspace, ["Carried", "Today"]);
}

#[test]
fn today_choose_excludes_scheduled_blocked_and_trashed_and_puts_unstaffed_work_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let progress = workspace.create_ticket("Already started").unwrap();
    let ready = workspace.create_ticket("Can start").unwrap();
    let scheduled = workspace.create_ticket("Tomorrow").unwrap();
    let blocked = workspace
        .create_ticket("Waiting for the first ticket")
        .unwrap();
    let trashed = workspace.create_ticket("Trashed").unwrap();
    workspace
        .change_ticket(
            &progress.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .add_dependency(&ready.reference, &blocked.reference, None)
        .unwrap();
    workspace
        .set_trashed(&trashed.reference, true, None)
        .unwrap();
    change(
        &mut workspace,
        "schedule",
        TodayAction::Add {
            target: TodayTarget::ticket(scheduled.reference),
            day: Some(date("2099-07-01")),
            note: None,
            tomorrow: false,
        },
    );
    let page = workspace.today_ready(0, 5).unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|choice| choice.reference.as_deref().unwrap())
            .collect::<Vec<_>>(),
        [&progress.reference, &ready.reference]
    );
    assert!(!page.has_more);
}

#[test]
fn today_paste_links_exact_references_and_undo_leaves_an_existing_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let existing = workspace.create_ticket("Already on Today").unwrap();
    let linked = workspace.create_ticket("Link from pasted text").unwrap();
    let bucket = date("2027-01-01");
    let first = change(
        &mut workspace,
        "existing",
        TodayAction::Add {
            target: TodayTarget::ticket(&existing.reference),
            day: Some(bucket),
            note: None,
            tomorrow: false,
        },
    );
    let request = WriteRequest::TodayAddMany {
        targets: vec![
            TodayTarget::Text {
                words: existing.reference.clone(),
            },
            TodayTarget::Text {
                words: format!("ticketd://ticket/{}", linked.reference),
            },
            TodayTarget::Text {
                words: "Call the printer".into(),
            },
        ],
        day: Some(bucket),
    };
    let result = workspace.write(Some("paste"), request.clone()).unwrap();
    assert!(matches!(result, WriteResult::TodayBatch(changes) if changes.len() == 3));
    workspace.write(Some("paste"), request).unwrap();
    let rows = workspace.today_list(bucket).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[1].source.reference.as_deref(),
        Some(linked.reference.as_str())
    );
    workspace
        .write(
            Some("undo-paste"),
            WriteRequest::TodayUndoMany {
                request_id: "paste".into(),
            },
        )
        .unwrap();
    let rows = workspace.today_list(bucket).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].todo, first.todo);
}

#[test]
fn a_ticket_ticks_its_todo_until_reopened_on_the_same_day() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let day =
        ticketd_core::today::TodayBucket::Date(workspace.today_day(chrono::Local::now()).unwrap());
    let ticket = workspace.create_ticket("Prepare proof").unwrap();
    change(
        &mut workspace,
        "proof",
        TodayAction::Add {
            target: TodayTarget::ticket(&ticket.reference),
            day: Some(day),
            note: None,
            tomorrow: false,
        },
    );
    workspace
        .change_ticket(
            &ticket.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        workspace.today_list(day).unwrap()[0]
            .tick
            .as_ref()
            .unwrap()
            .automatic
    );
    workspace
        .change_ticket(
            &ticket.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::Todo),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(workspace.today_list(day).unwrap()[0].tick.is_none());
}
