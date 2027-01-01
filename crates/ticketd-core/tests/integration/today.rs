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
fn a_completion_syncs_when_the_finishing_desk_never_saw_the_todo() {
    let mut devices = super::support::sync_desks::Devices::new(&["Studio", "Laptop"]);
    let ticket = devices.workspaces[0]
        .create_ticket("Inspect the proof")
        .unwrap();
    let done = ticketd_core::TicketPatch {
        status: Some(ticketd_core::Status::Done),
        ..Default::default()
    };
    devices.sync(0);
    devices.sync(1);
    let rollback_day = devices.workspaces[1]
        .today_day(chrono::Local::now() + chrono::TimeDelta::days(2))
        .unwrap();
    let day = TodayBucket::Date(rollback_day);
    let added = change(
        &mut devices.workspaces[0],
        "add privately",
        TodayAction::Add {
            target: TodayTarget::ticket(&ticket.reference),
            note: None,
            day: Some(day),
            tomorrow: false,
        },
    );
    devices.workspaces[1]
        .change_ticket(&ticket.reference, done)
        .unwrap();
    assert!(devices.workspaces[1].today_list(day).unwrap().is_empty());
    devices.sync(1);
    devices.sync(0);
    devices.sync(1);
    let first = devices.workspaces[0]
        .today_list(day)
        .unwrap()
        .remove(0)
        .tick
        .unwrap();
    assert!(first.done && first.automatic);
    assert_eq!(first.day, rollback_day);
    assert_eq!(first.todo_id, added.todo.id);
    let receiving_zone = chrono::FixedOffset::west_opt(11 * 3_600).unwrap();
    assert_eq!(
        devices.workspaces[0]
            .today_completed_tickets(rollback_day, receiving_zone)
            .unwrap()[0]
            .reference,
        ticket.reference,
    );
    assert_eq!(
        devices.workspaces[1]
            .today_list(day)
            .unwrap()
            .remove(0)
            .tick,
        Some(first),
    );
}

#[test]
fn a_completion_after_a_clock_rollback_reconciles_an_unseen_todo() {
    use super::support::sync_desks::Devices;
    use ticketd_core::{Status, TicketPatch};

    let zone = FixedOffset::east_opt(0).unwrap();
    let six = zone.with_ymd_and_hms(2100, 1, 2, 6, 0, 0).unwrap();
    let cases = [
        ("Added before completion", Some((true, true))),
        ("Personally unticked", None),
        ("Added after seeing completion", None),
        ("Backdated on a later day", None),
    ];
    for first in [0, 1] {
        let mut devices = Devices::new(&["Studio", "Laptop"]);
        let tickets: Vec<_> = cases
            .iter()
            .map(|(title, _)| devices.workspaces[0].create_ticket(title).unwrap())
            .collect();
        devices.sync(0);
        devices.sync(1);
        let day = devices.workspaces[0].today_day(six).unwrap();
        assert_eq!(devices.workspaces[1].today_day(six).unwrap(), day);
        let bucket = TodayBucket::Date(day);
        let done = |devices: &mut Devices, index: usize| {
            let ticket = &tickets[index];
            devices.workspaces[1]
                .change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        status: Some(Status::Done),
                        ..Default::default()
                    },
                )
                .unwrap();
            let fixture =
                rusqlite::Connection::open(devices.desks.directory.path().join("Laptop")).unwrap();
            fixture
                .execute(
                    "UPDATE record_origins SET created_at = '2100-01-02T03:30:00Z'
                     WHERE ticket_id = ?1 AND to_status = 'Done'",
                    [&ticket.id],
                )
                .unwrap();
        };
        let add = |devices: &mut Devices, index: usize| {
            let ticket = &tickets[index];
            let added = change(
                &mut devices.workspaces[0],
                &format!("add {index}"),
                TodayAction::Add {
                    target: TodayTarget::ticket(&ticket.reference),
                    note: None,
                    day: Some(bucket),
                    tomorrow: false,
                },
            );
            let fixture =
                rusqlite::Connection::open(devices.desks.directory.path().join("Studio")).unwrap();
            fixture
                .execute(
                    "UPDATE today_todos SET payload = json_set(payload, '$.origin.created_at', ?1)
                     WHERE id = ?2",
                    (six.to_rfc3339(), added.todo.id),
                )
                .unwrap();
        };

        done(&mut devices, 2);
        devices.sync(1);
        devices.sync(0);
        for index in [0, 1, 2] {
            add(&mut devices, index);
        }
        change(
            &mut devices.workspaces[0],
            "keep a personal untick",
            TodayAction::Done {
                row: tickets[1].reference.clone(),
                day: Some(bucket),
                undo: true,
            },
        );
        for index in [0, 1, 3] {
            done(&mut devices, index);
        }
        let next_day = six + chrono::TimeDelta::days(1);
        devices.workspaces[0].today_day(next_day).unwrap();
        add(&mut devices, 3);
        assert!(devices.workspaces[1].today_list(bucket).unwrap().is_empty());

        for device in [first, 1 - first, first, 1 - first] {
            devices.sync(device);
        }
        for (name, desk) in devices.names.iter().zip(&mut devices.workspaces) {
            let rows = desk.today_list(bucket).unwrap();
            assert_eq!(rows.len(), cases.len());
            for (title, expected) in cases {
                let row = rows.iter().find(|row| row.source.title == title).unwrap();
                let tick = row.tick.as_ref().map(|tick| (tick.done, tick.automatic));
                assert_eq!(tick, expected, "{title} on {name}, starting with {first}");
            }
            let previous_tick = change(
                desk,
                "verify personal untick",
                TodayAction::Done {
                    row: tickets[1].reference.clone(),
                    day: Some(bucket),
                    undo: true,
                },
            )
            .previous_tick
            .unwrap();
            assert!(!previous_tick.done && !previous_tick.automatic);
        }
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
fn dismissing_a_review_hides_its_todo_until_undo_or_a_new_cycle() {
    use ticketd_core::{Status, TicketPatch};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let day = workspace.today_day(chrono::Local::now()).unwrap();
    let ticket = workspace.create_ticket("Review the lighting").unwrap();
    change(
        &mut workspace,
        "add-review-todo",
        TodayAction::Add {
            target: TodayTarget::ticket(&ticket.reference),
            note: None,
            day: Some(TodayBucket::Date(day)),
            tomorrow: false,
        },
    );
    workspace.act_from_command_line().unwrap();
    let set_status = |workspace: &mut Workspace, status| {
        workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(status),
                    ..Default::default()
                },
            )
            .unwrap();
    };
    set_status(&mut workspace, Status::InReview);
    let cycle = workspace.inbox_attention().unwrap().entries[0]
        .review_cycle
        .as_ref()
        .unwrap()
        .id
        .clone();
    let ids = std::slice::from_ref(&cycle);
    let before = workspace.today_list_through(day).unwrap();
    assert_eq!(before.len(), 1);

    workspace.set_reviews_dismissed(ids, true).unwrap();
    assert!(workspace.today_list_through(day).unwrap().is_empty());
    assert!(workspace.inbox_attention().unwrap().entries.is_empty());
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().status,
        Status::InReview
    );

    workspace.set_reviews_dismissed(ids, false).unwrap();
    assert_eq!(workspace.today_list_through(day).unwrap(), before);
    assert_eq!(workspace.inbox_attention().unwrap().entries.len(), 1);

    workspace.set_reviews_dismissed(ids, true).unwrap();
    set_status(&mut workspace, Status::InProgress);
    set_status(&mut workspace, Status::InReview);
    assert_eq!(workspace.today_list_through(day).unwrap(), before);
    let attention = workspace.inbox_attention().unwrap();
    let next_cycle = attention.entries[0].review_cycle.as_ref().unwrap();
    assert_ne!(next_cycle.id, cycle);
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
fn ready_pages_follow_a_ticket_as_it_is_unblocked_scheduled_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let progress = workspace.create_ticket("Already started").unwrap();
    let blocker = workspace.create_ticket("Prerequisite").unwrap();
    let ready = workspace.create_ticket("Newest ready ticket").unwrap();
    let later = workspace.create_ticket("Last on the list").unwrap();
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
        .add_dependency(&blocker.reference, &ready.reference, None)
        .unwrap();
    let add = |id, bucket| TodayAction::Add {
        target: TodayTarget::ticket(id),
        day: Some(bucket),
        note: None,
        tomorrow: false,
    };
    change(
        &mut workspace,
        "put ticket on Later",
        add(later.reference.clone(), TodayBucket::Later),
    );
    change(
        &mut workspace,
        "unrelated note",
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "An unrelated Later note".into(),
            },
            day: Some(TodayBucket::Later),
            note: None,
            tomorrow: false,
        },
    );

    let first = workspace.today_ready(0, 1).unwrap();
    assert_eq!(first.items[0].reference.as_ref(), Some(&progress.reference));
    assert!(first.has_more);
    let second = workspace.today_ready(1, 1).unwrap();
    assert_eq!(second.items[0].reference.as_ref(), Some(&blocker.reference));
    assert!(second.has_more);

    workspace
        .change_ticket(
            &blocker.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let unblocked = workspace.today_ready(1, 1).unwrap();
    assert_eq!(
        unblocked.items[0].reference.as_ref(),
        Some(&ready.reference)
    );
    assert!(
        unblocked.items[0]
            .reason
            .as_ref()
            .unwrap()
            .starts_with("Ready since ")
    );
    assert!(unblocked.has_more);

    let scheduled = change(
        &mut workspace,
        "schedule the unblocked ticket",
        add(ready.reference.clone(), date("2099-07-01")),
    );
    let last = workspace.today_ready(1, 1).unwrap();
    assert_eq!(last.items[0].reference.as_ref(), Some(&later.reference));
    assert_eq!(last.items[0].reason.as_deref(), Some("Later"));
    assert!(!last.has_more);

    change(
        &mut workspace,
        "remove the scheduled to-do",
        TodayAction::Remove {
            row: scheduled.todo.id,
        },
    );
    let restored = workspace.today_ready(1, 1).unwrap();
    assert_eq!(restored.items[0].reference, unblocked.items[0].reference);
    assert_eq!(restored.items[0].reason, unblocked.items[0].reason);
    assert!(restored.has_more);
}

