use ticketd_core::{
    CHAT_CHANGE_TAIL, CHAT_EFFECTIVE_SETTINGS_LIMIT, CHAT_NOTICE_LIMIT, CHAT_RESET_TIME_MAX,
    CHAT_TOOL_OUTPUT_LIMIT, Chat, ChatCatchUp, ChatDelivery, ChatDeliveryDecision, ChatInputChange,
    ChatInputStanding, ChatInteractionKind, ChatInteractionState, ChatItem, ChatLink, ChatLinkKind,
    ChatLinkScope, ChatLinkTarget, ChatLinkedRecord, ChatListFilter, ChatMessage, ChatObservation,
    ChatOwner, ChatQueueEdit, ChatRecord, ChatSessionOrigin, ChatSubAgent,
    ChatSubAgentInputOutcome, ChatSubAgentRun, ChatSubAgentState, ChatSubAgentStopper,
    ChatSubmissionIntent, ChatToolState, ChatTurnState, CliChatLinkResult, CliChatLinksResult,
    Error, NewChat, Status, TicketPatch, TicketWorkAction, TicketWorkState, Workspace,
};

/// A Workspace file as format `version` left it, holding one Chat (`chat-1`) with one
/// turn (`turn-1`, position 1) in `state`. Rows are seeded with SQL valid at that version,
/// so each column the test cares about is one the version already had.
#[allow(clippy::unwrap_used)] // Setup that fails fails the test.
fn old_chat_workspace(path: &std::path::Path, version: i64, state: &str) {
    ticketd_core::create_workspace_at_format_version(path, version).unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute(
        "INSERT INTO chats (id, harness, execution_folder) VALUES ('chat-1', 'claude-code', '/work/app')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO chat_turns (id, chat_id, position, state) VALUES ('turn-1', 'chat-1', 1, ?1)",
        [state],
    )
    .unwrap();
}

fn new_chat() -> NewChat {
    NewChat {
        title: None,
        harness: "claude-code".into(),
        execution_folder: "/work/app".into(),
        folder_managed: false,
        links: Vec::new(),
    }
}

#[test]
fn deliberate_preview_can_read_an_outside_file_that_passive_routes_refuse() {
    use std::path::Path;
    use ticketd_core::ChatLocalFilePreview;

    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("work");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("stall.ts"), "const answer = 42;").unwrap();
    std::fs::write(folder.join("chart.svg"), "<svg><path/></svg>").unwrap();
    std::fs::write(directory.path().join("private.txt"), "outside").unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                execution_folder: folder.to_string_lossy().into_owned(),
                ..new_chat()
            },
        )
        .unwrap();

    let scratch = directory.path().join("private.txt");
    assert_eq!(
        ticketd_core::preview_clicked_chat_file(&folder, &scratch, |_| {
            panic!("an ordinary local file needs no consent")
        })
        .unwrap(),
        Some(ChatLocalFilePreview::Text {
            text: "outside".into()
        })
    );
    assert!(!workspace.chat_has_local_file(&chat.id, &scratch).unwrap());
    assert!(workspace.chat_read_local_image(&chat.id, &scratch).is_err());
    assert!(
        workspace
            .chat_preview_local_file(&chat.id, &scratch)
            .is_err()
    );

    assert_eq!(
        workspace
            .chat_preview_local_file(&chat.id, Path::new("stall.ts"))
            .unwrap(),
        ChatLocalFilePreview::Text {
            text: "const answer = 42;".into()
        }
    );
    assert_eq!(
        workspace
            .chat_preview_local_file(&chat.id, Path::new("chart.svg"))
            .unwrap(),
        ChatLocalFilePreview::Svg {
            text: "<svg><path/></svg>".into()
        }
    );
    assert!(
        workspace
            .chat_has_local_file(&chat.id, Path::new("stall.ts"))
            .unwrap()
    );
    std::fs::remove_file(folder.join("stall.ts")).unwrap();
    assert!(
        !workspace
            .chat_has_local_file(&chat.id, Path::new("stall.ts"))
            .unwrap()
    );
    for denied in [
        "../private.txt",
        "missing.txt",
        ".",
        "//other/share/file.txt",
    ] {
        assert!(
            workspace
                .chat_preview_local_file(&chat.id, Path::new(denied))
                .is_err()
        );
    }
    #[cfg(windows)]
    for denied in [
        "NUL.txt",
        "stall.ts:AlternateStream",
        r"\\.\C:\stall.ts",
        r"\\?\UNC\other\share\file.txt",
    ] {
        assert!(
            !workspace
                .chat_has_local_file(&chat.id, Path::new(denied))
                .unwrap()
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            directory.path().join("private.txt"),
            folder.join("link.txt"),
        )
        .unwrap();
        assert!(
            !workspace
                .chat_has_local_file(&chat.id, Path::new("link.txt"))
                .unwrap()
        );
    }
}

#[test]
fn an_external_chat_open_keeps_the_checked_file_and_rejects_a_replacement() {
    use std::path::Path;
    use ticketd_core::checked_chat_file;

    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("file.txt");
    std::fs::write(&path, "original").unwrap();
    let file = checked_chat_file(&folder, Path::new("file.txt")).unwrap();
    file.revalidate().unwrap();
    let rename = std::fs::rename(&path, directory.path().join("previous.txt"));
    #[cfg(unix)]
    {
        rename.unwrap();
        std::fs::write(&path, "replacement").unwrap();
        assert!(file.revalidate().is_err());
    }
    #[cfg(windows)]
    {
        assert!(
            rename.is_err(),
            "Windows must keep the verified path in place during dispatch."
        );
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), "original");
        assert!(std::fs::rename(&folder, directory.path().join("moved")).is_err());
        drop(file);
        std::fs::rename(&folder, directory.path().join("moved")).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_chat_folder_on_a_separately_mounted_local_filesystem_can_preview_files() {
    use std::path::Path;
    use ticketd_core::ChatLocalFilePreview;
    let directory = tempfile::tempdir_in("/dev/shm").unwrap();
    let path = directory.path().join("file.txt");
    std::fs::write(&path, "from the local tmpfs").unwrap();
    let mut workspace = Workspace::open(directory.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                execution_folder: directory.path().to_string_lossy().into_owned(),
                ..new_chat()
            },
        )
        .unwrap();
    assert_eq!(
        workspace
            .chat_preview_local_file(&chat.id, Path::new("file.txt"))
            .unwrap(),
        ChatLocalFilePreview::Text {
            text: "from the local tmpfs".into()
        }
    );
}

// Clippy only exempts #[test] functions from the unwrap lint, not their helpers.
#[allow(clippy::unwrap_used)]
fn workspace_with_chat(dir: &tempfile::TempDir) -> (Workspace, Chat) {
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    (workspace, chat)
}

/// Saves one input and takes it through a possible submission into an active turn.
#[allow(clippy::unwrap_used)]
fn start_turn(workspace: &mut Workspace, chat: &Chat, text: &str, turn: &str) -> ChatMessage {
    let input = workspace.save_chat_input(None, &chat.id, text).unwrap();
    let attempt = format!("attempt-{turn}");
    workspace
        .record_chat_submission(&chat.id, &input.id, &attempt, ChatSubmissionIntent::NewTurn)
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::SubmissionAcknowledged {
                    attempt_id: attempt.clone(),
                },
                ChatObservation::TurnStarted {
                    turn_id: turn.into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: attempt,
                    turn_id: turn.into(),
                },
            ],
        )
        .unwrap();
    input
}

#[allow(clippy::unwrap_used)]
fn message(workspace: &Workspace, chat: &Chat, id: &str) -> ChatMessage {
    workspace
        .chat_snapshot(&chat.id, 500)
        .unwrap()
        .items
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.id == id => Some(message),
            _ => None,
        })
        .unwrap()
}

#[test]
fn guarded_chat_input_and_queue_cannot_write_after_the_lock_deadline() {
    use std::time::{Duration, Instant};

    for resume in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut workspace, chat) = workspace_with_chat(&dir);
        if resume {
            workspace.save_chat_input(None, &chat.id, "Queued").unwrap();
            workspace.set_chat_queue_paused(&chat.id, true).unwrap();
        }
        let id = chat.id;
        let holder = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();

        let (ready, entered) = std::sync::mpsc::channel();
        let writer = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_millis(100);
            workspace.try_chat_write_before(Duration::from_secs(2), deadline, |workspace| {
                ready.send(deadline).unwrap();
                let check = |_: &Workspace| Ok(());
                if resume {
                    workspace.resume_chat_queue_checked(&id, || true, check)
                } else {
                    workspace
                        .save_chat_input_checked(None, &id, "Too late", &[], None, check)
                        .map(|_| ())
                }
            })
        });
        let deadline = entered.recv().unwrap();
        std::thread::sleep(
            deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(50),
        );
        holder.execute_batch("ROLLBACK").unwrap();

        let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let id = workspace
            .list_chats(ChatListFilter::Active)
            .unwrap()
            .remove(0)
            .id;
        let result = writer.join().unwrap();
        if resume {
            assert!(workspace.chat(&id).unwrap().queue_paused);
        } else {
            assert!(workspace.chat_queue(&id).unwrap().is_empty());
        }
        assert_eq!(
            result.unwrap_err().kind(),
            ticketd_core::FailureKind::WorkspaceLocked
        );
    }
}

#[test]
fn refreshing_an_unchanged_today_delegation_does_not_require_the_writer() {
    use ticketd_core::{
        WriteRequest, WriteResult,
        today::{TodayAction, TodayBucket, TodayTarget},
    };

    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let WriteResult::Today(added) = workspace
        .write(
            None,
            WriteRequest::Today {
                action: TodayAction::Add {
                    target: TodayTarget::Text {
                        words: "Check the receipts".into(),
                    },
                    note: None,
                    day: Some(TodayBucket::Later),
                    tomorrow: false,
                },
            },
        )
        .unwrap()
    else {
        unreachable!();
    };
    let row = added.todo.id;
    let request = uuid::Uuid::new_v4();
    workspace
        .save_today_chat_start(request, &row, "{}", &added.todo.revision)
        .unwrap();
    workspace.bind_today_chat_start(request, &chat.id).unwrap();
    workspace
        .record_today_delegation(request, &row, None, "Claude Code")
        .unwrap();
    start_turn(&mut workspace, &chat, "Check the receipts", "answer");
    assert!(
        workspace
            .pending_today_chat_rows()
            .unwrap()
            .contains_key(&chat.id)
    );
    assert!(workspace.confirm_today_delegation(&row, &chat.id).unwrap());
    assert!(workspace.pending_today_chat_rows().unwrap().is_empty());
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnEnded {
                turn_id: "answer".into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    assert!(
        workspace
            .settle_today_delegation(&row, &chat.id, Some("answer"), false)
            .unwrap()
    );
    let before = workspace.today_todo_for_start(&row).unwrap();
    assert!(before.delegation.as_ref().unwrap().answered);

    let holder = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(!workspace.confirm_today_delegation(&row, &chat.id).unwrap());
    assert!(
        !workspace
            .settle_today_delegation(&row, &chat.id, Some("answer"), false)
            .unwrap()
    );
    assert_eq!(workspace.today_todo_for_start(&row).unwrap(), before);
}

#[test]
fn confirming_a_removed_today_delegation_does_not_require_the_writer() {
    use ticketd_core::{
        WriteRequest, WriteResult,
        today::{TodayAction, TodayBucket, TodayTarget},
    };

    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let tomorrow = workspace
        .today_day(chrono::Local::now())
        .unwrap()
        .succ_opt()
        .unwrap();
    let bucket = TodayBucket::Date(tomorrow);
    let WriteResult::Today(added) = workspace
        .write(
            None,
            WriteRequest::Today {
                action: TodayAction::Add {
                    target: TodayTarget::Text {
                        words: "Check the receipts".into(),
                    },
                    note: None,
                    day: Some(bucket),
                    tomorrow: false,
                },
            },
        )
        .unwrap()
    else {
        unreachable!();
    };
    let row = added.todo.id;
    let request = uuid::Uuid::new_v4();
    workspace
        .save_today_chat_start(request, &row, "{}", &added.todo.revision)
        .unwrap();
    workspace.bind_today_chat_start(request, &chat.id).unwrap();
    workspace
        .record_today_delegation(request, &row, None, "Claude Code")
        .unwrap();
    assert!(
        workspace
            .pending_today_chat_rows()
            .unwrap()
            .contains_key(&chat.id)
    );
    workspace
        .write(
            None,
            WriteRequest::Today {
                action: TodayAction::Remove { row: row.clone() },
            },
        )
        .unwrap();

    let holder = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(!workspace.confirm_today_delegation(&row, &chat.id).unwrap());
    assert!(workspace.today_list(bucket).unwrap().is_empty());
}

#[test]
fn list_rows_keep_the_last_result_after_work_starts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let reported = workspace.create_ticket("Has a result").unwrap();
    let unreported = workspace.create_ticket("Only a start").unwrap();
    start_turn(&mut workspace, &chat, "Work on the list", "list");
    workspace.act_for_chat(&chat.id).unwrap();
    workspace
        .record_ticket_work(&reported.reference, TicketWorkAction::Start, "Start", None)
        .unwrap();
    let result = workspace
        .record_ticket_work(
            &reported.reference,
            TicketWorkAction::Finish,
            "Checked the earlier result",
            None,
        )
        .unwrap();
    for ticket in [&reported, &unreported] {
        workspace
            .record_ticket_work(&ticket.reference, TicketWorkAction::Start, "Resume", None)
            .unwrap();
    }

    let filter = ticketd_core::TicketFilter::default();
    let full = workspace.find_tickets_with_updates(&filter).unwrap();
    let rows = workspace.find_ticket_rows(&filter).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(full[0].ticket.reference, unreported.reference);
    assert_eq!(full[0].latest_update, None);
    assert_eq!(
        full[1].latest_update.as_ref().unwrap().activity_id,
        result.activity.id
    );
    for (row, full) in rows.iter().zip(full) {
        assert_eq!(row.reference, full.ticket.reference);
        assert_eq!(row.latest_update, full.latest_update, "{}", row.reference);
        let detail = workspace.show_ticket_with_update(&row.reference).unwrap();
        assert_eq!(detail.ticket, full.ticket);
        assert_eq!(detail.latest_update, row.latest_update);
    }
}

#[test]
fn review_keeps_the_recorded_result_during_concurrent_progress_in_the_same_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, implementer) = workspace_with_chat(&dir);
    let checker = host.create_chat(None, new_chat()).unwrap();
    let ticket = host.create_ticket("Keep the sign-in form open").unwrap();
    start_turn(&mut host, &implementer, "Fix sign-in", "implement");
    start_turn(&mut host, &checker, "Check sign-in", "check");

    let path = dir.path().join("workspace.sqlite3");
    let mut implementation = Workspace::open(&path).unwrap();
    implementation.act_for_chat(&implementer.id).unwrap();
    let mut verification = Workspace::open(&path).unwrap();
    verification.act_for_chat(&checker.id).unwrap();
    let reference = &ticket.reference;
    implementation
        .record_ticket_work(reference, TicketWorkAction::Start, "Fix the retry", None)
        .unwrap();
    verification
        .record_ticket_work(reference, TicketWorkAction::Start, "Run tests", None)
        .unwrap();
    let outcome = implementation
        .record_ticket_work(reference, TicketWorkAction::Finish, "Fixed retry", None)
        .unwrap();
    let update = verification
        .record_ticket_work(
            reference,
            TicketWorkAction::Progress,
            "Running Windows",
            None,
        )
        .unwrap();
    let patch = |status| TicketPatch {
        status: Some(status),
        ..Default::default()
    };
    host.change_ticket(reference, patch(Status::InReview))
        .unwrap();
    assert_eq!(
        host.latest_update(reference).unwrap().unwrap().activity_id,
        update.activity.id
    );
    let review_report = host.latest_review_report(reference).unwrap().unwrap();
    assert_eq!(review_report.activity_id, outcome.activity.id);
    assert_eq!(review_report.origin, outcome.activity.origin);

    host.change_ticket(reference, patch(Status::InProgress))
        .unwrap();
    let followup = verification
        .record_ticket_work(
            reference,
            TicketWorkAction::Progress,
            "Checking the new scenario",
            None,
        )
        .unwrap();
    host.change_ticket(reference, patch(Status::InReview))
        .unwrap();
    assert_eq!(
        host.latest_review_report(reference)
            .unwrap()
            .unwrap()
            .activity_id,
        followup.activity.id
    );

    let manual = host
        .add_activity(reference, "Verified the new scenario manually", None)
        .unwrap();
    assert_eq!(
        host.latest_review_report(reference)
            .unwrap()
            .unwrap()
            .activity_id,
        manual.id
    );
}

#[test]
fn work_can_finish_during_an_archived_chats_active_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let ticket = workspace.create_ticket("Check the changes").unwrap();
    start_turn(&mut workspace, &chat, "Run checks", "turn-1");
    workspace.act_for_chat(&chat.id).unwrap();
    workspace
        .record_ticket_work(
            &ticket.reference,
            TicketWorkAction::Start,
            "Run checks",
            None,
        )
        .unwrap();
    workspace.set_chat_archived(&chat.id, true).unwrap();
    workspace
        .record_ticket_work(
            &ticket.reference,
            TicketWorkAction::Progress,
            "Running",
            None,
        )
        .unwrap();
    workspace
        .record_ticket_work(&ticket.reference, TicketWorkAction::Finish, "Passed", None)
        .unwrap();
    assert_eq!(
        workspace.ticket_work_attempts(&ticket.reference).unwrap()[0].state,
        TicketWorkState::Finished
    );
}

#[test]
fn pickup_on_another_ticket_keeps_the_old_interruption_dismissible() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let first = workspace.create_ticket("Check sign-in").unwrap();
    let second = workspace.create_ticket("Check sign-out").unwrap();
    start_turn(&mut workspace, &chat, "Check sign-in", "turn-1");
    workspace.act_for_chat(&chat.id).unwrap();
    let attempt = workspace
        .record_ticket_work(
            &first.reference,
            TicketWorkAction::Start,
            "Check sign-in",
            None,
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnEnded {
                turn_id: "turn-1".into(),
                state: ChatTurnState::Failed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    start_turn(&mut workspace, &chat, "Check sign-out", "turn-2");
    workspace
        .record_ticket_work(
            &second.reference,
            TicketWorkAction::Start,
            "Check sign-out",
            None,
        )
        .unwrap();
    assert!(workspace.visible_ticket_work().unwrap().iter().any(|work| {
        work.id == attempt.attempt_id && work.state == TicketWorkState::Interrupted
    }));
    workspace.dismiss_ticket_work(&attempt.attempt_id).unwrap();
    assert_eq!(
        workspace.visible_ticket_work().unwrap()[0].ticket_id,
        second.id
    );
    assert_eq!(
        workspace.ticket_work_attempts(&first.reference).unwrap()[0].state,
        TicketWorkState::Dismissed
    );
}

#[test]
fn a_saved_input_replays_after_the_upload_limit_is_lowered() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let file =
        |data| ticketd_core::ChatAttachmentContent::from_data_url("note.txt", data, 100).unwrap();
    let original = [file("data:text/plain;base64,bm90ZQ==")];
    let different = [file("data:text/plain;base64,c3RvcA==")];
    let saved = workspace
        .save_chat_input_with_attachments(Some("save"), &chat.id, "Caption", &original)
        .unwrap();
    workspace.set_attachment_upload_limit(2).unwrap();
    assert_eq!(
        workspace
            .save_chat_input_with_attachments(Some("save"), &chat.id, "Caption", &original)
            .unwrap(),
        saved
    );
    assert!(matches!(
        workspace.save_chat_input_with_attachments(Some("save"), &chat.id, "Caption", &different),
        Err(Error::RequestConflict(_))
    ));
    assert!(matches!(
        workspace.save_chat_input_with_attachments(Some("new"), &chat.id, "Caption", &original),
        Err(Error::UploadLimit { limit: 2 })
    ));
    assert_eq!(workspace.chat_queue(&chat.id).unwrap(), [saved]);
}

#[test]
fn a_complete_backup_restores_the_exact_image_in_sent_chat_history() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let other = workspace.create_chat(None, new_chat()).unwrap();
    let image = ticketd_core::ChatAttachmentContent::from_image_data_url(
        "Screenshot.png",
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    )
    .unwrap();
    let sent = workspace
        .save_chat_input_with_attachments(None, &chat.id, "", std::slice::from_ref(&image))
        .unwrap();
    let attachment = &sent.attachments[0];
    workspace
        .record_chat_submission(
            &chat.id,
            &sent.id,
            "attempt-image",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::SubmissionAcknowledged {
                attempt_id: "attempt-image".into(),
            }],
        )
        .unwrap();
    assert!(workspace.attachments(50, 0).unwrap().is_empty());
    assert!(
        workspace
            .chat_attachment_content(&other.id, &attachment.id)
            .is_err()
    );

    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let target = dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(&target).unwrap();
    let restored_message = message(&restored, &chat, &sent.id);
    assert_eq!(restored_message.standing(), ChatInputStanding::Delivered);
    assert_eq!(restored_message.attachments, sent.attachments);
    assert_eq!(
        restored
            .chat_attachment_content(&chat.id, &attachment.id)
            .unwrap(),
        image
    );
}

#[test]
fn a_complete_backup_restores_the_exact_files_of_a_held_queue_edit() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let first = ticketd_core::ChatAttachmentContent::from_data_url(
        "sample.txt",
        "data:text/plain;base64,b3JpZ2luYWwgYnl0ZXMNCg==",
        100,
    )
    .unwrap();
    let second = ticketd_core::ChatAttachmentContent::from_data_url(
        "empty.bin",
        "data:application/octet-stream;base64,",
        100,
    )
    .unwrap();
    let queued = workspace
        .save_chat_input_with_attachments(None, &chat.id, "Use both", &[first, second])
        .unwrap();
    assert!(
        workspace
            .confirm_chat_queue_edit(&chat.id, &queued.id, "edit")
            .unwrap()
    );
    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    let target = dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(&target).unwrap();
    let queue = restored.chat_queue(&chat.id).unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].id, queued.id);
    let queued = &queue[0];
    assert!(queued.editing);
    assert!(queued.queued);
    assert_eq!(queued.text, "Use both");
    assert_eq!(queued.attachments.len(), 2);
    for (file, name, expected) in [
        (
            &queued.attachments[0],
            "sample.txt",
            b"original bytes\r\n".as_slice(),
        ),
        (&queued.attachments[1], "empty.bin", b"".as_slice()),
    ] {
        assert_eq!(file.name, name);
        let destination = dir.path().join(name);
        restored
            .export_chat_attachment(&chat.id, &file.id, &destination)
            .unwrap();
        assert_eq!(std::fs::read(destination).unwrap(), expected);
    }
}

#[test]
fn queued_edit_replacement_is_atomic_and_replays_after_its_originals_are_consumed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let file = ticketd_core::ChatAttachmentContent::from_data_url(
        "notes.txt",
        "data:text/plain;base64,c25hcHNob3Q=",
        100,
    )
    .unwrap();
    let original = workspace
        .save_chat_input_with_attachments(
            None,
            &chat.id,
            "Before editing",
            std::slice::from_ref(&file),
        )
        .unwrap();
    let other = workspace
        .save_chat_input(None, &chat.id, "Another message")
        .unwrap();
    let before_edit = workspace.chat_change_sequence().unwrap();
    assert!(
        workspace
            .confirm_chat_queue_edit(&chat.id, &original.id, "edit-one")
            .unwrap()
    );
    assert!(
        workspace
            .record_chat_queue_submission(
                &chat.id,
                &original.id,
                "send-held",
                ChatSubmissionIntent::NewTurn
            )
            .is_err()
    );

    let ChatCatchUp::Changes { changes, .. } =
        workspace.chat_changes(&chat.id, before_edit, 10).unwrap()
    else {
        panic!("expected queue edit changes");
    };
    assert!(changes.iter().any(|change| matches!(
        &change.record,
        ChatRecord::Item(ChatItem::Message(message)) if message.id == original.id && message.editing
    )));
    assert!(changes.iter().any(|change| matches!(
        &change.record,
        ChatRecord::Chat(updated) if updated.id == chat.id
    )));

    let replaces = vec![original.id.clone(), other.id.clone()];
    let edited = std::slice::from_ref(&file);
    assert!(
        workspace
            .save_chat_input_replacing(Some("save-edit"), &chat.id, "Edited", edited, &replaces)
            .is_err()
    );
    assert_eq!(workspace.chat_queue(&chat.id).unwrap().len(), 2);
    assert_eq!(
        workspace
            .chat_message_attachment_contents(&chat.id, &original.id)
            .unwrap()
            .as_slice(),
        edited
    );
    assert!(
        workspace
            .confirm_chat_queue_edit(&chat.id, &other.id, "edit-two")
            .unwrap()
    );

    workspace.set_attachment_upload_limit(1).unwrap();
    assert!(matches!(
        workspace.save_chat_input_replacing(
            Some("save-edit"),
            &chat.id,
            "Edited",
            edited,
            &replaces
        ),
        Err(Error::UploadLimit { limit: 1 })
    ));
    assert!(
        workspace
            .chat_queue(&chat.id)
            .unwrap()
            .iter()
            .all(|message| message.editing)
    );
    workspace.set_attachment_upload_limit(100).unwrap();

    let cursor = workspace.chat_snapshot(&chat.id, 10).unwrap().sequence;
    let receipt = workspace
        .save_chat_input_replacing(Some("save-edit"), &chat.id, "Edited", edited, &replaces)
        .unwrap();
    let saved = receipt.message.as_ref().unwrap();
    assert_eq!(
        workspace.chat_changes(&chat.id, cursor, 10).unwrap(),
        ChatCatchUp::Resync
    );
    let refreshed = workspace.chat_snapshot(&chat.id, 10).unwrap();
    assert!(matches!(
        workspace.chat_changes(&chat.id, refreshed.sequence, 10).unwrap(),
        ChatCatchUp::Changes { changes, .. } if changes.is_empty()
    ));
    assert_eq!(
        workspace.chat_queue(&chat.id).unwrap().as_slice(),
        std::slice::from_ref(saved)
    );
    assert!(!saved.editing);
    assert_eq!(
        workspace
            .chat_message_attachment_contents(&chat.id, &saved.id)
            .unwrap()
            .as_slice(),
        edited
    );
    assert!(
        workspace
            .chat_attachment_content(&chat.id, &original.attachments[0].id)
            .is_err()
    );

    workspace.set_attachment_upload_limit(1).unwrap();
    assert_eq!(
        workspace
            .save_chat_input_replacing(Some("save-edit"), &chat.id, "Edited", edited, &replaces)
            .unwrap(),
        receipt
    );
    assert_eq!(
        workspace
            .replay_chat_input_replacing("save-edit", &chat.id, "Edited", edited, &replaces)
            .unwrap(),
        Some(receipt)
    );
    assert!(matches!(
        workspace.replay_chat_input_replacing(
            "save-edit",
            &chat.id,
            "Edited",
            edited,
            &replaces[..1]
        ),
        Err(Error::RequestConflict(_))
    ));
}

#[test]
fn a_chat_links_to_several_records_without_belonging_to_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Outcome").unwrap();
    let other = workspace.create_ticket("Other outcome").unwrap();
    let document = workspace.create_document(Some("Notes"), "Body").unwrap();
    let folder = |name: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let first = workspace.create_project("App", &folder("app")).unwrap();
    let second = workspace.create_project("Site", &folder("site")).unwrap();
    let link = |kind, id: &str| ChatLink {
        kind,
        id: id.into(),
    };

    let projectless = workspace.create_chat(None, new_chat()).unwrap();
    assert!(projectless.links.is_empty());
    assert_eq!(projectless.native_session_id, None);

    let chat = workspace
        .create_chat(
            None,
            NewChat {
                folder_managed: true,
                links: vec![
                    link(ChatLinkKind::Project, &first.id),
                    link(ChatLinkKind::Project, &second.id),
                    link(ChatLinkKind::Ticket, &ticket.id),
                ],
                ..new_chat()
            },
        )
        .unwrap();
    workspace
        .set_chat_link(&chat.id, link(ChatLinkKind::Ticket, &other.id), true)
        .unwrap();
    let chat = workspace
        .set_chat_link(&chat.id, link(ChatLinkKind::Document, &document.id), true)
        .unwrap();
    assert_eq!(chat.links.len(), 5);
    assert!(chat.folder_managed);
    assert_eq!(chat.harness, "claude-code");

    let chat = workspace
        .set_chat_link(&chat.id, link(ChatLinkKind::Project, &second.id), false)
        .unwrap();
    assert_eq!(chat.links.len(), 4);
    assert!(matches!(
        workspace.set_chat_link(&chat.id, link(ChatLinkKind::Ticket, "missing"), true),
        Err(Error::NotFound(_))
    ));
    // Linked records are untouched and the ticket still has no project.
    assert_eq!(workspace.show_ticket(&ticket.reference).unwrap(), ticket);
    assert_eq!(workspace.list_projects().unwrap().len(), 2);
    assert_eq!(
        workspace.list_chats(ChatListFilter::Active).unwrap().len(),
        2
    );
}

#[test]
fn the_first_save_of_a_partial_legacy_edit_applies_its_links_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let original = workspace
        .save_chat_input(None, &chat.id, "Original")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &original.id, "hold")
        .unwrap();
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: workspace.create_ticket("Original context").unwrap().id,
    };
    workspace
        .add_chat_links(&chat.id, std::slice::from_ref(&link))
        .unwrap();
    let legacy_link_request = serde_json::json!({
        "operation": "chat_queue_edit_links",
        "chat_id": chat.id,
        "links": [["ticket", link.id]],
    })
    .to_string();
    let db = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    db.execute(
        "INSERT INTO request_outcomes (id, request, outcome) VALUES ('chat_queue_edit_links:edit', ?1, ?2)",
        [legacy_link_request, serde_json::to_string(&chat.id).unwrap()],
    ).unwrap();
    workspace
        .set_chat_link(&chat.id, link.clone(), false)
        .unwrap();

    let edit = ChatQueueEdit {
        replaces: vec![original.id],
        links: vec![link],
    };
    assert!(!workspace.chat_queue_edit_saved(&chat.id, "edit").unwrap());
    assert!(matches!(
        workspace.replay_chat_input_replacing("edit", &chat.id, "Edited", &[], &edit.replaces),
        Err(Error::RequestConflict(_))
    ));
    assert!(matches!(
        workspace.save_chat_input_replacing(Some("edit"), &chat.id, "Edited", &[], &edit.replaces),
        Err(Error::RequestConflict(_))
    ));
    assert!(workspace.chat_queue(&chat.id).unwrap()[0].editing);
    let (saved, linked) = workspace
        .save_chat_input_with_edit(Some("edit"), &chat.id, "Edited", &[], Some(&edit))
        .unwrap();

    assert!(linked);
    assert!(workspace.chat_queue_edit_saved(&chat.id, "edit").unwrap());
    assert_eq!(workspace.chat(&chat.id).unwrap().links, edit.links);
    let replacement = workspace.chat_queue(&chat.id).unwrap().remove(0);
    assert_eq!(replacement.id, saved.id);
    assert!(replacement.requires_link_context);
}

