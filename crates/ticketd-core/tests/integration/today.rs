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