#[test]
fn ready_uses_visible_history_after_creation_events_expire() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let edited = workspace.create_ticket("Reopened").unwrap();
    let untouched = workspace.create_ticket("No edits").unwrap();
    for status in [ticketd_core::Status::Done, ticketd_core::Status::Todo] {
        workspace
            .change_ticket(
                &edited.reference,
                ticketd_core::TicketPatch {
                    status: Some(status),
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let history = workspace.ticket_history(&edited.reference).unwrap();
    let created = history.iter().map(|entry| &entry.timestamp).min().unwrap();
    let expected_reason = format!("Ready since {}", &created[..10]);
    let after_retention = chrono::Utc::now() + chrono::Duration::days(91);
    workspace
        .upkeep(Some(&after_retention.to_rfc3339()))
        .unwrap();

    let page = workspace.today_ready(0, 5).unwrap();
    let choices: Vec<_> = page
        .items
        .iter()
        .map(|choice| (choice.reference.as_deref(), choice.reason.as_deref()))
        .collect();
    assert_eq!(
        choices,
        [
            (
                Some(edited.reference.as_str()),
                Some(expected_reason.as_str())
            ),
            (Some(untouched.reference.as_str()), Some("Ready")),
        ]
    );
}

#[test]
fn recent_cli_work_and_synced_delegations_stay_out_of_ready() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let cli = workspace
        .create_ticket("Worked on from the command line")
        .unwrap();
    let delegated = workspace
        .create_ticket("Given on another computer")
        .unwrap();
    let free = workspace.create_ticket("Ready to pick up").unwrap();
    workspace.act_from_command_line().unwrap();
    workspace
        .change_ticket(
            &cli.reference,
            ticketd_core::TicketPatch {
                status: Some(ticketd_core::Status::InProgress),
                editing_agent: Some("Builder".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let added = change(
        &mut workspace,
        "scheduled later",
        TodayAction::Add {
            target: TodayTarget::ticket(&delegated.reference),
            day: Some(TodayBucket::Later),
            note: None,
            tomorrow: false,
        },
    );
    change(
        &mut workspace,
        "delegated",
        TodayAction::Delegate {
            row: added.todo.id.clone(),
            delegation: Some(ticketd_core::today::TodayDelegation {
                agent_id: None,
                agent_label: "Builder".into(),
                device_id: uuid::Uuid::new_v4().to_string(),
                device_label: "Laptop".into(),
                since: chrono::Utc::now().to_rfc3339(),
                answered: false,
            }),
        },
    );
    let choices = workspace.today_ready(0, 10).unwrap();
    assert_eq!(choices.items.len(), 1);
    assert_eq!(
        choices.items[0].reference.as_deref(),
        Some(free.reference.as_str())
    );
    assert!(workspace.today_todo_for_start(&added.todo.id).is_err());
    let busy = workspace.inbox_attention().unwrap().busy_tickets;
    assert_eq!(busy.len(), 2);
    assert!(busy.contains(&cli.reference));
    assert!(busy.contains(&delegated.reference));

    let blocked = change(
        &mut workspace,
        "add free",
        TodayAction::Add {
            target: TodayTarget::ticket(&free.reference),
            day: None,
            note: None,
            tomorrow: false,
        },
    );
    workspace
        .add_dependency(&cli.reference, &free.reference, None)
        .unwrap();
    assert!(
        workspace.today_list(blocked.todo.bucket).unwrap()[0]
            .source
            .blocked
    );
    assert!(workspace.today_todo_for_start(&blocked.todo.id).is_err());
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
    // Advance the displayed day and then record the changes at the earlier wall clock.
    let day = TodayBucket::Date(
        workspace
            .today_day(chrono::Local::now() + chrono::TimeDelta::days(2))
            .unwrap(),
    );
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
#[test]
fn past_keeps_completed_snapshots_and_upcoming_keeps_empty_and_distant_days() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let add = |words: &str, day| TodayAction::Add {
        target: TodayTarget::Text {
            words: words.into(),
        },
        note: None,
        day: Some(day),
        tomorrow: false,
    };
    let completed = change(
        &mut workspace,
        "finish",
        add("Finished", date("2026-12-25")),
    );
    change(
        &mut workspace,
        "tick",
        TodayAction::Done {
            row: completed.todo.id,
            day: Some(date("2026-12-26")),
            undo: false,
        },
    );
    change(&mut workspace, "carry", add("Carry", date("2026-12-26")));
    change(&mut workspace, "far", add("Far", date("2027-02-19")));
    change(&mut workspace, "later", add("Later", TodayBucket::Later));

    let now = "2026-12-29".parse().unwrap();
    let past = workspace.today_past(now, 0, 3).unwrap();
    assert_eq!(past.len(), 1);
    assert_eq!(past[0].day.to_string(), "2026-12-26");
    assert_eq!(past[0].rows[0].source.title, "Finished");
    assert_eq!(
        workspace.today_list_through(now).unwrap()[0].source.title,
        "Carry"
    );
    let upcoming = workspace
        .today_upcoming(
            now,
            chrono::Utc
                .with_ymd_and_hms(2026, 12, 29, 12, 0, 0)
                .unwrap(),
        )
        .unwrap();
    assert_eq!(upcoming.len(), 7);
    assert_eq!(upcoming[0].bucket, date("2026-12-30"));
    assert!(upcoming[0].rows.is_empty());
    assert_eq!(upcoming[5].bucket, date("2027-02-19"));
    assert_eq!(upcoming[5].rows[0].source.title, "Far");
    assert_eq!(upcoming[6].bucket, TodayBucket::Later);
    assert_eq!(upcoming[6].rows[0].source.title, "Later");
}
#[test]
fn a_due_reminder_moves_once_and_can_be_reordered_and_undone() {
    use chrono::Local;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Check the proofs").unwrap();
    let day = workspace.today_day(Local::now()).unwrap();
    let at = |hour| {
        day.and_hms_opt(hour, 0, 0)
            .unwrap()
            .and_local_timezone(Local)
            .single()
            .unwrap()
    };
    let row = change(
        &mut workspace,
        "call",
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "Call the printer".into(),
            },
            note: None,
            day: Some(TodayBucket::Date(day)),
            tomorrow: false,
        },
    );
    let second = change(
        &mut workspace,
        "check",
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "Check the print run".into(),
            },
            note: None,
            day: Some(TodayBucket::Date(day)),
            tomorrow: false,
        },
    );
    workspace
        .set_reminder(&ticket.reference, Some(&at(12).to_rfc3339()))
        .unwrap();
    let holder = rusqlite::Connection::open(&path).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let before_due = workspace
        .today_desktop_rows(TodayBucket::Date(day), true, at(11))
        .unwrap();
    assert_eq!(before_due[0].todo.id, row.todo.id);
    assert_eq!(before_due[1].todo.id, second.todo.id);
    assert!(before_due[2].reminder.as_ref().unwrap().standalone);
    holder.execute_batch("ROLLBACK").unwrap();
    let rows = workspace
        .today_desktop_rows(TodayBucket::Date(day), true, at(13))
        .unwrap();
    assert!(rows[0].reminder.as_ref().unwrap().standalone);
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let after_promotion = workspace
        .today_desktop_rows(TodayBucket::Date(day), true, at(13))
        .unwrap();
    assert_eq!(after_promotion[0].todo, rows[0].todo);
    holder.execute_batch("ROLLBACK").unwrap();
    change(
        &mut workspace,
        "reorder due",
        TodayAction::Reorder {
            row: rows[0].todo.id.clone(),
            day,
            before: None,
            after: Some(row.todo.id.clone()),
        },
    );
    drop(workspace);
    let mut workspace = Workspace::open(&path).unwrap();
    let rows = workspace
        .today_desktop_rows(TodayBucket::Date(day), true, at(13))
        .unwrap();
    assert_eq!(rows[0].todo.id, row.todo.id);
    assert!(rows[1].reminder.as_ref().unwrap().due);
    let added = change(
        &mut workspace,
        "new at end",
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "Read the letter".into(),
            },
            note: None,
            day: Some(TodayBucket::Date(day)),
            tomorrow: false,
        },
    );
    let rows = workspace
        .today_desktop_rows(TodayBucket::Date(day), true, at(13))
        .unwrap();
    assert_eq!(rows.last().unwrap().todo.id, added.todo.id);
    change(
        &mut workspace,
        "restore reminder place",
        TodayAction::Undo {
            request_id: "reorder due".into(),
        },
    );
    let rows = workspace
        .today_desktop_rows(TodayBucket::Date(day), true, at(13))
        .unwrap();
    assert!(rows[0].reminder.as_ref().unwrap().standalone);
    workspace
        .set_reminder(&ticket.reference, Some(&at(14).to_rfc3339()))
        .unwrap();
    let rows = workspace
        .today_desktop_rows(TodayBucket::Date(day), true, at(15))
        .unwrap();
    assert_eq!(
        rows[0].reminder.as_ref().unwrap().due_at,
        at(14)
            .with_timezone(&chrono::Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    );
    workspace.dismiss_reminder(&ticket.reference).unwrap();
    assert_eq!(
        workspace
            .today_desktop_rows(TodayBucket::Date(day), true, at(15))
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn past_uses_the_reopening_after_a_same_day_clock_rollback() {
    use ticketd_core::{Status, TicketPatch};
    let mut devices = super::support::sync_desks::Devices::new(&["Studio", "Laptop"]);
    let path = devices.desks.directory.path().join("Studio");
    let workspace = &mut devices.workspaces[0];
    let zone = FixedOffset::east_opt(0).unwrap();
    let day = workspace
        .today_day(zone.with_ymd_and_hms(2100, 1, 2, 6, 0, 0).unwrap())
        .unwrap();

    for (title, listed, legacy_reopen, completed) in [
        ("Listed ticket", true, false, false),
        ("Unlisted ticket", false, false, false),
        ("Ticket reopened on an older client", false, true, false),
        ("Ticket completed after rollback", false, false, true),
    ] {
        let ticket = workspace.create_ticket(title).unwrap();
        if listed {
            change(
                workspace,
                "add listed ticket",
                TodayAction::Add {
                    target: TodayTarget::ticket(&ticket.reference),
                    note: None,
                    day: Some(TodayBucket::Date(day)),
                    tomorrow: false,
                },
            );
        }
        let statuses = if completed {
            [Status::InReview, Status::Done]
        } else {
            [Status::Done, Status::Todo]
        };
        for status in statuses {
            workspace
                .change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        status: Some(status),
                        ..Default::default()
                    },
                )
                .unwrap();
        }

        // Give the saved Done and reopen events their wall times before and after rollback.
        let fixture = rusqlite::Connection::open(&path).unwrap();
        let late_wall_time = day
            .and_hms_opt(23, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .single()
            .unwrap()
            .to_rfc3339();
        if legacy_reopen {
            fixture
                .execute(
                    "UPDATE record_origins SET today_order = NULL, today_day = NULL, today_wall_day = NULL,
                        today_predecessor = NULL
                     WHERE ticket_id = ?1 AND kind = 'status' AND to_status = 'Todo'",
                    [&ticket.id],
                )
                .unwrap();
        }
        let times = if completed {
            [late_wall_time.as_str(), "2100-01-02T03:30:00Z"]
        } else if legacy_reopen {
            ["2100-01-02T06:00:00Z", late_wall_time.as_str()]
        } else {
            ["2100-01-02T06:00:00Z", "2100-01-02T03:30:00Z"]
        };
        for (status, time) in statuses.into_iter().zip(times) {
            let status = status.to_string();
            fixture
                .execute(
                    "UPDATE ticket_history SET timestamp = ?1 WHERE ticket_id = ?2 AND kind = 'status' AND to_value = ?3",
                    (time, &ticket.id, &status),
                )
                .unwrap();
            fixture
                .execute(
                    "UPDATE record_origins SET created_at = ?1 WHERE ticket_id = ?2 AND kind = 'status' AND to_status = ?3",
                    (time, &ticket.id, status),
                )
                .unwrap();
        }
    }
    let next_day = workspace
        .today_day(zone.with_ymd_and_hms(2100, 1, 3, 6, 0, 0).unwrap())
        .unwrap();
    // Both transitions reach the laptop together, without earlier ticket snapshots.
    devices.sync(0);
    devices.sync(1);
    for (name, desk) in devices.names.iter().zip(&devices.workspaces) {
        let past = desk.today_past(next_day, 0, 10).unwrap();
        assert_eq!(past.len(), 1, "Past on {name}: {past:?}");
        assert_eq!(past[0].day, day);
        assert!(past[0].rows.is_empty());
        let completed = &past[0].completed_tickets;
        assert_eq!(
            completed.len(),
            1,
            "Completed tickets on {name}: {completed:?}"
        );
        assert_eq!(completed[0].title, "Ticket completed after rollback");
    }
}

#[test]
fn past_keeps_the_reopening_of_a_legacy_completion() {
    assert_past_keeps_the_reopening(true);
}

#[test]
fn past_keeps_the_reopening_when_a_completion_origin_arrives_late() {
    assert_past_keeps_the_reopening(false);
}

fn assert_past_keeps_the_reopening(legacy: bool) {
    use super::support::sync_desks::{Devices, intercepted};
    use ticketd_core::{
        Status, TicketPatch,
        sync::remote::{RemoteError, RemoteKey, RemoteKind, RemoteOp},
    };

    let clock = chrono::Local.with_ymd_and_hms(2100, 1, 2, 6, 0, 0).unwrap();
    let complete = "ffffffff-ffff-4fff-bfff-ffffffffffff";
    for finisher in [0, 1] {
        let mut devices = Devices::new(&["Studio", "Laptop"]);
        let reopener = 1 - finisher;
        let ticket = devices.workspaces[finisher]
            .create_ticket("Check print quality")
            .unwrap();
        devices.sync(finisher);
        devices.sync(reopener);
        let day = devices.workspaces[finisher].today_day(clock).unwrap();
        devices.workspaces[reopener].today_day(clock).unwrap();
        let change_status = |workspace: &mut Workspace, status| {
            workspace
                .change_ticket(
                    &ticket.reference,
                    TicketPatch {
                        status: Some(status),
                        ..Default::default()
                    },
                )
                .unwrap();
        };
        change_status(&mut devices.workspaces[finisher], Status::Done);
        let desks = devices.desks.directory.path().to_owned();
        let names = devices.names.clone();
        let fixture = |side: usize| rusqlite::Connection::open(desks.join(&names[side])).unwrap();
        // This completion's GUID wins any tie. A legacy writer sends no Today fields.
        let db = fixture(finisher);
        db.execute(
            "UPDATE record_origins SET id = ?1, record_id = ?1, created_at = ?2,
                 today_day = CASE WHEN ?3 THEN NULL ELSE today_day END,
                 today_order = CASE WHEN ?3 THEN NULL ELSE today_order END,
                 today_wall_day = CASE WHEN ?3 THEN NULL ELSE today_wall_day END,
                 today_predecessor = CASE WHEN ?3 THEN NULL ELSE today_predecessor END
             WHERE ticket_id = ?4 AND kind = 'status'",
            (complete, clock.to_rfc3339(), legacy, &ticket.id),
        )
        .unwrap();
        db.execute(
            "UPDATE ticket_history SET origin_id = ?1, timestamp = ?2
             WHERE ticket_id = ?3 AND kind = 'status'",
            (complete, clock.to_rfc3339(), &ticket.id),
        )
        .unwrap();
        drop(db);
        devices.sync(finisher);
        if legacy {
            devices.sync(reopener);
        } else {
            let missing = RemoteKey::new(RemoteKind::RecordOrigin, complete);
            let remote = intercepted(&devices.remote, |op, key| {
                if op == RemoteOp::Download && *key == missing {
                    Err(RemoteError::NotFound)
                } else {
                    Ok(())
                }
            });
            assert_eq!(
                devices.workspaces[reopener]
                    .sync_now(&remote)
                    .unwrap()
                    .recovery,
                None
            );
        }
        assert_eq!(
            devices.workspaces[reopener]
                .show_ticket(&ticket.reference)
                .unwrap()
                .status,
            Status::Done,
        );
        assert_eq!(
            devices.workspaces[reopener]
                .ticket_history(&ticket.reference)
                .unwrap()[0]
                .origin
                .is_some(),
            legacy,
        );
        change_status(&mut devices.workspaces[reopener], Status::Todo);
        let rollback_time = (clock - chrono::TimeDelta::hours(1)).to_rfc3339();
        let db = fixture(reopener);
        db.execute(
            "UPDATE record_origins SET created_at = ?1 WHERE ticket_id = ?2 AND to_status = 'Todo'",
            (&rollback_time, &ticket.id),
        )
        .unwrap();
        db.execute(
            "UPDATE ticket_history SET timestamp = ?1 WHERE ticket_id = ?2 AND to_value = 'Todo'",
            (&rollback_time, &ticket.id),
        )
        .unwrap();
        drop(db);
        let before = day.succ_opt().unwrap();
        devices.sync(reopener);
        devices.sync(finisher);
        for (name, desk) in devices.names.iter().zip(&devices.workspaces) {
            assert!(
                desk.ticket_history(&ticket.reference)
                    .unwrap()
                    .iter()
                    .any(|event| {
                        event
                            .origin
                            .as_ref()
                            .is_some_and(|origin| origin.id == complete)
                    }),
                "{name} did not receive the completion origin"
            );
            let past = desk.today_past(before, 0, 10).unwrap();
            assert!(past.is_empty(), "{name}, {finisher}, {legacy}: {past:?}");
        }
    }
}

#[test]
fn past_orders_an_originless_snapshot_by_its_observed_transition() {
    use super::support::sync_desks::Devices;
    use std::io::Cursor;
    use ticketd_core::{
        Status, SyncKind, SyncValue, TicketPatch,
        sync::remote::{RemoteKey, RemoteKind, RemoteStorage},
    };
    let clock = chrono::Local.with_ymd_and_hms(2100, 1, 2, 6, 0, 0).unwrap();
    for next_day in [false, true] {
        let mut devices = Devices::new(&["Studio", "Laptop"]);
        let ticket = devices.workspaces[0]
            .create_ticket("Proof the print")
            .unwrap();
        devices.sync(0);
        devices.sync(1);
        let day = devices.workspaces[1].today_day(clock).unwrap();
        let key = RemoteKey::new(RemoteKind::Ticket, &ticket.id);
        let original = devices
            .remote
            .list(&devices.folder)
            .unwrap()
            .into_iter()
            .find(|file| file.key == key)
            .unwrap();
        let mut legacy = devices.workspaces[0]
            .export_sync_record(SyncKind::Ticket, &ticket.id)
            .unwrap();
        legacy
            .fields
            .insert("status".into(), SyncValue::Text("Done".into()));
        devices
            .remote
            .write(
                &devices.folder,
                &key,
                "legacy.md",
                Some(&original.version),
                &mut Cursor::new(legacy.to_markdown()),
            )
            .unwrap();
        devices.sync(1);
        let receiver = &mut devices.workspaces[1];
        let observed = receiver.ticket_history(&ticket.reference).unwrap();
        assert_eq!(observed.len(), 1);
        assert_eq!(observed[0].to_value, "Done");
        assert!(observed[0].origin.is_none());
        let db = rusqlite::Connection::open(devices.desks.directory.path().join("Laptop")).unwrap();
        let fixture_time = |time: String, status| {
            db.execute(
                "UPDATE ticket_history SET timestamp = ?1 WHERE ticket_id = ?2 AND to_value = ?3",
                (&time, &ticket.id, status),
            )
            .unwrap();
            db.execute(
                "UPDATE record_origins SET created_at = ?1 WHERE ticket_id = ?2 AND to_status = ?3",
                (&time, &ticket.id, status),
            )
            .unwrap();
        };
        fixture_time(clock.to_rfc3339(), "Done");
        let tomorrow = day.succ_opt().unwrap();
        let past = receiver.today_past(tomorrow, 0, 10).unwrap();
        assert_eq!(past[0].completed_tickets[0].reference, ticket.reference);
        if next_day {
            receiver
                .today_day(clock + chrono::TimeDelta::days(1))
                .unwrap();
        }
        receiver
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    status: Some(Status::Todo),
                    ..Default::default()
                },
            )
            .unwrap();
        let reopen =
            (clock - chrono::TimeDelta::hours(1)) + chrono::TimeDelta::days(i64::from(next_day));
        fixture_time(reopen.to_rfc3339(), "Todo");
        let past = receiver
            .today_past(tomorrow.succ_opt().unwrap(), 0, 10)
            .unwrap();
        assert_eq!(past.len(), usize::from(next_day), "{past:?}");
        if next_day {
            assert_eq!(past[0].day, day);
            assert_eq!(past[0].completed_tickets[0].reference, ticket.reference);
        }
    }
}