#[test]
fn legacy_queue_edit_links_replay_while_another_connection_holds_the_writer() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let original = workspace
        .save_chat_input(None, &chat.id, "Original")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &original.id, "hold")
        .unwrap();
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: workspace.create_ticket("Context").unwrap().id,
    };
    let edit = ChatQueueEdit {
        replaces: vec![original.id],
        links: vec![link.clone()],
    };
    let (saved, linked) = workspace
        .save_chat_input_with_edit(Some("edit"), &chat.id, "Edited", &[], Some(&edit))
        .unwrap();
    assert!(linked);
    let mut peer = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    peer.execute(
        "UPDATE request_outcomes SET request = json_remove(request, '$.links', '$.links_ordered') WHERE id = 'edit'",
        [],
    )
    .unwrap();
    let companion = serde_json::json!({
        "operation": "chat_queue_edit_links",
        "chat_id": chat.id,
        "links": [["ticket", link.id]],
    });
    peer.execute(
        "INSERT INTO request_outcomes (id, request, outcome) VALUES ('chat_queue_edit_links:edit', ?1, ?2)",
        [companion.to_string(), serde_json::to_string(&chat.id).unwrap()],
    ).unwrap();
    assert!(matches!(
        workspace.save_chat_input_replacing(Some("edit"), &chat.id, "Edited", &[], &edit.replaces),
        Err(Error::RequestConflict(_))
    ));
    workspace
        .set_chat_link(&chat.id, link.clone(), false)
        .unwrap();

    let _writer = peer
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    assert_eq!(
        workspace
            .replay_chat_input_with_edit("edit", &chat.id, "Edited", &[], Some(&edit))
            .unwrap(),
        Some(saved),
    );
    let changed = ChatQueueEdit {
        links: Vec::new(),
        ..edit
    };
    assert!(matches!(
        workspace.replay_chat_input_with_edit("edit", &chat.id, "Edited", &[], Some(&changed)),
        Err(Error::RequestConflict(_))
    ));
    assert!(matches!(
        workspace.replay_chat_input_replacing("edit", &chat.id, "Edited", &[], &changed.replaces),
        Err(Error::RequestConflict(_))
    ));
    assert!(matches!(
        workspace.replay_chat_queue_edit("edit", &chat.id, "Edited", &[], &changed.replaces),
        Err(Error::RequestConflict(_))
    ));
    assert!(workspace.chat(&chat.id).unwrap().links.is_empty());
}

#[test]
fn a_replacement_only_save_binds_empty_links_even_after_withdrawal() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let original = workspace
        .save_chat_input(None, &chat.id, "Original")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &original.id, "hold")
        .unwrap();
    let replaces = vec![original.id];
    let mut saved = workspace
        .save_chat_input_replacing(Some("edit"), &chat.id, "Edited", &[], &replaces)
        .unwrap();
    workspace.withdraw_chat_input(&chat.id, &saved.id).unwrap();
    saved.message = None;

    assert_eq!(
        workspace
            .replay_chat_input_replacing("edit", &chat.id, "Edited", &[], &replaces)
            .unwrap(),
        Some(saved.clone()),
    );
    assert_eq!(
        workspace
            .save_chat_input_replacing(Some("edit"), &chat.id, "Edited", &[], &replaces)
            .unwrap(),
        saved,
    );
    let changed = ChatQueueEdit {
        replaces,
        links: vec![ChatLink {
            kind: ChatLinkKind::Ticket,
            id: workspace
                .create_ticket("Added only to the retry")
                .unwrap()
                .id,
        }],
    };
    assert!(matches!(
        workspace.replay_chat_input_with_edit("edit", &chat.id, "Edited", &[], Some(&changed)),
        Err(Error::RequestConflict(id)) if id == "edit"
    ));
    assert!(matches!(
        workspace.save_chat_input_with_edit(Some("edit"), &chat.id, "Edited", &[], Some(&changed)),
        Err(Error::RequestConflict(id)) if id == "edit"
    ));
    assert!(workspace.chat(&chat.id).unwrap().links.is_empty());
    assert!(workspace.chat_queue(&chat.id).unwrap().is_empty());
}

#[test]
fn a_saved_legacy_input_with_no_link_receipt_replays_only_without_links() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let text = "Legacy input";
    let saved = workspace.save_chat_input(None, &chat.id, text).unwrap();
    let request =
        serde_json::json!({"operation": "save_chat_input", "chat_id": chat.id, "text": text});
    rusqlite::Connection::open(dir.path().join("workspace.sqlite3"))
        .unwrap()
        .execute(
            "INSERT INTO request_outcomes (id, request, outcome) VALUES ('legacy', ?1, ?2)",
            [
                request.to_string(),
                serde_json::to_string(&saved.id).unwrap(),
            ],
        )
        .unwrap();

    let linked = ChatInputChange::Link(vec![ChatLink {
        kind: ChatLinkKind::Ticket,
        id: workspace.create_ticket("New link").unwrap().id,
    }]);
    assert!(matches!(
        workspace.replay_chat_input_with_change("legacy", &chat.id, text, &[], Some(&linked)),
        Err(Error::RequestConflict(id)) if id == "legacy"
    ));
    assert!(matches!(
        workspace.save_chat_input_with_change(Some("legacy"), &chat.id, text, &[], Some(&linked)),
        Err(Error::RequestConflict(id)) if id == "legacy"
    ));
    assert_eq!(
        workspace
            .replay_chat_input("legacy", &chat.id, text, &[])
            .unwrap(),
        Some(saved.clone())
    );
    assert_eq!(
        workspace
            .save_chat_input(Some("legacy"), &chat.id, text)
            .unwrap(),
        saved
    );
    assert!(workspace.chat(&chat.id).unwrap().links.is_empty());
    assert_eq!(workspace.chat_queue(&chat.id).unwrap(), [saved]);
}

#[test]
fn public_command_ids_with_the_old_link_prefix_do_not_collide_with_input_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let change = ChatInputChange::Link(vec![ChatLink {
        kind: ChatLinkKind::Ticket,
        id: workspace.create_ticket("Context").unwrap().id,
    }]);
    let public = workspace
        .save_chat_input(
            Some("chat_queue_edit_links:before"),
            &chat.id,
            "Public input",
        )
        .unwrap();
    let (linked, added) = workspace
        .save_chat_input_with_change(Some("before"), &chat.id, "Linked input", &[], Some(&change))
        .unwrap();
    assert!(!public.requires_link_context);
    assert!(added);
    assert!(linked.message.as_ref().unwrap().requires_link_context);
    assert_eq!(
        workspace
            .replay_chat_input_with_change("before", &chat.id, "Linked input", &[], Some(&change))
            .unwrap(),
        Some(linked),
    );
    assert_eq!(
        workspace
            .replay_chat_input(
                "chat_queue_edit_links:before",
                &chat.id,
                "Public input",
                &[]
            )
            .unwrap(),
        Some(public),
    );

    let (already_linked, added) = workspace
        .save_chat_input_with_change(Some("after"), &chat.id, "Linked input", &[], Some(&change))
        .unwrap();
    assert!(!added);
    assert!(already_linked.message.unwrap().requires_link_context);
    workspace
        .save_chat_input(
            Some("chat_queue_edit_links:after"),
            &chat.id,
            "Public input",
        )
        .unwrap();
}

#[test]
fn linked_input_replay_binds_first_occurrence_order_for_new_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let ticket = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: workspace.create_ticket("Outcome").unwrap().id,
    };
    let document = ChatLink {
        kind: ChatLinkKind::Document,
        id: workspace.create_document(Some("Notes"), "Body").unwrap().id,
    };
    let original = ChatInputChange::Link(vec![ticket.clone(), document.clone(), ticket.clone()]);
    let deduplicated = ChatInputChange::Link(vec![ticket.clone(), document.clone()]);
    let reversed = ChatInputChange::Link(vec![document.clone(), ticket.clone()]);
    let (saved, added) = workspace
        .save_chat_input_with_change(Some("new"), &chat.id, "Linked input", &[], Some(&original))
        .unwrap();
    assert!(added);
    let links = workspace.chat_linked_records(&chat.id).unwrap();
    assert_eq!([&links[0].id, &links[1].id], [&ticket.id, &document.id]);
    assert_eq!(
        workspace
            .replay_chat_input_with_change(
                "new",
                &chat.id,
                "Linked input",
                &[],
                Some(&deduplicated)
            )
            .unwrap(),
        Some(saved.clone())
    );
    assert!(matches!(
        workspace.replay_chat_input_with_change("new", &chat.id, "Linked input", &[], Some(&reversed)),
        Err(Error::RequestConflict(id)) if id == "new"
    ));
    assert!(matches!(
        workspace.save_chat_input_with_change(Some("new"), &chat.id, "Linked input", &[], Some(&reversed)),
        Err(Error::RequestConflict(id)) if id == "new"
    ));
    let wrong_kind = ChatInputChange::Link(vec![
        ticket.clone(),
        document,
        ChatLink {
            kind: ChatLinkKind::Project,
            id: ticket.id,
        },
    ]);
    assert!(matches!(
        workspace.replay_chat_input_with_change("new", &chat.id, "Linked input", &[], Some(&wrong_kind)),
        Err(Error::RequestConflict(id)) if id == "new"
    ));

    let (legacy, _) = workspace
        .save_chat_input_with_change(
            Some("legacy"),
            &chat.id,
            "Linked input",
            &[],
            Some(&reversed),
        )
        .unwrap();
    let db = rusqlite::Connection::open(dir.path().join("workspace.sqlite3")).unwrap();
    // This receipt already had input_source but wrote links in sorted order.
    db.execute(
        "UPDATE request_outcomes SET request = json_remove(request, '$.links_ordered') WHERE id = 'legacy'",
        [],
    )
    .unwrap();
    for change in [&original, &reversed] {
        assert_eq!(
            workspace
                .replay_chat_input_with_change(
                    "legacy",
                    &chat.id,
                    "Linked input",
                    &[],
                    Some(change)
                )
                .unwrap(),
            Some(legacy.clone())
        );
        assert_eq!(
            workspace
                .save_chat_input_with_change(
                    Some("legacy"),
                    &chat.id,
                    "Linked input",
                    &[],
                    Some(change)
                )
                .unwrap(),
            (legacy.clone(), false)
        );
    }
    assert_eq!(workspace.chat_queue(&chat.id).unwrap().len(), 2);
}

#[test]
fn a_wording_edit_keeps_the_link_context_requirement_of_held_input() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: workspace.create_ticket("Context").unwrap().id,
    };
    let (linked, _) = workspace
        .save_chat_input_with_change(
            None,
            &chat.id,
            "Linked input",
            &[],
            Some(&ChatInputChange::Link(vec![link.clone()])),
        )
        .unwrap();
    let plain = workspace
        .save_chat_input(None, &chat.id, "Plain input")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &linked.id, "hold-linked")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &plain.id, "hold-plain")
        .unwrap();
    let edit = ChatQueueEdit {
        replaces: vec![linked.id, plain.id],
        links: Vec::new(),
    };

    let (receipt, links_changed) = workspace
        .save_chat_input_with_edit(Some("edit"), &chat.id, "New wording", &[], Some(&edit))
        .unwrap();
    let replacement = receipt.into_message().unwrap();
    assert!(replacement.requires_link_context);
    assert!(!links_changed);
    assert_eq!(workspace.chat(&chat.id).unwrap().links, [link]);
    assert_eq!(workspace.chat_queue(&chat.id).unwrap(), [replacement]);
}

#[test]
fn archived_projects_reject_new_chat_links_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.db")).unwrap();
    let project = workspace
        .create_project("App", dir.path().to_str().unwrap())
        .unwrap();
    let link = ChatLink {
        kind: ChatLinkKind::Project,
        id: project.id.clone(),
    };
    let linked = workspace
        .create_chat(
            None,
            NewChat {
                links: vec![link.clone()],
                ..new_chat()
            },
        )
        .unwrap();
    let other = workspace.create_chat(None, new_chat()).unwrap();
    let ticket = workspace.create_ticket("Context").unwrap();
    let ticket_link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: ticket.id,
    };
    workspace.set_project_archived(&project.id, true).unwrap();

    assert!(workspace.project_for_folder(dir.path()).unwrap().is_none());
    assert!(matches!(
        workspace.create_project("Other project", dir.path().to_str().unwrap()),
        Err(Error::CheckoutTaken(name)) if name == "App"
    ));

    assert!(matches!(
        workspace.create_chat(
            None,
            NewChat {
                links: vec![link.clone()],
                ..new_chat()
            }
        ),
        Err(Error::ProjectArchived(_))
    ));
    assert_eq!(
        workspace.list_chats(ChatListFilter::Active).unwrap().len(),
        2
    );
    assert!(matches!(
        workspace.set_chat_link(&other.id, link.clone(), true),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.add_chat_links(&other.id, &[ticket_link, link.clone()]),
        Err(Error::ProjectArchived(_))
    ));
    assert!(workspace.chat(&other.id).unwrap().links.is_empty());

    assert!(
        !workspace
            .add_chat_links(&linked.id, std::slice::from_ref(&link))
            .unwrap()
    );
    assert_eq!(
        workspace
            .set_chat_title(&linked.id, Some("Renamed"))
            .unwrap()
            .links
            .as_slice(),
        std::slice::from_ref(&link)
    );
    assert!(
        workspace
            .set_chat_link(&linked.id, link, false)
            .unwrap()
            .links
            .is_empty()
    );
    workspace.set_project_archived(&project.id, false).unwrap();
    assert_eq!(
        workspace.project_for_folder(dir.path()).unwrap(),
        Some(project)
    );
}

#[test]
fn archiving_a_project_preserves_its_tickets_chats_and_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.db")).unwrap();
    let checkout = dir.path().to_str().unwrap();
    let project = workspace
        .create_project_with_remote("App", checkout, Some("github.com/team/app"))
        .unwrap();
    let active = workspace
        .create_ticket_in_project("Open", Some(&project.id))
        .unwrap();
    let trashed = workspace
        .create_ticket_in_project("Future restoration", Some(&project.id))
        .unwrap();
    let plan = workspace.create_plan("Release").unwrap();
    workspace
        .set_plan(&active.reference, Some(&plan.id), None)
        .unwrap();
    workspace
        .add_dependency(&active.reference, &trashed.reference, None)
        .unwrap();
    let trashed = workspace
        .set_trashed(&trashed.reference, true, None)
        .unwrap();
    let active = workspace.show_ticket(&active.reference).unwrap();
    let link = ChatLink {
        kind: ChatLinkKind::Project,
        id: project.id.clone(),
    };
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                links: vec![link],
                ..new_chat()
            },
        )
        .unwrap();

    assert!(!project.archived);
    let before = workspace.change_token().unwrap();
    let archived = workspace.set_project_archived(&project.id, true).unwrap();
    assert!(archived.archived);
    assert_eq!(workspace.show_project(&project.id).unwrap(), archived);
    assert_eq!(
        workspace.list_projects().unwrap().as_slice(),
        std::slice::from_ref(&archived)
    );
    assert_eq!(workspace.list_tickets().unwrap().len(), 1);
    assert_eq!(workspace.show_ticket(&active.reference).unwrap(), active);
    assert_eq!(
        workspace.chat_snapshot(&chat.id, 1).unwrap().chat.links,
        chat.links
    );
    let token = workspace.change_token().unwrap();
    assert!(token > before);
    assert_eq!(
        workspace.set_project_archived(&project.id, true).unwrap(),
        archived
    );
    assert_eq!(workspace.change_token().unwrap(), token);

    assert!(matches!(
        workspace.edit_project(&project.id, "Rename", checkout),
        Err(Error::ProjectArchived(name)) if name == "App"
    ));
    assert!(matches!(
        workspace.register_checkout(&project.id, checkout),
        Err(Error::ProjectArchived(_))
    ));
    assert!(matches!(
        workspace.remove_checkout(&project.id, checkout),
        Err(Error::ProjectArchived(_))
    ));
    let restored = workspace
        .set_trashed(&trashed.reference, false, None)
        .unwrap();
    assert_eq!(restored.project_id.as_deref(), Some(project.id.as_str()));
    assert_eq!(restored.id, trashed.id);
    assert_eq!(restored.status, trashed.status);
    assert!(!restored.trashed);
    assert_eq!(
        workspace.set_project_archived(&project.id, false).unwrap(),
        project
    );
    assert_eq!(
        workspace.set_project_archived(&project.id, false).unwrap(),
        project
    );
}

#[test]
fn a_repeated_command_id_returns_the_first_result_instead_of_a_second_record() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace.create_chat(Some("create-1"), new_chat()).unwrap();
    let again = workspace.create_chat(Some("create-1"), new_chat()).unwrap();
    assert_eq!(again.id, chat.id);
    assert_eq!(
        workspace.list_chats(ChatListFilter::Active).unwrap().len(),
        1
    );

    let input = workspace
        .save_chat_input(Some("send-1"), &chat.id, "Run the tests")
        .unwrap();
    let repeated = workspace
        .save_chat_input(Some("send-1"), &chat.id, "Run the tests")
        .unwrap();
    assert_eq!(repeated.id, input.id);
    assert_eq!(workspace.chat_queue(&chat.id).unwrap().len(), 1);
    assert!(
        !workspace
            .replay_chat_queue_edit("send-1", &chat.id, "Run the tests", &[], &[])
            .unwrap()
    );
    assert!(matches!(
        workspace.save_chat_input(Some("send-1"), &chat.id, "Something else"),
        Err(Error::RequestConflict(_))
    ));

    // The same attempt identity is one attempt; it never becomes a second submission.
    workspace
        .record_chat_submission(
            &chat.id,
            &input.id,
            "attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    let repeated = workspace
        .record_chat_submission(
            &chat.id,
            &input.id,
            "attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    assert_eq!(repeated.attempts.len(), 1);
}

#[test]
fn a_chats_first_input_text_is_read_whatever_came_after() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    assert_eq!(workspace.chat_first_input_text(&chat.id).unwrap(), None);
    workspace
        .save_chat_input(None, &chat.id, "First message\nmore")
        .unwrap();
    workspace
        .save_chat_input(None, &chat.id, "Second message")
        .unwrap();
    assert_eq!(
        workspace
            .chat_first_input_text(&chat.id)
            .unwrap()
            .as_deref(),
        Some("First message\nmore")
    );
}

#[test]
fn a_chats_first_input_text_is_the_first_saved_even_when_queued_input_is_sent_out_of_order() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let first = workspace
        .save_chat_input(None, &chat.id, "First message")
        .unwrap();
    workspace
        .save_chat_input(None, &chat.id, "First message, then more")
        .unwrap();
    // Sending the first from the queue moves it after the second in the transcript.
    workspace
        .record_chat_queue_submission(
            &chat.id,
            &first.id,
            "attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    assert_eq!(
        workspace
            .chat_first_input_text(&chat.id)
            .unwrap()
            .as_deref(),
        Some("First message")
    );
}

#[test]
fn saved_input_possible_submission_acknowledgment_processing_and_outcome_are_separate_facts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);

    let input = workspace
        .save_chat_input(None, &chat.id, "Fix the bug")
        .unwrap();
    assert!(input.queued);
    assert!(input.attempts.is_empty());
    assert_eq!(workspace.chat_queue(&chat.id).unwrap(), vec![input.clone()]);

    let submitted = workspace
        .record_chat_submission(
            &chat.id,
            &input.id,
            "attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    assert!(!submitted.queued);
    assert_eq!(submitted.attempts[0].delivery, ChatDelivery::Possible);
    assert_eq!(submitted.attempts[0].turn_id, None);
    assert!(workspace.chat_queue(&chat.id).unwrap().is_empty());
    assert_eq!(workspace.chat(&chat.id).unwrap().active_turn, None);

    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::SubmissionAcknowledged {
                attempt_id: "attempt-1".into(),
            }],
        )
        .unwrap();
    let acknowledged = message(&workspace, &chat, &input.id);
    assert_eq!(
        acknowledged.attempts[0].delivery,
        ChatDelivery::Acknowledged
    );
    assert_eq!(acknowledged.attempts[0].turn_id, None);
    assert_eq!(workspace.chat(&chat.id).unwrap().active_turn, None);

    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "turn-1".into(),
                    native_turn_id: Some("native-7".into()),
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "attempt-1".into(),
                    turn_id: "turn-1".into(),
                },
            ],
        )
        .unwrap();
    let active = workspace.chat(&chat.id).unwrap().active_turn.unwrap();
    assert_eq!(active.state, ChatTurnState::Active);
    assert_eq!(active.native_turn_id.as_deref(), Some("native-7"));
    assert_eq!(
        message(&workspace, &chat, &input.id).attempts[0]
            .turn_id
            .as_deref(),
        Some("turn-1")
    );
    // A Chat has at most one active turn.
    assert!(matches!(
        workspace.record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: "turn-2".into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            }],
        ),
        Err(Error::Chat(_))
    ));

    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::AssistantText {
                    message_id: "reply-1".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ticketd_core::ChatOwner::Main,
                    text: "Looking".into(),
                    complete: false,
                },
                ChatObservation::Tool {
                    tool_id: "tool-1".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ChatOwner::Main,
                    name: "Bash".into(),
                    input: "cargo test".into(),
                    state: ChatToolState::Completed,
                    output: Some(format!("START{}END", "é".repeat(CHAT_TOOL_OUTPUT_LIMIT))),
                },
                ChatObservation::InteractionRequested {
                    interaction_id: "ask-1".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::Approval,
                    native_request_id: Some("req-1".into()),
                    prompt: "Allow Bash?".into(),
                    reason: None,
                    tool_id: Some("tool-1".into()),
                },
                ChatObservation::InteractionResolved {
                    interaction_id: "ask-1".into(),
                    state: ChatInteractionState::Answered,
                    response: Some("allow".into()),
                },
                ChatObservation::AssistantText {
                    message_id: "reply-1".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ticketd_core::ChatOwner::Main,
                    text: "Looking. Fixed.".into(),
                    complete: true,
                },
                ChatObservation::TurnEnded {
                    turn_id: "turn-1".into(),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                },
            ],
        )
        .unwrap();
    assert_eq!(workspace.chat(&chat.id).unwrap().active_turn, None);
    let snapshot = workspace.chat_snapshot(&chat.id, 50).unwrap();
    let kinds: Vec<&str> = snapshot
        .items
        .iter()
        .map(|item| match item {
            ChatItem::Session(_) => "session",
            ChatItem::Message(_) => "message",
            ChatItem::Turn(_) => "turn",
            ChatItem::Tool(_) => "tool",
            ChatItem::Interaction(_) => "interaction",
            ChatItem::Notice(_) => "notice",
            ChatItem::SubAgentRun(_) => "sub-agent run",
        })
        .collect();
    assert_eq!(kinds, ["message", "turn", "message", "tool", "interaction"]);
    let reply = message(&workspace, &chat, "reply-1");
    assert_eq!(
        (reply.text.as_str(), reply.complete),
        ("Looking. Fixed.", true)
    );
    let ChatItem::Tool(tool) = &snapshot.items[3] else {
        panic!("expected the tool");
    };
    // The approval remembers the tool call it was asked for.
    let ChatItem::Interaction(asked) = &snapshot.items[4] else {
        panic!("expected the approval");
    };
    assert_eq!(asked.tool_id.as_deref(), Some("tool-1"));
    // It keeps when it was asked and answered, so the turn's time can leave the wait out.
    assert!(asked.asked_at.is_some() && asked.resolved_at.is_some());
    assert!(tool.output_truncated);
    // A running step's clock counts from when the host recorded the call.
    assert!(tool.started_at.is_some());
    // The end of the output is what is kept: it is where a command says how it went.
    let kept = tool.output.as_ref().unwrap();
    assert!(kept.len() <= CHAT_TOOL_OUTPUT_LIMIT && kept.len() > CHAT_TOOL_OUTPUT_LIMIT - 4);
    assert!(kept.ends_with("éEND") && !kept.starts_with("START"));
    let ChatItem::Interaction(interaction) = &snapshot.items[4] else {
        panic!("expected the interaction");
    };
    assert_eq!(interaction.state, ChatInteractionState::Answered);
    let ChatItem::Turn(turn) = &snapshot.items[1] else {
        panic!("expected the turn");
    };
    assert_eq!(turn.state, ChatTurnState::Completed);
}

#[test]
fn input_known_not_delivered_returns_to_the_queue_but_uncertain_delivery_is_never_resubmitted() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let input = workspace.save_chat_input(None, &chat.id, "Deploy").unwrap();
    let submit = |workspace: &mut Workspace, attempt: &str| {
        workspace.record_chat_submission(&chat.id, &input.id, attempt, ChatSubmissionIntent::Steer)
    };

    submit(&mut workspace, "attempt-1").unwrap();
    // While the first attempt is unresolved a second one is refused.
    assert!(matches!(
        submit(&mut workspace, "attempt-2"),
        Err(Error::ChatSubmissionUnresolved(_))
    ));
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::SubmissionNotDelivered {
                attempt_id: "attempt-1".into(),
                detail: Some("steering is not supported".into()),
            }],
        )
        .unwrap();
    assert_eq!(workspace.chat_queue(&chat.id).unwrap().len(), 1);

    submit(&mut workspace, "attempt-2").unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::SubmissionUncertain {
                attempt_id: "attempt-2".into(),
                detail: Some("the reply was lost".into()),
            }],
        )
        .unwrap();
    let uncertain = message(&workspace, &chat, &input.id);
    assert_eq!(uncertain.attempts.len(), 2);
    assert_eq!(uncertain.attempts[1].delivery, ChatDelivery::Uncertain);
    assert!(!uncertain.queued);
    assert!(workspace.chat_queue(&chat.id).unwrap().is_empty());
    assert!(matches!(
        submit(&mut workspace, "attempt-3"),
        Err(Error::ChatSubmissionUnresolved(_))
    ));

    // Later native evidence can settle an uncertain attempt.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::SubmissionAcknowledged {
                attempt_id: "attempt-2".into(),
            }],
        )
        .unwrap();
    assert_eq!(
        message(&workspace, &chat, &input.id).attempts[1].delivery,
        ChatDelivery::Acknowledged
    );
    // An acknowledged attempt cannot be rewritten as not delivered.
    assert!(matches!(
        workspace.record_chat_observations(
            &chat.id,
            vec![ChatObservation::SubmissionNotDelivered {
                attempt_id: "attempt-2".into(),
                detail: None,
            }],
        ),
        Err(Error::Chat(_))
    ));
}

#[test]
fn losing_contact_marks_work_uncertain_and_keeps_the_queue_without_dispatching() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "First", "turn-1");
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::AssistantText {
                    message_id: "reply-1".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ticketd_core::ChatOwner::Main,
                    text: "Partial".into(),
                    complete: false,
                },
                ChatObservation::Tool {
                    tool_id: "tool-1".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ChatOwner::Main,
                    name: "Bash".into(),
                    input: "sleep 100".into(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::InteractionRequested {
                    interaction_id: "ask-1".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::Question,
                    native_request_id: None,
                    prompt: "Which branch?".into(),
                    reason: None,
                    tool_id: None,
                },
            ],
        )
        .unwrap();
    let steering = workspace
        .save_chat_input(None, &chat.id, "Also this")
        .unwrap();
    workspace
        .record_chat_submission(
            &chat.id,
            &steering.id,
            "steer-1",
            ChatSubmissionIntent::Steer,
        )
        .unwrap();
    let queued = workspace.save_chat_input(None, &chat.id, "Later").unwrap();

    let affected = workspace
        .mark_chat_contact_lost(None, "the harness process exited", "contact_lost")
        .unwrap();
    assert_eq!(affected, vec![chat.id.clone()]);
    assert_eq!(workspace.chat(&chat.id).unwrap().active_turn, None);
    let snapshot = workspace.chat_snapshot(&chat.id, 50).unwrap();
    for item in &snapshot.items {
        match item {
            ChatItem::Turn(turn) => {
                assert_eq!(turn.state, ChatTurnState::Unknown);
                assert_eq!(turn.detail.as_deref(), Some("the harness process exited"));
                assert_eq!(turn.ending.as_deref(), Some("contact_lost"));
            }
            ChatItem::Tool(tool) => assert_eq!(tool.state, ChatToolState::Unknown),
            ChatItem::Interaction(interaction) => {
                assert_eq!(interaction.state, ChatInteractionState::Expired);
            }
            ChatItem::Message(message) if message.id == "reply-1" => {
                assert_eq!(
                    (message.text.as_str(), message.complete),
                    ("Partial", false)
                );
            }
            ChatItem::Message(_)
            | ChatItem::Session(_)
            | ChatItem::Notice(_)
            | ChatItem::SubAgentRun(_) => {}
        }
    }
    assert_eq!(
        message(&workspace, &chat, &steering.id).attempts[0].delivery,
        ChatDelivery::Uncertain
    );
    // Queued input is retained, untouched, and nothing was submitted for it.
    let queue = workspace.chat_queue(&chat.id).unwrap();
    assert_eq!(queue, vec![queued]);
    // An expired request cannot be answered later.
    assert!(matches!(
        workspace.record_chat_observations(
            &chat.id,
            vec![ChatObservation::InteractionResolved {
                interaction_id: "ask-1".into(),
                state: ChatInteractionState::Answered,
                response: Some("main".into()),
            }],
        ),
        Err(Error::Chat(_))
    ));
    // Nothing is left to reconcile the second time.
    assert!(
        workspace
            .mark_chat_contact_lost(None, "again", "contact_lost")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_failed_observation_rolls_back_the_whole_batch_and_its_change_entries() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "First", "turn-1");
    let before = workspace.chat_snapshot(&chat.id, 50).unwrap();

    let result = workspace.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::AssistantText {
                message_id: "reply-1".into(),
                turn_id: Some("turn-1".into()),
                owner: ticketd_core::ChatOwner::Main,
                text: "Half".into(),
                complete: false,
            },
            ChatObservation::TurnEnded {
                turn_id: "no-such-turn".into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            },
        ],
    );
    assert!(matches!(result, Err(Error::Chat(_))));
    let after = workspace.chat_snapshot(&chat.id, 50).unwrap();
    assert_eq!(after, before);
    assert_eq!(workspace.chat_change_sequence().unwrap(), before.sequence);
    assert!(matches!(
        workspace.chat_changes(&chat.id, before.sequence, 10).unwrap(),
        ChatCatchUp::Changes { changes, .. } if changes.is_empty()
    ));
}

#[test]
fn a_view_reads_a_bounded_snapshot_then_follows_ordered_changes_and_resyncs_on_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let other = workspace.create_chat(None, new_chat()).unwrap();
    let token = workspace.change_token().unwrap();
    for index in 0..5 {
        workspace
            .save_chat_input(None, &chat.id, &format!("Input {index}"))
            .unwrap();
    }

    let snapshot = workspace.chat_snapshot(&chat.id, 2).unwrap();
    let texts = |items: &[ChatItem]| -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                ChatItem::Message(message) => message.text.clone(),
                other => panic!("unexpected item {other:?}"),
            })
            .collect()
    };
    assert_eq!(texts(&snapshot.items), ["Input 3", "Input 4"]);
    assert!(snapshot.earlier);
    let ChatItem::Message(oldest) = &snapshot.items[0] else {
        panic!("expected a message");
    };
    let earlier = workspace
        .chat_history(&chat.id, oldest.position, 10)
        .unwrap();
    assert_eq!(texts(&earlier.items), ["Input 0", "Input 1", "Input 2"]);
    assert!(!earlier.earlier);

    // Changes in another Chat are not delivered to this one.
    workspace
        .save_chat_input(None, &other.id, "Elsewhere")
        .unwrap();
    let sixth = workspace
        .save_chat_input(None, &chat.id, "Input 5")
        .unwrap();
    workspace
        .record_chat_submission(
            &chat.id,
            &sixth.id,
            "attempt-1",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    workspace.set_chat_archived(&chat.id, true).unwrap();
    workspace
        .save_chat_input(None, &chat.id, "Input 6")
        .unwrap();

    let ChatCatchUp::Changes {
        changes,
        sequence,
        more,
    } = workspace
        .chat_changes(&chat.id, snapshot.sequence, 2)
        .unwrap()
    else {
        panic!("expected changes");
    };
    assert!(more);
    assert!(changes[0].sequence < changes[1].sequence);
    assert_eq!(sequence, changes[1].sequence);
    // The input changed twice; a follower receives its latest state once.
    assert!(matches!(
        &changes[0].record,
        ChatRecord::Item(ChatItem::Message(message))
            if message.id == sixth.id && message.attempts.len() == 1
    ));
    assert!(matches!(&changes[1].record, ChatRecord::Chat(chat) if chat.archived));
    let ChatCatchUp::Changes { changes, more, .. } =
        workspace.chat_changes(&chat.id, sequence, 2).unwrap()
    else {
        panic!("expected changes");
    };
    assert!(!more);
    assert_eq!(changes.len(), 1);
    assert!(matches!(
        &changes[0].record,
        ChatRecord::Item(ChatItem::Message(message)) if message.text == "Input 6"
    ));

    // High-frequency Chat writes leave the workspace change token alone.
    assert_eq!(workspace.change_token().unwrap(), token);

    // A cursor from before the retained tail, or from another database, must resync.
    start_turn(&mut workspace, &chat, "Long answer", "turn-1");
    let checkpoints = (0..CHAT_CHANGE_TAIL + 10)
        .map(|index| ChatObservation::AssistantText {
            message_id: "reply-1".into(),
            turn_id: Some("turn-1".into()),
            owner: ticketd_core::ChatOwner::Main,
            text: format!("checkpoint {index}"),
            complete: false,
        })
        .collect();
    let head = workspace
        .record_chat_observations(&chat.id, checkpoints)
        .unwrap();
    assert_eq!(head, workspace.chat_change_sequence().unwrap());
    assert_eq!(
        workspace
            .chat_changes(&chat.id, snapshot.sequence, 10)
            .unwrap(),
        ChatCatchUp::Resync
    );
    assert_eq!(
        workspace.chat_changes(&chat.id, head + 1, 10).unwrap(),
        ChatCatchUp::Resync
    );
    let fresh = workspace.chat_snapshot(&chat.id, 2).unwrap();
    assert_eq!(fresh.sequence, head);
    assert!(matches!(
        workspace.chat_changes(&chat.id, fresh.sequence, 10).unwrap(),
        ChatCatchUp::Changes { changes, .. } if changes.is_empty()
    ));
    // The other Chat's log was not trimmed by this one's activity.
    assert!(matches!(
        workspace.chat_changes(&other.id, 0, 10).unwrap(),
        ChatCatchUp::Changes { changes, .. } if changes.len() == 2
    ));
}

