//! Background tasks of a Chat, through the Workspace interface (format step 128).

use ticketd_core::{
    BACKGROUND_TASK_OUTPUT_LIMIT, BackgroundTaskKind, BackgroundTaskState, BackgroundTaskStopper,
    Chat, ChatBackgroundTask, ChatCatchUp, ChatMessageNote, ChatMessageNoteKind, ChatObservation,
    ChatRecord, NewChat, Workspace,
};

#[allow(clippy::unwrap_used)]
fn workspace_with_chat(dir: &tempfile::TempDir) -> (Workspace, Chat) {
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: "/work/app".into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    (workspace, chat)
}

fn started(native: &str, run: Option<&str>) -> ChatObservation {
    ChatObservation::BackgroundTaskStarted {
        native_id: native.into(),
        run_id: run.map(str::to_owned),
        kind: BackgroundTaskKind::Command,
        owner: None,
        tool_id: None,
        turn_id: None,
        title: Some("Run the API tests".into()),
        command: Some("npm test".into()),
        output_file: None,
    }
}

fn ended(native: &str, run: Option<&str>, state: BackgroundTaskState) -> ChatObservation {
    ChatObservation::BackgroundTaskEnded {
        native_id: native.into(),
        run_id: run.map(str::to_owned),
        state,
        stopped_by: Some(BackgroundTaskStopper::Person),
        stop_reason: None,
        summary: None,
        detail: None,
        exit_code: None,
        output_file: None,
    }
}

fn output(native: &str, text: &str) -> ChatObservation {
    ChatObservation::BackgroundTaskOutput {
        native_id: native.into(),
        run_id: None,
        text: text.into(),
        dropped_bytes: 0,
    }
}

#[allow(clippy::unwrap_used)]
fn task(workspace: &Workspace, chat: &Chat, native: &str) -> ChatBackgroundTask {
    workspace
        .chat_background_task(&chat.id, native)
        .unwrap()
        .unwrap()
}

#[allow(clippy::unwrap_used)]
fn observe(workspace: &mut Workspace, chat: &Chat, observations: Vec<ChatObservation>) {
    workspace
        .record_chat_observations(&chat.id, observations)
        .unwrap();
}

#[test]
fn a_task_starts_updates_and_settles() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", Some("r1")),
            ChatObservation::BackgroundTaskUpdated {
                native_id: "bash-1".into(),
                run_id: Some("r1".into()),
                title: None,
                summary: Some("12 of 40 tests".into()),
                tool_id: None,
                output_file: None,
            },
        ],
    );
    let running = task(&workspace, &chat, "bash-1");
    assert_eq!(running.state, BackgroundTaskState::Running);
    assert_eq!(running.title.as_deref(), Some("Run the API tests"));
    assert_eq!(running.summary.as_deref(), Some("12 of 40 tests"));
    assert_eq!(running.owner, None);

    observe(
        &mut workspace,
        &chat,
        vec![ChatObservation::BackgroundTaskEnded {
            native_id: "bash-1".into(),
            run_id: Some("r1".into()),
            state: BackgroundTaskState::Stopped,
            stopped_by: Some(BackgroundTaskStopper::Ticketd),
            stop_reason: Some("quit".into()),
            summary: None,
            detail: None,
            exit_code: Some(143),
            output_file: Some("/tmp/bash-1.log".into()),
        }],
    );
    let stopped = task(&workspace, &chat, "bash-1");
    assert_eq!(stopped.state, BackgroundTaskState::Stopped);
    assert_eq!(stopped.stopped_by, Some(BackgroundTaskStopper::Ticketd));
    assert_eq!(stopped.stop_reason.as_deref(), Some("quit"));
    assert_eq!(stopped.summary.as_deref(), Some("12 of 40 tests"));
    assert_eq!(stopped.output_file.as_deref(), Some("/tmp/bash-1.log"));
    assert_eq!(stopped.exit_code, Some(143));
    assert!(stopped.ended_at.is_some());

    // The first end settles it; a trailing one cannot change the outcome.
    observe(
        &mut workspace,
        &chat,
        vec![ended("bash-1", Some("r1"), BackgroundTaskState::Failed)],
    );
    assert_eq!(
        task(&workspace, &chat, "bash-1").state,
        BackgroundTaskState::Stopped
    );
    // An update or end for a task never seen is ignored, and a running end is refused.
    observe(
        &mut workspace,
        &chat,
        vec![ended("ghost", None, BackgroundTaskState::Completed)],
    );
    assert_eq!(workspace.chat_background_tasks(&chat.id).unwrap().len(), 1);
    assert!(
        workspace
            .record_chat_observations(
                &chat.id,
                vec![ended("bash-1", None, BackgroundTaskState::Running)]
            )
            .is_err()
    );
}