#[test]
fn past_keeps_the_completed_day_for_an_unlisted_ticket_reopened_later() {
    use chrono::Local;
    use ticketd_core::{Status, TicketPatch};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("work.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let ticket = workspace.create_ticket("Publish the article").unwrap();
    let today = workspace.today_day(Local::now()).unwrap();
    let yesterday = today.pred_opt().unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
    let completed_at = yesterday
        .and_hms_opt(14, 0, 0)
        .unwrap()
        .and_local_timezone(Local)
        .single()
        .unwrap()
        .to_rfc3339();
    let fixture = rusqlite::Connection::open(&path).unwrap();
    fixture
        .execute(
            "UPDATE ticket_history SET timestamp = ?1 WHERE ticket_id = ?2 AND to_value = 'Done'",
            (&completed_at, &ticket.id),
        )
        .unwrap();
    fixture
        .execute(
            "UPDATE record_origins SET today_day = ?1 WHERE ticket_id = ?2 AND to_status = 'Done'",
            (yesterday.to_string(), &ticket.id),
        )
        .unwrap();
    drop(fixture);
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::Todo),
                ..Default::default()
            },
        )
        .unwrap();
    let older = yesterday.pred_opt().unwrap();
    let added = change(
        &mut workspace,
        "old",
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "Write the caption".into(),
            },
            note: None,
            day: Some(TodayBucket::Date(older)),
            tomorrow: false,
        },
    );
    change(
        &mut workspace,
        "tick old",
        TodayAction::Done {
            row: added.todo.id,
            day: Some(TodayBucket::Date(older)),
            undo: false,
        },
    );
    let past = workspace.today_past(today, 0, 1).unwrap();
    assert_eq!(past.len(), 1);
    let second = workspace.today_past(today, 1, 1).unwrap();
    assert_eq!(second[0].day, older);
    assert_eq!(second[0].rows[0].source.title, "Write the caption");
    assert_eq!(past[0].day, yesterday);
    assert!(past[0].rows.is_empty());
    assert_eq!(past[0].completed_tickets[0].reference, ticket.reference);
}