#[test]
fn archive_and_trash_keep_identity_history_queue_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("Outcome").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                links: vec![ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: ticket.id.clone(),
                }],
                ..new_chat()
            },
        )
        .unwrap();
    start_turn(&mut workspace, &chat, "First", "turn-1");
    let queued = workspace.save_chat_input(None, &chat.id, "Queued").unwrap();
    let list = |workspace: &Workspace, filter| -> Vec<String> {
        workspace
            .list_chats(filter)
            .unwrap()
            .into_iter()
            .map(|chat| chat.id)
            .collect()
    };

    // Archive hides the Chat; its active work and queue are unaffected.
    let archived = workspace.set_chat_archived(&chat.id, true).unwrap();
    assert!(archived.archived);
    assert!(archived.active_turn.is_some());
    assert!(list(&workspace, ChatListFilter::Active).is_empty());
    assert_eq!(
        list(&workspace, ChatListFilter::Archived),
        vec![chat.id.clone()]
    );
    workspace
        .save_chat_input(None, &chat.id, "Still accepted")
        .unwrap();
    workspace.set_chat_archived(&chat.id, false).unwrap();
    assert_eq!(
        list(&workspace, ChatListFilter::Active),
        vec![chat.id.clone()]
    );

    // Trash exposes the still-active turn so the host can stop it, and refuses new work.
    let trashed = workspace.set_chat_trashed(&chat.id, true).unwrap();
    assert!(trashed.trashed);
    assert_eq!(
        trashed.active_turn.as_ref().map(|turn| turn.id.as_str()),
        Some("turn-1")
    );
    assert!(list(&workspace, ChatListFilter::Active).is_empty());
    assert_eq!(
        list(&workspace, ChatListFilter::Trashed),
        vec![chat.id.clone()]
    );
    assert!(matches!(
        workspace.save_chat_input(None, &chat.id, "Not while trashed"),
        Err(Error::ChatTrashed(_))
    ));
    assert!(matches!(
        workspace.record_chat_submission(
            &chat.id,
            &queued.id,
            "attempt-9",
            ChatSubmissionIntent::NewTurn
        ),
        Err(Error::ChatTrashed(_))
    ));
    // The host's stop is still recorded against the trashed Chat.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnEnded {
                turn_id: "turn-1".into(),
                state: ChatTurnState::Interrupted,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();

    let restored = workspace.set_chat_trashed(&chat.id, false).unwrap();
    assert_eq!(restored.id, chat.id);
    assert_eq!(restored.links, chat.links);
    assert_eq!(restored.active_turn, None);
    let queue = workspace.chat_queue(&chat.id).unwrap();
    assert_eq!(queue.len(), 2);
    assert_eq!(queue[0], queued);
    assert_eq!(
        workspace.chat_snapshot(&chat.id, 50).unwrap().items.len(),
        4
    );
    // The linked ticket was never touched.
    assert_eq!(workspace.show_ticket(&ticket.reference).unwrap(), ticket);
    assert!(workspace.list_trash().unwrap().is_empty());
}

#[test]
fn a_resume_records_a_new_native_session_identity_for_the_same_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let started = workspace
        .record_chat_session(&chat.id, "native-a", ChatSessionOrigin::New)
        .unwrap();
    assert_eq!(started.native_session_id.as_deref(), Some("native-a"));
    // Reporting the identity already in use is not a new session.
    workspace
        .record_chat_session(&chat.id, "native-a", ChatSessionOrigin::NativeResume)
        .unwrap();
    workspace.save_chat_input(None, &chat.id, "Before").unwrap();
    let resumed = workspace
        .record_chat_session(&chat.id, "native-b", ChatSessionOrigin::FreshSession)
        .unwrap();
    assert_eq!(resumed.id, chat.id);
    assert_eq!(resumed.native_session_id.as_deref(), Some("native-b"));

    let sessions: Vec<(String, ChatSessionOrigin)> = workspace
        .chat_snapshot(&chat.id, 50)
        .unwrap()
        .items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Session(session) => Some((session.native_session_id, session.origin)),
            _ => None,
        })
        .collect();
    assert_eq!(
        sessions,
        [
            ("native-a".to_owned(), ChatSessionOrigin::New),
            ("native-b".to_owned(), ChatSessionOrigin::FreshSession)
        ]
    );
    // The earlier input keeps its place and is not replayed into the new session.
    assert_eq!(workspace.chat_queue(&chat.id).unwrap().len(), 1);
}

#[test]
fn restore_installs_dispatchable_chat_queues_paused() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, queued) = workspace_with_chat(&dir);
    let delivered = workspace.create_chat(None, new_chat()).unwrap();
    start_turn(&mut workspace, &delivered, "Already delivered", "turn-1");
    let held = workspace.create_chat(None, new_chat()).unwrap();
    let draft = workspace
        .save_chat_input(None, &held.id, "Held input")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&held.id, &draft.id, "hold")
        .unwrap();
    let message = workspace
        .save_chat_input(None, &queued.id, "Queued")
        .unwrap();
    let backup = dir.path().join("backup.sqlite3");
    assert!(workspace.backup(&backup).unwrap());
    assert!(!workspace.chat(&queued.id).unwrap().queue_paused);

    let target = dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(&target).unwrap();
    assert!(restored.chat(&queued.id).unwrap().queue_paused);
    assert_eq!(restored.chat_queue(&queued.id).unwrap(), [message]);
    assert!(!restored.chat(&delivered.id).unwrap().queue_paused);
    assert!(!restored.chat(&held.id).unwrap().queue_paused);
    assert!(restored.chat_queue(&held.id).unwrap()[0].editing);
}

#[test]
fn restore_keeps_the_live_workspace_when_staging_cannot_pause_chat_queues() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace.save_chat_input(None, &chat.id, "Queued").unwrap();
    let backup = dir.path().join("backup.sqlite3");
    assert!(workspace.backup(&backup).unwrap());
    let live = workspace
        .create_ticket("Only in the live Workspace")
        .unwrap();
    drop(workspace);
    rusqlite::Connection::open(&backup)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_queue_pause BEFORE UPDATE OF queue_paused ON chats
             WHEN NEW.queue_paused = 1 BEGIN SELECT RAISE(ABORT, 'queue pause refused'); END;",
        )
        .unwrap();

    let refused = Workspace::restore(&path, &backup).unwrap_err();
    assert!(
        refused.to_string().contains("queue pause refused"),
        "{refused}"
    );
    let workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.show_ticket(&live.reference).unwrap(), live);
    assert!(!workspace.chat(&chat.id).unwrap().queue_paused);
}

#[test]
fn a_backup_before_held_edits_can_still_pause_its_queued_input_on_restore() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("backup.sqlite3");
    old_chat_workspace(&backup, 101, "completed");
    rusqlite::Connection::open(&backup)
        .unwrap()
        .execute(
            "INSERT INTO chat_messages (id, chat_id, position, role, text, complete)
             VALUES ('input', 'chat-1', 2, 'user', 'Queued on an older version', 1)",
            [],
        )
        .unwrap();
    let target = dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(&target).unwrap();
    assert!(restored.chat("chat-1").unwrap().queue_paused);
    assert_eq!(
        restored.chat_queue("chat-1").unwrap()[0].text,
        "Queued on an older version"
    );
}

#[test]
fn chat_state_survives_backup_and_restore_without_resuming_work() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.create_chat(Some("create-1"), new_chat()).unwrap();
    workspace
        .record_chat_session(&chat.id, "native-a", ChatSessionOrigin::New)
        .unwrap();
    start_turn(&mut workspace, &chat, "First", "turn-1");
    workspace.save_chat_input(None, &chat.id, "Queued").unwrap();
    workspace.set_chat_queue_paused(&chat.id, true).unwrap();
    workspace
        .set_chat_execution_folder(&chat.id, "/work/elsewhere", false)
        .unwrap();
    let saved = workspace.chat_snapshot(&chat.id, 50).unwrap();
    workspace.backup(&backup).unwrap();
    let export = workspace.export().unwrap();
    assert_eq!(export["chats"][0]["id"], chat.id.as_str());
    assert_eq!(export["chat_messages"].as_array().unwrap().len(), 2);
    workspace.set_chat_trashed(&chat.id, true).unwrap();
    drop(workspace);

    Workspace::restore(&path, &backup).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    let restored = workspace.chat_snapshot(&chat.id, 50).unwrap();
    assert_eq!(restored, saved);
    assert!(restored.chat.queue_paused);
    assert_eq!(restored.chat.execution_folder, "/work/elsewhere");
    assert_eq!(restored.chat.native_session_id.as_deref(), Some("native-a"));
    assert_eq!(
        workspace
            .create_chat(Some("create-1"), new_chat())
            .unwrap()
            .id,
        chat.id
    );
    // The restored turn has no process behind it; the host reconciles before anything runs.
    assert_eq!(
        workspace
            .mark_chat_contact_lost(None, "restored", "contact_lost")
            .unwrap(),
        vec![chat.id.clone()]
    );
    assert_eq!(workspace.chat_queue(&chat.id).unwrap().len(), 1);
}

#[test]
fn a_format_before_chat_and_its_backups_gain_chat_storage_without_losing_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("old-backup.sqlite3");
    // Format 66 added Chat storage.
    ticketd_core::create_workspace_at_format_version(&path, 65).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO tickets (id, title, status, reference) VALUES ('t-1', 'Kept', 'Todo', 'T-KQ1')",
        [],
    )
    .unwrap();
    db.execute("VACUUM INTO ?1", [backup.to_string_lossy()])
        .unwrap();
    drop(db);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.show_ticket("T-KQ1").unwrap().title, "Kept");
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    workspace.save_chat_input(None, &chat.id, "Hello").unwrap();
    assert_eq!(workspace.chat_queue(&chat.id).unwrap().len(), 1);
    drop(workspace);

    // A backup taken before Chat existed still restores and then migrates on open.
    Workspace::restore(&path, &backup).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.show_ticket("T-KQ1").unwrap().title, "Kept");
    assert!(
        workspace
            .list_chats(ChatListFilter::Active)
            .unwrap()
            .is_empty()
    );
    workspace.create_chat(None, new_chat()).unwrap();
}

#[test]
fn linked_records_are_read_as_they_are_now_not_as_they_were_when_linked() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let ticket = workspace.create_ticket("First title").unwrap();
    let document = workspace.create_document(None, "# Notes\n\nBody").unwrap();
    let project = workspace
        .create_project("App", dir.path().to_str().unwrap())
        .unwrap();
    let link = |kind, id: &str| ChatLink {
        kind,
        id: id.into(),
    };
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                links: vec![
                    link(ChatLinkKind::Ticket, &ticket.id),
                    link(ChatLinkKind::Document, &document.id),
                    link(ChatLinkKind::Project, &project.id),
                ],
                ..new_chat()
            },
        )
        .unwrap();

    let summary = |workspace: &Workspace| -> Vec<(Option<String>, String, bool)> {
        workspace
            .chat_linked_records(&chat.id)
            .unwrap()
            .into_iter()
            .map(|record| (record.reference, record.title, record.trashed))
            .collect()
    };
    assert_eq!(
        summary(&workspace),
        [
            (Some("T-KQ1".into()), "First title".into(), false),
            (None, "Notes".into(), false),
            (None, "App".into(), false),
        ]
    );

    workspace
        .change_ticket(
            "T-KQ1",
            ticketd_core::TicketPatch {
                title: Some("Second title".into()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace.set_document_trashed(&document.id, true).unwrap();
    let records = workspace.chat_linked_records(&chat.id).unwrap();
    assert_eq!(records[0].title, "Second title");
    assert_eq!(records[0].id, ticket.id);
    assert_eq!(records[0].kind, ChatLinkKind::Ticket);
    assert!(records[1].trashed);
    // Linking a project is context only; the Chat keeps its own folder.
    assert_eq!(
        workspace.chat(&chat.id).unwrap().execution_folder,
        "/work/app"
    );
    assert!(matches!(
        workspace.chat_linked_records("missing"),
        Err(Error::ChatNotFound(_))
    ));
}

#[test]
fn chat_list_tickets_follow_resolved_links_and_read_current_labels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    assert!(workspace.chat_list_tickets(&[]).unwrap().is_empty());
    let first = workspace.create_ticket(&"界".repeat(201)).unwrap();
    let shared = workspace.create_ticket("Before\0after").unwrap();
    let plan = workspace.create_plan("Release").unwrap();
    let link = |kind, id: &str| ChatLink {
        kind,
        id: id.into(),
    };
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                links: vec![
                    link(ChatLinkKind::Ticket, &shared.id),
                    link(ChatLinkKind::Plan, &plan.id),
                    link(ChatLinkKind::Ticket, &first.id),
                ],
                ..new_chat()
            },
        )
        .unwrap();
    let other = workspace.create_chat(None, new_chat()).unwrap();
    workspace.set_trashed(&first.reference, true, None).unwrap();

    // A missing target and a pending CLI write visible only in the resolved Chat.
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO chat_links (chat_id, kind, target_id) VALUES (?1, 'ticket', 'missing')",
        [&chat.id],
    )
    .unwrap();
    db.execute(
        "INSERT INTO chat_link_observations (chat_id, action, kind, target_id, target_reference, source)
         VALUES (?1, 'auto_write', 'ticket', ?2, ?3, 'cli')",
        rusqlite::params![other.id, shared.id, shared.reference],
    )
    .unwrap();
    let chats = [
        workspace.chat(&chat.id).unwrap(),
        workspace.chat(&other.id).unwrap(),
    ];
    let rows = workspace.chat_list_tickets(&chats).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].len(), 2);
    assert_eq!(rows[0][0].id, shared.id);
    assert_eq!(rows[0][0].reference, shared.reference);
    assert_eq!(rows[0][0].title, "Before");
    assert_eq!(rows[0][0].status, Status::Todo);
    assert_eq!(rows[0][1].id, first.id);
    assert_eq!(rows[0][1].title, "界".repeat(200));
    assert_eq!(rows[1], rows[0][..1]);

    workspace
        .change_ticket(
            &shared.reference,
            TicketPatch {
                title: Some("Edited".into()),
                status: Some(Status::InReview),
                ..Default::default()
            },
        )
        .unwrap();
    for row in workspace.chat_list_tickets(&chats).unwrap() {
        assert_eq!(row[0].title, "Edited");
        assert_eq!(row[0].status, Status::InReview);
    }

    db.execute_batch("UPDATE plans SET name = x'FF'").unwrap();
    assert!(matches!(
        workspace.chat_list_tickets(&chats),
        Err(Error::Database(_))
    ));
    db.execute_batch("UPDATE plans SET name = 'Release'")
        .unwrap();
    db.execute(
        "UPDATE tickets SET status = 'bad' WHERE id = ?1",
        [&first.id],
    )
    .unwrap();
    assert_eq!(
        workspace.chat_list_tickets(&chats).unwrap_err().to_string(),
        workspace
            .ticket_status_of(&first.id)
            .unwrap_err()
            .to_string()
    );
    assert_eq!(
        workspace.chat_list_tickets(&chats[1..]).unwrap()[0].len(),
        1
    );
}

#[test]
fn withdrawing_held_input_requests_a_fresh_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let held = workspace
        .save_chat_input(None, &chat.id, "Held draft")
        .unwrap();
    workspace
        .confirm_chat_queue_edit(&chat.id, &held.id, "hold")
        .unwrap();
    let prior = workspace.chat_snapshot(&chat.id, 50).unwrap();
    assert!(workspace.chat_queue(&chat.id).unwrap()[0].editing);

    workspace.withdraw_chat_input(&chat.id, &held.id).unwrap();

    assert!(matches!(
        workspace
            .chat_changes(&chat.id, prior.sequence, 50)
            .unwrap(),
        ChatCatchUp::Resync
    ));
    assert!(workspace.chat_queue(&chat.id).unwrap().is_empty());
    assert!(
        !workspace
            .chat_snapshot(&chat.id, 50)
            .unwrap()
            .items
            .iter()
            .any(|item| matches!(item, ChatItem::Message(message) if message.id == held.id))
    );
}

#[test]
fn a_queue_reorder_survives_reopening_and_rejects_concurrent_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let first = workspace.save_chat_input(None, &chat.id, "First").unwrap();
    let second = workspace.save_chat_input(None, &chat.id, "Second").unwrap();
    let old_order = [first.id.clone(), second.id.clone()];
    let new_order = [second.id.clone(), first.id.clone()];
    let mut another = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    assert!(
        workspace
            .reorder_queued_message(&chat.id, &old_order, std::slice::from_ref(&first.id), &[])
            .is_err()
    );
    workspace
        .reorder_queued_message(&chat.id, &old_order, &new_order, &[])
        .unwrap();
    assert_eq!(
        another
            .chat_queue(&chat.id)
            .unwrap()
            .into_iter()
            .map(|input| input.id)
            .collect::<Vec<_>>(),
        new_order
    );

    let third = another.save_chat_input(None, &chat.id, "Third").unwrap();
    assert!(
        workspace
            .reorder_queued_message(&chat.id, &new_order, &old_order, &[])
            .is_err()
    );
    assert_eq!(
        workspace
            .chat_queue(&chat.id)
            .unwrap()
            .into_iter()
            .map(|input| input.id)
            .collect::<Vec<_>>(),
        [second.id, first.id, third.id]
    );
    assert_eq!(
        workspace
            .chat_first_input_text(&chat.id)
            .unwrap()
            .as_deref(),
        Some("First")
    );
}

#[test]
fn queued_input_can_be_withdrawn_until_a_submission_may_have_reached_the_harness() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let waiting = workspace.save_chat_input(None, &chat.id, "later").unwrap();
    let sent = start_turn(&mut workspace, &chat, "now", "turn-1");

    workspace
        .withdraw_chat_input(&chat.id, &waiting.id)
        .unwrap();

    assert!(workspace.chat_queue(&chat.id).unwrap().is_empty());
    assert!(matches!(
        workspace.withdraw_chat_input(&chat.id, &sent.id),
        Err(Error::Chat(_))
    ));
    assert_eq!(message(&workspace, &chat, &sent.id).text, "now");
}

#[test]
fn a_submission_its_turn_processed_stays_received_when_contact_is_lost() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let input = workspace.save_chat_input(None, &chat.id, "go").unwrap();
    workspace
        .record_chat_submission(&chat.id, &input.id, "a1", ChatSubmissionIntent::NewTurn)
        .unwrap();
    // The harness never acknowledged; it only correlated a turn, which then completed.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::TurnStarted {
                    turn_id: "t1".into(),
                    native_turn_id: None,
                    origin: None,
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "a1".into(),
                    turn_id: "t1".into(),
                },
                ChatObservation::TurnEnded {
                    turn_id: "t1".into(),
                    state: ChatTurnState::Completed,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: None,
                },
            ],
        )
        .unwrap();

    let affected = workspace
        .mark_chat_contact_lost(None, "ticketd was restarted", "contact_lost")
        .unwrap();

    let attempt = message(&workspace, &chat, &input.id).attempts[0].clone();
    assert!(affected.is_empty());
    assert_eq!(attempt.delivery, ChatDelivery::Possible);
    assert!(attempt.received());
    assert!(!message(&workspace, &chat, &input.id).awaits_decision());
}

#[test]
fn a_person_closes_uncertain_delivery_without_rewriting_what_was_observed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let uncertain = |workspace: &mut Workspace, text: &str, attempt: &str| {
        let input = workspace.save_chat_input(None, &chat.id, text).unwrap();
        workspace
            .record_chat_submission(&chat.id, &input.id, attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        workspace
            .mark_chat_contact_lost(None, "lost", "contact_lost")
            .unwrap();
        input
    };
    let discarded = uncertain(&mut workspace, "first", "a1");
    workspace
        .discard_uncertain_chat_submission(&chat.id, &discarded.id)
        .unwrap();
    workspace
        .undo_discard_uncertain_chat_submission(&chat.id, &discarded.id)
        .unwrap();
    assert!(message(&workspace, &chat, &discarded.id).awaits_decision());
    let resent = uncertain(&mut workspace, "second", "a2");
    assert!(message(&workspace, &chat, &resent.id).awaits_decision());

    let after = workspace
        .discard_uncertain_chat_submission(&chat.id, &discarded.id)
        .unwrap();
    assert_eq!(after.attempts.len(), 1);
    assert_eq!(after.attempts[0].delivery, ChatDelivery::Uncertain);
    assert_eq!(
        after.attempts[0].decision,
        Some(ChatDeliveryDecision::Discarded)
    );
    assert!(!after.awaits_decision() && !after.queued);
    assert!(
        workspace
            .undo_discard_uncertain_chat_submission(&chat.id, &discarded.id)
            .is_err()
    );
    // Decided once: it can be neither decided again nor submitted as if it were queued.
    assert!(
        workspace
            .record_chat_resubmission(&chat.id, &discarded.id, "a3")
            .is_err()
    );
    assert!(matches!(
        workspace.record_chat_submission(
            &chat.id,
            &discarded.id,
            "a3",
            ChatSubmissionIntent::NewTurn
        ),
        Err(Error::ChatSubmissionUnresolved(_))
    ));

    let after = workspace
        .record_chat_resubmission(&chat.id, &resent.id, "a4")
        .unwrap();
    let deliveries: Vec<_> = after.attempts.iter().map(|a| a.delivery).collect();
    assert_eq!(
        deliveries,
        [ChatDelivery::Uncertain, ChatDelivery::Possible]
    );
    assert_eq!(
        after.attempts[0].decision,
        Some(ChatDeliveryDecision::Resent)
    );
    assert_eq!(after.attempts[1].decision, None);
    // Repeating the same attempt records nothing new.
    let again = workspace
        .record_chat_resubmission(&chat.id, &resent.id, "a4")
        .unwrap();
    assert_eq!(again.attempts.len(), 2);
    assert!(workspace.chat_queue(&chat.id).unwrap().is_empty());
}

#[test]
fn a_failed_turn_keeps_its_problem_kind_and_notices_and_reported_settings_are_stored() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "go", "t1");
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::Notice {
                    notice_id: "n1".into(),
                    text: "x".repeat(CHAT_NOTICE_LIMIT + 10),
                    from_harness: false,
                },
                ChatObservation::TurnEnded {
                    turn_id: "t1".into(),
                    state: ChatTurnState::Failed,
                    detail: Some("usage limit reached".into()),
                    problem: Some("quota_exhausted".into()),
                    problem_resets_at: Some(1_730_948_100),
                    ending: Some("failed".into()),
                },
            ],
        )
        .unwrap();
    let chat = workspace
        .set_chat_effective_settings(&chat.id, r#"{"model":"m"}"#)
        .unwrap();

    assert_eq!(chat.effective_settings.as_deref(), Some(r#"{"model":"m"}"#));
    let items = workspace.chat_snapshot(&chat.id, 50).unwrap().items;
    let turn = items.iter().find_map(|item| match item {
        ChatItem::Turn(turn) => Some(turn),
        _ => None,
    });
    assert_eq!(turn.unwrap().problem.as_deref(), Some("quota_exhausted"));
    assert_eq!(turn.unwrap().problem_resets_at, Some(1_730_948_100));
    assert_eq!(turn.unwrap().ending.as_deref(), Some("failed"));
    let notice = items.iter().find_map(|item| match item {
        ChatItem::Notice(notice) => Some(notice),
        _ => None,
    });
    assert_eq!(notice.unwrap().text.chars().count(), CHAT_NOTICE_LIMIT);
}

#[test]
fn an_approval_keeps_why_it_was_asked_apart_from_what_would_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "go", "t1");
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::InteractionRequested {
                interaction_id: "ask-1".into(),
                turn_id: Some("t1".into()),
                owner: ChatOwner::Main,
                kind: ChatInteractionKind::Approval,
                native_request_id: Some("req-1".into()),
                prompt: "npm install".into(),
                reason: Some("x".repeat(CHAT_NOTICE_LIMIT + 10)),
                tool_id: None,
            }],
        )
        .unwrap();

    let items = workspace.chat_snapshot(&chat.id, 50).unwrap().items;
    let asked = items.iter().find_map(|item| match item {
        ChatItem::Interaction(interaction) => Some(interaction),
        _ => None,
    });
    assert_eq!(asked.unwrap().prompt, "npm install");
    let reason = asked.unwrap().reason.as_deref().unwrap();
    assert_eq!(reason.chars().count(), CHAT_NOTICE_LIMIT);
}

#[test]
fn input_of_another_chat_is_refused_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let other = workspace.create_chat(None, new_chat()).unwrap();
    let input = workspace.save_chat_input(None, &other.id, "go").unwrap();

    let refused = workspace
        .record_chat_submission(&chat.id, &input.id, "a1", ChatSubmissionIntent::NewTurn)
        .unwrap_err();

    assert!(refused.to_string().contains("belongs to another Chat"));
}

#[test]
fn what_a_harness_reports_is_stored_within_bounds() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let long = "s".repeat(CHAT_EFFECTIVE_SETTINGS_LIMIT + 10);
    let stored = workspace
        .set_chat_effective_settings(&chat.id, &long)
        .unwrap();
    let kept = stored.effective_settings.map(|kept| kept.chars().count());
    assert_eq!(kept, Some(CHAT_EFFECTIVE_SETTINGS_LIMIT));

    // A reset time that is not a time is dropped, not stored.
    for (turn, reported, kept) in [
        ("t1", CHAT_RESET_TIME_MAX, Some(CHAT_RESET_TIME_MAX)),
        ("t2", CHAT_RESET_TIME_MAX + 1, None),
        ("t3", -1, None),
    ] {
        start_turn(&mut workspace, &chat, "go", turn);
        let ended = ChatObservation::TurnEnded {
            turn_id: turn.into(),
            state: ChatTurnState::Failed,
            detail: None,
            problem: Some("quota_exhausted".into()),
            problem_resets_at: Some(reported),
            ending: None,
        };
        workspace
            .record_chat_observations(&chat.id, vec![ended])
            .unwrap();
        let items = workspace.chat_snapshot(&chat.id, 50).unwrap().items;
        let stored = items.iter().find_map(|item| match item {
            ChatItem::Turn(stored) if stored.id == turn => Some(stored.problem_resets_at),
            _ => None,
        });
        assert_eq!(stored, Some(kept), "{reported}");
    }
}