#[test]
fn a_start_of_the_same_run_corrects_what_kind_of_task_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    // A snapshot named it a command; the start, which names its tool, says a monitor.
    observe(&mut workspace, &chat, vec![started("m1", Some("r1"))]);
    let mut monitor = started("m1", Some("r1"));
    if let ChatObservation::BackgroundTaskStarted { kind, .. } = &mut monitor {
        *kind = BackgroundTaskKind::Monitor;
    }
    observe(&mut workspace, &chat, vec![monitor]);
    let stored = task(&workspace, &chat, "m1");
    assert_eq!(stored.kind, BackgroundTaskKind::Monitor);
    assert_eq!(stored.state, BackgroundTaskState::Running);
}

#[test]
fn stopped_by_is_kept_for_a_stopped_task_only() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", None),
            ended("bash-1", None, BackgroundTaskState::Completed),
        ],
    );
    assert_eq!(task(&workspace, &chat, "bash-1").stopped_by, None);
}

#[test]
fn run_ids_order_frames_by_when_they_arrived() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", Some("zz-old")),
            output("bash-1", "first run\n"),
            ended("bash-1", Some("zz-old"), BackgroundTaskState::Completed),
            // A newer run (its ID sorts before the old one: IDs are never compared).
            started("bash-1", Some("aa-new")),
        ],
    );
    let renewed = task(&workspace, &chat, "bash-1");
    assert_eq!(renewed.state, BackgroundTaskState::Running);
    assert_eq!(renewed.run_id.as_deref(), Some("aa-new"));
    assert_eq!(renewed.output_preview, "");
    assert_eq!(renewed.ended_at, None);

    // Frames of the run it left behind change nothing.
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", Some("zz-old")),
            ended("bash-1", Some("zz-old"), BackgroundTaskState::Failed),
            ChatObservation::BackgroundTaskOutput {
                native_id: "bash-1".into(),
                run_id: Some("zz-old".into()),
                text: "late".into(),
                dropped_bytes: 0,
            },
        ],
    );
    assert_eq!(task(&workspace, &chat, "bash-1"), renewed);

    // The same run again changes nothing; no run means the current one.
    observe(
        &mut workspace,
        &chat,
        vec![started("bash-1", Some("aa-new"))],
    );
    let again = task(&workspace, &chat, "bash-1");
    assert_eq!(again.state, BackgroundTaskState::Running);
    assert_eq!(again.run_id.as_deref(), Some("aa-new"));
    observe(
        &mut workspace,
        &chat,
        vec![ended("bash-1", None, BackgroundTaskState::Completed)],
    );
    assert_eq!(
        task(&workspace, &chat, "bash-1").state,
        BackgroundTaskState::Completed
    );
    // A frame without a run that starts over an ended task begins a new run.
    observe(&mut workspace, &chat, vec![started("bash-1", None)]);
    assert_eq!(
        task(&workspace, &chat, "bash-1").state,
        BackgroundTaskState::Running
    );
}

#[test]
fn output_keeps_a_capped_tail_and_counts_everything() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![started("bash-1", None), output("bash-1", "one\n")],
    );
    let small = task(&workspace, &chat, "bash-1");
    assert_eq!(small.output_preview, "one\n");
    assert_eq!(small.output_bytes(), 4);
    assert!(!small.output_truncated());

    // Multi-byte text must be cut on a character boundary.
    let chunk = "é".repeat(BACKGROUND_TASK_OUTPUT_LIMIT / 2 / 2 + 7);
    observe(
        &mut workspace,
        &chat,
        vec![
            output("bash-1", &chunk),
            output("bash-1", &chunk),
            output("bash-1", "tail"),
        ],
    );
    let big = task(&workspace, &chat, "bash-1");
    assert!(big.output_preview.len() <= BACKGROUND_TASK_OUTPUT_LIMIT);
    assert!(big.output_preview.len() > BACKGROUND_TASK_OUTPUT_LIMIT - 4);
    assert!(big.output_preview.ends_with("étail"));
    assert_eq!(big.output_bytes(), 4 + 2 * chunk.len() as u64 + 4);
    assert!(big.output_truncated());
}

