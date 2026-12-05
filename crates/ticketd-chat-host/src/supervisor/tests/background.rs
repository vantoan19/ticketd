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

/// The stored task, once the Chat's journal has been applied to the Workspace.
async fn task(path: &Path, chat: &Chat, native: &str) -> ticketd_core::ChatBackgroundTask {
    for _ in 0..50 {
        tokio::task::yield_now().await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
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
        task(&path, &chat, "t1").await.state,
        BackgroundTaskState::Running
    );
    send(
        &mut supervisor,
        generation,
        EventKind::BackgroundTaskEnded(end("t1", BackgroundTaskOutcome::Stopped(Who::Harness))),
    );
    let stored = task(&path, &chat, "t1").await;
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