/// One step of a submission's life, as the host or the person causes it.
#[derive(Debug, Clone, Copy)]
enum Step {
    Submit(&'static str),
    NotDelivered(&'static str),
    Rejected(&'static str),
    Acknowledged(&'static str),
    Processing(&'static str),
    LoseContact,
    Resend(&'static str),
    Discard,
}

#[test]
fn every_combination_of_delivery_decision_and_later_observation_has_one_standing() {
    use ChatInputStanding::{AwaitsDecision, Delivered, Queued, Sending, SetAside};
    use Step::{
        Acknowledged, Discard, LoseContact, NotDelivered, Processing, Rejected, Resend, Submit,
    };
    let uncertain = [Submit("a1"), LoseContact];
    let discarded = [Submit("a1"), LoseContact, Discard];
    let resent = [Submit("a1"), LoseContact, Resend("a2")];
    let refused = [Submit("a1"), LoseContact, Resend("a2"), Rejected("a2")];
    let then = |start: &[Step], more: &[Step]| [start, more].concat();
    let table: Vec<(Vec<Step>, ChatInputStanding)> = vec![
        // One attempt, as observed.
        (vec![], Queued),
        (vec![Submit("a1")], Sending),
        (vec![Submit("a1"), NotDelivered("a1")], Queued),
        (vec![Submit("a1"), Rejected("a1")], Queued),
        (vec![Submit("a1"), Acknowledged("a1")], Delivered),
        (vec![Submit("a1"), Processing("a1")], Delivered),
        // Uncertain and undecided, then what is observed later.
        (uncertain.to_vec(), AwaitsDecision),
        (then(&uncertain, &[Rejected("a1")]), Queued),
        (then(&uncertain, &[NotDelivered("a1")]), Queued),
        (then(&uncertain, &[Acknowledged("a1")]), Delivered),
        (then(&uncertain, &[Processing("a1")]), Delivered),
        // Discarded: never queued again, whatever is observed later.
        (discarded.to_vec(), SetAside),
        (then(&discarded, &[Rejected("a1")]), SetAside),
        (then(&discarded, &[NotDelivered("a1")]), SetAside),
        (then(&discarded, &[Acknowledged("a1")]), Delivered),
        (then(&discarded, &[Processing("a1")]), Delivered),
        // Resent: the new attempt's outcome, with the first attempt still uncertain.
        (resent.to_vec(), Sending),
        (refused.to_vec(), AwaitsDecision),
        (then(&resent, &[NotDelivered("a2")]), AwaitsDecision),
        (then(&resent, &[Acknowledged("a2")]), Delivered),
        (then(&resent, &[Processing("a2")]), Delivered),
        (then(&resent, &[LoseContact]), AwaitsDecision),
        (then(&resent, &[Rejected("a1")]), Sending),
        (
            then(&resent, &[LoseContact, Rejected("a2")]),
            AwaitsDecision,
        ),
        (
            then(&resent, &[LoseContact, Rejected("a1")]),
            AwaitsDecision,
        ),
        (then(&resent, &[LoseContact, Discard]), SetAside),
        (
            then(&resent, &[LoseContact, Discard, Rejected("a2")]),
            SetAside,
        ),
        // A refused resend, then a later observation or another decision.
        (then(&refused, &[Rejected("a1")]), Queued),
        (then(&refused, &[Acknowledged("a1")]), Delivered),
        (then(&refused, &[Discard]), SetAside),
        (then(&refused, &[Discard, Rejected("a1")]), SetAside),
        (then(&refused, &[Resend("a3")]), Sending),
        (
            then(&refused, &[Resend("a3"), Rejected("a3")]),
            AwaitsDecision,
        ),
        (
            then(&refused, &[Resend("a3"), Acknowledged("a3")]),
            Delivered,
        ),
    ];

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    for (row, (steps, expected)) in table.into_iter().enumerate() {
        let chat = workspace.create_chat(None, new_chat()).unwrap();
        let input = workspace.save_chat_input(None, &chat.id, "go").unwrap();
        let id = |attempt: &str| format!("{row}-{attempt}");
        let observe = |workspace: &mut Workspace, observation| {
            workspace
                .record_chat_observations(&chat.id, vec![observation])
                .unwrap();
        };
        for step in &steps {
            match *step {
                Submit(attempt) => {
                    let intent = ChatSubmissionIntent::NewTurn;
                    workspace
                        .record_chat_submission(&chat.id, &input.id, &id(attempt), intent)
                        .unwrap();
                }
                NotDelivered(attempt) => observe(
                    &mut workspace,
                    ChatObservation::SubmissionNotDelivered {
                        attempt_id: id(attempt),
                        detail: None,
                    },
                ),
                Rejected(attempt) => observe(
                    &mut workspace,
                    ChatObservation::SubmissionRejected {
                        attempt_id: id(attempt),
                        detail: None,
                    },
                ),
                Acknowledged(attempt) => observe(
                    &mut workspace,
                    ChatObservation::SubmissionAcknowledged {
                        attempt_id: id(attempt),
                    },
                ),
                Processing(attempt) => {
                    observe(
                        &mut workspace,
                        ChatObservation::TurnStarted {
                            turn_id: id("turn"),
                            native_turn_id: None,
                            origin: None,
                            harness: None,
                            native_session_id: None,
                        },
                    );
                    observe(
                        &mut workspace,
                        ChatObservation::SubmissionProcessing {
                            attempt_id: id(attempt),
                            turn_id: id("turn"),
                        },
                    );
                }
                LoseContact => {
                    workspace
                        .mark_chat_contact_lost(Some(&chat.id), "lost", "contact_lost")
                        .unwrap();
                }
                Resend(attempt) => {
                    workspace
                        .record_chat_resubmission(&chat.id, &input.id, &id(attempt))
                        .unwrap();
                }
                Discard => {
                    workspace
                        .discard_uncertain_chat_submission(&chat.id, &input.id)
                        .unwrap();
                }
            }
        }
        let after = message(&workspace, &chat, &input.id);
        let case = format!("row {row}: {steps:?}");
        assert_eq!(after.standing(), expected, "standing, {case}");
        // U15: input the host holds to send as soon as its session opens is being sent,
        // not in the queue; held or not changes nothing else.
        let held = if expected == Queued {
            Sending
        } else {
            expected
        };
        assert_eq!(after.standing_while(false), expected, "not held, {case}");
        assert_eq!(after.standing_while(true), held, "held, {case}");
        assert_eq!(after.queued, expected == Queued, "queued, {case}");
        assert_eq!(
            after.awaits_decision(),
            expected == AwaitsDecision,
            "awaits a decision, {case}"
        );
        let in_queue = !workspace.chat_queue(&chat.id).unwrap().is_empty();
        assert_eq!(in_queue, expected == Queued, "in the queue, {case}");
        // Only queued input can be submitted, and only an open decision can be resent.
        if expected != Queued {
            let intent = ChatSubmissionIntent::NewTurn;
            let submitted =
                workspace.record_chat_submission(&chat.id, &input.id, &id("next"), intent);
            assert!(submitted.is_err(), "not submitted, {case}");
            let resent = workspace.record_chat_resubmission(&chat.id, &input.id, &id("again"));
            assert_eq!(resent.is_ok(), expected == AwaitsDecision, "resent, {case}");
        }
    }
}

/// L3: what the Chat's agent changed in ticketd during a turn, oldest first: status
/// moves and Activities written under the harness's agent name, not others' changes
/// and nothing from before the turn.
#[test]
fn the_ticket_changes_a_chats_agent_made_during_a_turn_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let ticket = workspace.create_ticket("Reset email").unwrap();
    let reference = ticket.reference.clone();
    let moved = |status| ticketd_core::TicketPatch {
        status: Some(status),
        editing_agent: Some("claude-code".into()),
        ..Default::default()
    };
    workspace
        .add_activity(&reference, "Before the turn", Some("claude-code"))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    start_turn(&mut workspace, &chat, "go", "turn-1");

    workspace
        .change_ticket(&reference, moved(ticketd_core::Status::InProgress))
        .unwrap();
    workspace
        .add_activity(&reference, "Drafted the copy", Some("claude-code"))
        .unwrap();
    workspace
        .add_activity(&reference, "Someone else", Some("codex"))
        .unwrap();
    workspace
        .add_activity(&reference, "A person", None)
        .unwrap();

    let changes = workspace
        .chat_turn_agent_changes(&chat.id, "turn-1")
        .unwrap();
    assert_eq!(
        changes,
        [
            ticketd_core::ChatAgentChange::Status {
                reference: reference.clone(),
                title: "Reset email".into(),
                from: "Todo".into(),
                to: "In progress".into(),
                from_project_status: None,
                to_project_status: None,
            },
            ticketd_core::ChatAgentChange::Update {
                reference,
                excerpt: "Drafted the copy".into(),
            },
        ]
    );
}

/// A move between two of a Project's statuses of one kind is a change, listed by name.
#[test]
fn a_move_inside_one_kind_is_listed_with_the_projects_names() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let project = workspace
        .create_project("Press", dir.path().to_str().unwrap())
        .unwrap()
        .id;
    for name in ["Drafting", "Scheduled"] {
        workspace
            .add_project_status(
                &project,
                name,
                ticketd_core::Status::InProgress,
                ticketd_core::TicketTagColor::Teal,
                None,
            )
            .unwrap();
    }
    let reference = workspace.create_ticket("Launch post").unwrap().reference;
    let agent = |patch: ticketd_core::TicketPatch| ticketd_core::TicketPatch {
        editing_agent: Some("claude-code".into()),
        ..patch
    };
    workspace
        .change_ticket(
            &reference,
            agent(ticketd_core::TicketPatch {
                project_id: Some(Some(project.clone())),
                status: Some(ticketd_core::Status::InProgress),
                project_status: Some("Drafting".into()),
                ..Default::default()
            }),
        )
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    start_turn(&mut workspace, &chat, "go", "turn-1");
    workspace
        .change_ticket(
            &reference,
            agent(ticketd_core::TicketPatch {
                project_status: Some("Scheduled".into()),
                ..Default::default()
            }),
        )
        .unwrap();

    let changes = workspace
        .chat_turn_agent_changes(&chat.id, "turn-1")
        .unwrap();
    let [
        ticketd_core::ChatAgentChange::Status {
            from,
            to,
            from_project_status,
            to_project_status,
            ..
        },
    ] = changes.as_slice()
    else {
        panic!("one status change, not {changes:?}");
    };
    assert_eq!((from.as_str(), to.as_str()), ("In progress", "In progress"));
    assert_eq!(from_project_status.as_ref().unwrap().name, "Drafting");
    assert_eq!(to_project_status.as_ref().unwrap().name, "Scheduled");
}

/// N2: two Chats of one harness working at the same time are each credited only with
/// the writes made for them (the CLI acting for a Chat); a write with no Chat identity
/// while they overlap is credited to neither, since either could have made it.
#[test]
fn overlapping_chats_of_one_harness_are_credited_only_with_their_own_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (mut workspace, first) = workspace_with_chat(&dir);
    let second = workspace.create_chat(None, new_chat()).unwrap();
    let reference = workspace.create_ticket("Reset email").unwrap().reference;
    start_turn(&mut workspace, &first, "go", "turn-a");
    start_turn(&mut workspace, &second, "go", "turn-b");

    let mut for_first = Workspace::open(&path).unwrap();
    for_first.act_for_chat(&first.id).unwrap();
    let mut for_second = Workspace::open(&path).unwrap();
    for_second.act_for_chat(&second.id).unwrap();
    for_first
        .add_activity(&reference, "A-note", Some("claude-code"))
        .unwrap();
    for_second
        .add_activity(&reference, "B-note", Some("claude-code"))
        .unwrap();
    workspace
        .add_activity(&reference, "No Chat identity", Some("claude-code"))
        .unwrap();

    let excerpts = |chat: &Chat, turn: &str| {
        workspace
            .chat_turn_agent_changes(&chat.id, turn)
            .unwrap()
            .into_iter()
            .map(|change| match change {
                ticketd_core::ChatAgentChange::Update { excerpt, .. } => excerpt,
                other => panic!("unexpected {other:?}"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(excerpts(&first, "turn-a"), ["A-note"]);
    assert_eq!(excerpts(&second, "turn-b"), ["B-note"]);
}

#[test]
fn adjacent_turns_credit_only_their_own_tagged_writes_at_the_same_millisecond() {
    use ticketd_core::{AGENT_CHANGES_RECORD_NAME, ChatAgentChange, Status, TicketPatch};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (mut host, chat) = workspace_with_chat(&dir);
    let ticket = host.create_ticket("Reset email").unwrap();
    let mut writer = Workspace::open(&path).unwrap();
    writer.act_for_chat(&chat.id).unwrap();

    start_turn(&mut host, &chat, "go", "first");
    writer
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    end_turn(&mut host, &chat, "first");
    let input = host.save_chat_input(None, &chat.id, "next").unwrap();
    writer
        .add_activity(&ticket.reference, "From the gap", None)
        .unwrap();
    host.record_chat_queue_submission(
        &chat.id,
        &input.id,
        "attempt-second",
        ChatSubmissionIntent::NewTurn,
    )
    .unwrap();
    writer
        .add_activity(&ticket.reference, "Before the start was observed", None)
        .unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::TurnStarted {
                turn_id: "second".into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            },
            ChatObservation::SubmissionProcessing {
                attempt_id: "attempt-second".into(),
                turn_id: "second".into(),
            },
        ],
    )
    .unwrap();
    host.mark_chat_contact_lost(Some(&chat.id), "lost", "unknown")
        .unwrap();
    writer
        .add_activity(&ticket.reference, "After contact was lost", None)
        .unwrap();
    end_turn(&mut host, &chat, "second");

    // Force an exact tie without relying on how fast these separate commits run.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "UPDATE ticket_history SET timestamp = '2026-01-01T00:00:00.000Z';
             UPDATE activities SET reported_at = '2026-01-01T00:00:00.000Z';
             UPDATE chat_submission_attempts SET recorded_at = '2026-01-01T00:00:00.000Z';
             UPDATE chat_turns SET started_at = '2026-01-01T00:00:00.000Z',
                                   ended_at = '2026-01-01T00:00:00.000Z';",
        )
        .unwrap();
    drop(writer);
    drop(host);

    let mut reopened = Workspace::open(&path).unwrap();
    let expected = [
        (
            "first",
            vec![ChatAgentChange::Status {
                reference: ticket.reference.clone(),
                title: ticket.title,
                from: "Todo".into(),
                to: "In progress".into(),
                from_project_status: None,
                to_project_status: None,
            }],
        ),
        (
            "second",
            vec![ChatAgentChange::Update {
                reference: ticket.reference,
                excerpt: "Before the start was observed".into(),
            }],
        ),
    ];
    for (turn, changes) in &expected {
        assert_eq!(
            &reopened.chat_turn_agent_changes(&chat.id, turn).unwrap(),
            changes
        );
        reopened
            .record_chat_observations(
                &chat.id,
                vec![ChatObservation::CaptureAgentChanges {
                    turn_id: (*turn).into(),
                }],
            )
            .unwrap();
    }
    let before_trim = reopened.chat_change_sequence().unwrap();
    reopened
        .record_chat_observations(
            &chat.id,
            (0..CHAT_CHANGE_TAIL)
                .map(|i| ChatObservation::Notice {
                    notice_id: format!("notice-{i}"),
                    text: "line".into(),
                    from_harness: true,
                })
                .collect(),
        )
        .unwrap();
    assert_eq!(
        reopened
            .chat_changes(&chat.id, before_trim - 1, 10)
            .unwrap(),
        ChatCatchUp::Resync
    );
    let saved = reopened
        .chat_history(&chat.id, before_trim + 1, 20)
        .unwrap();
    let backup = dir.path().join("copy.sqlite3");
    reopened.backup(&backup).unwrap();
    let check = reopened.inspect_backup(&backup).unwrap().check;
    assert!(
        matches!(
            check,
            ticketd_core::BackupCheck::Valid { format_version, .. }
                if i64::from(format_version) == ticketd_core::FORMAT_VERSION
        ),
        "receipt was written to an incompatible backup: {check:?}"
    );
    let restored = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored, &backup).unwrap();
    let restored = Workspace::open(&restored).unwrap();
    let portable = restored.export().unwrap();
    assert!(portable.get("chat_record_writes").is_none());
    for (turn, changes) in expected {
        assert_eq!(
            restored.chat_turn_agent_changes(&chat.id, turn).unwrap(),
            changes
        );
        let input = saved
            .items
            .iter()
            .find_map(|item| match item {
                ChatItem::Tool(tool)
                    if tool.turn_id.as_deref() == Some(turn)
                        && tool.name == AGENT_CHANGES_RECORD_NAME =>
                {
                    Some(&tool.input)
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Vec<ChatAgentChange>>(input).unwrap(),
            changes
        );
        assert!(
            portable["chat_tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| {
                    tool["turn_id"] == turn
                        && tool["name"] == AGENT_CHANGES_RECORD_NAME
                        && tool["input"] == *input
                })
        );
    }
}

#[allow(clippy::unwrap_used)]
fn end_turn(workspace: &mut Workspace, chat: &Chat, turn: &str) {
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnEnded {
                turn_id: turn.into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
}

#[allow(clippy::unwrap_used)]
fn last_turn(workspace: &Workspace, chat: &Chat) -> ticketd_core::ChatTurn {
    workspace
        .chat_snapshot(&chat.id, 500)
        .unwrap()
        .items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Turn(turn) => Some(turn),
            _ => None,
        })
        .max_by_key(|turn| turn.position)
        .unwrap()
}

#[test]
fn what_the_person_read_through_is_kept_and_only_moves_forward() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let message = start_turn(&mut workspace, &chat, "Hello", "turn-1");
    assert_eq!(chat.read_through, None);
    let read = workspace
        .mark_chat_read_through(&chat.id, "turn-1")
        .unwrap();
    assert_eq!(read.read_through.as_deref(), Some("turn-1"));
    // Scrolling back up to an earlier record does not move it back.
    let read = workspace
        .mark_chat_read_through(&chat.id, &message.id)
        .unwrap();
    assert_eq!(read.read_through.as_deref(), Some("turn-1"));
    // A record that is not in this Chat changes nothing.
    let read = workspace
        .mark_chat_read_through(&chat.id, "elsewhere")
        .unwrap();
    assert_eq!(read.read_through.as_deref(), Some("turn-1"));
    drop(workspace);
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(
        workspace.chat(&chat.id).unwrap().read_through.as_deref(),
        Some("turn-1")
    );
}

#[test]
fn a_turn_that_ends_after_the_chat_was_seen_is_unseen_until_seen_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "Hello", "turn-1");
    // Seen while the turn runs: its outcome is still to come.
    workspace.mark_chat_seen(&chat.id).unwrap();
    end_turn(&mut workspace, &chat, "turn-1");
    let turn = last_turn(&workspace, &chat);
    assert!(workspace.chat(&chat.id).unwrap().unseen(&turn));

    assert!(!workspace.mark_chat_seen(&chat.id).unwrap().unseen(&turn));
    // Seeing it again writes nothing.
    let sequence = workspace.chat_change_sequence().unwrap();
    workspace.mark_chat_seen(&chat.id).unwrap();
    assert_eq!(workspace.chat_change_sequence().unwrap(), sequence);

    // Marked unread, it reads unread without its outcome becoming unseen again.
    let marked = workspace.mark_chat_unread(&chat.id).unwrap();
    assert!(marked.marked_unread && !marked.unseen(&turn));
    let mut reopened = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    assert!(reopened.chat(&chat.id).unwrap().marked_unread);
    // Seeing it clears the mark.
    assert!(!reopened.mark_chat_seen(&chat.id).unwrap().marked_unread);
}

#[test]
fn a_pin_survives_reopening_and_keeps_a_chat_first_in_active_lists() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, older) = workspace_with_chat(&dir);
    let newer = workspace.create_chat(None, new_chat()).unwrap();
    assert!(!older.pinned);
    workspace.set_chat_pinned(&older.id, true).unwrap();
    workspace
        .save_chat_input(None, &newer.id, "New activity")
        .unwrap();
    drop(workspace);

    let mut reopened = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let list = reopened.chat_summaries(ChatListFilter::Active).unwrap();
    assert_eq!(list[0].chat.id, older.id);
    assert!(list[0].chat.pinned);
    assert!(!list[1].chat.pinned);
    reopened.set_chat_pinned(&older.id, false).unwrap();
    reopened
        .save_chat_input(None, &newer.id, "More activity")
        .unwrap();
    assert_eq!(
        reopened.list_chats(ChatListFilter::Active).unwrap()[0].id,
        newer.id
    );
}

#[test]
fn mute_is_kept_with_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    assert!(!chat.muted);
    assert!(workspace.set_chat_muted(&chat.id, true).unwrap().muted);
    assert!(workspace.chat(&chat.id).unwrap().muted);
    assert!(!workspace.set_chat_muted(&chat.id, false).unwrap().muted);
}

#[test]
fn upgrading_keeps_existing_requests_without_a_tool() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    // Format 69 added the tool call an approval was asked for.
    old_chat_workspace(&path, 68, "active");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO chat_interactions (id, chat_id, position, turn_id, kind, prompt, state) \
         VALUES ('ask-1', 'chat-1', 1, 'turn-1', 'approval', 'npm install', 'pending')",
        [],
    )
    .unwrap();
    drop(db);

    let workspace = Workspace::open(&path).unwrap();
    let items = workspace.chat_snapshot("chat-1", 50).unwrap().items;
    let asked = items.iter().find_map(|item| match item {
        ChatItem::Interaction(asked) => Some(asked),
        _ => None,
    });
    assert_eq!(
        asked.map(|asked| (asked.prompt.as_str(), asked.tool_id.as_deref())),
        Some(("npm install", None))
    );
}

#[test]
fn upgrading_counts_every_existing_turn_as_seen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    // Format 67 added what the person has seen of each Chat.
    old_chat_workspace(&path, 66, "completed");

    let workspace = Workspace::open(&path).unwrap();
    let chat = workspace.chat("chat-1").unwrap();
    let upgraded = workspace.chat(&chat.id).unwrap();
    assert!(!upgraded.unseen(&last_turn(&workspace, &chat)));
    assert!(!upgraded.muted);
}

/// Format 83 adds the column that records how a turn ended; turns recorded before it keep
/// everything else and have no ending.
#[test]
fn a_format_82_workspace_gains_the_turn_ending_column_and_keeps_its_turns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    old_chat_workspace(&path, 82, "completed");

    let workspace = Workspace::open(&path).unwrap();

    let chat = workspace.chat("chat-1").unwrap();
    let turn = last_turn(&workspace, &chat);
    assert_eq!(turn.state, ChatTurnState::Completed);
    assert_eq!(turn.ending, None);
}

#[test]
fn attachment_preview_format_102_keeps_held_files_and_gains_document_summaries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    old_chat_workspace(&path, 102, "completed");
    let db = rusqlite::Connection::open(&path).unwrap();
    // Preview 102 had held edits and attachment snapshots, before the summary column.
    db.execute_batch(
        "ALTER TABLE documents DROP COLUMN summary;
         ALTER TABLE chat_messages ADD COLUMN editing INTEGER NOT NULL DEFAULT 0;
         INSERT INTO chat_messages (id, chat_id, position, role, text, complete, editing)
         VALUES ('input', 'chat-1', 2, 'user', 'original text', 1, 1);
         INSERT INTO chat_attachments (id, message_id, position, name, media_type, bytes)
         VALUES ('file', 'input', 0, 'notes.txt', 'text/plain', x'616263');",
    )
    .unwrap();
    drop(db);

    let workspace = Workspace::open(&path).unwrap();
    let queue = workspace.chat_queue("chat-1").unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].text, "original text");
    assert!(queue[0].editing);
    assert!(!queue[0].requires_link_context);
    let files = workspace
        .chat_message_attachment_contents("chat-1", "input")
        .unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].bytes(), b"abc");
    let db = rusqlite::Connection::open(&path).unwrap();
    let summaries: i64 = db
        .query_row(
            "SELECT count(*) FROM pragma_table_info('documents') WHERE name = 'summary'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(summaries, 1);
}

#[test]
fn a_format_85_workspace_keeps_legacy_attribution_and_its_first_turn_end() {
    use ticketd_core::ChatAgentChange;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    old_chat_workspace(&path, 85, "unknown");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO tickets (id, title, status, reference) VALUES ('ticket', 'Kept', 'Todo', 'T-KQ1');
         UPDATE chat_turns SET position = 3, started_at = '2026-01-01T00:00:00.002Z',
                               ended_at = '2026-01-01T00:00:00.003Z' WHERE id = 'turn-1';
         INSERT INTO chat_changes (chat_id, kind, subject_id)
         VALUES ('chat-1', 'message', 'input'), ('chat-1', 'message', 'input'),
                ('chat-1', 'turn', 'turn-1'), ('chat-1', 'turn', 'turn-1');
         INSERT INTO chat_messages (id, chat_id, position, role, text, complete)
         VALUES ('input', 'chat-1', 1, 'user', 'go', 1);
         INSERT INTO chat_submission_attempts (id, chat_id, message_id, intent, delivery, turn_id, recorded_at)
         VALUES ('attempt', 'chat-1', 'input', 'new_turn', 'acknowledged', 'turn-1', '2026-01-01T00:00:00.000Z');
         INSERT INTO activities (id, ticket_id, brief, reported_at)
         VALUES ('activity', 'ticket', 'Before the observed start', '2026-01-01T00:00:00.001Z');
         INSERT INTO chat_record_writes (chat_id, activity_id) VALUES ('chat-1', 'activity');",
    )
    .unwrap();
    drop(db);

    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.chat("chat-1").unwrap();
    workspace.act_for_chat(&chat.id).unwrap();
    let after_old_end = workspace
        .add_activity("T-KQ1", "After the old Turn ended", None)
        .unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let version: i64 = db
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, ticketd_core::FORMAT_VERSION);
    // The first end predates the newer attribution rows, even if the timestamps tie.
    db.execute(
        "UPDATE activities SET reported_at = '2026-01-01T00:00:00.003Z' WHERE id = ?1",
        [&after_old_end.id],
    )
    .unwrap();
    end_turn(&mut workspace, &chat, "turn-1");

    assert_eq!(
        workspace
            .chat_turn_agent_changes(&chat.id, "turn-1")
            .unwrap(),
        [ChatAgentChange::Update {
            reference: "T-KQ1".into(),
            excerpt: "Before the observed start".into(),
        }]
    );
}

#[test]
fn the_chats_written_since_a_sequence_are_named_with_their_latest_change() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, quiet) = workspace_with_chat(&dir);
    let busy = workspace.create_chat(None, new_chat()).unwrap();
    start_turn(&mut workspace, &busy, "Go", "turn-1");
    let since = workspace.chat_change_sequence().unwrap();
    assert_eq!(workspace.chats_changed_since(since).unwrap(), Vec::new());

    workspace
        .record_chat_observations(
            &busy.id,
            vec![ChatObservation::Tool {
                tool_id: "tool-1".into(),
                turn_id: Some("turn-1".into()),
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: "cargo test".into(),
                state: ChatToolState::Completed,
                output: Some("line 1\nline 2\n".into()),
            }],
        )
        .unwrap();
    let head = workspace.chat_change_sequence().unwrap();
    assert_eq!(
        workspace.chats_changed_since(since).unwrap(),
        vec![(busy.id.clone(), head)]
    );
    assert_ne!(quiet.id, busy.id);
    // One step's output is read on its own, in full.
    assert_eq!(
        workspace
            .chat_tool_output(&busy.id, "tool-1")
            .unwrap()
            .as_deref(),
        Some("line 1\nline 2\n")
    );
    assert_eq!(
        workspace.chat_tool_output(&quiet.id, "tool-1").unwrap(),
        None
    );
}

fn sub_agent() -> ChatOwner {
    ChatOwner::SubAgent {
        native_id: "agent-1".into(),
    }
}

/// A Step and an approval of a sub-agent, recorded while no turn is active.
#[allow(clippy::unwrap_used)]
fn record_turnless_sub_agent_work(workspace: &mut Workspace, chat: &Chat) {
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::Tool {
                    tool_id: "sub-tool".into(),
                    turn_id: None,
                    owner: sub_agent(),
                    name: "Bash".into(),
                    input: "cargo test".into(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::InteractionRequested {
                    interaction_id: "sub-ask".into(),
                    turn_id: None,
                    owner: sub_agent(),
                    kind: ChatInteractionKind::Approval,
                    native_request_id: Some("req-sub".into()),
                    prompt: "Allow Bash?".into(),
                    reason: None,
                    tool_id: Some("sub-tool".into()),
                },
            ],
        )
        .unwrap();
}

#[allow(clippy::unwrap_used)]
fn steps_and_approvals(
    workspace: &Workspace,
    chat: &Chat,
) -> (
    Vec<ticketd_core::ChatTool>,
    Vec<ticketd_core::ChatInteraction>,
) {
    let items = workspace.chat_snapshot(&chat.id, 500).unwrap().items;
    let tools = items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) => Some(tool.clone()),
            _ => None,
        })
        .collect();
    let asks = items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Interaction(ask) => Some(ask.clone()),
            _ => None,
        })
        .collect();
    (tools, asks)
}

#[test]
fn a_sub_agents_step_and_approval_need_no_turn_and_keep_their_owner() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    // The main agent's records are owned by it and keep their turn, as before.
    start_turn(&mut workspace, &chat, "First", "turn-1");
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::Tool {
                tool_id: "main-tool".into(),
                turn_id: Some("turn-1".into()),
                owner: ChatOwner::Main,
                name: "Read".into(),
                input: "src/lib.rs".into(),
                state: ChatToolState::Completed,
                output: None,
            }],
        )
        .unwrap();
    record_turnless_sub_agent_work(&mut workspace, &chat);

    let (tools, asks) = steps_and_approvals(&workspace, &chat);
    let main = tools.iter().find(|tool| tool.id == "main-tool").unwrap();
    assert_eq!(
        (main.turn_id.as_deref(), &main.owner),
        (Some("turn-1"), &ChatOwner::Main)
    );
    let sub = tools.iter().find(|tool| tool.id == "sub-tool").unwrap();
    assert_eq!((sub.turn_id.as_deref(), &sub.owner), (None, &sub_agent()));
    assert_eq!(
        (asks[0].turn_id.as_deref(), &asks[0].owner),
        (None, &sub_agent())
    );

    // Repeating an observation leaves the record, owner included, as it was.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::Tool {
                tool_id: "sub-tool".into(),
                turn_id: Some("turn-1".into()),
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: "cargo test".into(),
                state: ChatToolState::Completed,
                output: Some("ok".into()),
            }],
        )
        .unwrap();
    let (tools, _) = steps_and_approvals(&workspace, &chat);
    let sub = tools.iter().find(|tool| tool.id == "sub-tool").unwrap();
    assert_eq!(
        (sub.state, sub.turn_id.as_deref(), &sub.owner),
        (ChatToolState::Completed, None, &sub_agent())
    );

    // A turn that is named must still be this Chat's.
    assert!(matches!(
        workspace.record_chat_observations(
            &chat.id,
            vec![ChatObservation::Tool {
                tool_id: "stray".into(),
                turn_id: Some("nope".into()),
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            }],
        ),
        Err(Error::Chat(_))
    ));
}

#[test]
fn history_pages_include_turnless_records() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "First", "turn-1");
    end_turn(&mut workspace, &chat, "turn-1");
    record_turnless_sub_agent_work(&mut workspace, &chat);

    let snapshot = workspace.chat_snapshot(&chat.id, 500).unwrap();
    let last = snapshot.items.len();
    let positions: Vec<i64> = snapshot
        .items
        .iter()
        .map(|item| match item {
            ChatItem::Session(item) => item.position,
            ChatItem::Message(item) => item.position,
            ChatItem::Turn(item) => item.position,
            ChatItem::Tool(item) => item.position,
            ChatItem::Interaction(item) => item.position,
            ChatItem::Notice(item) => item.position,
            ChatItem::SubAgentRun(item) => item.position,
        })
        .collect();
    let newest = *positions.iter().max().unwrap();
    // Page two items back from the newest; the turnless pair is what lies after.
    let page = workspace
        .chat_history(&chat.id, newest + 1, last - 1)
        .unwrap();
    let ids: Vec<&str> = page
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Tool(tool) => Some(tool.id.as_str()),
            ChatItem::Interaction(ask) => Some(ask.id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(ids, ["sub-tool", "sub-ask"]);
    let older = workspace.chat_history(&chat.id, newest - 1, 1).unwrap();
    assert_eq!(older.items.len(), 1);
}

#[test]
fn losing_contact_ends_turnless_work_and_it_outlives_a_turns_end() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "First", "turn-1");
    record_turnless_sub_agent_work(&mut workspace, &chat);
    // A turn ending does not touch what no turn owns.
    end_turn(&mut workspace, &chat, "turn-1");
    let (tools, asks) = steps_and_approvals(&workspace, &chat);
    assert_eq!(tools[0].state, ChatToolState::Running);
    assert_eq!(asks[0].state, ChatInteractionState::Pending);

    // With no active turn, the running Step and open request still count as live work.
    assert_eq!(
        workspace
            .mark_chat_contact_lost(None, "the harness process exited", "contact_lost")
            .unwrap(),
        vec![chat.id.clone()]
    );
    let (tools, asks) = steps_and_approvals(&workspace, &chat);
    assert_eq!(tools[0].state, ChatToolState::Unknown);
    assert_eq!(asks[0].state, ChatInteractionState::Expired);
}

#[test]
fn the_owner_and_the_missing_turn_are_exported_and_survive_backup_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    start_turn(&mut workspace, &chat, "First", "turn-1");
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::Tool {
                tool_id: "main-tool".into(),
                turn_id: Some("turn-1".into()),
                owner: ChatOwner::Main,
                name: "Read".into(),
                input: "src/lib.rs".into(),
                state: ChatToolState::Completed,
                output: None,
            }],
        )
        .unwrap();
    record_turnless_sub_agent_work(&mut workspace, &chat);

    let export = workspace.export().unwrap();
    let row = |table: &str, id: &str| {
        export[table]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    let sub_tool = row("chat_tools", "sub-tool");
    assert_eq!(sub_tool["sub_agent_id"], "agent-1");
    assert!(sub_tool["turn_id"].is_null());
    let sub_ask = row("chat_interactions", "sub-ask");
    assert_eq!(sub_ask["sub_agent_id"], "agent-1");
    assert!(sub_ask["turn_id"].is_null());
    let main_tool = row("chat_tools", "main-tool");
    assert!(main_tool["sub_agent_id"].is_null());
    assert_eq!(main_tool["turn_id"], "turn-1");

    let saved = workspace.chat_snapshot(&chat.id, 500).unwrap();
    workspace.backup(&backup).unwrap();
    drop(workspace);
    let restored_path = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(&restored_path).unwrap();
    assert_eq!(restored.chat_snapshot(&chat.id, 500).unwrap(), saved);
}

#[test]
fn upgrading_from_format_104_makes_existing_steps_and_approvals_main_agent_work() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    old_chat_workspace(&path, 104, "completed");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "INSERT INTO chat_tools (id, chat_id, position, turn_id, name, input, state) \
             VALUES ('tool-1', 'chat-1', 2, 'turn-1', 'Bash', 'ls', 'completed');
         INSERT INTO chat_interactions (id, chat_id, position, turn_id, kind, prompt, state) \
             VALUES ('ask-1', 'chat-1', 3, 'turn-1', 'approval', 'Allow ls?', 'answered');",
    )
    .unwrap();
    drop(db);

    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.chat("chat-1").unwrap();
    let (tools, asks) = steps_and_approvals(&workspace, &chat);
    assert_eq!(
        (tools[0].turn_id.as_deref(), &tools[0].owner),
        (Some("turn-1"), &ChatOwner::Main)
    );
    assert_eq!(
        (asks[0].turn_id.as_deref(), &asks[0].owner),
        (Some("turn-1"), &ChatOwner::Main)
    );
    // The upgraded tables take turnless records.
    record_turnless_sub_agent_work(&mut workspace, &chat);
    let (tools, _) = steps_and_approvals(&workspace, &chat);
    assert_eq!(tools.len(), 2);
}