#[test]
fn today_joins_same_day_reminders_and_moves_or_restores_both_in_one_request() {
    use ticketd_core::today::TodayReminderChange;

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace
        .create_ticket("Follow up with the printer")
        .unwrap();
    let now = chrono::Utc
        .with_ymd_and_hms(2026, 12, 29, 12, 0, 0)
        .unwrap();
    let old = "2026-12-29T09:00:00Z";
    let new = "2026-12-30T09:00:00Z";
    workspace
        .set_reminder(&ticket.reference, Some(old))
        .unwrap();
    let day = date("2026-12-29");
    let tomorrow = date("2026-12-30");
    let todo = change(
        &mut workspace,
        "add",
        TodayAction::Add {
            target: TodayTarget::ticket(ticket.id),
            day: Some(day),
            note: None,
            tomorrow: false,
        },
    );
    let rows = workspace.today_desktop_rows(day, true, now).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].todo.id, todo.todo.id);
    assert!(
        rows[0]
            .reminder
            .as_ref()
            .is_some_and(|r| r.due && !r.standalone)
    );

    let move_todo = |bucket| TodayAction::Change {
        row: todo.todo.id.clone(),
        words: None,
        note: None,
        day: Some(bucket),
        tomorrow: false,
        before: None,
        after: None,
    };
    let change_reminder =
        |expected: &str, due_at: Option<&str>, action| WriteRequest::TodayChangeReminder {
            change: TodayReminderChange {
                reference: ticket.reference.clone(),
                expected: Some(expected.into()),
                due_at: due_at.map(str::to_owned),
                tick_joined: false,
            },
            action: Some(action),
        };
    assert!(
        workspace
            .write(
                Some("stale"),
                change_reminder(new, Some(new), move_todo(tomorrow))
            )
            .is_err()
    );
    assert_eq!(workspace.today_list(day).unwrap().len(), 1);
    workspace
        .write(
            Some("move"),
            change_reminder(old, Some(new), move_todo(tomorrow)),
        )
        .unwrap();
    let rows = workspace.today_desktop_rows(tomorrow, false, now).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(
        rows[0]
            .reminder
            .as_ref()
            .is_some_and(|r| !r.due && !r.standalone)
    );
    assert_eq!(
        workspace.show_ticket(&ticket.reference).unwrap().status,
        ticket.status
    );

    workspace
        .write(
            Some("undo-move"),
            change_reminder(
                new,
                Some(old),
                TodayAction::Undo {
                    request_id: "move".into(),
                },
            ),
        )
        .unwrap();
    assert_eq!(workspace.today_list(day).unwrap().len(), 1);
    assert_eq!(
        workspace.reminder(&ticket.reference).unwrap().as_deref(),
        Some(old)
    );
    workspace.dismiss_reminder(&ticket.reference).unwrap();
    let rows = workspace.today_desktop_rows(day, true, now).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].reminder.is_none());
}

