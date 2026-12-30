//! Background tasks in the supervisor: the stop seam, cascades and the lost-contact note,
//! driven by events on a fake harness.
use super::*;
use crate::testing::Written;
use crate::{
    BackgroundTaskEnd, BackgroundTaskOutcome, BackgroundTaskStart, BackgroundTaskStopper as Who,
    StopBackgroundTaskOutcome,
};
use ticketd_core::{BackgroundTaskKind, BackgroundTaskState, BackgroundTaskStopper};

fn start(task: &str, kind: BackgroundTaskKind, owner: Option<&str>) -> BackgroundTaskStart {
    BackgroundTaskStart {
        task: crate::NativeBackgroundTaskId::new(task),
        run: None,
        kind,
        owner: owner.map(NativeSubAgentId::new),
        tool: None,
        title: Some(format!("title of {task}")),
        command: None,
        output_file: None,
    }
}

fn end(task: &str, outcome: BackgroundTaskOutcome) -> BackgroundTaskEnd {
    BackgroundTaskEnd {
        task: crate::NativeBackgroundTaskId::new(task),
        run: None,
        outcome,
        summary: None,
        exit_code: None,
        detail: None,
        output_file: None,
    }
}

fn send(supervisor: &mut Supervisor, generation: RuntimeGeneration, kind: EventKind) {
    supervisor.on_event(Some(RuntimeEvent { generation, kind }));
}

/// These fixtures drive the supervisor directly. Complete the journal's
/// admission and Workspace drain before checking the stored task.
async fn task(
    supervisor: &mut Supervisor,
    path: &Path,
    chat: &Chat,
    native: &str,
) -> ticketd_core::ChatBackgroundTask {
    supervisor.wait_for_save().await.unwrap();
    Workspace::open(path)
        .unwrap()
        .chat_background_task(&chat.id, native)
        .unwrap()
        .unwrap()
}

fn stop_requests(fake: &FakeAdapter) -> Vec<(String, Option<String>)> {
    fake.written()
        .into_iter()
        .filter_map(|written| match written {
            Written::StopTask(request) => {
                Some((request.task.0, request.owner.map(|owner| owner.0)))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn stopping_one_task_asks_the_harness_and_records_the_person_when_it_ends() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let fake = FakeAdapter::codex();
    let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
    let generation = open(&mut supervisor, &chat).await;
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskStarted(start("t1", BackgroundTaskKind::Command, Some("sa"))),
    );

    supervisor.stop_background_task("t1").await.unwrap();

    assert_eq!(
        stop_requests(&fake),
        [("t1".to_owned(), Some("sa".to_owned()))]
    );
    // Asked is not stopped: the record changes with the harness's report.
    assert_eq!(
        task(&mut supervisor, &path, &chat, "t1").await.state,
        BackgroundTaskState::Running
    );
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskEnded(end("t1", BackgroundTaskOutcome::Stopped(Who::Harness))),
    );
    let stored = task(&mut supervisor, &path, &chat, "t1").await;
    assert_eq!(stored.state, BackgroundTaskState::Stopped);
    assert_eq!(stored.stopped_by, Some(BackgroundTaskStopper::Person));
    assert!(supervisor.background_tasks.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_task_that_is_not_running_or_cannot_be_stopped_alone_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let fake = FakeAdapter::codex();
    let (mut supervisor, chat) = supervisor_with(path, fake.clone());
    let generation = open(&mut supervisor, &chat).await;
    assert!(matches!(
        supervisor.stop_background_task("nope").await,
        Err(HostError::BackgroundTaskGone)
    ));
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskStarted(start("t1", BackgroundTaskKind::Command, None)),
    );
    for (outcome, expected_gone) in [
        (StopBackgroundTaskOutcome::NotRunning, true),
        (
            StopBackgroundTaskOutcome::Refused {
                reason: "no".to_owned(),
            },
            false,
        ),
    ] {
        fake.script_stop_task(outcome);
        let result = supervisor.stop_background_task("t1").await;
        assert_eq!(
            matches!(result, Err(HostError::BackgroundTaskGone)),
            expected_gone
        );
        assert!(result.is_err());
    }
    fake.script_stop_task(StopBackgroundTaskOutcome::Unconfirmed);
    assert!(matches!(
        supervisor.stop_background_task("t1").await,
        Err(HostError::BackgroundTaskUnconfirmed)
    ));

    // Antigravity declares no per-task stop: nothing is written.
    let antigravity = FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        crate::Capabilities {
            steering: crate::Capability::Unknown {
                reason: "fake".to_owned(),
            },
        },
    );
    let dir = tempfile::tempdir().unwrap();
    let (mut supervisor, chat) =
        supervisor_with(dir.path().join("workspace.sqlite3"), antigravity.clone());
    let generation = open(&mut supervisor, &chat).await;
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskStarted(start("t1", BackgroundTaskKind::Command, None)),
    );
    assert!(matches!(
        supervisor.stop_background_task("t1").await,
        Err(HostError::BackgroundTaskNotStopped(_))
    ));
    assert!(stop_requests(&antigravity).is_empty());
}