// --- Sub-agents ---------------------------------------------------------------------

fn start_sub_agent(native_id: &str, run: Option<&str>, turn: Option<&str>) -> ChatObservation {
    ChatObservation::SubAgentStarted {
        native_id: native_id.into(),
        parent: None,
        tool_id: Some("tool-agent".into()),
        turn_id: turn.map(str::to_owned),
        native_run_id: run.map(str::to_owned),
        background: false,
        payload: r#"{"description":"Find limiter bypasses","subagent_type":"Explore"}"#.into(),
    }
}

fn end_sub_agent(native_id: &str, run: Option<&str>, state: ChatSubAgentState) -> ChatObservation {
    ChatObservation::SubAgentEnded {
        native_id: native_id.into(),
        native_run_id: run.map(str::to_owned),
        state,
        stopped_by: None,
        stop_reason: None,
        detail: None,
    }
}

#[allow(clippy::unwrap_used)]
fn sub_agents(workspace: &Workspace, chat: &Chat) -> Vec<ChatSubAgent> {
    workspace.chat_snapshot(&chat.id, 500).unwrap().sub_agents
}

#[allow(clippy::unwrap_used)]
fn run_rows(workspace: &Workspace, chat: &Chat) -> Vec<ChatSubAgentRun> {
    workspace
        .chat_snapshot(&chat.id, 500)
        .unwrap()
        .items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::SubAgentRun(run) => Some(run),
            _ => None,
        })
        .collect()
}

#[test]
fn a_sub_agent_is_one_record_per_chat_and_native_id_with_its_parent_and_starting_step() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "Review it", "turn-1");
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("agent-1", Some("run-a"), Some("turn-1")),
                ChatObservation::SubAgentStarted {
                    native_id: "agent-2".into(),
                    parent: Some("agent-1".into()),
                    tool_id: Some("tool-nested".into()),
                    turn_id: Some("turn-1".into()),
                    native_run_id: None,
                    background: true,
                    payload: r#"{"description":"Check the tests"}"#.into(),
                },
                // The same start again changes nothing.
                start_sub_agent("agent-1", Some("run-a"), Some("turn-1")),
            ],
        )
        .unwrap();
    let records = sub_agents(&workspace, &chat);
    assert_eq!(records.len(), 2);
    let first = &records[0];
    assert_eq!(first.native_id, "agent-1");
    assert_eq!(first.parent, None);
    assert_eq!(first.tool_id.as_deref(), Some("tool-agent"));
    assert_eq!(
        first.said("description").as_deref(),
        Some("Find limiter bypasses")
    );
    assert_eq!(first.said("subagent_type").as_deref(), Some("Explore"));
    assert!(!first.background);
    assert_eq!(first.runs.len(), 1);
    assert_eq!(
        first.latest().map(|run| run.state),
        Some(ChatSubAgentState::Running)
    );
    assert_eq!(
        first.latest().and_then(|run| run.turn_id.as_deref()),
        Some("turn-1")
    );
    let nested = &records[1];
    assert_eq!(nested.parent.as_deref(), Some("agent-1"));
    assert!(nested.background);
    // Each run is a row of the Chat's history, in the order they began.
    let rows = run_rows(&workspace, &chat);
    assert_eq!(
        rows.iter()
            .map(|run| run.sub_agent.as_str())
            .collect::<Vec<_>>(),
        ["agent-1", "agent-2"]
    );
    assert!(rows[0].position < rows[1].position);
}

#[test]
fn a_resumed_sub_agent_adds_a_run_and_a_late_frame_of_the_earlier_run_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let first_run_usage = || ChatObservation::SubAgentUpdated {
        native_id: "agent-1".to_owned(),
        native_run_id: Some("run-a".to_owned()),
        background: None,
        payload: Some(r#"{"usage":{"total_tokens":250}}"#.to_owned()),
    };
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("agent-1", Some("run-a"), None),
                first_run_usage(),
                end_sub_agent("agent-1", Some("run-a"), ChatSubAgentState::Completed),
                start_sub_agent("agent-1", Some("run-b"), None),
            ],
        )
        .unwrap();
    let record = &sub_agents(&workspace, &chat)[0];
    assert_eq!(
        record
            .runs
            .iter()
            .map(|run| (run.run, run.state))
            .collect::<Vec<_>>(),
        [
            (1, ChatSubAgentState::Completed),
            (2, ChatSubAgentState::Running)
        ]
    );
    // The notification of run a arrives again, late: run b is not ended by it.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                first_run_usage(),
                end_sub_agent("agent-1", Some("run-a"), ChatSubAgentState::Failed),
            ],
        )
        .unwrap();
    let record = &sub_agents(&workspace, &chat)[0];
    assert_eq!(
        record.latest().map(|run| run.state),
        Some(ChatSubAgentState::Running)
    );
    assert_eq!(record.runs[0].state, ChatSubAgentState::Completed);
    assert!(
        serde_json::from_str::<serde_json::Value>(&record.payload)
            .unwrap()
            .get("usage")
            .is_none()
    );
    assert_eq!(run_rows(&workspace, &chat).len(), 2);
}

// --- Restart: sub-agents lost, and the note the next message carries ---------------------

#[test]
fn contact_lost_in_a_chat_where_no_turn_ran_loses_its_running_sub_agents_and_holds_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    // A background sub-agent from an earlier session, a finished one, and one running now:
    // no turn is active, none ever had a Step running.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("done", Some("run-a"), None),
                end_sub_agent("done", Some("run-a"), ChatSubAgentState::Completed),
                start_sub_agent("agent-1", Some("run-b"), None),
                start_sub_agent("agent-2", Some("run-c"), None),
            ],
        )
        .unwrap();
    assert!(workspace.chat_restart_notice(&chat.id).unwrap().is_empty());

    let lost = workspace
        .mark_chat_contact_lost(None, "ticketd was restarted", "contact_lost")
        .unwrap();
    assert_eq!(lost, std::slice::from_ref(&chat.id));

    let states: Vec<_> = sub_agents(&workspace, &chat)
        .iter()
        .map(|record| (record.native_id.clone(), record.latest().unwrap().state))
        .collect();
    assert_eq!(
        states,
        [
            ("done".to_owned(), ChatSubAgentState::Completed),
            ("agent-1".to_owned(), ChatSubAgentState::Lost),
            ("agent-2".to_owned(), ChatSubAgentState::Lost),
        ]
    );
    // The Chat holds a notice naming the two lost ones, in the view's data and by the reader.
    let snapshot = workspace.chat_snapshot(&chat.id, 500).unwrap();
    assert_eq!(snapshot.chat.restart_notice, ["agent-1", "agent-2"]);
    let told: Vec<_> = workspace
        .chat_restart_notice(&chat.id)
        .unwrap()
        .into_iter()
        .map(|record| record.native_id)
        .collect();
    assert_eq!(told, ["agent-1", "agent-2"]);

    // Nothing running was lost the second time: the notice stays as it was.
    workspace
        .mark_chat_contact_lost(None, "again", "contact_lost")
        .unwrap();
    assert_eq!(
        workspace
            .chat_snapshot(&chat.id, 500)
            .unwrap()
            .chat
            .restart_notice,
        ["agent-1", "agent-2"]
    );
}

#[test]
fn a_lost_sub_agent_the_main_agent_resumes_leaves_the_notice_as_a_new_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("agent-1", Some("run-a"), None),
                start_sub_agent("agent-2", Some("run-b"), None),
            ],
        )
        .unwrap();
    workspace
        .mark_chat_contact_lost(None, "quit", "contact_lost")
        .unwrap();
    // Claude resumes agent-1 by itself before the person writes: a second run.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![start_sub_agent("agent-1", Some("run-d"), None)],
        )
        .unwrap();
    let records = sub_agents(&workspace, &chat);
    assert_eq!(
        records[0]
            .runs
            .iter()
            .map(|run| run.state)
            .collect::<Vec<_>>(),
        [ChatSubAgentState::Lost, ChatSubAgentState::Running]
    );
    let told: Vec<_> = workspace
        .chat_restart_notice(&chat.id)
        .unwrap()
        .into_iter()
        .map(|record| record.native_id)
        .collect();
    assert_eq!(told, ["agent-2"], "only what is still lost is told");
    assert_eq!(
        workspace
            .chat_snapshot(&chat.id, 500)
            .unwrap()
            .chat
            .restart_notice,
        ["agent-2"]
    );
}

#[test]
fn the_note_is_stored_on_the_message_that_carries_it_and_clears_the_notice() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace
        .record_chat_observations(&chat.id, vec![start_sub_agent("agent-1", None, None)])
        .unwrap();
    workspace
        .mark_chat_contact_lost(None, "quit", "contact_lost")
        .unwrap();
    let input = workspace
        .save_chat_input(None, &chat.id, "Pick the review back up")
        .unwrap();
    let note = ticketd_core::ChatMessageNote {
        kind: ticketd_core::ChatMessageNoteKind::LostSubAgents,
        sub_agents: vec!["agent-1".into()],
        background_tasks: Vec::new(),
        text: "From ticketd: this sub-agent was lost.".into(),
    };
    let since = workspace.chat_change_sequence().unwrap();
    workspace
        .record_chat_message_note(&chat.id, &input.id, &note)
        .unwrap();

    assert_eq!(
        message(&workspace, &chat, &input.id).note,
        Some(note.clone())
    );
    let snapshot = workspace.chat_snapshot(&chat.id, 500).unwrap();
    assert!(snapshot.chat.restart_notice.is_empty());
    assert!(workspace.chat_restart_notice(&chat.id).unwrap().is_empty());
    // The sub-agent itself is still lost; only the telling is done.
    assert_eq!(
        sub_agents(&workspace, &chat)[0].latest().unwrap().state,
        ChatSubAgentState::Lost
    );
    // A follower learns of both: the Chat (its notice) and the message (its note).
    let ChatCatchUp::Changes { changes, .. } =
        workspace.chat_changes(&chat.id, since, 100).unwrap()
    else {
        panic!("expected changes");
    };
    assert!(changes.iter().any(
        |change| matches!(&change.record, ChatRecord::Chat(chat) if chat.restart_notice.is_empty())
    ));
    assert!(changes.iter().any(|change| matches!(
        &change.record,
        ChatRecord::Item(ChatItem::Message(message)) if message.note == Some(note.clone())
    )));

    // A message that is not there is refused.
    assert!(
        workspace
            .record_chat_message_note(&chat.id, "no-such-message", &note)
            .is_err()
    );
}

#[test]
fn a_resumed_run_keeps_the_step_that_resumed_it_and_the_first_run_leaves_it_to_the_record() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let resume = |run: &str, tool: &str| ChatObservation::SubAgentStarted {
        native_id: "agent-1".into(),
        parent: None,
        tool_id: Some(tool.into()),
        turn_id: None,
        native_run_id: Some(run.into()),
        background: true,
        payload: "{}".into(),
    };
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                resume("run-a", "tool-agent"),
                end_sub_agent("agent-1", Some("run-a"), ChatSubAgentState::Completed),
                resume("run-b", "tool-send"),
            ],
        )
        .unwrap();
    let record = &sub_agents(&workspace, &chat)[0];
    assert_eq!(record.tool_id.as_deref(), Some("tool-agent"));
    assert_eq!(
        record
            .runs
            .iter()
            .map(|run| run.tool_id.as_deref())
            .collect::<Vec<_>>(),
        [None, Some("tool-send")]
    );
}

#[test]
fn a_resume_keeps_what_the_sub_agent_was_first_asked() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let started = |run: &str, prompt: &str| ChatObservation::SubAgentStarted {
        native_id: "agent-1".into(),
        parent: None,
        tool_id: None,
        turn_id: None,
        native_run_id: Some(run.into()),
        background: true,
        payload: format!(r#"{{"description":"Find limiter bypasses","prompt":"{prompt}"}}"#),
    };
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                started("run-a", "Find every way around the limiter."),
                end_sub_agent("agent-1", Some("run-a"), ChatSubAgentState::Completed),
                started("run-b", "Also check retries."),
            ],
        )
        .unwrap();
    let record = &sub_agents(&workspace, &chat)[0];
    assert_eq!(
        record.said("prompt").as_deref(),
        Some("Find every way around the limiter.")
    );
    assert_eq!(
        record.said("description").as_deref(),
        Some("Find limiter bypasses")
    );
}

#[test]
fn a_late_announcement_fills_in_whose_sub_agent_it_is_without_another_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let started = |parent: Option<&str>, tool: Option<&str>| ChatObservation::SubAgentStarted {
        native_id: "agent-g".into(),
        parent: parent.map(str::to_owned),
        tool_id: tool.map(str::to_owned),
        turn_id: None,
        native_run_id: Some("run-a".into()),
        background: true,
        payload: "{}".into(),
    };
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                started(None, None),
                end_sub_agent("agent-g", Some("run-a"), ChatSubAgentState::Completed),
                started(Some("agent-c"), Some("tool-spawn")),
                // What is known stays: a later guess does not replace it.
                started(Some("agent-x"), Some("tool-other")),
            ],
        )
        .unwrap();
    let record = &sub_agents(&workspace, &chat)[0];
    assert_eq!(record.parent.as_deref(), Some("agent-c"));
    assert_eq!(record.tool_id.as_deref(), Some("tool-spawn"));
    assert_eq!(record.runs.len(), 1);
    assert_eq!(record.runs[0].state, ChatSubAgentState::Completed);
}

#[test]
fn a_stopped_run_records_who_stopped_it_and_an_ended_run_stays_ended() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("agent-1", Some("run-a"), None),
                ChatObservation::SubAgentEnded {
                    native_id: "agent-1".into(),
                    native_run_id: Some("run-a".into()),
                    state: ChatSubAgentState::Stopped,
                    stopped_by: Some(ChatSubAgentStopper::MainAgent),
                    stop_reason: Some("ignored for the main agent".into()),
                    detail: Some("ignored for a stopped run".into()),
                },
                end_sub_agent("agent-1", Some("run-a"), ChatSubAgentState::Completed),
            ],
        )
        .unwrap();
    let run = &sub_agents(&workspace, &chat)[0].runs[0];
    assert_eq!(run.state, ChatSubAgentState::Stopped);
    assert_eq!(run.stopped_by, Some(ChatSubAgentStopper::MainAgent));
    assert!(run.ended_at.is_some());
    // A run cannot end as running.
    assert!(
        workspace
            .record_chat_observations(
                &chat.id,
                vec![end_sub_agent("agent-1", None, ChatSubAgentState::Running)],
            )
            .is_err()
    );
}

#[test]
fn the_foreground_runs_of_a_turn_end_with_it_and_a_background_run_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "Review it", "turn-1");
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("fore", Some("run-a"), Some("turn-1")),
                ChatObservation::SubAgentStarted {
                    native_id: "back".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: Some("turn-1".into()),
                    native_run_id: Some("run-b".into()),
                    background: true,
                    payload: "{}".into(),
                },
                ChatObservation::TurnEnded {
                    turn_id: "turn-1".into(),
                    state: ChatTurnState::Interrupted,
                    detail: None,
                    problem: None,
                    problem_resets_at: None,
                    ending: Some("stopped_by_ticketd:turned_off".into()),
                },
            ],
        )
        .unwrap();
    let records = sub_agents(&workspace, &chat);
    let fore = records[0].latest().unwrap();
    assert_eq!(
        (fore.state, fore.stopped_by, fore.stop_reason.as_deref()),
        (
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Ticketd),
            Some("turned_off")
        )
    );
    assert_eq!(
        records[1].latest().unwrap().state,
        ChatSubAgentState::Running
    );

    // Contact lost: nothing says whether the background one still runs.
    workspace
        .mark_chat_contact_lost(Some(&chat.id), "ticketd quit", "contact_lost")
        .unwrap();
    assert_eq!(
        sub_agents(&workspace, &chat)[1].latest().unwrap().state,
        ChatSubAgentState::Lost
    );
}

#[test]
fn a_sub_agents_change_reaches_a_follower_as_its_record_and_its_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let since = workspace.chat_change_sequence().unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![start_sub_agent("agent-1", Some("run-a"), None)],
        )
        .unwrap();
    let ticketd_core::ChatCatchUp::Changes { changes, .. } =
        workspace.chat_changes(&chat.id, since, 100).unwrap()
    else {
        panic!("expected changes");
    };
    let kinds: Vec<&str> = changes
        .iter()
        .map(|change| match &change.record {
            ChatRecord::SubAgent(_) => "record",
            ChatRecord::Item(ChatItem::SubAgentRun(_)) => "run",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["record", "run"]);
}

#[test]
fn upgrading_from_format_104_gives_a_chat_no_sub_agents_and_the_tables_take_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    old_chat_workspace(&path, 104, "completed");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.chat("chat-1").unwrap();
    assert!(sub_agents(&workspace, &chat).is_empty());
    workspace
        .record_chat_observations(
            &chat.id,
            vec![start_sub_agent("agent-1", None, Some("turn-1"))],
        )
        .unwrap();
    assert_eq!(sub_agents(&workspace, &chat).len(), 1);
}

#[test]
fn a_turn_the_harness_started_says_so_and_a_stop_of_sub_agents_with_no_turn_is_counted() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::SubAgentStarted {
                    native_id: "task_a".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: None,
                    background: true,
                    payload: "{}".into(),
                },
                ChatObservation::TurnStarted {
                    turn_id: "turn-1".into(),
                    native_turn_id: Some("local-turn-1".into()),
                    origin: Some(ticketd_core::ChatTurnOrigin {
                        by: ticketd_core::ChatTurnStarter::Harness,
                        sub_agent: Some("task_a".into()),
                    }),
                    harness: None,
                    native_session_id: None,
                },
                ChatObservation::SubAgentsStopped {
                    notice_id: "stopped-1".into(),
                    count: 2,
                },
            ],
        )
        .unwrap();
    let snapshot = workspace.chat_snapshot(&chat.id, 100).unwrap();
    let turn = snapshot
        .items
        .iter()
        .find_map(|item| match item {
            ChatItem::Turn(turn) => Some(turn),
            _ => None,
        })
        .expect("the turn");
    let origin = turn.origin.as_ref().expect("labelled");
    assert_eq!(origin.by, ticketd_core::ChatTurnStarter::Harness);
    assert_eq!(origin.sub_agent.as_deref(), Some("task_a"));
    let notice = snapshot
        .items
        .iter()
        .find_map(|item| match item {
            ChatItem::Notice(notice) => Some(notice),
            _ => None,
        })
        .expect("the note");
    assert_eq!(notice.sub_agents_stopped, Some(2));
    assert_eq!(notice.text, "You stopped 2 sub-agents.");
    assert!(!notice.from_harness);
}

#[test]
fn a_resumed_sub_agent_is_accepted_in_arrival_order_whatever_its_run_ids_sort_like() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    // Run IDs that are random: the resume's ID sorts before the first run's.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("agent-1", Some("f7c1-first"), None),
                end_sub_agent("agent-1", Some("f7c1-first"), ChatSubAgentState::Completed),
                start_sub_agent("agent-1", Some("0a3e-second"), None),
            ],
        )
        .unwrap();
    let states = |workspace: &Workspace| {
        sub_agents(workspace, &chat)[0]
            .runs
            .iter()
            .map(|run| (run.run, run.state))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        states(&workspace),
        [
            (1, ChatSubAgentState::Completed),
            (2, ChatSubAgentState::Running)
        ]
    );
    // Late output of the first run still changes nothing.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![end_sub_agent(
                "agent-1",
                Some("f7c1-first"),
                ChatSubAgentState::Failed,
            )],
        )
        .unwrap();
    assert_eq!(states(&workspace)[1], (2, ChatSubAgentState::Running));
    // The resume's own end is taken.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![end_sub_agent(
                "agent-1",
                Some("0a3e-second"),
                ChatSubAgentState::Completed,
            )],
        )
        .unwrap();
    assert_eq!(states(&workspace)[1], (2, ChatSubAgentState::Completed));
}

#[test]
fn a_name_the_harness_gives_a_running_run_later_is_kept_to_recognise_its_late_end() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    // The first start names no run; a second start names the same running run.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("agent-1", None, None),
                start_sub_agent("agent-1", Some("run-a"), None),
                end_sub_agent("agent-1", Some("run-a"), ChatSubAgentState::Completed),
                start_sub_agent("agent-1", Some("run-b"), None),
            ],
        )
        .unwrap();
    let runs = |workspace: &Workspace| {
        sub_agents(workspace, &chat)[0]
            .runs
            .iter()
            .map(|run| (run.run, run.native_run_id.clone(), run.state))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        runs(&workspace),
        [
            (1, Some("run-a".to_owned()), ChatSubAgentState::Completed),
            (2, Some("run-b".to_owned()), ChatSubAgentState::Running)
        ]
    );
    // The first run's end repeated: it must not end the newer run.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![end_sub_agent(
                "agent-1",
                Some("run-a"),
                ChatSubAgentState::Failed,
            )],
        )
        .unwrap();
    assert_eq!(runs(&workspace)[1].2, ChatSubAgentState::Running);
}

#[test]
fn an_older_runs_start_does_not_change_what_the_record_says_of_the_current_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let background = |run: &str, background: bool, payload: &str| {
        let mut started = start_sub_agent("agent-1", Some(run), None);
        if let ChatObservation::SubAgentStarted {
            background: flag,
            payload: said,
            ..
        } = &mut started
        {
            *flag = background;
            *said = payload.into();
        }
        started
    };
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                background("run-1", false, r#"{"description":"First"}"#),
                end_sub_agent("agent-1", Some("run-1"), ChatSubAgentState::Completed),
                background("run-2", true, r#"{"description":"Second"}"#),
                // The first run's start arrives again, late.
                background("run-1", false, r#"{"description":"First, again"}"#),
            ],
        )
        .unwrap();
    let record = &sub_agents(&workspace, &chat)[0];
    assert!(record.background);
    assert_eq!(record.said("description").as_deref(), Some("Second"));
    assert_eq!(record.runs.len(), 2);
}

#[test]
fn the_chat_list_shows_a_harness_started_active_turn_with_its_origin() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: "turn-1".into(),
                native_turn_id: None,
                origin: Some(ticketd_core::ChatTurnOrigin {
                    by: ticketd_core::ChatTurnStarter::Harness,
                    sub_agent: Some("task_a".into()),
                }),
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    let summaries = workspace.chat_summaries(ChatListFilter::Active).unwrap();
    let active = summaries
        .iter()
        .find(|summary| summary.chat.id == chat.id)
        .and_then(|summary| summary.chat.active_turn.as_ref())
        .expect("the active turn is listed");
    let origin = active.origin.as_ref().expect("labelled");
    assert_eq!(origin.by, ticketd_core::ChatTurnStarter::Harness);
    assert_eq!(origin.sub_agent.as_deref(), Some("task_a"));
}

#[test]
fn a_chat_list_reads_a_running_turn_as_the_chat_itself_does() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "Fix the login", "turn-1");

    let running = workspace.chat(&chat.id).unwrap().active_turn;
    let turn = running.as_ref().expect("the Turn runs");
    assert_eq!(
        (turn.harness.as_str(), turn.model.as_deref()),
        (chat.harness.as_str(), None)
    );

    let listed = workspace.list_chats(ChatListFilter::Active).unwrap();
    let summaries = workspace.chat_summaries(ChatListFilter::Active).unwrap();
    assert_eq!(listed[0].active_turn, running);
    assert_eq!(summaries[0].chat.active_turn, running);
}

#[test]
fn a_streamed_checkpoint_requires_its_exact_byte_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    start_turn(&mut workspace, &chat, "First", "turn-1");
    let append = |offset, text: &str| ChatObservation::AssistantTextAppend {
        message_id: "streamed".into(),
        turn_id: "turn-1".into(),
        offset,
        text: text.into(),
    };
    let write = |workspace: &mut Workspace, observations| {
        workspace.record_chat_observations(&chat.id, observations)
    };
    assert!(write(&mut workspace, vec![append(1, "tail")]).is_err());
    assert!(write(&mut workspace, vec![append(0, "é"), append(1, "wrong")]).is_err());
    assert!(write(&mut workspace, vec![append(2, "tail")]).is_err());
    write(&mut workspace, vec![append(0, "é"), append(2, "tail")]).unwrap();
    assert!(write(&mut workspace, vec![append(2, "tail")]).is_err());
    assert_eq!(message(&workspace, &chat, "streamed").text, "étail");
}

#[test]
fn a_refused_direct_input_resyncs_a_reader_that_saw_it_pending() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![start_sub_agent("child", Some("run-1"), None)],
        )
        .unwrap();
    workspace
        .begin_chat_sub_agent_input(
            &chat.id,
            "child",
            "direct-attempt",
            "Check again",
            ChatSubmissionIntent::Steer,
        )
        .unwrap();
    let pending = workspace.chat_snapshot(&chat.id, 10).unwrap();
    let is_input = |item: &ChatItem| matches!(item, ChatItem::Message(message) if message.text == "Check again");
    assert!(pending.items.iter().any(is_input));

    assert!(
        !workspace
            .settle_chat_sub_agent_input(
                &chat.id,
                "child",
                "direct-attempt",
                ChatSubAgentInputOutcome::NotSent,
            )
            .unwrap()
    );

    assert!(matches!(
        workspace
            .chat_changes(&chat.id, pending.sequence, 10)
            .unwrap(),
        ChatCatchUp::Resync
    ));
    let current = workspace.chat_snapshot(&chat.id, 10).unwrap();
    assert!(!current.items.iter().any(is_input));
}

#[test]
fn uncertain_direct_input_does_not_join_the_main_chat_queue_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![start_sub_agent("child", Some("run-1"), None)],
        )
        .unwrap();
    workspace
        .begin_chat_sub_agent_input(
            &chat.id,
            "child",
            "direct-attempt",
            "Check again",
            ChatSubmissionIntent::Steer,
        )
        .unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    workspace
        .settle_chat_sub_agent_input(
            &chat.id,
            "child",
            "direct-attempt",
            ChatSubAgentInputOutcome::Uncertain,
        )
        .unwrap();

    let snapshot = workspace.chat_snapshot(&chat.id, 10).unwrap();
    let input = snapshot
        .items
        .iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.text == "Check again" => Some(message),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        input.owner,
        ChatOwner::SubAgent {
            native_id: "child".to_owned()
        }
    );
    assert_eq!(input.attempts[0].delivery, ChatDelivery::Uncertain);
    assert!(!input.queued);
    assert!(workspace.chat_queue(&chat.id).unwrap().is_empty());
    assert!(workspace.chat_first_input_text(&chat.id).unwrap().is_none());
    assert!(
        workspace
            .record_chat_resubmission(&chat.id, &input.id, "main-attempt")
            .is_err()
    );
    assert!(
        !workspace
            .settle_chat_sub_agent_input(
                &chat.id,
                "sibling",
                "direct-attempt",
                ChatSubAgentInputOutcome::Accepted {
                    native_run_id: "wrong".to_owned()
                }
            )
            .unwrap()
    );
    assert!(
        workspace
            .settle_chat_sub_agent_input(
                &chat.id,
                "child",
                "direct-attempt",
                ChatSubAgentInputOutcome::Accepted {
                    native_run_id: "run-1".to_owned()
                }
            )
            .unwrap()
    );
    let accepted = message(&workspace, &chat, &input.id);
    assert_eq!(accepted.native_sub_agent_run_id.as_deref(), Some("run-1"));
    assert_eq!(accepted.turn_id, None);
    assert_eq!(accepted.attempts[0].delivery, ChatDelivery::Acknowledged);
    let export = workspace.export().unwrap();
    let exported = export["chat_messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == input.id)
        .unwrap();
    assert_eq!(exported["sub_agent_id"], "child");
    assert_eq!(exported["native_sub_agent_run_id"], "run-1");
}

#[test]
fn a_sub_agents_message_has_its_owner_and_may_have_no_turn_and_is_exported_and_backed_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    start_turn(&mut workspace, &chat, "First", "turn-1");
    let said = |id: &str, turn: Option<&str>, owner: ChatOwner, text: &str| {
        ChatObservation::AssistantText {
            message_id: id.into(),
            turn_id: turn.map(str::to_owned),
            owner,
            text: text.into(),
            complete: true,
        }
    };
    let agent = || ChatOwner::SubAgent {
        native_id: "agent-1".into(),
    };
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                said("main-said", Some("turn-1"), ChatOwner::Main, "Reply"),
                said("sub-said", Some("turn-1"), agent(), "Looking"),
            ],
        )
        .unwrap();
    end_turn(&mut workspace, &chat, "turn-1");
    // After the turn: nothing owns it but the sub-agent.
    workspace
        .record_chat_observations(&chat.id, vec![said("sub-late", None, agent(), "Done")])
        .unwrap();

    let of = |workspace: &Workspace, id: &str| message(workspace, &chat, id);
    assert_eq!(of(&workspace, "main-said").owner, ChatOwner::Main);
    assert_eq!(of(&workspace, "sub-said").owner, agent());
    let late = of(&workspace, "sub-late");
    assert_eq!((late.owner, late.turn_id), (agent(), None));

    let export = workspace.export().unwrap();
    let row = |id: &str| {
        export["chat_messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row("sub-said")["sub_agent_id"], "agent-1");
    assert!(row("main-said")["sub_agent_id"].is_null());
    assert!(row("sub-late")["turn_id"].is_null());

    let saved = workspace.chat_snapshot(&chat.id, 500).unwrap();
    workspace.backup(&backup).unwrap();
    drop(workspace);
    let restored_path = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(&restored_path).unwrap();
    assert_eq!(restored.chat_snapshot(&chat.id, 500).unwrap(), saved);
}

#[test]
fn a_chat_with_sub_agents_runs_and_their_work_is_exported_and_survives_backup_and_restore() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    start_turn(&mut workspace, &chat, "Review the rate limiter", "turn-1");
    let nested = |parent: &str| ChatObservation::SubAgentStarted {
        native_id: "agent-2".into(),
        parent: Some(parent.to_owned()),
        tool_id: None,
        turn_id: Some("turn-1".into()),
        native_run_id: Some("run-2a".into()),
        background: true,
        payload: r#"{"description":"Read the tests"}"#.into(),
    };
    let mut work = start_sub_agent("agent-1", Some("run-1a"), Some("turn-1"));
    if let ChatObservation::SubAgentStarted { background, .. } = &mut work {
        *background = true;
    }
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                work,
                nested("agent-1"),
                ChatObservation::SubAgentUpdated {
                    native_id: "agent-1".into(),
                    native_run_id: Some("run-1a".into()),
                    background: None,
                    payload: Some(r#"{"model":"claude-haiku-5-5"}"#.into()),
                },
                ChatObservation::AssistantText {
                    message_id: "agent-1-said".into(),
                    turn_id: Some("turn-1".into()),
                    owner: ChatOwner::SubAgent {
                        native_id: "agent-1".into(),
                    },
                    text: "Reading the limiter".into(),
                    complete: true,
                },
            ],
        )
        .unwrap();
    end_turn(&mut workspace, &chat, "turn-1");
    // After the turn: the first sub-agent finishes, runs again (a resume), and a request of
    // the second waits; the second is stopped by ticketd, with its reason.
    record_turnless_sub_agent_work(&mut workspace, &chat);
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                end_sub_agent("agent-1", Some("run-1a"), ChatSubAgentState::Completed),
                ChatObservation::SubAgentStarted {
                    native_id: "agent-1".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: Some("run-1b".into()),
                    background: true,
                    payload: "{}".into(),
                },
                ChatObservation::SubAgentEnded {
                    native_id: "agent-2".into(),
                    native_run_id: Some("run-2a".into()),
                    state: ChatSubAgentState::Stopped,
                    stopped_by: Some(ChatSubAgentStopper::Ticketd),
                    stop_reason: Some("turned_off".into()),
                    detail: None,
                },
            ],
        )
        .unwrap();

    workspace
        .begin_chat_sub_agent_input(
            &chat.id,
            "agent-1",
            "direct-1",
            "Check again",
            ticketd_core::ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    workspace
        .settle_chat_sub_agent_input(
            &chat.id,
            "agent-1",
            "direct-1",
            ticketd_core::ChatSubAgentInputOutcome::AcceptedEnded {
                native_run_id: "run-1c".into(),
                state: ChatSubAgentState::Failed,
                stopped_by: None,
                detail: Some("The check failed".into()),
            },
        )
        .unwrap();

    // What a person would see of them, before anything is copied.
    let saved = workspace.chat_snapshot(&chat.id, 500).unwrap();
    let find = |native_id: &str| {
        saved
            .sub_agents
            .iter()
            .find(|record| record.native_id == native_id)
            .unwrap()
            .clone()
    };
    let first = find("agent-1");
    assert_eq!(first.runs.len(), 3);
    assert_eq!(first.runs[0].state, ChatSubAgentState::Completed);
    assert_eq!(first.latest().unwrap().state, ChatSubAgentState::Running);
    assert_eq!(first.runs[2].state, ChatSubAgentState::Failed);
    assert!(first.runs[2].terminal_only);
    assert_eq!(first.said("model").as_deref(), Some("claude-haiku-5-5"));
    let second = find("agent-2");
    assert_eq!(second.parent.as_deref(), Some("agent-1"));
    let run = second.latest().unwrap();
    assert_eq!(
        (run.state, run.stopped_by, run.stop_reason.as_deref()),
        (
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Ticketd),
            Some("turned_off")
        )
    );

    // Both tables are exported, with their rows and their parent link.
    let export = workspace.export().unwrap();
    let rows = |table: &str| export[table].as_array().unwrap().clone();
    assert_eq!(rows("chat_sub_agents").len(), 2);
    assert_eq!(rows("chat_sub_agent_runs").len(), 4);
    assert!(rows("chat_sub_agent_runs").iter().any(|row| {
        row["native_run_id"] == "run-1c" && row["state"] == "failed" && row["terminal_only"] == 1
    }));
    assert!(
        rows("chat_messages").iter().any(|row| {
            row["text"] == "Check again" && row["native_sub_agent_run_id"] == "run-1c"
        })
    );
    assert!(
        rows("chat_sub_agents")
            .iter()
            .any(|row| row["native_id"] == "agent-2" && row["parent_native_id"] == "agent-1")
    );
    assert!(
        rows("chat_sub_agent_runs")
            .iter()
            .any(|row| row["state"] == "stopped" && row["stop_reason"] == "turned_off")
    );

    workspace.backup(&backup).unwrap();
    drop(workspace);
    let restored_path = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let restored = Workspace::open(&restored_path).unwrap();
    let after = restored.chat_snapshot(&chat.id, 500).unwrap();
    assert_eq!(after.sub_agents, saved.sub_agents);
    assert_eq!(after, saved);
}