#[test]
fn inbox_reminder_dismissal_checks_the_current_join_and_undoes_both_changes() {
    use chrono::{Local, SecondsFormat, TimeDelta};
    use ticketd_core::today::TodayReminderChange;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut inbox = Workspace::open(&path).unwrap();
    let ticket = inbox.create_ticket("Follow up with the printer").unwrap();
    let now = Local::now();
    let due = (now - TimeDelta::days(2)).to_rfc3339_opts(SecondsFormat::Millis, true);
    let reminder_day = inbox.today_day(now - TimeDelta::days(2)).unwrap();
    let today = inbox.today_day(now).unwrap();
    let reminder_bucket = TodayBucket::Date(reminder_day);
    inbox.set_reminder(&ticket.reference, Some(&due)).unwrap();
    let todo = change(
        &mut inbox,
        "added",
        TodayAction::Add {
            target: TodayTarget::ticket(&ticket.id),
            day: Some(reminder_bucket),
            note: None,
            tomorrow: false,
        },
    )
    .todo;
    let joined = inbox
        .today_desktop_rows(TodayBucket::Date(today), true, now)
        .unwrap();
    assert_eq!(joined.len(), 1);
    assert_eq!(joined[0].todo.id, todo.id);
    assert!(!joined[0].reminder.as_ref().unwrap().standalone);

    let mut other = Workspace::open_existing(&path).unwrap();
    let move_todo = |day| TodayAction::Change {
        row: todo.id.clone(),
        words: None,
        note: None,
        day: Some(day),
        tomorrow: false,
        before: None,
        after: None,
    };
    let reminder_write = |expected: Option<&str>, due_at: Option<&str>, tick_joined, action| {
        WriteRequest::TodayChangeReminder {
            change: TodayReminderChange {
                reference: ticket.reference.clone(),
                expected: expected.map(str::to_owned),
                due_at: due_at.map(str::to_owned),
                tick_joined,
            },
            action,
        }
    };
    let stored_due = inbox.reminder(&ticket.reference).unwrap().unwrap();
    change(&mut other, "moved-away", move_todo(TodayBucket::Later));
    assert!(matches!(
        inbox
            .write(
                Some("dismiss-detached"),
                reminder_write(Some(&stored_due), None, true, None)
            )
            .unwrap(),
        WriteResult::TodayReminder(None)
    ));
    assert_eq!(inbox.reminder(&ticket.reference).unwrap(), None);
    assert_eq!(inbox.today_list(TodayBucket::Later).unwrap().len(), 1);
    assert!(inbox.today_list_through(today).unwrap().is_empty());
    inbox
        .write(
            Some("undo-detached"),
            reminder_write(None, Some(&stored_due), false, None),
        )
        .unwrap();
    change(&mut other, "moved-back", move_todo(reminder_bucket));
    let dismiss = || reminder_write(Some(&stored_due), None, true, None);
    for _ in 0..2 {
        let WriteResult::TodayReminder(Some(result)) =
            inbox.write(Some("dismiss-joined"), dismiss()).unwrap()
        else {
            panic!("expected to tick the joined to-do");
        };
        let tick = result.tick.unwrap();
        assert_eq!(tick.todo_id, todo.id);
        assert_eq!(tick.day, today);
        assert!(tick.done);
        assert_eq!(inbox.reminder(&ticket.reference).unwrap(), None);
    }
    inbox
        .write(
            Some("undo-joined"),
            reminder_write(
                None,
                Some(&stored_due),
                false,
                Some(TodayAction::Undo {
                    request_id: "dismiss-joined".into(),
                }),
            ),
        )
        .unwrap();
    let restored = inbox
        .today_desktop_rows(TodayBucket::Date(today), true, now)
        .unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].todo.id, todo.id);
    assert!(!restored[0].tick.as_ref().is_some_and(|tick| tick.done));
    assert!(!restored[0].reminder.as_ref().unwrap().standalone);
}