#[test]
fn output_is_logged_only_when_it_first_appears() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(&mut workspace, &chat, vec![started("bash-1", None)]);
    let after_start = workspace.chat_change_sequence().unwrap();
    observe(&mut workspace, &chat, vec![output("bash-1", "a")]);
    let first = workspace.chat_change_sequence().unwrap();
    assert!(first > after_start);
    observe(&mut workspace, &chat, vec![output("bash-1", "b")]);
    assert_eq!(workspace.chat_change_sequence().unwrap(), first);
    assert_eq!(task(&workspace, &chat, "bash-1").output_preview, "ab");
}

#[test]
fn followers_catch_up_on_a_task_and_a_snapshot_lists_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let since = workspace.chat_change_sequence().unwrap();
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", None),
            ChatObservation::BackgroundTaskUpdated {
                native_id: "bash-1".into(),
                run_id: None,
                title: Some("Tests".into()),
                summary: None,
                tool_id: None,
                output_file: None,
            },
        ],
    );
    let ChatCatchUp::Changes { changes, .. } =
        workspace.chat_changes(&chat.id, since, 100).unwrap()
    else {
        panic!("expected changes");
    };
    // A record that changed several times appears once, as it is now.
    assert_eq!(changes.len(), 1);
    assert!(
        matches!(&changes[0].record, ChatRecord::BackgroundTask(task) if task.title.as_deref() == Some("Tests"))
    );
    let snapshot = workspace.chat_snapshot(&chat.id, 50).unwrap();
    assert_eq!(snapshot.background_tasks.len(), 1);
    assert_eq!(snapshot.background_tasks[0].native_id, "bash-1");
}

#[test]
fn a_running_task_is_lost_when_contact_is_lost_and_the_notice_waits_for_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", None),
            started("bash-2", None),
            ended("bash-2", None, BackgroundTaskState::Completed),
        ],
    );
    // A running task alone makes the Chat one that has something to reconcile.
    let affected = workspace
        .mark_chat_contact_lost(None, "quit", "contact_lost")
        .unwrap();
    assert_eq!(affected, std::slice::from_ref(&chat.id));
    assert_eq!(
        task(&workspace, &chat, "bash-1").state,
        BackgroundTaskState::Lost
    );
    assert!(task(&workspace, &chat, "bash-1").ended_at.is_some());
    assert_eq!(
        task(&workspace, &chat, "bash-2").state,
        BackgroundTaskState::Completed
    );
    let lost = workspace.chat_background_restart_notice(&chat.id).unwrap();
    assert_eq!(
        lost.iter()
            .map(|t| t.native_id.as_str())
            .collect::<Vec<_>>(),
        ["bash-1"]
    );
    // Sub-agents have their own notice.
    assert!(workspace.chat_restart_notice(&chat.id).unwrap().is_empty());
    // Losing contact again finds nothing running and keeps the notice.
    assert!(
        workspace
            .mark_chat_contact_lost(None, "quit", "contact_lost")
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        workspace
            .chat_background_restart_notice(&chat.id)
            .unwrap()
            .len(),
        1
    );

    let input = workspace
        .save_chat_input(None, &chat.id, "Carry on")
        .unwrap();
    let note = ChatMessageNote {
        kind: ChatMessageNoteKind::LostBackgroundTasks,
        sub_agents: Vec::new(),
        background_tasks: vec!["bash-1".into()],
        text: "From ticketd: a background task was lost.".into(),
    };
    workspace
        .record_chat_message_note(&chat.id, &input.id, &note)
        .unwrap();
    assert!(
        workspace
            .chat_background_restart_notice(&chat.id)
            .unwrap()
            .is_empty()
    );
    // Telling is done; the task itself stays lost.
    assert_eq!(
        task(&workspace, &chat, "bash-1").state,
        BackgroundTaskState::Lost
    );
}