#[test]
fn main_agent_cli_writes_auto_link_qualifying_plans_and_tickets_with_suppression() {
    use ticketd_core::{
        ActivityPatch, BatchOperation, EvidenceInput, EvidenceKind, Status, TicketChange,
        TicketPatch, WriteRequest,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut host = Workspace::open(&path).unwrap();
    let mut cli = Workspace::open(&path).unwrap();

    let chat = host.create_chat(None, new_chat()).unwrap();
    cli.act_for_chat(&chat.id).unwrap();

    // Unknown / stale TICKETD_CHAT_ID must never fail a CLI write with a FK error.
    let mut stale_cli = Workspace::open(&path).unwrap();
    stale_cli.act_for_chat("missing-chat-id").unwrap();
    let ignored_ticket = stale_cli.create_ticket("Stale chat ticket").unwrap();
    assert!(!ignored_ticket.id.is_empty());

    // 1. Plan qualifying writes: create, rename, purpose, spec, document, add.
    let plan = cli.create_plan("Autonomous Linking").unwrap();
    assert_eq!(
        host.chat(&chat.id).unwrap().links,
        vec![ChatLink {
            kind: ChatLinkKind::Plan,
            id: plan.id.clone(),
        }]
    );

    let plan_for_rename = host.create_plan("Rename Target").unwrap();
    cli.change_plan(&plan_for_rename.id, Some("Renamed Plan"), None)
        .unwrap();
    let plan_for_purpose = host.create_plan("Purpose Target").unwrap();
    cli.set_plan_purpose(&plan_for_purpose.id, "Clear purpose")
        .unwrap();
    let spec_doc = host.create_document(Some("Spec Doc"), "Body").unwrap();
    let plan_for_spec = host.create_plan("Spec Target").unwrap();
    cli.set_plan_spec(&plan_for_spec.id, Some(&spec_doc.id))
        .unwrap();
    let attached_doc = host.create_document(Some("Attached Doc"), "Body").unwrap();
    let plan_for_doc = host.create_plan("Doc Target").unwrap();
    cli.set_plan_document(&plan_for_doc.id, &attached_doc.id, true)
        .unwrap();

    let existing_ticket = host.create_ticket("Existing member").unwrap();
    let plan_for_add = host.create_plan("Add Target").unwrap();
    cli.set_plan(&existing_ticket.reference, Some(&plan_for_add.id), None)
        .unwrap();

    // Creating member Tickets in a Plan links the Plan only (Plan-batch restraint).
    let plan_for_create = host.create_plan("Batch Create Target").unwrap();
    let member_ticket = cli
        .create_ticket_in_context("Plan member via create", None, Some(&plan_for_create.id))
        .unwrap();
    let plan_for_batch = host.create_plan("Batch Array Target").unwrap();
    let batch_created = cli
        .apply_batch(vec![
            BatchOperation::Create {
                name: "a".into(),
                title: "Batch member 1".into(),
                project_id: None,
            },
            BatchOperation::Change {
                ticket: "$a".into(),
                change: Box::new(TicketChange {
                    patch: TicketPatch {
                        plan_id: Some(Some(plan_for_batch.id.clone())),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            },
        ])
        .unwrap();
    let plan_for_write = host.create_plan("Write CreateWithContent Target").unwrap();
    let ticketd_core::WriteResult::Ticket(write_created) = cli
        .write_from_cli(
            None,
            WriteRequest::CreateTicketWithContent {
                title: "Write member".into(),
                body: "Details".into(),
                status: Status::Todo,
                project_id: None,
                plan_id: Some(plan_for_write.id.clone()),
                tags: Vec::new(),
                follow: false,
                blockers: Vec::new(),
                project_status: None,
                ticket_type: None,
                fields: Default::default(),
            },
        )
        .unwrap()
    else {
        panic!("expected ticket");
    };

    let links = host.chat(&chat.id).unwrap().links;
    for expected_plan in [
        &plan,
        &plan_for_rename,
        &plan_for_purpose,
        &plan_for_spec,
        &plan_for_doc,
        &plan_for_add,
        &plan_for_create,
        &plan_for_batch,
        &plan_for_write,
    ] {
        assert!(
            links.contains(&ChatLink {
                kind: ChatLinkKind::Plan,
                id: expected_plan.id.clone(),
            }),
            "expected Plan {} in {links:?}",
            expected_plan.name
        );
    }
    // None of the Documents or Plan-created/added member Tickets were linked.
    assert!(!links.iter().any(|l| l.kind == ChatLinkKind::Document));
    for skipped_ticket in [
        &existing_ticket,
        &member_ticket,
        &batch_created[0],
        &write_created,
    ] {
        assert!(
            !links.contains(&ChatLink {
                kind: ChatLinkKind::Ticket,
                id: skipped_ticket.id.clone(),
            }),
            "ticket {} should not auto-link on Plan batch/add",
            skipped_ticket.reference
        );
    }

    // 2. Standalone Ticket creation & qualifying Ticket updates link the Ticket.
    let solo = cli.create_ticket("Standalone ticket").unwrap();
    let changed_ticket = host.create_ticket("Changed ticket").unwrap();
    cli.change_ticket(
        &changed_ticket.reference,
        TicketPatch {
            status: Some(Status::InProgress),
            ..Default::default()
        },
    )
    .unwrap();
    let act_ticket = host.create_ticket("Activity add ticket").unwrap();
    cli.add_activity(&act_ticket.reference, "Progress", Some("claude-code"))
        .unwrap();
    let act_edit_ticket = host.create_ticket("Activity edit ticket").unwrap();
    let act = host
        .add_activity(&act_edit_ticket.reference, "Draft", None)
        .unwrap();
    cli.edit_activity(
        &act_edit_ticket.reference,
        &act.id,
        ActivityPatch {
            brief: Some("Revised".into()),
            editing_agent: Some("claude-code".into()),
        },
    )
    .unwrap();
    let ev_add_ticket = host.create_ticket("Evidence add ticket").unwrap();
    let ev = cli
        .add_evidence(
            &ev_add_ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::Verification,
                name: "tests".into(),
                value: "pass".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    let ev_edit_ticket = host.create_ticket("Evidence edit ticket").unwrap();
    let ev2 = host
        .add_evidence(
            &ev_edit_ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::Branch,
                name: "branch".into(),
                value: "feat/x".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    assert_ne!(ev.id, ev2.id);
    cli.edit_evidence(
        &ev_edit_ticket.reference,
        &ev2.id,
        EvidenceInput {
            kind: EvidenceKind::Branch,
            name: "branch".into(),
            value: "feat/y".into(),
            editing_agent: None,
        },
    )
    .unwrap();
    let batch_update_ticket = host.create_ticket("Batch update ticket").unwrap();
    cli.apply_ticket_change(
        &batch_update_ticket.reference,
        TicketChange {
            patch: TicketPatch {
                body: Some("Updated body".into()),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();

    let links = host.chat(&chat.id).unwrap().links;
    for linked_ticket in [
        &solo,
        &changed_ticket,
        &act_ticket,
        &act_edit_ticket,
        &ev_add_ticket,
        &ev_edit_ticket,
        &batch_update_ticket,
    ] {
        assert!(
            links.contains(&ChatLink {
                kind: ChatLinkKind::Ticket,
                id: linked_ticket.id.clone(),
            }),
            "expected Ticket {} in {links:?}",
            linked_ticket.reference
        );
    }
    // chat_summaries and chat_linked_records stay consistent with chat().
    assert_eq!(
        host.chat_summaries(ChatListFilter::Active).unwrap()[0]
            .chat
            .links,
        links
    );
    assert_eq!(
        host.chat_linked_records(&chat.id).unwrap().len(),
        links.len()
    );

    // 3. Non-triggering operations MUST NOT auto-link.
    let before_non_trigger = host.chat(&chat.id).unwrap().links;
    let doc_only = cli.create_document(Some("Doc only"), "Text").unwrap();
    cli.change_document(
        &doc_only.id,
        ticketd_core::DocumentPatch {
            body: Some("Edited".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let proj_dir = dir.path().join("proj");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let proj = cli
        .create_project("Proj", proj_dir.to_str().unwrap())
        .unwrap();
    let t_non = host.create_ticket("Non-triggering ops").unwrap();
    cli.set_ticket_document(&t_non.reference, &doc_only.id, true)
        .unwrap();
    cli.add_tag_as(&t_non.reference, "triage", None).unwrap();
    cli.remove_tag_as(&t_non.reference, "triage", None).unwrap();
    cli.set_reminder(&t_non.reference, Some("2030-01-01T00:00:00Z"))
        .unwrap();
    let t_blocker = host.create_ticket("Blocker").unwrap();
    cli.add_dependency(&t_blocker.reference, &t_non.reference, None)
        .unwrap();
    cli.apply_ticket_change(
        &t_non.reference,
        TicketChange {
            add_tags: vec!["tag-only".into()],
            ..Default::default()
        },
    )
    .unwrap();
    cli.set_trashed(&t_non.reference, true, None).unwrap();
    cli.set_trashed(&t_non.reference, false, None).unwrap();
    let t_plan_rem = host.create_ticket("In plan for remove").unwrap();
    let p_rem = host.create_plan("Remove plan").unwrap();
    host.set_plan(&t_plan_rem.reference, Some(&p_rem.id), None)
        .unwrap();
    cli.set_plan(&t_plan_rem.reference, None, None).unwrap();
    cli.set_plan_document(&p_rem.id, &doc_only.id, false)
        .unwrap();
    cli.change_plan(&p_rem.id, None, Some(true)).unwrap();
    let _ = proj;
    assert_eq!(host.chat(&chat.id).unwrap().links, before_non_trigger);

    // 4. Unlink suppression + manual re-link clearing + backup/restore & export.
    let solo_link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: solo.id.clone(),
    };
    host.set_chat_link(&chat.id, solo_link.clone(), false)
        .unwrap();
    assert!(!host.chat(&chat.id).unwrap().links.contains(&solo_link));

    // Subsequent qualifying write to suppressed Ticket does not re-link it.
    cli.change_ticket(
        &solo.reference,
        TicketPatch {
            title: Some("Edited after unlink".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!host.chat(&chat.id).unwrap().links.contains(&solo_link));

    // Export and backup/restore preserve suppressions.
    let export = host.export().unwrap();
    assert!(
        export["chat_link_suppressions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["chat_id"] == chat.id && row["target_id"] == solo.id)
    );
    assert!(export.get("chat_link_observations").is_none());

    let backup = dir.path().join("backup.sqlite3");
    host.backup(&backup).unwrap();
    let restored_path = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let mut restored_host = Workspace::open(&restored_path).unwrap();
    let mut restored_cli = Workspace::open(&restored_path).unwrap();
    restored_cli.act_for_chat(&chat.id).unwrap();
    restored_cli
        .add_activity(&solo.reference, "Still suppressed after restore", None)
        .unwrap();
    assert!(
        !restored_host
            .chat(&chat.id)
            .unwrap()
            .links
            .contains(&solo_link)
    );

    // Manual re-link clears suppression.
    restored_host
        .add_chat_links(&chat.id, std::slice::from_ref(&solo_link))
        .unwrap();
    let suppression_count: i64 = rusqlite::Connection::open(&restored_path)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM chat_link_suppressions
             WHERE chat_id = ?1 AND kind = 'ticket' AND target_id = ?2",
            rusqlite::params![&chat.id, &solo.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(suppression_count, 0);
    assert!(
        restored_host
            .chat(&chat.id)
            .unwrap()
            .links
            .contains(&solo_link)
    );
    restored_host
        .set_chat_link(&chat.id, solo_link.clone(), false)
        .unwrap();
    restored_cli
        .add_activity(
            &solo.reference,
            "Suppressed again after second unlink",
            None,
        )
        .unwrap();
    assert!(
        !restored_host
            .chat(&chat.id)
            .unwrap()
            .links
            .contains(&solo_link)
    );
}

#[test]
fn cli_chat_link_unlink_and_links_cover_all_kinds_idempotency_suppression_and_validation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let mut cli = Workspace::open(&path).unwrap();
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    cli.act_for_chat(&chat.id).unwrap();

    let ticket = workspace.create_ticket("Linked ticket").unwrap();
    let ticket_by_id = workspace.create_ticket("Linked by ID").unwrap();
    let plan = workspace.create_plan("Linked plan").unwrap();
    let document = workspace
        .create_document(Some("Linked doc"), "Body")
        .unwrap();
    let proj_dir = dir.path().join("proj");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let project = workspace
        .create_project("Linked project", proj_dir.to_str().unwrap())
        .unwrap();
    let archived_dir = dir.path().join("archived");
    std::fs::create_dir_all(&archived_dir).unwrap();
    let archived_project = workspace
        .create_project("Archived project", archived_dir.to_str().unwrap())
        .unwrap();
    workspace
        .set_project_archived(&archived_project.id, true)
        .unwrap();

    // Missing Chat and blank/missing target validation.
    assert!(matches!(
        workspace.cli_chat_link(
            "missing-chat",
            None,
            ChatLinkTarget::Ticket(ticket.reference.clone()),
        ),
        Err(Error::ChatNotFound(_))
    ));
    assert!(matches!(
        workspace.cli_chat_unlink(
            "missing-chat",
            None,
            ChatLinkTarget::Ticket(ticket.reference.clone()),
        ),
        Err(Error::ChatNotFound(_))
    ));
    assert!(matches!(
        workspace.cli_chat_links("missing-chat", None),
        Err(Error::ChatNotFound(_))
    ));
    assert!(matches!(
        workspace.cli_chat_link(&chat.id, None, ChatLinkTarget::Ticket("   ".into())),
        Err(Error::InvalidChatLinkTarget(_))
    ));
    assert!(matches!(
        workspace.cli_chat_unlink(&chat.id, None, ChatLinkTarget::Plan("".into())),
        Err(Error::InvalidChatLinkTarget(_))
    ));
    assert!(matches!(
        workspace.cli_chat_link(&chat.id, None, ChatLinkTarget::Ticket("T-XX99".into())),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        workspace.cli_chat_link(&chat.id, None, ChatLinkTarget::Plan("missing-plan".into())),
        Err(Error::PlanNotFound(_))
    ));
    assert!(matches!(
        workspace.cli_chat_link(
            &chat.id,
            None,
            ChatLinkTarget::Document("missing-doc".into())
        ),
        Err(Error::DocumentNotFound(_))
    ));
    assert!(matches!(
        workspace.cli_chat_link(
            &chat.id,
            None,
            ChatLinkTarget::Project("missing-proj".into())
        ),
        Err(Error::ProjectNotFound(_))
    ));
    assert!(matches!(
        workspace.cli_chat_link(
            &chat.id,
            None,
            ChatLinkTarget::Project(archived_project.id.clone()),
        ),
        Err(Error::ProjectArchived(_))
    ));

    // Link all 4 kinds (including Ticket by ref and Ticket by ID).
    workspace
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::Tool {
                tool_id: "call-1".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            }],
        )
        .unwrap();
    let seq_before = workspace.chat_change_sequence().unwrap();
    let res_ticket = workspace
        .cli_chat_link(
            &chat.id,
            Some("call-1"),
            ChatLinkTarget::Ticket(ticket.reference.clone()),
        )
        .unwrap();
    assert_eq!(
        res_ticket,
        CliChatLinkResult {
            scope: ChatLinkScope::Chat,
            chat_id: chat.id.clone(),
            sub_agent_id: None,
            kind: ChatLinkKind::Ticket,
            id: ticket.id.clone(),
            reference: Some(ticket.reference.clone()),
            changed: true,
        }
    );
    let seq_after_ticket = workspace.chat_change_sequence().unwrap();
    assert!(seq_after_ticket > seq_before);

    // Idempotent re-link does not emit chat_changes and reports changed = false.
    let res_ticket_repeat = workspace
        .cli_chat_link(&chat.id, None, ChatLinkTarget::Ticket(ticket.id.clone()))
        .unwrap();
    assert!(!res_ticket_repeat.changed);
    assert_eq!(res_ticket_repeat.id, ticket.id);
    assert_eq!(
        res_ticket_repeat.reference.as_deref(),
        Some(ticket.reference.as_str())
    );
    assert_eq!(workspace.chat_change_sequence().unwrap(), seq_after_ticket);

    let res_ticket_id = workspace
        .cli_chat_link(
            &chat.id,
            None,
            ChatLinkTarget::Ticket(ticket_by_id.id.clone()),
        )
        .unwrap();
    assert!(res_ticket_id.changed);
    assert_eq!(
        res_ticket_id.reference.as_deref(),
        Some(ticket_by_id.reference.as_str())
    );

    let res_plan = workspace
        .cli_chat_link(&chat.id, None, ChatLinkTarget::Plan(plan.id.clone()))
        .unwrap();
    assert_eq!(
        res_plan,
        CliChatLinkResult {
            scope: ChatLinkScope::Chat,
            chat_id: chat.id.clone(),
            sub_agent_id: None,
            kind: ChatLinkKind::Plan,
            id: plan.id.clone(),
            reference: None,
            changed: true,
        }
    );
    let res_doc = workspace
        .cli_chat_link(
            &chat.id,
            None,
            ChatLinkTarget::Document(document.id.clone()),
        )
        .unwrap();
    assert!(res_doc.changed);
    assert_eq!(res_doc.kind, ChatLinkKind::Document);
    assert_eq!(res_doc.reference, None);

    let res_proj = workspace
        .cli_chat_link(&chat.id, None, ChatLinkTarget::Project(project.id.clone()))
        .unwrap();
    assert!(res_proj.changed);
    assert_eq!(res_proj.kind, ChatLinkKind::Project);

    // cli_chat_links returns the same records as chat_linked_records.
    let listed = workspace.cli_chat_links(&chat.id, None).unwrap();
    assert_eq!(
        listed,
        CliChatLinksResult {
            scope: ChatLinkScope::Chat,
            chat_id: chat.id.clone(),
            sub_agent_id: None,
            links: workspace.chat_linked_records(&chat.id).unwrap(),
        }
    );
    assert_eq!(listed.links.len(), 5);
    assert_eq!(
        listed.links[0],
        ChatLinkedRecord {
            kind: ChatLinkKind::Ticket,
            id: ticket.id.clone(),
            reference: Some(ticket.reference.clone()),
            title: ticket.title.clone(),
            trashed: false,
        }
    );

    // Unlink removes link, emits chat_changes, and suppresses future auto-linking.
    let seq_before_unlink = workspace.chat_change_sequence().unwrap();
    let unlinked = workspace
        .cli_chat_unlink(
            &chat.id,
            None,
            ChatLinkTarget::Ticket(ticket.reference.clone()),
        )
        .unwrap();
    assert!(unlinked.changed);
    assert_eq!(unlinked.id, ticket.id);
    assert_eq!(
        unlinked.reference.as_deref(),
        Some(ticket.reference.as_str())
    );
    assert!(workspace.chat_change_sequence().unwrap() > seq_before_unlink);

    // Second unlink is a no-op for chat_links (changed = false, no chat_changes) and keeps suppression.
    let seq_before_repeat_unlink = workspace.chat_change_sequence().unwrap();
    let unlinked_repeat = workspace
        .cli_chat_unlink(&chat.id, None, ChatLinkTarget::Ticket(ticket.id.clone()))
        .unwrap();
    assert!(!unlinked_repeat.changed);
    assert_eq!(
        workspace.chat_change_sequence().unwrap(),
        seq_before_repeat_unlink
    );

    // Subsequent qualifying write to the unlinked ticket stays suppressed.
    cli.change_ticket(
        &ticket.reference,
        TicketPatch {
            status: Some(Status::InProgress),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        !workspace
            .cli_chat_links(&chat.id, None)
            .unwrap()
            .links
            .iter()
            .any(|record| record.id == ticket.id)
    );

    // Explicit cli_chat_link clears the suppression and re-attaches the link.
    let relinked = workspace
        .cli_chat_link(
            &chat.id,
            None,
            ChatLinkTarget::Ticket(ticket.reference.clone()),
        )
        .unwrap();
    assert!(relinked.changed);
    assert!(
        workspace
            .cli_chat_links(&chat.id, None)
            .unwrap()
            .links
            .iter()
            .any(|record| record.id == ticket.id)
    );

    // Unlinking a never-linked Plan records suppression so subsequent auto-write does not link it.
    let suppressed_plan = workspace.create_plan("Suppressed via CLI").unwrap();
    let pre_suppressed = workspace
        .cli_chat_unlink(
            &chat.id,
            None,
            ChatLinkTarget::Plan(suppressed_plan.id.clone()),
        )
        .unwrap();
    assert!(!pre_suppressed.changed);
    cli.set_plan_purpose(&suppressed_plan.id, "Purpose should stay suppressed")
        .unwrap();
    assert!(
        !workspace
            .cli_chat_links(&chat.id, None)
            .unwrap()
            .links
            .iter()
            .any(|record| record.id == suppressed_plan.id)
    );

    // Unlinking a Project that was archived after being linked still succeeds.
    workspace.set_project_archived(&project.id, true).unwrap();
    let unlinked_archived = workspace
        .cli_chat_unlink(&chat.id, None, ChatLinkTarget::Project(project.id.clone()))
        .unwrap();
    assert!(unlinked_archived.changed);
    assert_eq!(unlinked_archived.kind, ChatLinkKind::Project);
}

#[test]
fn sub_agent_ticket_links_isolate_accumulate_suppress_and_survive_backup_and_export() {
    use ticketd_core::{
        ChatPlannedWrite, ChatPlannedWriteKind, EvidenceInput, EvidenceKind, SubAgentLinkedTicket,
        TicketLinkedSubAgent,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("backup.sqlite3");
    let mut host = Workspace::open(&path).unwrap();
    let chat = host.create_chat(None, new_chat()).unwrap();
    let trashed_chat = host.create_chat(None, new_chat()).unwrap();

    // Start two sub-agents in `chat` and one in `trashed_chat`.
    host.record_chat_observations(
        &chat.id,
        vec![
            start_sub_agent("sa-1", Some("run-1"), None),
            start_sub_agent("sa-2", Some("run-2"), None),
        ],
    )
    .unwrap();
    host.record_chat_observations(
        &trashed_chat.id,
        vec![start_sub_agent("sa-trashed", Some("run-t"), None)],
    )
    .unwrap();

    // Exact call_id attribution for sa-1 across create (with plan_id!), change, evidence.
    let plan = host.create_plan("Feature Plan").unwrap();
    let t_non_status = host.create_ticket("Non-status change ticket").unwrap();
    let t_evidence = host.create_ticket("Evidence ticket").unwrap();
    let t_trashed = host.create_ticket("Trashed ticket").unwrap();

    host.record_chat_observations(
        &chat.id,
        vec![ChatObservation::Tool {
            tool_id: "call-sa1".into(),
            turn_id: None,
            owner: ChatOwner::SubAgent {
                native_id: "sa-1".into(),
            },
            name: "Bash".into(),
            input: String::new(),
            state: ChatToolState::Running,
            output: None,
        }],
    )
    .unwrap();

    let mut cli_sa1 = Workspace::open(&path).unwrap();
    cli_sa1
        .act_for_chat_call(&chat.id, Some("call-sa1"))
        .unwrap();
    // Plan-batch restraint does NOT prevent a sub-agent from linking its created Ticket.
    let t_created_in_plan = cli_sa1
        .create_ticket_in_context("Sub-agent Plan member", None, Some(&plan.id))
        .unwrap();
    cli_sa1
        .change_ticket(
            &t_non_status.reference,
            TicketPatch {
                title: Some("Edited by sub-agent".into()),
                ..Default::default()
            },
        )
        .unwrap();
    cli_sa1
        .add_evidence(
            &t_evidence.reference,
            EvidenceInput {
                kind: EvidenceKind::Verification,
                name: "unit".into(),
                value: "pass".into(),
                editing_agent: None,
            },
        )
        .unwrap();

    // While sa-1 is still running (before Step closes), reads reflect all 3 links in insertion order
    // and parent Chat links remain empty!
    assert!(host.chat(&chat.id).unwrap().links.is_empty());
    let sa_links = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert_eq!(
        sa_links.get("sa-1").unwrap(),
        &vec![
            SubAgentLinkedTicket {
                project_status: None,
                id: t_created_in_plan.id.clone(),
                reference: t_created_in_plan.reference.clone(),
                title: "Sub-agent Plan member".into(),
                status: "Todo".into(),
                trashed: false,
            },
            SubAgentLinkedTicket {
                project_status: None,
                id: t_non_status.id.clone(),
                reference: t_non_status.reference.clone(),
                title: "Edited by sub-agent".into(),
                status: "Todo".into(),
                trashed: false,
            },
            SubAgentLinkedTicket {
                project_status: None,
                id: t_evidence.id.clone(),
                reference: t_evidence.reference.clone(),
                title: "Evidence ticket".into(),
                status: "Todo".into(),
                trashed: false,
            },
        ]
    );
    assert_eq!(
        host.ticket_linked_sub_agents(&t_created_in_plan.id)
            .unwrap(),
        vec![TicketLinkedSubAgent {
            chat_id: chat.id.clone(),
            sub_agent_id: "sa-1".into(),
        }]
    );
    let mut running = host.tickets_with_running_linked_sub_agents().unwrap();
    running.sort();
    let mut expected_running = vec![
        (
            t_created_in_plan.id.clone(),
            t_created_in_plan.reference.clone(),
        ),
        (t_non_status.id.clone(), t_non_status.reference.clone()),
        (t_evidence.id.clone(), t_evidence.reference.clone()),
    ];
    expected_running.sort();
    assert_eq!(running, expected_running);

    // Trashed Ticket remains attached with trashed: true; trashed Chat is excluded from ticket queries.
    host.set_trashed(&t_evidence.reference, true, None).unwrap();
    let sa_links = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert!(
        sa_links["sa-1"]
            .iter()
            .any(|t| t.id == t_evidence.id && t.trashed)
    );
    assert!(
        host.set_sub_agent_ticket_link(&trashed_chat.id, "sa-trashed", &t_trashed.id, true)
            .unwrap()
    );
    host.set_chat_trashed(&trashed_chat.id, true).unwrap();
    assert!(
        host.ticket_linked_sub_agents(&t_trashed.id)
            .unwrap()
            .is_empty()
    );
    assert!(
        !host
            .tickets_with_running_linked_sub_agents()
            .unwrap()
            .iter()
            .any(|(id, _)| id == &t_trashed.id)
    );

    // Late call_id (written BEFORE Tool arrives) does NOT leak on &self reads, then resolves once Tool arrives.
    let t_late = host.create_ticket("Late call ticket").unwrap();
    let mut cli_late = Workspace::open(&path).unwrap();
    cli_late
        .act_for_chat_call(&chat.id, Some("call-late"))
        .unwrap();
    cli_late
        .add_activity(&t_late.reference, "Before tool observed", None)
        .unwrap();
    assert!(
        !host
            .sub_agent_linked_tickets(&chat.id)
            .unwrap()
            .get("sa-2")
            .is_some_and(|list| list.iter().any(|t| t.id == t_late.id))
    );
    assert!(
        host.ticket_linked_sub_agents(&t_late.id)
            .unwrap()
            .is_empty()
    );

    let seq_before_late = host.chat_change_sequence().unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![ChatObservation::Tool {
            tool_id: "call-late".into(),
            turn_id: None,
            owner: ChatOwner::SubAgent {
                native_id: "sa-2".into(),
            },
            name: "Bash".into(),
            input: String::new(),
            state: ChatToolState::Completed,
            output: None,
        }],
    )
    .unwrap();
    let ChatCatchUp::Changes { changes, .. } =
        host.chat_changes(&chat.id, seq_before_late, 50).unwrap()
    else {
        panic!("expected ChatCatchUp::Changes");
    };
    assert!(
        changes
            .iter()
            .any(|c| matches!(&c.record, ChatRecord::SubAgent(sa) if sa.native_id == "sa-2"))
    );
    assert!(
        host.sub_agent_linked_tickets(&chat.id)
            .unwrap()
            .get("sa-2")
            .unwrap()
            .iter()
            .any(|t| t.id == t_late.id)
    );
    assert_eq!(
        host.ticket_linked_sub_agents(&t_late.id).unwrap(),
        vec![TicketLinkedSubAgent {
            chat_id: chat.id.clone(),
            sub_agent_id: "sa-2".into(),
        }]
    );

    // Unkeyed sub-agent write while a main-agent window covers an unrelated target must NOT
    // link the Ticket to the parent Chat when a sub-agent is running.
    let t_unkeyed_late = host.create_ticket("Unkeyed late sub-agent write").unwrap();
    let t_main_unrelated = host.create_ticket("Unrelated main target").unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-main-unrelated".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-main-unrelated".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Activity,
                    references: vec![t_main_unrelated.reference.clone()],
                }],
            },
        ],
    )
    .unwrap();
    let mut cli_unkeyed_late = Workspace::open(&path).unwrap();
    cli_unkeyed_late.act_for_chat(&chat.id).unwrap();
    cli_unkeyed_late
        .add_activity(
            &t_unkeyed_late.reference,
            "Unkeyed write while sub-agent running",
            None,
        )
        .unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-sa2-late".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-2".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa2-late".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Activity,
                    references: vec![t_unkeyed_late.reference.clone()],
                }],
            },
            ChatObservation::Tool {
                tool_id: "bash-sa2-late".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-2".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "bash-main-unrelated".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
        ],
    )
    .unwrap();
    assert!(
        !host
            .chat(&chat.id)
            .unwrap()
            .links
            .iter()
            .any(|link| link.id == t_unkeyed_late.id),
        "unkeyed write while a sub-agent runs must not leak onto the parent Chat"
    );

    // When no sub-agent is running, an unkeyed write inside a main-agent window still links the parent Chat.
    let solo_chat = host.create_chat(None, new_chat()).unwrap();
    let t_main_solo = host.create_ticket("Solo main target").unwrap();
    host.record_chat_observations(
        &solo_chat.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-solo-main".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-solo-main".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Other,
                    references: vec![t_main_unrelated.reference.clone()],
                }],
            },
        ],
    )
    .unwrap();
    let mut cli_solo = Workspace::open(&path).unwrap();
    cli_solo.act_for_chat(&solo_chat.id).unwrap();
    cli_solo
        .add_activity(&t_main_solo.reference, "Solo main write", None)
        .unwrap();
    assert!(
        host.chat(&solo_chat.id)
            .unwrap()
            .links
            .iter()
            .any(|link| link.id == t_main_solo.id),
        "main-agent unkeyed write must still link when no sub-agent is running"
    );

    // Overlapping shell windows disambiguated by ChatPlannedWriteKind (TicketChange vs Evidence).
    let t_overlap_a = host.create_ticket("Overlap A").unwrap();
    let t_overlap_b = host.create_ticket("Overlap B").unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-sa1".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-1".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa1".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::TicketChange,
                    references: vec![t_overlap_a.reference.clone()],
                }],
            },
            ChatObservation::Tool {
                tool_id: "bash-sa2".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-2".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa2".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Evidence,
                    references: vec![t_overlap_b.reference.clone()],
                }],
            },
        ],
    )
    .unwrap();
    let mut cli_win = Workspace::open(&path).unwrap();
    cli_win.act_for_chat(&chat.id).unwrap();
    cli_win
        .change_ticket(
            &t_overlap_a.reference,
            TicketPatch {
                body: Some("Updated body".into()),
                ..Default::default()
            },
        )
        .unwrap();
    cli_win
        .add_evidence(
            &t_overlap_b.reference,
            EvidenceInput {
                kind: EvidenceKind::Branch,
                name: "branch".into(),
                value: "feat/overlap".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    // While both sa-1 and sa-2 are active, unkeyed overlap writes remain pending until
    // competing sub-agents finish (guarding against delayed competing ShellSteps).
    let links_while_active = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert!(
        !links_while_active["sa-1"]
            .iter()
            .any(|t| t.id == t_overlap_a.id || t.id == t_overlap_b.id)
    );
    assert!(!links_while_active.get("sa-2").is_some_and(|list| {
        list.iter()
            .any(|t| t.id == t_overlap_b.id || t.id == t_overlap_a.id)
    }));

    // Overlapping shell windows of the same kind disambiguate when a Ticket's UUID is named.
    let t_uuid_a = host.create_ticket("Overlap UUID A").unwrap();
    let t_uuid_b = host.create_ticket("Overlap UUID B").unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-uuid-sa1".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-1".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-uuid-sa1".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Status,
                    references: vec![t_uuid_a.id.clone()],
                }],
            },
            ChatObservation::Tool {
                tool_id: "bash-uuid-sa2".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-2".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-uuid-sa2".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Status,
                    references: vec![t_uuid_b.id.clone()],
                }],
            },
        ],
    )
    .unwrap();
    let mut cli_uuid = Workspace::open(&path).unwrap();
    cli_uuid.act_for_chat(&chat.id).unwrap();
    cli_uuid
        .change_ticket(
            &t_uuid_a.reference,
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    cli_uuid
        .change_ticket(
            &t_uuid_b.reference,
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    let links_while_uuid_active = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert!(
        !links_while_uuid_active["sa-1"]
            .iter()
            .any(|t| t.id == t_uuid_a.id || t.id == t_uuid_b.id)
    );
    assert!(!links_while_uuid_active.get("sa-2").is_some_and(|list| {
        list.iter()
            .any(|t| t.id == t_uuid_b.id || t.id == t_uuid_a.id)
    }));

    // Manual unlink suppression via set_sub_agent_ticket_link blocks auto-relinking,
    // and manual re-link clears suppression.
    let seq_before_unlink = host.chat_change_sequence().unwrap();
    assert!(
        host.set_sub_agent_ticket_link(&chat.id, "sa-1", &t_non_status.id, false)
            .unwrap()
    );
    assert!(
        !host
            .set_sub_agent_ticket_link(&chat.id, "sa-1", &t_non_status.id, false)
            .unwrap()
    );
    assert!(host.chat_change_sequence().unwrap() > seq_before_unlink);
    cli_sa1
        .change_ticket(
            &t_non_status.reference,
            TicketPatch {
                title: Some("Edited while suppressed".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        !host.sub_agent_linked_tickets(&chat.id).unwrap()["sa-1"]
            .iter()
            .any(|t| t.id == t_non_status.id)
    );

    // Resumed sub-agent run retains prior links and accumulates new ones; closing the Steps
    // and ending both sub-agents settles the disambiguated overlap writes cleanly.
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-sa1".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-1".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "bash-sa2".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-2".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "bash-uuid-sa1".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-1".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "bash-uuid-sa2".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-2".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            end_sub_agent("sa-1", Some("run-1"), ChatSubAgentState::Completed),
            end_sub_agent("sa-2", Some("run-2"), ChatSubAgentState::Completed),
        ],
    )
    .unwrap();
    let links_after_overlap = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert!(
        links_after_overlap["sa-1"]
            .iter()
            .any(|t| t.id == t_overlap_a.id)
    );
    assert!(
        !links_after_overlap["sa-1"]
            .iter()
            .any(|t| t.id == t_overlap_b.id)
    );
    assert!(
        links_after_overlap["sa-2"]
            .iter()
            .any(|t| t.id == t_overlap_b.id)
    );
    assert!(
        !links_after_overlap["sa-2"]
            .iter()
            .any(|t| t.id == t_overlap_a.id)
    );
    assert!(
        links_after_overlap["sa-1"]
            .iter()
            .any(|t| t.id == t_uuid_a.id)
    );
    assert!(
        !links_after_overlap["sa-1"]
            .iter()
            .any(|t| t.id == t_uuid_b.id)
    );
    assert!(
        links_after_overlap["sa-2"]
            .iter()
            .any(|t| t.id == t_uuid_b.id)
    );
    assert!(
        !links_after_overlap["sa-2"]
            .iter()
            .any(|t| t.id == t_uuid_a.id)
    );
    assert!(
        host.tickets_with_running_linked_sub_agents()
            .unwrap()
            .is_empty()
    );

    let t_resumed = host.create_ticket("Resumed run ticket").unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            start_sub_agent("sa-1", Some("run-1b"), None),
            ChatObservation::Tool {
                tool_id: "call-sa1-resumed".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-1".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
        ],
    )
    .unwrap();
    let mut cli_resumed = Workspace::open(&path).unwrap();
    cli_resumed
        .act_for_chat_call(&chat.id, Some("call-sa1-resumed"))
        .unwrap();
    cli_resumed
        .add_activity(&t_resumed.reference, "From resumed run", None)
        .unwrap();

    let links_resumed = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert!(
        links_resumed["sa-1"]
            .iter()
            .any(|t| t.id == t_created_in_plan.id)
    );
    assert!(links_resumed["sa-1"].iter().any(|t| t.id == t_resumed.id));

    // Export and backup/restore preserve sub-agent links and suppressions.
    let export = host.export().unwrap();
    assert!(
        export["chat_sub_agent_links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["chat_id"] == chat.id
                && row["sub_agent_id"] == "sa-1"
                && row["ticket_id"] == t_resumed.id)
    );
    assert!(
        export["chat_sub_agent_link_suppressions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["chat_id"] == chat.id
                && row["sub_agent_id"] == "sa-1"
                && row["ticket_id"] == t_non_status.id)
    );

    host.backup(&backup).unwrap();
    let restored_path = dir.path().join("restored.sqlite3");
    Workspace::restore(&restored_path, &backup).unwrap();
    let mut restored_host = Workspace::open(&restored_path).unwrap();
    assert_eq!(
        restored_host.sub_agent_linked_tickets(&chat.id).unwrap(),
        links_resumed
    );
    // Suppression still holds after restore, and re-link clears it.
    let mut restored_cli = Workspace::open(&restored_path).unwrap();
    restored_cli
        .act_for_chat_call(&chat.id, Some("call-sa1-resumed"))
        .unwrap();
    restored_cli
        .add_activity(&t_non_status.reference, "Still suppressed", None)
        .unwrap();
    assert!(
        !restored_host.sub_agent_linked_tickets(&chat.id).unwrap()["sa-1"]
            .iter()
            .any(|t| t.id == t_non_status.id)
    );
    assert!(
        restored_host
            .set_sub_agent_ticket_link(&chat.id, "sa-1", &t_non_status.id, true)
            .unwrap()
    );
    assert!(
        restored_host.sub_agent_linked_tickets(&chat.id).unwrap()["sa-1"]
            .iter()
            .any(|t| t.id == t_non_status.id)
    );
}