#[test]
fn upcoming_includes_only_enabled_weekly_automations_on_their_today_day() {
    use ticketd_core::{
        AutomationDefinition, NotifyTarget, Schedule, Step, StepAction, Trigger, Weekday,
    };

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let create = |workspace: &mut Workspace, name: &str, schedule| {
        workspace
            .create_automation(AutomationDefinition {
                name: name.into(),
                trigger: Some(Trigger::Schedule { schedule }),
                conditions: vec![],
                steps: vec![Step {
                    id: "notify".into(),
                    action: StepAction::Notify {
                        text: "Remember to file the notes".into(),
                        opens: NotifyTarget::Run,
                        on_failure: None,
                    },
                }],
            })
            .unwrap()
    };
    let weekly = || Schedule::Weekly {
        time: "02:00".into(),
        weekdays: vec![Weekday::Thu],
    };
    let on = create(&mut workspace, "Weekly", weekly());
    create(&mut workspace, "Off", weekly());
    let repeating = create(
        &mut workspace,
        "Repeating",
        Schedule::EveryHours { hours: 4 },
    );
    workspace.set_automation_enabled(&on.id, true).unwrap();
    workspace
        .set_automation_enabled(&repeating.id, true)
        .unwrap();
    let upcoming = workspace
        .today_upcoming(
            "2026-12-29".parse().unwrap(),
            chrono::Utc
                .with_ymd_and_hms(2026, 12, 29, 12, 0, 0)
                .unwrap(),
        )
        .unwrap();
    assert_eq!(upcoming[0].bucket, date("2026-12-30"));
    let runs = upcoming
        .iter()
        .flat_map(|group| &group.runs)
        .collect::<Vec<_>>();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].id, on.id);
    assert_eq!(upcoming[0].runs[0].time.to_string(), "02:00:00");
}