#[test]
fn a_task_that_runs_again_leaves_the_notice() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(&mut workspace, &chat, vec![started("bash-1", Some("r1"))]);
    workspace
        .mark_chat_contact_lost(None, "quit", "contact_lost")
        .unwrap();
    assert_eq!(
        workspace
            .chat_background_restart_notice(&chat.id)
            .unwrap()
            .len(),
        1
    );
    observe(&mut workspace, &chat, vec![started("bash-1", Some("r2"))]);
    assert!(
        workspace
            .chat_background_restart_notice(&chat.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn tasks_survive_a_backup_and_restore_and_an_export_lists_them() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", Some("r1")),
            output("bash-1", "ok\n"),
            started("bash-2", None),
        ],
    );
    workspace
        .mark_chat_contact_lost(None, "quit", "contact_lost")
        .unwrap();
    let expected = workspace.chat_background_tasks(&chat.id).unwrap();
    assert_eq!(expected.len(), 2);

    let exported = workspace.export().unwrap();
    let rows = exported["chat_background_tasks"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["native_id"], "bash-1");
    assert_eq!(rows[0]["state"], "lost");
    assert!(rows[0].get("exit_code").is_some());
    assert!(rows[0]["ended_at"].is_string());
    assert_eq!(rows[0]["output_preview"], "ok\n");
    assert!(
        exported["chats"][0]["background_restart_notice"]
            .as_str()
            .unwrap()
            .contains("bash-2")
    );

    let backup = dir.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();
    drop(workspace);
    let target = dir.path().join("restored").join("workspace.sqlite3");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    Workspace::restore(&target, &backup).unwrap();
    let restored = Workspace::open(&target).unwrap();
    assert_eq!(restored.chat_background_tasks(&chat.id).unwrap(), expected);
    assert_eq!(
        restored
            .chat_background_restart_notice(&chat.id)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn bytes_dropped_before_writing_still_count_and_mark_the_output_truncated() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", None),
            ChatObservation::BackgroundTaskOutput {
                native_id: "bash-1".into(),
                run_id: None,
                text: "tail".into(),
                dropped_bytes: 1000,
            },
        ],
    );
    let task = task(&workspace, &chat, "bash-1");
    assert_eq!(task.output_preview, "tail");
    assert_eq!(task.output_bytes(), 1004);
    assert!(task.output_truncated());
}

#[test]
fn a_remembered_run_stays_late_after_an_unnamed_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", Some("r1")),
            ended("bash-1", Some("r1"), BackgroundTaskState::Completed),
            // No run named: a new run, so r1 is remembered and the current run unnamed.
            started("bash-1", None),
            ended("bash-1", Some("r1"), BackgroundTaskState::Failed),
            ChatObservation::BackgroundTaskOutput {
                native_id: "bash-1".into(),
                run_id: Some("r1".into()),
                text: "late".into(),
                dropped_bytes: 0,
            },
        ],
    );
    let task = task(&workspace, &chat, "bash-1");
    assert_eq!(task.state, BackgroundTaskState::Running);
    assert_eq!(task.output_preview, "");
}

#[test]
fn a_named_run_over_an_ended_unnamed_task_starts_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    observe(
        &mut workspace,
        &chat,
        vec![
            started("bash-1", None),
            ended("bash-1", None, BackgroundTaskState::Completed),
            started("bash-1", Some("r2")),
        ],
    );
    let task = task(&workspace, &chat, "bash-1");
    assert_eq!(task.state, BackgroundTaskState::Running);
    assert_eq!(task.run_id.as_deref(), Some("r2"));
}

#[test]
fn a_gap_in_the_output_restarts_the_preview_and_huge_counts_saturate() {
    let dir = tempfile::tempdir().unwrap();
    let (mut workspace, chat) = workspace_with_chat(&dir);
    let gap = |text: &str, dropped_bytes: u64| ChatObservation::BackgroundTaskOutput {
        native_id: "bash-1".into(),
        run_id: None,
        text: text.into(),
        dropped_bytes,
    };
    observe(
        &mut workspace,
        &chat,
        vec![started("bash-1", None), gap("head", 0), gap("tail", 1000)],
    );
    let task_now = task(&workspace, &chat, "bash-1");
    assert_eq!(task_now.output_preview, "tail");
    assert_eq!(task_now.output_bytes(), 1008);

    observe(&mut workspace, &chat, vec![gap("x", u64::MAX)]);
    assert_eq!(task(&workspace, &chat, "bash-1").output_bytes(), u64::MAX);
}