#[test]
fn cli_chat_link_unlink_and_links_route_sub_agents_refuse_non_tickets_and_reject_ambiguity() {
    use ticketd_core::{ChatPlannedWrite, ChatPlannedWriteKind};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    let t1 = workspace.create_ticket("First review ticket").unwrap();
    let t2 = workspace.create_ticket("Second review ticket").unwrap();
    let plan = workspace.create_plan("Some plan").unwrap();
    let doc = workspace.create_document(Some("Doc"), "Body").unwrap();
    let proj_dir = dir.path().join("proj");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let proj = workspace
        .create_project("Proj", proj_dir.to_str().unwrap())
        .unwrap();

    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                start_sub_agent("sa-1", Some("run-1"), None),
                start_sub_agent("sa-2", Some("run-2"), None),
                ChatObservation::Tool {
                    tool_id: "call-sa1".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "sa-1".into(),
                    },
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
            ],
        )
        .unwrap();

    // 1. Sub-agent refuses non-Ticket targets with InvalidChatLinkTarget (exit 2 in CLI).
    for non_ticket in [
        ChatLinkTarget::Plan(plan.id.clone()),
        ChatLinkTarget::Document(doc.id.clone()),
        ChatLinkTarget::Project(proj.id.clone()),
    ] {
        assert!(matches!(
            workspace.cli_chat_link(&chat.id, Some("call-sa1"), non_ticket.clone()),
            Err(Error::InvalidChatLinkTarget(_))
        ));
        assert!(matches!(
            workspace.cli_chat_unlink(&chat.id, Some("call-sa1"), non_ticket),
            Err(Error::InvalidChatLinkTarget(_))
        ));
    }

    // 2. Sub-agent links Tickets strictly to itself, preserving insertion order & trashed state,
    //    never touching parent Chat links.
    let seq_before = workspace.chat_change_sequence().unwrap();
    let linked_1 = workspace
        .cli_chat_link(
            &chat.id,
            Some("call-sa1"),
            ChatLinkTarget::Ticket(t1.reference.clone()),
        )
        .unwrap();
    assert_eq!(
        linked_1,
        CliChatLinkResult {
            scope: ChatLinkScope::SubAgent,
            chat_id: chat.id.clone(),
            sub_agent_id: Some("sa-1".into()),
            kind: ChatLinkKind::Ticket,
            id: t1.id.clone(),
            reference: Some(t1.reference.clone()),
            changed: true,
        }
    );
    assert!(workspace.chat_change_sequence().unwrap() > seq_before);
    assert!(workspace.chat(&chat.id).unwrap().links.is_empty());

    let linked_2 = workspace
        .cli_chat_link(
            &chat.id,
            Some("call-sa1"),
            ChatLinkTarget::Ticket(t2.id.clone()),
        )
        .unwrap();
    assert!(linked_2.changed);
    workspace.set_trashed(&t2.reference, true, None).unwrap();

    let listed = workspace
        .cli_chat_links(&chat.id, Some("call-sa1"))
        .unwrap();
    assert_eq!(
        listed,
        CliChatLinksResult {
            scope: ChatLinkScope::SubAgent,
            chat_id: chat.id.clone(),
            sub_agent_id: Some("sa-1".into()),
            links: vec![
                ChatLinkedRecord {
                    kind: ChatLinkKind::Ticket,
                    id: t1.id.clone(),
                    reference: Some(t1.reference.clone()),
                    title: t1.title.clone(),
                    trashed: false,
                },
                ChatLinkedRecord {
                    kind: ChatLinkKind::Ticket,
                    id: t2.id.clone(),
                    reference: Some(t2.reference.clone()),
                    title: t2.title.clone(),
                    trashed: true,
                },
            ],
        }
    );

    // 3. Sub-agent unlink removes from sa-1, records per-sub-agent suppression, emits chat_changes.
    let seq_before_unlink = workspace.chat_change_sequence().unwrap();
    let unlinked = workspace
        .cli_chat_unlink(
            &chat.id,
            Some("call-sa1"),
            ChatLinkTarget::Ticket(t1.reference.clone()),
        )
        .unwrap();
    assert_eq!(unlinked.scope, ChatLinkScope::SubAgent);
    assert_eq!(unlinked.sub_agent_id.as_deref(), Some("sa-1"));
    assert!(unlinked.changed);
    assert!(workspace.chat_change_sequence().unwrap() > seq_before_unlink);

    // Subsequent auto-write by sa-1 to t1 stays suppressed until explicit cli_chat_link.
    let mut cli = Workspace::open(&path).unwrap();
    cli.act_for_chat_call(&chat.id, Some("call-sa1")).unwrap();
    cli.add_activity(&t1.reference, "While suppressed", None)
        .unwrap();
    assert_eq!(
        workspace
            .cli_chat_links(&chat.id, Some("call-sa1"))
            .unwrap()
            .links
            .iter()
            .map(|l| l.id.as_str())
            .collect::<Vec<_>>(),
        vec![t2.id.as_str()]
    );

    // 4. Unknown call_id and no-window while child active fail cleanly (Error::Chat, not InvalidChatLinkTarget).
    assert!(matches!(
        workspace.cli_chat_link(
            &chat.id,
            Some("unknown-call"),
            ChatLinkTarget::Ticket(t1.reference.clone()),
        ),
        Err(Error::Chat(_))
    ));
    assert!(matches!(
        workspace.cli_chat_links(&chat.id, None),
        Err(Error::Chat(_))
    ));

    // 5. Commit-order shell Step windows disambiguate overlapping commands for link/unlink/links,
    //    and reject genuinely ambiguous overlaps.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::Tool {
                    tool_id: "bash-sa2".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "sa-2".into(),
                    },
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::ShellStep {
                    tool_id: "bash-sa2".into(),
                    writes: vec![ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::ChatLink,
                        references: vec![t1.reference.clone()],
                    }],
                },
                ChatObservation::Tool {
                    tool_id: "bash-main".into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::ShellStep {
                    tool_id: "bash-main".into(),
                    writes: vec![ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::ChatLinks,
                        references: Vec::new(),
                    }],
                },
            ],
        )
        .unwrap();

    // `chat link t1` uniquely matches bash-sa2 (ChatLink for t1); `chat links` uniquely matches bash-main (ChatLinks).
    let win_linked = workspace
        .cli_chat_link(&chat.id, None, ChatLinkTarget::Ticket(t1.reference.clone()))
        .unwrap();
    assert_eq!(win_linked.scope, ChatLinkScope::SubAgent);
    assert_eq!(win_linked.sub_agent_id.as_deref(), Some("sa-2"));
    assert!(workspace.chat(&chat.id).unwrap().links.is_empty());

    let win_links = workspace.cli_chat_links(&chat.id, None).unwrap();
    assert_eq!(win_links.scope, ChatLinkScope::Chat);
    assert_eq!(win_links.sub_agent_id, None);
    assert!(win_links.links.is_empty());

    // Overlapping ChatLinks windows with different owners are ambiguous -> Error::Chat.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::Tool {
                    tool_id: "bash-sa2-links".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "sa-2".into(),
                    },
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::ShellStep {
                    tool_id: "bash-sa2-links".into(),
                    writes: vec![ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::ChatLinks,
                        references: Vec::new(),
                    }],
                },
            ],
        )
        .unwrap();
    assert!(matches!(
        workspace.cli_chat_links(&chat.id, None),
        Err(Error::Chat(_))
    ));
}

#[test]
fn review_regressions_patch_plan_restraint_summary_batch_and_sub_agent_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut host = Workspace::open(&path).unwrap();

    let chat_a = host.create_chat(None, new_chat()).unwrap();
    let chat_b = host.create_chat(None, new_chat()).unwrap();
    host.record_chat_observations(
        &chat_a.id,
        vec![start_sub_agent("sa-a", Some("run-a"), None)],
    )
    .unwrap();

    // 1. Validation rejects unknown or another Chat's sub-agent native ID (both link & unlink).
    let ticket_a = host.create_ticket("Target A").unwrap();
    assert!(matches!(
        host.set_sub_agent_ticket_link(&chat_a.id, "missing-sa", &ticket_a.id, true),
        Err(Error::Chat(_))
    ));
    assert!(matches!(
        host.set_sub_agent_ticket_link(&chat_b.id, "sa-a", &ticket_a.id, true),
        Err(Error::Chat(_))
    ));
    assert!(matches!(
        host.set_sub_agent_ticket_link(&chat_b.id, "sa-a", &ticket_a.id, false),
        Err(Error::Chat(_))
    ));

    // 2. Qualifying patch with both title and plan_id links both the Ticket and the Plan,
    //    whereas a plan_id-only patch links the Plan only.
    let chat_patch = host.create_chat(None, new_chat()).unwrap();
    let plan = host.create_plan("Combined Patch Plan").unwrap();
    let patched = host.create_ticket("Before retitling").unwrap();
    let plan_only = host.create_ticket("Assigned to Plan only").unwrap();
    let mut cli_patch = Workspace::open(&path).unwrap();
    cli_patch.act_for_chat(&chat_patch.id).unwrap();
    cli_patch
        .change_ticket(
            &patched.reference,
            TicketPatch {
                title: Some("After retitling".into()),
                plan_id: Some(Some(plan.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        host.chat(&chat_patch.id).unwrap().links,
        vec![
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: patched.id.clone(),
            },
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: plan.id.clone(),
            },
        ]
    );
    let chat_plan_only = host.create_chat(None, new_chat()).unwrap();
    cli_patch.act_for_chat(&chat_plan_only.id).unwrap();
    cli_patch
        .change_ticket(
            &plan_only.reference,
            TicketPatch {
                plan_id: Some(Some(plan.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        host.chat(&chat_plan_only.id).unwrap().links,
        vec![ChatLink {
            kind: ChatLinkKind::Plan,
            id: plan.id.clone(),
        }]
    );

    // 3. Pending unresolved observations across multiple Chats resolve cleanly in list_chat_summaries
    //    and unrelated Ticket/Plan pending observations stay excluded from ticket_linked_sub_agents.
    let ticket_b = host.create_ticket("Target B").unwrap();
    host.record_chat_observations(
        &chat_a.id,
        vec![ChatObservation::Tool {
            tool_id: "call-pend-a".into(),
            turn_id: None,
            owner: ChatOwner::Main,
            name: "Bash".into(),
            input: String::new(),
            state: ChatToolState::Running,
            output: None,
        }],
    )
    .unwrap();
    host.record_chat_observations(
        &chat_b.id,
        vec![ChatObservation::Tool {
            tool_id: "call-pend-b".into(),
            turn_id: None,
            owner: ChatOwner::Main,
            name: "Bash".into(),
            input: String::new(),
            state: ChatToolState::Running,
            output: None,
        }],
    )
    .unwrap();
    let mut cli_b = Workspace::open(&path).unwrap();
    cli_b
        .act_for_chat_call(&chat_b.id, Some("pending-call-b"))
        .unwrap();
    cli_b
        .add_activity(&ticket_b.reference, "Pending update B", None)
        .unwrap();
    let mut cli_a = Workspace::open(&path).unwrap();
    cli_a
        .act_for_chat_call(&chat_a.id, Some("pending-call-a"))
        .unwrap();
    cli_a
        .add_activity(&ticket_a.reference, "Pending update A", None)
        .unwrap();

    // Before Tool delivery, chat_summaries must list both Chats without prematurely linking pending calls.
    let pending_summaries = host.chat_summaries(ChatListFilter::Active).unwrap();
    let pending_a = pending_summaries
        .iter()
        .find(|s| s.chat.id == chat_a.id)
        .unwrap();
    let pending_b = pending_summaries
        .iter()
        .find(|s| s.chat.id == chat_b.id)
        .unwrap();
    assert!(!pending_a.chat.links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: ticket_a.id.clone(),
    }));
    assert!(!pending_b.chat.links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: ticket_b.id.clone(),
    }));

    // Now deliver Tool records for both, and check batched chat_summaries + reverse lookup.
    host.record_chat_observations(
        &chat_a.id,
        vec![ChatObservation::Tool {
            tool_id: "pending-call-a".into(),
            turn_id: None,
            owner: ChatOwner::Main,
            name: "Bash".into(),
            input: String::new(),
            state: ChatToolState::Running,
            output: None,
        }],
    )
    .unwrap();
    host.record_chat_observations(
        &chat_b.id,
        vec![ChatObservation::Tool {
            tool_id: "pending-call-b".into(),
            turn_id: None,
            owner: ChatOwner::Main,
            name: "Bash".into(),
            input: String::new(),
            state: ChatToolState::Running,
            output: None,
        }],
    )
    .unwrap();

    let summaries = host.chat_summaries(ChatListFilter::Active).unwrap();
    let sum_a = summaries.iter().find(|s| s.chat.id == chat_a.id).unwrap();
    let sum_b = summaries.iter().find(|s| s.chat.id == chat_b.id).unwrap();
    assert!(sum_a.chat.links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: ticket_a.id.clone(),
    }));
    assert!(sum_b.chat.links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: ticket_b.id.clone(),
    }));

    let unrelated = host.create_ticket("Completely unrelated").unwrap();
    assert!(
        host.ticket_linked_sub_agents(&unrelated.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_sent_csv_previews_the_saved_bytes_after_the_original_changes() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ticketd_core::{ChatAttachmentContent, ChatAttachmentPreview, ChatLocalFilePreview};

    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("roadmap.csv");
    let original_text = "Milestone,Status\nDraft,Ready\n";
    std::fs::write(&original, original_text).unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let encoded = STANDARD.encode(std::fs::read(&original).unwrap());
    let snapshot = ChatAttachmentContent::from_data_url(
        "roadmap.csv",
        &format!("data:text/csv;base64,{encoded}"),
        1024,
    )
    .unwrap();
    let message = workspace
        .save_chat_input_with_attachments(None, &chat.id, "Roadmap", &[snapshot])
        .unwrap();
    std::fs::write(&original, "Milestone,Status\nReview,Blocked\n").unwrap();
    let id = &message.attachments[0].id;
    assert_eq!(
        workspace.chat_attachment_preview(&chat.id, id).unwrap(),
        ChatAttachmentPreview::View {
            view: ChatLocalFilePreview::Csv {
                text: original_text.into()
            },
        },
    );
    let other = workspace.create_chat(None, new_chat()).unwrap();
    assert!(workspace.chat_attachment_preview(&other.id, id).is_err());
}

#[test]
fn a_chat_previews_only_svg_documents_as_images() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ticketd_core::{ChatAttachmentContent, ChatAttachmentPreview};

    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    for (source, svg) in [
        ("notes from the design session", false),
        ("<div><svg/></div>", false),
        ("<svg><path/></svg>", true),
        (
            "<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            true,
        ),
    ] {
        let url = format!("data:image/svg+xml;base64,{}", STANDARD.encode(source));
        let file = ChatAttachmentContent::from_data_url("diagram.svg", &url, 1024).unwrap();
        let sent = workspace
            .save_chat_input_with_attachments(None, &chat.id, "files", &[file])
            .unwrap();
        let preview = workspace
            .chat_attachment_preview(&chat.id, &sent.attachments[0].id)
            .unwrap();
        assert_eq!(
            preview,
            if svg {
                ChatAttachmentPreview::Svg {
                    text: source.into(),
                }
            } else {
                ChatAttachmentPreview::Text {
                    text: source.into(),
                }
            }
        );
    }
}

#[cfg(unix)]
#[test]
fn a_chat_diff_refuses_a_symlink_and_never_shows_the_targets_patch() {
    use std::{fs, os::unix::fs::symlink, path::Path};
    use ticketd_core::{ChatFilePatch, ChatPatch};

    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, _) = workspace_with_chat(&dir);
    let mut config = new_chat();
    config.execution_folder = dir.path().to_string_lossy().into_owned();
    let chat = workspace.create_chat(None, config).unwrap();
    fs::write(dir.path().join("target.txt"), "target\n").unwrap();
    symlink("target.txt", dir.path().join("requested.txt")).unwrap();
    let saved = [ChatFilePatch {
        path: "target.txt".into(),
        change: ChatPatch::Added("the target's patch\n".into()),
    }];
    assert!(
        workspace
            .chat_file_diff(&chat.id, Path::new("requested.txt"), &saved)
            .is_err()
    );
    let target = workspace
        .chat_file_diff(&chat.id, Path::new("target.txt"), &saved)
        .unwrap();
    assert_eq!(target.path, "target.txt");
    assert_eq!(target.hunks[0].lines[0].text, "the target's patch");
}

#[test]
fn a_chat_diff_reports_changes_in_non_utf8_text_as_binary() {
    use std::{fs, path::Path, process::Command};

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&["init"]);
    fs::write(repo.join("legacy.txt"), b"value \xff\n").unwrap();
    git(&["add", "legacy.txt"]);
    git(&[
        "-c",
        "user.name=Preview Test",
        "-c",
        "user.email=preview@example.invalid",
        "-c",
        "commit.gpgSign=false",
        "commit",
        "-m",
        "Before",
    ]);
    fs::write(repo.join("legacy.txt"), b"value \xfe\n").unwrap();

    let (mut workspace, _) = workspace_with_chat(&dir);
    let mut config = new_chat();
    config.execution_folder = repo.to_string_lossy().into_owned();
    let chat = workspace.create_chat(None, config).unwrap();
    let diff = workspace
        .chat_file_diff(&chat.id, Path::new("legacy.txt"), &[])
        .unwrap();
    assert!(diff.binary);
    assert!(diff.hunks.is_empty());
}

#[test]
fn a_git_comparison_keeps_committed_lines_separate_from_the_scoped_worktree() {
    use std::{fs, process::Command};
    use ticketd_core::{ChatGitComparison, GitComparisonScope};

    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(dir.path())
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "-b", "main"]);
    let scoped = dir.path().join("scoped");
    fs::create_dir(&scoped).unwrap();
    fs::write(scoped.join("edit.txt"), "original\n").unwrap();
    fs::write(scoped.join("same.txt"), "same\n").unwrap();
    fs::write(dir.path().join("outside.txt"), "outside\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "Base"]);
    git(&["switch", "-c", "work"]);
    fs::write(scoped.join("edit.txt"), "in commit\n").unwrap();
    fs::write(dir.path().join("outside.txt"), "outside commit\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "Change both"]);
    let oid = git(&["rev-parse", "HEAD"]);
    fs::write(scoped.join("edit.txt"), "current disk\n").unwrap();
    fs::write(scoped.join("same.txt"), "same\r\n").unwrap();
    fs::write(scoped.join("added.txt"), "untracked\n").unwrap();
    fs::write(dir.path().join("outside.txt"), "outside disk\n").unwrap();
    // Any filter invocation should fail the comparison. It must use its local-file reader.
    git(&["config", "filter.block.clean", "exit 13"]);
    git(&["config", "filter.block.required", "true"]);
    fs::write(dir.path().join(".gitattributes"), "*.txt filter=block\n").unwrap();

    let repo = ChatGitComparison::open(&scoped).unwrap().unwrap();
    let lines = |file: &ticketd_core::ChatFileDiff| {
        file.hunks[0]
            .lines
            .iter()
            .map(|line| line.text.clone())
            .collect::<Vec<_>>()
    };
    let commit = repo.read(GitComparisonScope::Commit(oid.trim())).unwrap();
    assert_eq!(commit.files.len(), 1);
    assert_eq!(commit.files[0].path, "edit.txt");
    assert_eq!(
        lines(commit.files[0].diff.as_ref().unwrap()),
        ["original", "in commit"]
    );
    let branch = repo.read(GitComparisonScope::Branch).unwrap();
    assert_eq!(branch.files.len(), 1);
    assert_eq!(
        lines(branch.files[0].diff.as_ref().unwrap()),
        ["original", "in commit"]
    );
    let work = repo.read(GitComparisonScope::Uncommitted).unwrap();
    assert_eq!(
        work.files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["added.txt", "edit.txt"]
    );
    assert_eq!(lines(work.files[0].diff.as_ref().unwrap()), ["untracked"]);
    assert_eq!(
        lines(work.files[1].diff.as_ref().unwrap()),
        ["in commit", "current disk"]
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("outside.txt"), scoped.join("link.txt"))
            .unwrap();
        let repo = ChatGitComparison::open(&scoped).unwrap().unwrap();
        let work = repo.read(GitComparisonScope::Uncommitted).unwrap();
        let link = work
            .files
            .iter()
            .find(|file| file.path == "link.txt")
            .unwrap();
        assert!(link.diff.is_none());
    }
    assert!(
        repo.read(GitComparisonScope::Commit("--output=outside.txt"))
            .is_err()
    );
}