#[test]
fn planning_reuses_one_chat_and_only_publishes_finished_suggestions() {
    use ticketd_core::NewChat;
    use ticketd_core::today::PlanningHelper;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("planning.sqlite3");
    let mut ws = Workspace::open(&path).unwrap();
    let observing = Workspace::open(&path).unwrap();
    let day = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
    let helper = PlanningHelper::App { id: "codex".into() };
    let new = NewChat {
        title: Some("Plan for Tuesday".into()),
        harness: "codex".into(),
        execution_folder: dir.path().to_string_lossy().into_owned(),
        folder_managed: false,
        links: Vec::new(),
    };
    let chat = ws.planning_chat(day, &helper, new.clone()).unwrap();
    assert!(ws.is_today_planning_chat(&chat.id).unwrap());
    assert_eq!(ws.planning_chat(day, &helper, new).unwrap().id, chat.id);

    let idle = observing.change_token().unwrap();
    let claim = ws.begin_planning_turn(&chat.id).unwrap();
    let working = observing.change_token().unwrap();
    assert!(working > idle);
    assert_eq!(
        observing.latest_planning_turn(day).unwrap().unwrap().state,
        "working"
    );
    assert!(
        ws.save_chat_input(None, &chat.id, "An ordinary send")
            .is_err()
    );
    assert!(
        ws.save_planning_prompt(&chat.id, "forged", "Wrong owner")
            .is_err()
    );
    ws.save_planning_prompt(&chat.id, &claim, "Suggest three things")
        .unwrap();
    for words in ["Call the printer", "Order paper", "Publish the schedule"] {
        ws.record_day_suggestion(&chat.id, &claim, words, "We need it today", None)
            .unwrap();
    }
    assert!(
        ws.record_day_suggestion(&chat.id, &claim, "Fourth item", "No room", None)
            .is_err()
    );
    assert!(ws.day_suggestions(day).unwrap().is_empty());
    ws.finish_planning_turn(&claim, "finished").unwrap();
    assert!(observing.change_token().unwrap() > working);
    let suggestions = observing.day_suggestions(day).unwrap();
    assert_eq!(suggestions.len(), 3);
    assert_eq!(suggestions[0].title, "Call the printer");
    ws.decide_day_suggestion(&suggestions[0].id, false).unwrap();

    let next = ws.begin_planning_turn(&chat.id).unwrap();
    assert!(!ws.planning_has_claim(&chat.id, &claim).unwrap());
    assert!(
        ws.record_day_suggestion(&chat.id, &next, "Call the printer", "Already skipped", None)
            .is_err()
    );
    ws.record_day_suggestion(&chat.id, &next, "Buy ink", "We are out", None)
        .unwrap();
    ws.finish_planning_turn(&next, "stopped").unwrap();
    assert_eq!(ws.day_suggestions(day).unwrap().len(), 2);
    assert!(
        ws.day_suggestions(day.succ_opt().unwrap())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_planning_turn_sends_its_own_message_and_no_other() {
    use ticketd_core::{NewChat, today::PlanningHelper};

    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("planning.sqlite3")).unwrap();
    let chat = ws
        .planning_chat(
            NaiveDate::from_ymd_opt(2026, 12, 29).unwrap(),
            &PlanningHelper::App { id: "codex".into() },
            NewChat {
                title: Some("Plan for Tuesday".into()),
                harness: "codex".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    let first = ws.begin_planning_turn(&chat).unwrap();
    let missed = ws
        .save_planning_prompt(&chat, &first, "Suggest three things")
        .unwrap();
    ws.finish_planning_turn(&first, "stopped").unwrap();
    assert_eq!(
        ws.record_automation_chat_submission(&chat, &first, &missed.id, "late")
            .unwrap(),
        None,
        "a Turn that is over sends nothing"
    );

    let second = ws.begin_planning_turn(&chat).unwrap();
    let prompt = ws
        .save_planning_prompt(&chat, &second, "Suggest two things")
        .unwrap();
    assert!(
        ws.record_automation_chat_submission(&chat, &second, &missed.id, "other")
            .is_err()
    );
    let sent = ws
        .record_automation_chat_submission(&chat, &second, &prompt.id, "own")
        .unwrap()
        .unwrap();
    assert_eq!((sent.id, sent.attempts.len()), (prompt.id, 1));
}

#[test]
fn weekday_suggestions_are_opt_in_and_consider_the_whole_day() {
    use ticketd_core::today::{PlanningHelper, PlanningSettings};
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("planning.sqlite3")).unwrap();
    let at = |date, hour| {
        chrono::Utc
            .with_ymd_and_hms(2026, 12, date, hour, 0, 0)
            .unwrap()
    };
    assert!(!ws.planning_weekday_due(at(29, 8)).unwrap());
    ws.set_planning_settings(&PlanningSettings {
        weekday: true,
        ..PlanningSettings::default()
    })
    .unwrap();
    assert!(!ws.planning_weekday_due(at(29, 7)).unwrap());
    assert!(ws.planning_weekday_due(at(29, 8)).unwrap());
    let chat = ws
        .planning_chat(
            at(29, 8).date_naive(),
            &PlanningHelper::App { id: "codex".into() },
            ticketd_core::NewChat {
                title: Some("Plan for Tuesday".into()),
                harness: "codex".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    ws.begin_planning_turn(&chat.id).unwrap();
    assert!(!ws.planning_weekday_due(at(29, 10)).unwrap());
    ws.recover_planning_turns().unwrap();
    assert_eq!(
        ws.latest_planning_turn(at(29, 8).date_naive())
            .unwrap()
            .unwrap()
            .state,
        "interrupted"
    );
    assert!(ws.planning_weekday_due(at(30, 8)).unwrap());
}

#[test]
fn one_planning_undo_restores_unchanged_rows_and_preserves_later_edits() {
    use ticketd_core::{NewChat, today::PlanningHelper};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("undo.sqlite3");
    let mut human = Workspace::open(&path).unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
    let bucket = TodayBucket::Date(day);
    let add = |who: &mut Workspace, id: &str, words: &str| {
        change(
            who,
            id,
            TodayAction::Add {
                target: TodayTarget::Text {
                    words: words.into(),
                },
                note: None,
                day: Some(bucket),
                tomorrow: false,
            },
        )
        .todo
        .id
    };
    let edit = |who: &mut Workspace, request: &str, row: &str, words: &str| {
        change(
            who,
            request,
            TodayAction::Change {
                row: row.into(),
                words: Some(words.into()),
                note: None,
                day: None,
                tomorrow: false,
                before: None,
                after: None,
            },
        )
    };
    let first = add(&mut human, "first", "Call the printer");
    let second = add(&mut human, "second", "Review the layout");
    let chat = human
        .planning_chat(
            day,
            &PlanningHelper::App { id: "codex".into() },
            NewChat {
                title: Some("Plan today".into()),
                harness: "codex".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let suggestion = human.begin_planning_turn(&chat.id).unwrap();
    human
        .record_day_suggestion(
            &chat.id,
            &suggestion,
            "Try ink",
            "The old tin is empty",
            None,
        )
        .unwrap();
    human.finish_planning_turn(&suggestion, "finished").unwrap();
    let mut agent = Workspace::open(&path).unwrap();
    let claim = human
        .begin_planning_message(&chat.id, "Make both shorter", true)
        .unwrap();
    agent.act_for_planning_turn(&chat.id, &claim).unwrap();
    edit(&mut agent, "agent-a", &first, "Call");
    edit(&mut agent, "agent-b", &first, "Printer");
    edit(&mut agent, "agent-c", &second, "Layout");
    agent
        .record_day_suggestion(
            &chat.id,
            &claim,
            "Check the proof",
            "The printer sent it",
            None,
        )
        .unwrap();
    human.finish_planning_turn(&claim, "finished").unwrap();
    assert_eq!(
        human.day_suggestions(day).unwrap()[0].title,
        "Check the proof"
    );
    edit(
        &mut human,
        "human-edit",
        &second,
        "Review pages two and three",
    );
    let result = human.undo_planning_changes(&chat.id, &claim).unwrap();
    assert_eq!((result.restored, result.skipped), (1, 1));
    let rows = human.today_list(bucket).unwrap();
    assert_eq!(rows[0].source.title, "Call the printer");
    assert_eq!(rows[1].source.title, "Review pages two and three");
    assert_eq!(
        human
            .undo_planning_changes(&chat.id, &claim)
            .unwrap()
            .restored,
        0
    );
}

#[test]
fn planning_authority_requires_unique_names_and_respects_explicit_ids() {
    use ticketd_core::today::{PlanningAction, PlanningHelper};
    use ticketd_core::{AgentChanges, ChatInteractionKind, ChatObservation, ChatOwner, NewChat};
    use uuid::Uuid;

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("planning-aliases.sqlite3")).unwrap();
    let day = workspace.today_planning_day().unwrap();
    let new_chat = |title: &str| NewChat {
        title: Some(title.into()),
        harness: "codex".into(),
        execution_folder: dir.path().to_string_lossy().into_owned(),
        folder_managed: false,
        links: Vec::new(),
    };
    let planner = workspace
        .planning_chat(
            day,
            &PlanningHelper::App { id: "codex".into() },
            new_chat("Today"),
        )
        .unwrap();
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Codex".into()),
            handle: Some("cabinet-maker".into()),
            ..Default::default()
        })
        .unwrap()
        .agent;
    workspace
        .create_agent(AgentChanges {
            name: Some("Codex".into()),
            handle: Some("front-end".into()),
            ..Default::default()
        })
        .unwrap();
    let mut rows = Vec::new();
    for request in ["notes-first", "notes-second"] {
        let row = change(
            &mut workspace,
            request,
            TodayAction::Add {
                target: TodayTarget::Text {
                    words: "Read the notes".into(),
                },
                note: None,
                day: Some(TodayBucket::Date(day)),
                tomorrow: false,
            },
        );
        rows.push(row.todo.id);
    }
    assert_ne!(rows[0], rows[1]);

    for message in [
        format!("Give Read the notes to {}", agent.id),
        format!("Give {} to Codex", rows[0]),
    ] {
        let claim = workspace
            .begin_planning_message(&planner.id, &message, true)
            .unwrap();
        assert!(
            !workspace
                .request_planning_give(
                    &planner.id,
                    Some(&claim),
                    Uuid::new_v4(),
                    &rows[0],
                    &agent.id
                )
                .unwrap()
        );
        assert!(
            workspace
                .take_planning_action(&planner.id, &claim)
                .unwrap()
                .is_none()
        );
        workspace.finish_planning_turn(&claim, "finished").unwrap();
    }

    let message = format!("PLEASE give {} to {}", rows[0], agent.id);
    let claim = workspace
        .begin_planning_message(&planner.id, &message, true)
        .unwrap();
    assert!(
        !workspace
            .request_planning_give(
                &planner.id,
                Some(&claim),
                Uuid::new_v4(),
                &rows[1],
                &agent.id
            )
            .unwrap()
    );
    assert!(
        workspace
            .request_planning_give(
                &planner.id,
                Some(&claim),
                Uuid::new_v4(),
                &rows[0],
                &agent.id
            )
            .unwrap()
    );
    let (_, action) = workspace
        .take_planning_action(&planner.id, &claim)
        .unwrap()
        .unwrap();
    assert!(
        matches!(action, PlanningAction::Give { row, to: PlanningHelper::Agent { id }, .. } if row == rows[0] && id == agent.id)
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();

    let message = format!("Give {} to app:codex", rows[0]);
    let claim = workspace
        .begin_planning_message(&planner.id, &message, true)
        .unwrap();
    assert!(
        workspace
            .request_planning_give(&planner.id, Some(&claim), Uuid::new_v4(), &rows[0], "codex")
            .unwrap()
    );
    assert!(matches!(
        workspace.take_planning_action(&planner.id, &claim).unwrap(),
        Some((_, PlanningAction::Give { to: PlanningHelper::App { id }, .. })) if id == "codex"
    ));
    workspace.finish_planning_turn(&claim, "finished").unwrap();

    for question in ["first-question", "second-question"] {
        let worker = workspace
            .create_chat(None, new_chat("Cabinet maker"))
            .unwrap();
        workspace
            .record_chat_observations(
                &worker.id,
                vec![ChatObservation::InteractionRequested {
                    interaction_id: question.into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::Question,
                    native_request_id: None,
                    prompt: "Which finish?".into(),
                    reason: None,
                    tool_id: None,
                }],
            )
            .unwrap();
    }
    let claim = workspace
        .begin_planning_message(&planner.id, "Answer Cabinet maker: Oak", true)
        .unwrap();
    assert!(
        workspace
            .request_planning_answer(&planner.id, &claim, Uuid::new_v4(), "first-question", "Oak")
            .is_err()
    );
    assert!(
        workspace
            .take_planning_action(&planner.id, &claim)
            .unwrap()
            .is_none()
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();

    let claim = workspace
        .begin_planning_message(&planner.id, "Answer second-question: Oak", true)
        .unwrap();
    assert!(
        workspace
            .request_planning_answer(&planner.id, &claim, Uuid::new_v4(), "first-question", "Oak")
            .is_err()
    );
    workspace
        .request_planning_answer(
            &planner.id,
            &claim,
            Uuid::new_v4(),
            "second-question",
            "Oak",
        )
        .unwrap();
    let (_, action) = workspace
        .take_planning_action(&planner.id, &claim)
        .unwrap()
        .unwrap();
    assert!(
        matches!(action, PlanningAction::Answer { question, text, .. } if question == "second-question" && text == "Oak")
    );
}

#[test]
fn skipping_a_chat_suggestion_suppresses_edits_for_the_rest_of_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("suggestions.sqlite3");
    let mut ws = Workspace::open(&path).unwrap();
    let observing = Workspace::open(&path).unwrap();
    let chat = ws
        .create_chat(
            None,
            ticketd_core::NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let day = ws.today_planning_day().unwrap();
    let todo = change(
        &mut ws,
        "add",
        TodayAction::Add {
            target: TodayTarget::Text {
                words: "Call the printer".into(),
            },
            note: None,
            day: None,
            tomorrow: false,
        },
    )
    .todo;
    let first = uuid::Uuid::new_v4();
    let before = observing.change_token().unwrap();
    ws.request_planning_give(&chat.id, None, first, &todo.id, "codex")
        .unwrap();
    assert!(observing.change_token().unwrap() > before);
    assert_eq!(
        observing.day_suggestions(day).unwrap()[0].id,
        first.to_string()
    );
    ws.decide_day_suggestion(&first.to_string(), false).unwrap();
    let edited = change(
        &mut ws,
        "edit",
        TodayAction::Change {
            row: todo.id.clone(),
            words: None,
            note: Some("Explain the edits".into()),
            day: None,
            tomorrow: false,
            before: None,
            after: None,
        },
    )
    .todo;
    ws.request_planning_give(&chat.id, None, uuid::Uuid::new_v4(), &todo.id, "codex")
        .unwrap();
    assert!(ws.day_suggestions(day).unwrap().is_empty());
    assert!(
        ws.check_today_start(
            first,
            &todo.id,
            &ticketd_core::today::PlanningHelper::App { id: "codex".into() },
            Some(&edited.revision),
            None,
            None,
        )
        .is_err()
    );
}
