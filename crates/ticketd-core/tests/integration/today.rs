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