#[test]
fn unkeyed_auto_link_guards_pre_window_sub_agent_writes_unrelated_sub_agent_targets_and_noop_edits()
{
    use ticketd_core::{ActivityPatch, ChatPlannedWrite, ChatPlannedWriteKind, ChatSubAgentState};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut host = Workspace::open(&path).unwrap();

    // 1. Pre-window sub-agent write while a running main-agent window matches the same Ticket
    //    must stay pending during the sub-agent run and settle Ambiguous once the sub-agent's
    //    matching window is later ingested.
    let chat_pre = host.create_chat(None, new_chat()).unwrap();
    let t_raced = host.create_ticket("Raced sub-agent target").unwrap();
    let t_legit_main = host.create_ticket("Legitimate main target").unwrap();
    host.record_chat_observations(
        &chat_pre.id,
        vec![
            start_sub_agent("sa-race", Some("run-race"), None),
            ChatObservation::Tool {
                tool_id: "bash-main-race".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-main-race".into(),
                writes: vec![
                    ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::Activity,
                        references: vec![t_raced.reference.clone()],
                    },
                    ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::Activity,
                        references: vec![t_legit_main.reference.clone()],
                    },
                ],
            },
        ],
    )
    .unwrap();

    let mut cli_pre = Workspace::open(&path).unwrap();
    cli_pre.act_for_chat(&chat_pre.id).unwrap();
    // Written BEFORE `bash-sa-race` is ingested: must NOT leak onto the parent Chat.
    cli_pre
        .add_activity(&t_raced.reference, "Pre-window sub-agent update", None)
        .unwrap();
    // Legitimate main-agent write while sub-agent runs: held pending until sub-agent settles.
    cli_pre
        .add_activity(&t_legit_main.reference, "Legit main update", None)
        .unwrap();
    assert!(
        host.chat(&chat_pre.id).unwrap().links.is_empty(),
        "matching main window must not settle unkeyed writes while a sub-agent runs"
    );

    // Sub-agent's ShellStep is now ingested and both Steps finish alongside the sub-agent.
    host.record_chat_observations(
        &chat_pre.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-sa-race".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-race".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa-race".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Activity,
                    references: vec![t_raced.reference.clone()],
                }],
            },
            ChatObservation::Tool {
                tool_id: "bash-sa-race".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-race".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "bash-main-race".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            end_sub_agent("sa-race", Some("run-race"), ChatSubAgentState::Completed),
        ],
    )
    .unwrap();
    let pre_links = host.chat(&chat_pre.id).unwrap().links;
    assert!(
        !pre_links.iter().any(|l| l.id == t_raced.id),
        "raced ticket matched later by sub-agent window must stay excluded from parent Chat"
    );
    assert!(
        pre_links.iter().any(|l| l.id == t_legit_main.id),
        "main-agent target never matched by any sub-agent settles once the sub-agent ends"
    );

    // 2. Single sub-agent window planning Ticket X must NOT capture an unkeyed write to Ticket Y.
    let chat_pos = host.create_chat(None, new_chat()).unwrap();
    let t_planned = host.create_ticket("Sub-agent planned X").unwrap();
    let t_unrelated = host.create_ticket("Unrelated Y").unwrap();
    host.record_chat_observations(
        &chat_pos.id,
        vec![
            start_sub_agent("sa-pos", Some("run-pos"), None),
            ChatObservation::Tool {
                tool_id: "bash-sa-pos".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-pos".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa-pos".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Activity,
                    references: vec![t_planned.reference.clone()],
                }],
            },
        ],
    )
    .unwrap();
    let mut cli_pos = Workspace::open(&path).unwrap();
    cli_pos.act_for_chat(&chat_pos.id).unwrap();
    cli_pos
        .add_activity(&t_unrelated.reference, "Unrelated write Y", None)
        .unwrap();
    assert!(
        !host
            .sub_agent_linked_tickets(&chat_pos.id)
            .unwrap()
            .get("sa-pos")
            .is_some_and(|list| list.iter().any(|t| t.id == t_unrelated.id)),
        "single sub-agent window must require a positive target match before linking"
    );
    assert!(host.chat(&chat_pos.id).unwrap().links.is_empty());

    // 3. Concurrent main-agent Status plan and sub-agent Activity plan on the SAME Ticket X:
    //    operation subtype disambiguates the sub-agent Activity immediately, and the main
    //    status move settles to the parent Chat once the sub-agent ends.
    let chat_op = host.create_chat(None, new_chat()).unwrap();
    let t_shared = host
        .create_ticket("Shared Status vs Activity ticket")
        .unwrap();
    host.record_chat_observations(
        &chat_op.id,
        vec![
            start_sub_agent("sa-act", Some("run-act"), None),
            ChatObservation::Tool {
                tool_id: "bash-main-status".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-main-status".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Status,
                    references: vec![t_shared.reference.clone()],
                }],
            },
            ChatObservation::Tool {
                tool_id: "bash-sa-act".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-act".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa-act".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Activity,
                    references: vec![t_shared.reference.clone()],
                }],
            },
        ],
    )
    .unwrap();
    let mut cli_op = Workspace::open(&path).unwrap();
    cli_op.act_for_chat(&chat_op.id).unwrap();
    cli_op
        .add_activity(&t_shared.reference, "Sub-agent activity on shared", None)
        .unwrap();
    cli_op
        .change_ticket(
            &t_shared.reference,
            TicketPatch {
                status: Some(Status::InProgress),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        host.sub_agent_linked_tickets(&chat_op.id).unwrap()["sa-act"]
            .iter()
            .any(|t| t.id == t_shared.id),
        "sub-agent Activity plan must disambiguate from concurrent main Status plan"
    );
    host.record_chat_observations(
        &chat_op.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-sa-act".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-act".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "bash-main-status".into(),
                turn_id: None,
                owner: ChatOwner::Main,
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            end_sub_agent("sa-act", Some("run-act"), ChatSubAgentState::Completed),
        ],
    )
    .unwrap();
    assert!(
        host.chat(&chat_op.id)
            .unwrap()
            .links
            .iter()
            .any(|l| l.id == t_shared.id),
        "main status move must link parent Chat after sub-agent completes"
    );

    // 4. `edit_activity` with unchanged brief (exact no-op and metadata-only `editing_agent`)
    //    must NOT auto-link, whereas changing the brief DOES auto-link.
    let chat_noop = host.create_chat(None, new_chat()).unwrap();
    let t_noop = host.create_ticket("No-op activity edit").unwrap();
    let activity = host
        .add_activity(&t_noop.reference, "Initial brief", Some("antigravity"))
        .unwrap();
    let mut cli_noop = Workspace::open(&path).unwrap();
    cli_noop.act_for_chat(&chat_noop.id).unwrap();
    cli_noop
        .edit_activity(
            &t_noop.reference,
            &activity.id,
            ActivityPatch {
                brief: Some("Initial brief".into()),
                editing_agent: Some("antigravity".into()),
            },
        )
        .unwrap();
    cli_noop
        .edit_activity(
            &t_noop.reference,
            &activity.id,
            ActivityPatch {
                brief: None,
                editing_agent: Some("codex".into()),
            },
        )
        .unwrap();
    assert!(
        host.chat(&chat_noop.id).unwrap().links.is_empty(),
        "no-op and attribution-only activity edits must not auto-link"
    );
    cli_noop
        .edit_activity(
            &t_noop.reference,
            &activity.id,
            ActivityPatch {
                brief: Some("Revised brief".into()),
                editing_agent: None,
            },
        )
        .unwrap();
    assert!(
        host.chat(&chat_noop.id)
            .unwrap()
            .links
            .iter()
            .any(|l| l.id == t_noop.id),
        "activity edit that changes brief must auto-link"
    );
}

#[test]
fn unkeyed_sub_agent_write_waits_for_competing_active_sub_agent_while_solo_or_keyed_links_immediately()
 {
    use ticketd_core::{ChatPlannedWrite, ChatPlannedWriteKind, ChatSubAgentState};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut host = Workspace::open(&path).unwrap();

    // 1. Two active sub-agents (sa-a, sa-b): unkeyed writes matching sa-a stay pending until
    //    sa-b finishes; sa-b's delayed competing ShellStep disqualifies contested target X while
    //    exclusive target Z settles to sa-a. Exact call_id still links immediately.
    let chat = host.create_chat(None, new_chat()).unwrap();
    let t_contested = host.create_ticket("Contested X").unwrap();
    let t_exclusive = host.create_ticket("Exclusive Z").unwrap();
    let t_exact = host.create_ticket("Exact call_id").unwrap();
    host.record_chat_observations(
        &chat.id,
        vec![
            start_sub_agent("sa-a", Some("run-a"), None),
            start_sub_agent("sa-b", Some("run-b"), None),
            ChatObservation::Tool {
                tool_id: "bash-sa-a".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-a".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa-a".into(),
                writes: vec![
                    ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::Activity,
                        references: vec![t_contested.reference.clone()],
                    },
                    ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::Activity,
                        references: vec![t_exclusive.reference.clone()],
                    },
                ],
            },
            ChatObservation::Tool {
                tool_id: "call-sa-a-exact".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-a".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
        ],
    )
    .unwrap();

    let mut cli_unkeyed = Workspace::open(&path).unwrap();
    cli_unkeyed.act_for_chat(&chat.id).unwrap();
    cli_unkeyed
        .add_activity(&t_contested.reference, "Contested write", None)
        .unwrap();
    cli_unkeyed
        .add_activity(&t_exclusive.reference, "Exclusive write", None)
        .unwrap();

    let mut cli_exact = Workspace::open(&path).unwrap();
    cli_exact
        .act_for_chat_call(&chat.id, Some("call-sa-a-exact"))
        .unwrap();
    cli_exact
        .add_activity(&t_exact.reference, "Exact call write", None)
        .unwrap();

    // Exact call_id links immediately while sa-b is still active, whereas unkeyed writes stay
    // pending rather than settling prematurely onto sa-a.
    let while_b_active = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert!(
        while_b_active["sa-a"].iter().any(|t| t.id == t_exact.id),
        "exact call_id must still link immediately while another sub-agent is active"
    );
    assert!(
        !while_b_active["sa-a"]
            .iter()
            .any(|t| t.id == t_contested.id || t.id == t_exclusive.id),
        "unkeyed writes must remain pending while sibling sub-agent sa-b can still supply a delayed ShellStep"
    );
    assert!(
        host.ticket_linked_sub_agents(&t_contested.id)
            .unwrap()
            .is_empty()
    );

    // Delayed ShellStep from sa-b arrives matching t_contested, then both sub-agents complete.
    host.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::Tool {
                tool_id: "bash-sa-b".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-b".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa-b".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Activity,
                    references: vec![t_contested.reference.clone()],
                }],
            },
            ChatObservation::Tool {
                tool_id: "bash-sa-a".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-a".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "call-sa-a-exact".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-a".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            ChatObservation::Tool {
                tool_id: "bash-sa-b".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-b".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Completed,
                output: None,
            },
            end_sub_agent("sa-a", Some("run-a"), ChatSubAgentState::Completed),
            end_sub_agent("sa-b", Some("run-b"), ChatSubAgentState::Completed),
        ],
    )
    .unwrap();

    let settled = host.sub_agent_linked_tickets(&chat.id).unwrap();
    assert!(
        !settled["sa-a"].iter().any(|t| t.id == t_contested.id),
        "contested write with delayed competing ShellStep must be skipped on sa-a"
    );
    assert!(
        !settled
            .get("sa-b")
            .is_some_and(|list| list.iter().any(|t| t.id == t_contested.id)),
        "contested write must also stay skipped on sa-b"
    );
    assert!(
        settled["sa-a"].iter().any(|t| t.id == t_exclusive.id),
        "uncontested write must settle to sa-a after competing sub-agent finishes"
    );
    assert!(host.chat(&chat.id).unwrap().links.is_empty());

    // 2. Solo active sub-agent with matching open window links immediately while still running.
    let solo_chat = host.create_chat(None, new_chat()).unwrap();
    let t_solo = host.create_ticket("Solo sub-agent target").unwrap();
    host.record_chat_observations(
        &solo_chat.id,
        vec![
            start_sub_agent("sa-solo", Some("run-solo"), None),
            ChatObservation::Tool {
                tool_id: "bash-sa-solo".into(),
                turn_id: None,
                owner: ChatOwner::SubAgent {
                    native_id: "sa-solo".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
            ChatObservation::ShellStep {
                tool_id: "bash-sa-solo".into(),
                writes: vec![ChatPlannedWrite {
                    kind: ChatPlannedWriteKind::Activity,
                    references: vec![t_solo.reference.clone()],
                }],
            },
        ],
    )
    .unwrap();
    let mut cli_solo = Workspace::open(&path).unwrap();
    cli_solo.act_for_chat(&solo_chat.id).unwrap();
    cli_solo
        .add_activity(&t_solo.reference, "Solo sub-agent update", None)
        .unwrap();
    assert!(
        host.sub_agent_linked_tickets(&solo_chat.id).unwrap()["sa-solo"]
            .iter()
            .any(|t| t.id == t_solo.id),
        "solo active sub-agent with matching window must still link immediately"
    );
}

#[test]
fn noop_and_attribution_only_evidence_plan_and_ticket_writes_do_not_auto_link() {
    use ticketd_core::{
        BatchOperation, EvidenceInput, EvidenceKind, Status, TicketChange, TicketPatch,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let proj_dir = dir.path().join("proj");
    std::fs::create_dir_all(&proj_dir).unwrap();

    let mut host = Workspace::open(&path).unwrap();
    let chat = host.create_chat(None, new_chat()).unwrap();
    let project = host
        .create_project("Proj", proj_dir.to_str().unwrap())
        .unwrap();
    let doc1 = host.create_document(Some("Doc 1"), "Body 1").unwrap();
    let doc2 = host.create_document(Some("Doc 2"), "Body 2").unwrap();
    let plan = host.create_plan("Plan Noop").unwrap();
    host.set_plan_purpose(&plan.id, "Initial purpose").unwrap();
    host.set_plan_spec(&plan.id, Some(&doc1.id)).unwrap();

    let ticket = host
        .create_ticket_in_context("Original", Some(&project.id), Some(&plan.id))
        .unwrap();
    host.change_ticket(
        &ticket.reference,
        TicketPatch {
            body: Some("Initial body".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let evidence = host
        .add_evidence(
            &ticket.reference,
            EvidenceInput {
                kind: EvidenceKind::Verification,
                name: "unit".into(),
                value: "pass".into(),
                editing_agent: Some("antigravity".into()),
            },
        )
        .unwrap();

    let mut cli = Workspace::open(&path).unwrap();
    cli.act_for_chat(&chat.id).unwrap();

    // 1. Attribution-only evidence edit saves editing_agent but must not auto-link.
    let edited_ev = cli
        .edit_evidence(
            &ticket.reference,
            &evidence.id,
            EvidenceInput {
                kind: EvidenceKind::Verification,
                name: "unit".into(),
                value: "pass".into(),
                editing_agent: Some("codex".into()),
            },
        )
        .unwrap();
    assert_eq!(edited_ev.editing_agent.as_deref(), Some("codex"));
    assert!(host.chat(&chat.id).unwrap().links.is_empty());

    // 2. Duplicate plan document attach & no-op plan rename/purpose/spec must not auto-link.
    cli.set_plan_document(&plan.id, &doc1.id, true).unwrap();
    cli.change_plan(&plan.id, Some("Plan Noop"), None).unwrap();
    cli.set_plan_purpose(&plan.id, "Initial purpose").unwrap();
    cli.set_plan_spec(&plan.id, Some(&doc1.id)).unwrap();
    assert!(host.chat(&chat.id).unwrap().links.is_empty());

    // 3. No-op change_ticket & apply_batch (including trimmed same title and same status/project/plan) must not auto-link.
    cli.change_ticket(
        &ticket.reference,
        TicketPatch {
            title: Some("  Original  ".into()),
            body: Some("Initial body".into()),
            status: Some(Status::Todo),
            project_id: Some(Some(project.id.clone())),
            plan_id: Some(Some(plan.id.clone())),
            editing_agent: Some("codex".into()),
            ..Default::default()
        },
    )
    .unwrap();
    cli.apply_batch(vec![BatchOperation::Change {
        ticket: ticket.reference.clone(),
        change: Box::new(TicketChange {
            patch: TicketPatch {
                status: Some(Status::Todo),
                plan_id: Some(Some(plan.id.clone())),
                editing_agent: Some("codex".into()),
                ..Default::default()
            },
            ..Default::default()
        }),
    }])
    .unwrap();
    assert!(host.chat(&chat.id).unwrap().links.is_empty());

    // 4. Actual changes (evidence content edit, newly attached doc, real ticket change & batch activity) DO auto-link.
    cli.edit_evidence(
        &ticket.reference,
        &evidence.id,
        EvidenceInput {
            kind: EvidenceKind::Verification,
            name: "unit".into(),
            value: "fail".into(),
            editing_agent: Some("codex".into()),
        },
    )
    .unwrap();
    cli.set_plan_document(&plan.id, &doc2.id, true).unwrap();

    let links = host.chat(&chat.id).unwrap().links;
    assert!(
        links
            .iter()
            .any(|l| l.kind == ChatLinkKind::Ticket && l.id == ticket.id)
    );
    assert!(
        links
            .iter()
            .any(|l| l.kind == ChatLinkKind::Plan && l.id == plan.id)
    );

    let chat_batch = host.create_chat(None, new_chat()).unwrap();
    let t_batch = host.create_ticket("Batch target").unwrap();
    let mut cli_batch = Workspace::open(&path).unwrap();
    cli_batch.act_for_chat(&chat_batch.id).unwrap();
    cli_batch
        .apply_batch(vec![BatchOperation::Change {
            ticket: t_batch.reference.clone(),
            change: Box::new(TicketChange {
                patch: TicketPatch {
                    status: Some(Status::Todo),
                    ..Default::default()
                },
                activities: vec!["Real update".into()],
                ..Default::default()
            }),
        }])
        .unwrap();
    assert_eq!(
        host.chat(&chat_batch.id).unwrap().links,
        vec![ChatLink {
            kind: ChatLinkKind::Ticket,
            id: t_batch.id,
        }]
    );
}

#[test]
fn a_scheduled_continue_survives_reopen_fires_once_and_respects_all_cancel_rules() {
    use chrono::{DateTime, Duration as ChronoDuration, Utc};
    use std::time::Duration;
    use ticketd_core::{ChatTurnOrigin, ChatTurnStarter};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&path).unwrap();
    let chat = workspace.create_chat(None, new_chat()).unwrap();
    let base: DateTime<Utc> = "2026-12-25T12:00:00Z".parse().unwrap();
    let due_str = "2026-12-25T12:31:00Z";

    assert_eq!(workspace.chat(&chat.id).unwrap().continue_at, None);
    assert!(!workspace.any_chat_continue_scheduled().unwrap());
    assert_eq!(workspace.next_chat_continue_due_in_at(base).unwrap(), None);

    // Persists across reopen and reports remaining wait accurately.
    let saved = workspace
        .set_chat_continue_at(&chat.id, Some(due_str))
        .unwrap();
    assert_eq!(saved.continue_at.as_deref(), Some(due_str));
    assert!(workspace.any_chat_continue_scheduled().unwrap());
    drop(workspace);

    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(
        workspace.chat(&chat.id).unwrap().continue_at.as_deref(),
        Some(due_str)
    );
    let wait = workspace
        .next_chat_continue_due_in_at(base)
        .unwrap()
        .unwrap();
    assert!(
        wait >= Duration::from_secs(1859) && wait <= Duration::from_secs(1861),
        "{wait:?}"
    );
    assert!(workspace.chat_continues_due_at(base).unwrap().is_empty());
    assert!(!workspace.take_due_chat_continue_at(&chat.id, base).unwrap());

    // Listing takes nothing; each due time is taken once, also by two windows.
    let overdue = base + ChronoDuration::minutes(35);
    assert_eq!(
        workspace.next_chat_continue_due_in_at(overdue).unwrap(),
        Some(Duration::ZERO)
    );
    let mut other_window = Workspace::open(&path).unwrap();
    for _ in 0..2 {
        assert_eq!(
            workspace.chat_continues_due_at(overdue).unwrap(),
            std::slice::from_ref(&chat.id)
        );
    }
    assert!(
        workspace
            .take_due_chat_continue_at(&chat.id, overdue)
            .unwrap()
    );
    assert!(
        !other_window
            .take_due_chat_continue_at(&chat.id, overdue)
            .unwrap()
    );
    drop(other_window);
    assert_eq!(workspace.chat(&chat.id).unwrap().continue_at, None);
    assert!(!workspace.any_chat_continue_scheduled().unwrap());
    assert!(workspace.chat_continues_due_at(overdue).unwrap().is_empty());

    // Cancel rule 1: explicit cancel.
    workspace
        .set_chat_continue_at(&chat.id, Some(due_str))
        .unwrap();
    assert_eq!(
        workspace
            .set_chat_continue_at(&chat.id, None)
            .unwrap()
            .continue_at,
        None
    );

    // Cancel rule 2: a message the person sends.
    workspace
        .set_chat_continue_at(&chat.id, Some(due_str))
        .unwrap();
    workspace
        .save_chat_input(Some("cmd-cancel-continue"), &chat.id, "hello")
        .unwrap();
    assert_eq!(workspace.chat(&chat.id).unwrap().continue_at, None);

    // Cancel rule 3: Stop (queue paused).
    workspace
        .set_chat_continue_at(&chat.id, Some(due_str))
        .unwrap();
    workspace.set_chat_queue_paused(&chat.id, true).unwrap();
    assert_eq!(workspace.chat(&chat.id).unwrap().continue_at, None);

    // Cancel rule 4: Trash clears continue_at, refuses scheduling while trashed, and Restore leaves it cleared.
    workspace
        .set_chat_continue_at(&chat.id, Some(due_str))
        .unwrap();
    assert_eq!(
        workspace
            .set_chat_trashed(&chat.id, true)
            .unwrap()
            .continue_at,
        None
    );
    assert!(!workspace.any_chat_continue_scheduled().unwrap());
    assert!(matches!(
        workspace.set_chat_continue_at(&chat.id, Some(due_str)),
        Err(Error::ChatTrashed(_))
    ));
    assert_eq!(
        workspace
            .set_chat_trashed(&chat.id, false)
            .unwrap()
            .continue_at,
        None
    );

    // Cancel rule 5: backup restore does not bring back a scheduled continue_at.
    workspace
        .set_chat_continue_at(&chat.id, Some(due_str))
        .unwrap();
    let backup_path = dir.path().join("backup.zip");
    workspace.backup(&backup_path).unwrap();
    drop(workspace);

    Workspace::restore(&path, &backup_path).unwrap();
    let mut restored = Workspace::open(&path).unwrap();
    assert_eq!(restored.chat(&chat.id).unwrap().continue_at, None);
    assert!(!restored.any_chat_continue_scheduled().unwrap());

    // Turn origin TicketdContinue round-trips through chat_turns.origin_by.
    restored
        .record_chat_observations(
            &chat.id,
            vec![ChatObservation::TurnStarted {
                turn_id: "cont-turn-1".into(),
                native_turn_id: Some("native-cont-1".into()),
                origin: Some(ChatTurnOrigin {
                    by: ChatTurnStarter::TicketdContinue,
                    sub_agent: None,
                }),
                harness: None,
                native_session_id: None,
            }],
        )
        .unwrap();
    let snapshot = restored.chat_snapshot(&chat.id, 50).unwrap();
    let turn = snapshot
        .items
        .iter()
        .find_map(|item| match item {
            ChatItem::Turn(turn) if turn.id == "cont-turn-1" => Some(turn),
            _ => None,
        })
        .expect("continued turn");
    assert_eq!(
        turn.origin,
        Some(ChatTurnOrigin {
            by: ChatTurnStarter::TicketdContinue,
            sub_agent: None,
        })
    );
}

#[test]
fn branch_points_respect_harness_support_inclusive_turns_fresh_sessions_and_steers() {
    use ticketd_core::{ChatBranchTarget, ChatMessageNote, ChatMessageNoteKind, harnesses};

    assert!(harnesses::CLAUDE_CODE.can_branch);
    assert_eq!(
        harnesses::CLAUDE_CODE.branch_point_source,
        harnesses::BranchPointSource::BranchPointId
    );
    assert!(harnesses::CODEX.can_branch);
    assert_eq!(
        harnesses::CODEX.branch_point_source,
        harnesses::BranchPointSource::NativeTurnId
    );
    assert!(!harnesses::ANTIGRAVITY.can_branch);
    assert_eq!(
        harnesses::ANTIGRAVITY.branch_point_source,
        harnesses::BranchPointSource::None
    );

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();

    // Codex: historical turns with native_turn_id (no branch_point_id) support branching.
    let codex_chat = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Payment retries".into()),
                harness: "codex".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_session(&codex_chat.id, "codex-sess-1", ChatSessionOrigin::New)
        .unwrap();
    let u1 = workspace
        .save_chat_input(Some("c1"), &codex_chat.id, "First prompt")
        .unwrap();
    start_turn_with_native(&mut workspace, &codex_chat, &u1.id, "turn-1", "codex-t1").unwrap();
    end_turn_completed(&mut workspace, &codex_chat, "turn-1").unwrap();

    // Steer inside turn-1 must not be editable.
    let steer = workspace
        .save_chat_input(Some("c-steer"), &codex_chat.id, "Steer note")
        .unwrap();
    workspace
        .record_chat_submission(
            &codex_chat.id,
            &steer.id,
            "att-steer",
            ChatSubmissionIntent::Steer,
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &codex_chat.id,
            vec![
                ChatObservation::SubmissionAcknowledged {
                    attempt_id: "att-steer".into(),
                },
                ChatObservation::SubmissionProcessing {
                    attempt_id: "att-steer".into(),
                    turn_id: "turn-1".into(),
                },
            ],
        )
        .unwrap();

    let u2 = workspace
        .save_chat_input(Some("c2"), &codex_chat.id, "Second prompt")
        .unwrap();
    start_turn_with_native(&mut workspace, &codex_chat, &u2.id, "turn-2", "codex-t2").unwrap();
    // While turn-2 is active, u2 is still editable because turn-1 is already finished.
    let targets = workspace.chat_branch_targets(&codex_chat.id).unwrap();
    assert_eq!(targets.get(&u1.id), Some(&new_session("codex")));
    assert_eq!(
        targets.get(&u2.id),
        Some(&ChatBranchTarget::Fork {
            session: "codex-sess-1".into(),
            up_to: "codex-t1".into(),
            on: branch_home("codex"),
        })
    );
    assert!(!targets.contains_key(&steer.id));

    // A queued message keeps its own edit and is not a branch target.
    let queued = workspace
        .save_chat_input(Some("c-queued"), &codex_chat.id, "Queued prompt")
        .unwrap();
    assert!(
        !workspace
            .chat_branch_targets(&codex_chat.id)
            .unwrap()
            .contains_key(&queued.id)
    );

    // A Fresh session hides edit on messages before it, and starts fresh for its own first turn.
    workspace
        .record_chat_session(
            &codex_chat.id,
            "codex-sess-2",
            ChatSessionOrigin::FreshSession,
        )
        .unwrap();
    let targets_after_fresh = workspace.chat_branch_targets(&codex_chat.id).unwrap();
    assert!(!targets_after_fresh.contains_key(&u1.id));
    assert!(!targets_after_fresh.contains_key(&u2.id));

    let u3 = workspace
        .save_chat_input(Some("c3"), &codex_chat.id, "After fresh")
        .unwrap();
    end_turn_completed(&mut workspace, &codex_chat, "turn-2").unwrap();
    start_turn_with_native(&mut workspace, &codex_chat, &u3.id, "turn-3", "codex-t3").unwrap();
    assert_eq!(
        workspace
            .chat_branch_targets(&codex_chat.id)
            .unwrap()
            .get(&u3.id),
        Some(&new_session("codex"))
    );

    // Claude Code: historical turns without branch_point_id omit Edit; recorded UUIDs enable Fork.
    let claude_chat = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Claude chat".into()),
                harness: "claude-code".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_session(&claude_chat.id, "claude-sess-1", ChatSessionOrigin::New)
        .unwrap();
    let cu1 = workspace
        .save_chat_input(Some("cc1"), &claude_chat.id, "One")
        .unwrap();
    start_turn_with_native(&mut workspace, &claude_chat, &cu1.id, "ct-1", "native-ct-1").unwrap();
    end_turn_completed(&mut workspace, &claude_chat, "ct-1").unwrap();
    let cu2 = workspace
        .save_chat_input(Some("cc2"), &claude_chat.id, "Two")
        .unwrap();
    start_turn_with_native(&mut workspace, &claude_chat, &cu2.id, "ct-2", "native-ct-2").unwrap();
    let claude_targets = workspace.chat_branch_targets(&claude_chat.id).unwrap();
    assert_eq!(
        claude_targets.get(&cu1.id),
        Some(&new_session("claude-code"))
    );
    assert!(!claude_targets.contains_key(&cu2.id));

    workspace
        .record_chat_observations(
            &claude_chat.id,
            vec![ChatObservation::TurnBranchPoint {
                turn_id: "ct-2".into(),
                branch_point_id: "uuid-ct-2-end".into(),
            }],
        )
        .unwrap();
    end_turn_completed(&mut workspace, &claude_chat, "ct-2").unwrap();
    let cu3 = workspace
        .save_chat_input(Some("cc3"), &claude_chat.id, "Three")
        .unwrap();
    start_turn_with_native(&mut workspace, &claude_chat, &cu3.id, "ct-3", "native-ct-3").unwrap();
    let claude_targets = workspace.chat_branch_targets(&claude_chat.id).unwrap();
    assert_eq!(
        claude_targets.get(&cu3.id),
        Some(&ChatBranchTarget::Fork {
            session: "claude-sess-1".into(),
            up_to: "uuid-ct-2-end".into(),
            on: branch_home("claude-code"),
        })
    );

    // Antigravity stays disabled.
    let agy_chat = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Agy".into()),
                harness: "antigravity".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let au1 = workspace
        .save_chat_input(Some("a1"), &agy_chat.id, "Hello")
        .unwrap();
    start_turn_with_native(&mut workspace, &agy_chat, &au1.id, "at-1", "native-at-1").unwrap();
    assert!(
        workspace
            .chat_branch_targets(&agy_chat.id)
            .unwrap()
            .is_empty()
    );

    // Branched Chat persists continued_from_* and omits Edit on its first local message.
    let board = workspace.create_board("Spring").unwrap().id;
    workspace.set_chat_board(&claude_chat.id, &board).unwrap();
    let mut branch = || {
        workspace
            .create_chat_for_branch(
                "branch-cmd-1",
                ticketd_core::NewBranchChat {
                    chat: NewChat {
                        title: Some("Two edited".into()),
                        harness: "claude-code".into(),
                        execution_folder: "/work/app".into(),
                        folder_managed: false,
                        links: Vec::new(),
                    },
                    source_chat_id: &claude_chat.id,
                    source_message_id: &cu3.id,
                    forked_native_session_id: Some("claude-sess-fork"),
                    codex_account: None,
                    effective_settings: claude_chat.effective_settings.as_deref(),
                    worktree_id: None,
                },
            )
            .unwrap()
    };
    let branched = branch();
    // A retry of the same command answers with the same Chat.
    assert_eq!(branch().id, branched.id);
    assert_eq!(
        branched.continued_from_chat_id.as_deref(),
        Some(claude_chat.id.as_str())
    );
    assert_eq!(
        branched.continued_from_message_id.as_deref(),
        Some(cu3.id.as_str())
    );
    // It stays beside the same board.
    assert_eq!(
        workspace.chat_board(&branched.id).unwrap().map(|b| b.id),
        Some(board)
    );
    let bu1 = workspace
        .save_chat_input(Some("b1"), &branched.id, "Two edited")
        .unwrap();
    start_turn_with_native(&mut workspace, &branched, &bu1.id, "bt-1", "native-bt-1").unwrap();
    assert!(
        !workspace
            .chat_branch_targets(&branched.id)
            .unwrap()
            .contains_key(&bu1.id)
    );

    let note = ChatMessageNote {
        kind: ChatMessageNoteKind::BranchedFilesChanged,
        sub_agents: Vec::new(),
        background_tasks: Vec::new(),
        text: "Files in the working folder may have changed since then.".into(),
    };
    workspace
        .record_chat_message_note(&branched.id, &bu1.id, &note)
        .unwrap();
    let snapshot = workspace.chat_snapshot(&branched.id, 10).unwrap();
    assert!(snapshot.items.iter().any(|item| matches!(
        item,
        ChatItem::Message(message)
            if message.id == bu1.id
                && message.note.as_ref().map(|n| n.kind)
                    == Some(ChatMessageNoteKind::BranchedFilesChanged)
    )));
}

fn branch_home(harness: &str) -> ticketd_core::ChatBranchHome {
    ticketd_core::ChatBranchHome {
        harness: harness.into(),
        codex_account: None,
    }
}

fn new_session(harness: &str) -> ticketd_core::ChatBranchTarget {
    ticketd_core::ChatBranchTarget::NewSession {
        on: branch_home(harness),
    }
}

fn start_turn_with_native(
    workspace: &mut Workspace,
    chat: &Chat,
    message_id: &str,
    turn_id: &str,
    native_turn_id: &str,
) -> Result<(), ticketd_core::Error> {
    let attempt_id = format!("att-{turn_id}");
    workspace.record_chat_submission(
        &chat.id,
        message_id,
        &attempt_id,
        ChatSubmissionIntent::NewTurn,
    )?;
    workspace.record_chat_observations(
        &chat.id,
        vec![
            ChatObservation::SubmissionAcknowledged {
                attempt_id: attempt_id.clone(),
            },
            ChatObservation::TurnStarted {
                turn_id: turn_id.to_owned(),
                native_turn_id: Some(native_turn_id.to_owned()),
                origin: None,
                harness: None,
                native_session_id: None,
            },
            ChatObservation::SubmissionProcessing {
                attempt_id,
                turn_id: turn_id.to_owned(),
            },
        ],
    )?;
    Ok(())
}

fn end_turn_completed(
    workspace: &mut Workspace,
    chat: &Chat,
    turn_id: &str,
) -> Result<(), ticketd_core::Error> {
    workspace.record_chat_observations(
        &chat.id,
        vec![ChatObservation::TurnEnded {
            turn_id: turn_id.to_owned(),
            state: ChatTurnState::Completed,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: Some("completed".into()),
        }],
    )?;
    Ok(())
}