fn started_event(task: &str, run: Option<&str>) -> EventKind {
    let mut started = start(task, BackgroundTaskKind::Command, None);
    started.run = run.map(str::to_owned);
    EventKind::BackgroundTaskStarted(started)
}

#[tokio::test]
async fn input_buffered_before_a_background_only_stop_waits_for_explicit_resume() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let fake = FakeAdapter::codex();
    let (mut supervisor, chat) = supervisor_with(path.clone(), fake.clone());
    let generation = open(&mut supervisor, &chat).await;
    send(
        &mut supervisor,
        generation,
        started_event("background", None),
    );
    supervisor.wait_for_save().await.unwrap();
    let mut confirmations = supervisor.persistence.confirmations();
    let before_stop = confirmations.borrow().committed;

    let (commands, receiver) = CommandSender::channel(1);
    supervisor.commands = receiver;
    let (reply, saved) = oneshot::channel();
    commands
        .send(Command::Send {
            command_id: Some("buffered-before-stop".into()),
            text: "Held input".into(),
            mode: SendMode::Auto,
            attachments: Vec::new(),
            change: None,
            note: None,
            admission: None,
            reply,
        })
        .await
        .unwrap();
    let (reply, stopped) = oneshot::channel();
    commands.send(Command::Stop(reply)).await.unwrap();
    let actor = tokio::spawn(supervisor.run());

    timeout(Duration::from_secs(5), stopped)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let receipt = timeout(Duration::from_secs(5), saved)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let workspace = Workspace::open(&path).unwrap();
    let replay = workspace
        .replay_chat_input_replacing("buffered-before-stop", &chat.id, "Held input", &[], &[])
        .unwrap()
        .unwrap();
    assert_eq!(receipt, replay);
    timeout(Duration::from_secs(5), async {
        while !workspace.chat(&chat.id).unwrap().queue_paused {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    timeout(Duration::from_secs(5), async {
        drop(
            confirmations
                .wait_for(|save| save.committed > before_stop)
                .await
                .unwrap(),
        );
    })
    .await
    .unwrap();
    assert!(
        fake.written()
            .iter()
            .all(|entry| !matches!(entry, Written::Submit(_) | Written::Close(_)))
    );

    let (reply, resumed) = oneshot::channel();
    commands
        .send(Command::ResumeQueue(None, reply))
        .await
        .unwrap();
    timeout(Duration::from_secs(5), resumed)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(5), async {
        loop {
            let submitted: Vec<_> = fake
                .written()
                .into_iter()
                .filter_map(|entry| match entry {
                    Written::Submit(submission) => Some(submission.text),
                    _ => None,
                })
                .collect();
            if !submitted.is_empty() {
                assert_eq!(submitted, ["Held input"]);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    actor.abort();
}

#[tokio::test(start_paused = true)]
async fn a_refused_chat_stop_of_a_task_is_reported_and_asked_again_next_time() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAdapter::codex();
    let (mut supervisor, chat) =
        supervisor_with(dir.path().join("workspace.sqlite3"), fake.clone());
    let generation = open(&mut supervisor, &chat).await;
    send(&mut supervisor, generation, started_event("t1", None));

    fake.script_stop_task(StopBackgroundTaskOutcome::Refused {
        reason: "no".to_owned(),
    });
    assert!(matches!(
        supervisor.stop_sub_agents_or_pending_start().await,
        Err(HostError::BackgroundTaskNotStopped(reason)) if reason == "no"
    ));
    // The refused request took back its mark, so the next Stop asks again.
    assert!(supervisor.stop_sub_agents_or_pending_start().await.is_ok());
    assert_eq!(stop_requests(&fake).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_list_taken_before_an_unwritten_end_does_not_reopen_the_task() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (mut supervisor, chat) = supervisor_with(path.clone(), FakeAdapter::codex());
    let generation = open(&mut supervisor, &chat).await;
    send(&mut supervisor, generation, started_event("t1", None));
    task(&mut supervisor, &path, &chat, "t1").await;

    // The end and the older list arrive before the store has applied the end.
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskEnded(end("t1", BackgroundTaskOutcome::Failed)),
    );
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTasksSnapshot(crate::BackgroundTasksSnapshot {
            running: vec![start("t1", BackgroundTaskKind::Command, None)],
        }),
    );
    assert!(supervisor.background_tasks.is_empty());
    assert_eq!(
        task(&mut supervisor, &path, &chat, "t1").await.state,
        BackgroundTaskState::Failed
    );

    // A started frame still begins it again.
    send(&mut supervisor, generation, started_event("t1", None));
    assert!(supervisor.background_tasks.contains_key("t1"));
}

#[tokio::test(start_paused = true)]
async fn an_unnamed_restart_of_an_ended_task_stays_live_before_the_store_applies_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (mut supervisor, chat) = supervisor_with(path.clone(), FakeAdapter::codex());
    let generation = open(&mut supervisor, &chat).await;
    send(&mut supervisor, generation, started_event("t1", None));
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskEnded(end("t1", BackgroundTaskOutcome::Completed)),
    );
    assert_eq!(
        task(&mut supervisor, &path, &chat, "t1").await.state,
        BackgroundTaskState::Completed
    );

    send(&mut supervisor, generation, started_event("t1", None));
    assert!(supervisor.background_tasks.contains_key("t1"));
    assert_eq!(
        task(&mut supervisor, &path, &chat, "t1").await.state,
        BackgroundTaskState::Running
    );
}

#[tokio::test(start_paused = true)]
async fn a_replacement_run_is_not_marked_as_already_asked_to_stop() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAdapter::codex();
    let (mut supervisor, chat) =
        supervisor_with(dir.path().join("workspace.sqlite3"), fake.clone());
    let generation = open(&mut supervisor, &chat).await;
    send(&mut supervisor, generation, started_event("t1", Some("r1")));
    supervisor.stop_background_task("t1").await.unwrap();

    send(&mut supervisor, generation, started_event("t1", Some("r2")));
    assert!(supervisor.background_tasks["t1"].stop.is_none());
    supervisor.stop_sub_agents_or_pending_start().await.unwrap();
    assert_eq!(stop_requests(&fake).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn pending_output_of_many_tasks_is_written_early_and_keeps_the_dropped_count() {
    let dir = tempfile::tempdir().unwrap();
    let (mut supervisor, chat) =
        supervisor_with(dir.path().join("workspace.sqlite3"), FakeAdapter::codex());
    let generation = open(&mut supervisor, &chat).await;
    let delta = |task: &str, bytes: usize| {
        EventKind::BackgroundTaskOutputDelta(crate::BackgroundTaskOutputDelta {
            task: crate::NativeBackgroundTaskId::new(task),
            run: None,
            text: "x".repeat(bytes),
        })
    };
    // Alternating tasks never merge; the buffer is still bounded.
    for index in 0..9 {
        send(
            &mut supervisor,
            generation,
            delta(if index % 2 == 0 { "a" } else { "b" }, 256 * 1024),
        );
    }
    assert!(
        supervisor
            .checkpoint_at
            .is_some_and(|at| at <= tokio::time::Instant::now())
    );

    // What one task's burst drops is counted.
    supervisor.task_output.clear();
    send(&mut supervisor, generation, delta("a", 300 * 1024));
    let written = supervisor.drain_task_output();
    assert!(matches!(
        written.as_slice(),
        [ticketd_core::ChatObservation::BackgroundTaskOutput { text, dropped_bytes, .. }]
            if text.len() + *dropped_bytes as usize == 300 * 1024 && *dropped_bytes > 0
    ));
}

#[tokio::test(start_paused = true)]
async fn output_arriving_while_a_task_stop_waits_is_still_flushed_in_bounded_batches() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAdapter::codex();
    let (mut supervisor, chat) =
        supervisor_with(dir.path().join("workspace.sqlite3"), fake.clone());
    let generation = open(&mut supervisor, &chat).await;
    send(&mut supervisor, generation, started_event("a", None));
    send(&mut supervisor, generation, started_event("b", None));
    let release = fake.hold_next_stop_task();
    let delta = |task: &str| {
        EventKind::BackgroundTaskOutputDelta(crate::BackgroundTaskOutputDelta {
            task: crate::NativeBackgroundTaskId::new(task),
            run: None,
            text: "x".repeat(256 * 1024),
        })
    };
    let stopping = supervisor.stop_background_task("a");
    let flooding = async {
        // Alternating tasks never merge; the stop's reply is still pending throughout.
        for index in 0..9 {
            fake.emit(delta(if index % 2 == 0 { "a" } else { "b" }))
                .await;
            tokio::task::yield_now().await;
        }
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        let _ = release.send(());
    };
    let (stopped, ()) = tokio::join!(stopping, flooding);
    stopped.unwrap();
    // The buffer was written along the way, not held for the checkpoint.
    let held: usize = supervisor
        .task_output
        .iter()
        .map(|(_, _, text, _)| text.len())
        .sum();
    assert!(held < 2 * 1024 * 1024, "held {held} bytes");
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_chat_stop_of_a_task_is_reported_and_may_be_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let fake = FakeAdapter::codex();
    let (mut supervisor, chat) =
        supervisor_with(dir.path().join("workspace.sqlite3"), fake.clone());
    let generation = open(&mut supervisor, &chat).await;
    send(&mut supervisor, generation, started_event("t1", None));

    fake.script_stop_task(StopBackgroundTaskOutcome::Unconfirmed);
    assert!(matches!(
        supervisor.stop_sub_agents_or_pending_start().await,
        Err(HostError::BackgroundTaskUnconfirmed)
    ));
    // Attribution stays for a possible end, yet a new Stop asks again.
    assert!(supervisor.background_tasks["t1"].stop.is_some());
    assert!(supervisor.stop_sub_agents_or_pending_start().await.is_ok());
    assert_eq!(stop_requests(&fake).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn reopened_chat_ignores_task_frames_for_previous_runs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    let (mut supervisor, chat) = supervisor(path.clone());
    let generation = open(&mut supervisor, &chat).await;
    let started = |run: &str| BackgroundTaskStart {
        run: Some(run.to_owned()),
        ..start("task", BackgroundTaskKind::Command, None)
    };
    for run in ["prior", "ended"] {
        send(
            &mut supervisor,
            generation,
            EventKind::BackgroundTaskStarted(started(run)),
        );
    }
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
            run: Some("ended".to_owned()),
            ..end("task", BackgroundTaskOutcome::Completed)
        }),
    );
    assert_eq!(
        task(&mut supervisor, &path, &chat, "task").await.state,
        BackgroundTaskState::Completed,
    );

    supervisor
        .close_runtime(StopReason::ExplicitResume, false)
        .await;
    supervisor.wait_for_save().await.unwrap();
    let reopened = open(&mut supervisor, &chat).await;
    send(
        &mut supervisor,
        reopened,
        EventKind::BackgroundTasksSnapshot(crate::BackgroundTasksSnapshot {
            running: vec![started("prior"), started("ended")],
        }),
    );
    assert_eq!(supervisor.live().background_tasks, 0);

    send(
        &mut supervisor,
        reopened,
        EventKind::BackgroundTaskStarted(started("current")),
    );
    send(
        &mut supervisor,
        reopened,
        EventKind::BackgroundTaskStarted(started("prior")),
    );
    assert_eq!(supervisor.live().background_tasks, 1);
    assert_eq!(
        supervisor.background_tasks["task"].run.as_deref(),
        Some("current")
    );
}
