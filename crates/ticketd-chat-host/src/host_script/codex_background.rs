//! Codex background tasks through the whole host: app-server traffic from a fixture, the
//! real Codex runtime, supervisor and core, and what the Chat's stored tasks say.
//! A command still running when its turn ends, on the main agent's thread or a child's,
//! is a background task (its `processId` is the task's ID). The fixtures are hand-built
//! from the shapes of the live 0.172.0 captures (each one's first line says so).

use super::{HostScript, fixture};
use crate::HostError;
use crate::attention::Rank;
use std::time::Duration;
use ticketd_core::{
    BackgroundTaskState, BackgroundTaskStopper, ChatBackgroundTask, ChatSubAgentState,
    ChatTurnState,
};

const CHILD: &str = "00000000-0000-4000-8000-000000000003";
/// Output is written with the next checkpoint, not frame by frame.
const CHECKPOINT: Duration = Duration::from_secs(2);

fn only_task(h: &HostScript) -> ChatBackgroundTask {
    let mut tasks = h.background_tasks();
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    tasks.remove(0)
}

fn handshake_and(name: super::Fixture) -> [super::Fixture; 2] {
    [fixture!("codex", "handshake"), name]
}

#[tokio::test(start_paused = true)]
async fn a_main_command_that_outlives_its_turn_is_a_task_that_holds_monitoring_until_it_ends() {
    let mut h = HostScript::codex()
        .process(handshake_and(fixture!("codex", "background_main")))
        .start();
    h.send("Start a slow command and carry on").await;
    h.play_to("the turn ended while the command runs").await;

    let task = only_task(&h);
    assert_eq!(task.native_id, "thr_1:exec1");
    assert_eq!(task.state, BackgroundTaskState::Running);
    assert_eq!(task.owner, None);
    assert_eq!(task.command.as_deref(), Some("sleep 60; echo ready"));
    assert!(task.tool_id.is_some(), "{task:?}");
    assert_eq!(task.output_preview, "ready\n");
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
    let attention = h.attention().await;
    assert_eq!(attention.rank, Rank::Monitoring, "{attention:?}");
    let transcript = h.transcript();

    h.play_to("the command printed after the turn").await;
    h.pass(CHECKPOINT).await;
    assert_eq!(only_task(&h).output_preview, "ready\ntick\n");
    assert_eq!(h.turns().len(), 1, "late output opened a turn");
    assert_eq!(h.attention().await.rank, Rank::Monitoring);

    h.play_to("the command ended").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Completed);
    assert_eq!(task.exit_code, Some(0));
    assert_eq!(task.stopped_by, None);
    assert!(task.ended_at.is_some());
    assert_ne!(h.attention().await.rank, Rank::Monitoring);
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.transcript().len(), transcript.len());
    assert!(h.notices().is_empty(), "{:?}", h.notices());
}

#[tokio::test(start_paused = true)]
async fn a_main_command_that_exits_non_zero_after_its_turn_is_a_failed_task() {
    let mut h = HostScript::codex()
        .process(handshake_and(fixture!("codex", "background_main_failed")))
        .start();
    h.send("Start a slow command and carry on").await;
    h.play_to("the turn ended while the command runs").await;
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);
    h.play_to("the command failed").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Failed);
    assert_eq!(task.exit_code, Some(1));
}

#[tokio::test(start_paused = true)]
async fn stopping_one_task_records_the_person_only_when_codex_terminated_it_and_codexs_later_end_is_not_a_second_end()
 {
    let mut h = HostScript::codex()
        .process(handshake_and(fixture!("codex", "background_main_stop")))
        .start();
    h.send("Start a slow command and carry on").await;
    h.play_to("the turn ended while the command runs").await;

    // `terminated: false`: it was not running. The record is not touched.
    let error = h
        .stop_background_task_then("thr_1:exec1", "codex said the process is not running")
        .await
        .expect_err("not running");
    assert!(matches!(error, HostError::BackgroundTaskGone), "{error:?}");
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);

    // An error reply: refused, and still running.
    let error = h
        .stop_background_task_then("thr_1:exec1", "codex refused")
        .await
        .expect_err("refused");
    assert!(
        matches!(error, HostError::BackgroundTaskNotStopped(_)),
        "{error:?}"
    );
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);

    // A reply without the field: unconfirmed.
    let error = h
        .stop_background_task_then("thr_1:exec1", "codex answered nothing usable")
        .await
        .expect_err("unconfirmed");
    assert!(
        matches!(error, HostError::BackgroundTaskUnconfirmed),
        "{error:?}"
    );
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);

    // `terminated: true`: the task ends as stopped by the person, at once.
    h.stop_background_task_then("thr_1:exec1", "codex terminated the process")
        .await
        .expect("asked");
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Stopped);
    assert_eq!(task.stopped_by, Some(BackgroundTaskStopper::Person));
    let ended_at = task.ended_at.clone();
    assert_ne!(h.attention().await.rank, Rank::Monitoring);

    // Codex then reports the command's own end: nothing changes.
    h.play_to("codex reported the command's end").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Stopped);
    assert_eq!(task.stopped_by, Some(BackgroundTaskStopper::Person));
    assert_eq!(task.ended_at, ended_at);
    assert_eq!(task.exit_code, None, "{task:?}");
}

#[tokio::test(start_paused = true)]
async fn a_sub_agents_command_belongs_to_that_sub_agent_and_outlives_its_turn() {
    let mut h = HostScript::codex()
        .process(handshake_and(fixture!("codex", "background_child")))
        .start();
    h.send("Start a sub-agent to run the slow check, and wait for it")
        .await;
    h.play_to("the sub-agent ended while its command runs")
        .await;

    let records = h.sub_agents();
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        records[0].latest().map(|run| run.state),
        Some(ChatSubAgentState::Completed)
    );
    let task = only_task(&h);
    assert_eq!(task.native_id, "00000000-0000-4000-8000-000000000003:exec9");
    assert_eq!(task.owner.as_deref(), Some(CHILD));
    assert_eq!(task.state, BackgroundTaskState::Running);
    assert_eq!(task.command.as_deref(), Some("sleep 45; echo child-done"));
    assert_eq!(task.output_preview, "child-ready\n");
    assert_eq!(h.attention().await.rank, Rank::Monitoring);

    h.play_to("the sub-agent's command printed").await;
    h.pass(CHECKPOINT).await;
    assert_eq!(only_task(&h).output_preview, "child-ready\nchild-tick\n");

    h.play_to("the sub-agent's command ended").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Completed);
    assert_eq!(task.owner.as_deref(), Some(CHILD));
    assert_eq!(task.exit_code, Some(0));
}

#[tokio::test(start_paused = true)]
async fn stopping_a_chat_that_only_has_a_sub_agents_command_running_terminates_it_on_the_sub_agents_thread()
 {
    let mut h = HostScript::codex()
        .process(handshake_and(fixture!(
            "codex",
            "background_child_chat_stop"
        )))
        .start();
    h.send("Start a sub-agent to run the slow check, and wait for it")
        .await;
    h.play_to("the sub-agent ended while its command runs")
        .await;
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);

    h.stop().await;
    h.play_to("codex terminated the sub-agent's process").await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Stopped);
    assert_eq!(task.stopped_by, Some(BackgroundTaskStopper::Person));
    assert_eq!(task.owner.as_deref(), Some(CHILD));

    h.play_to("codex reported the command's end").await;
    h.finish().await;
    assert_eq!(only_task(&h).state, BackgroundTaskState::Stopped);
}

#[tokio::test(start_paused = true)]
async fn a_list_round_adds_a_process_ticketd_never_saw_and_settles_one_it_stops_listing_after_the_grace_window()
 {
    let mut h = HostScript::codex_reconciling()
        .process(handshake_and(fixture!("codex", "background_reconcile")))
        .start();
    h.send("Start a slow command and carry on").await;
    h.play_to("the list added a process ticketd never saw")
        .await;

    let tasks = h.background_tasks();
    let names: Vec<(&str, BackgroundTaskState)> = tasks
        .iter()
        .map(|task| (task.native_id.as_str(), task.state))
        .collect();
    assert_eq!(
        names,
        [
            ("thr_1:exec1", BackgroundTaskState::Running),
            ("thr_1:exec2", BackgroundTaskState::Running)
        ]
    );
    assert_eq!(tasks[1].command.as_deref(), Some("sleep 90"));
    assert_eq!(tasks[1].owner, None);

    h.send("Check again").await;
    h.play_to("the list no longer holds the first process")
        .await;
    // Unlisted is not ended: its own end may be on its way.
    assert_eq!(h.background_tasks()[0].state, BackgroundTaskState::Running);
    h.pass(Duration::from_secs(2)).await;
    assert_eq!(h.background_tasks()[0].state, BackgroundTaskState::Running);
    h.pass(Duration::from_secs(2)).await;
    let tasks = h.background_tasks();
    assert_eq!(tasks[0].state, BackgroundTaskState::Completed);
    assert_eq!(tasks[0].stopped_by, None);
    assert_eq!(tasks[1].state, BackgroundTaskState::Running);
    h.finish().await;
    assert_eq!(h.attention().await.rank, Rank::Monitoring);
}

#[tokio::test(start_paused = true)]
async fn stopping_a_sub_agent_that_runs_again_ends_the_commands_it_left_as_the_persons_stop() {
    let mut h = HostScript::codex()
        .process(handshake_and(fixture!("codex", "background_child_stop")))
        .start();
    h.send("Start a sub-agent to run the slow check, and wait for it")
        .await;
    h.play_to("the sub-agent ended while its command runs")
        .await;
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);
    h.play_to("the sub-agent works again while its command runs")
        .await;
    assert_eq!(
        h.sub_agents()[0].latest().map(|run| run.state),
        Some(ChatSubAgentState::Running)
    );

    h.stop_sub_agent(CHILD).await;
    h.play_to("the sub-agent was stopped").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Stopped);
    assert_eq!(task.stopped_by, Some(BackgroundTaskStopper::Person));
    assert_eq!(task.owner.as_deref(), Some(CHILD));
    assert_ne!(h.attention().await.rank, Rank::Monitoring);
}

// --- The stored history, pinned for the desktop ----------------------------------------

/// The stored history while the main command still runs after its turn, with ids and times
/// made stable: the file the desktop builds its view of a Codex task from
/// (`apps/desktop/src-tauri/src/chat_view.rs`). Regenerated only with
/// `TICKETD_UPDATE_VIEW_FIXTURES=1`.
const STORED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/codex/background_main.stored.json"
);

#[tokio::test(start_paused = true)]
async fn the_stored_history_of_a_codex_task_is_the_file_the_desktop_builds_its_view_from() {
    let mut h = HostScript::codex()
        .process(handshake_and(fixture!("codex", "background_main")))
        .start();
    h.send("Start a slow command and carry on").await;
    h.play_to("the turn ended while the command runs").await;

    let snapshot = h.snapshot_for_fixture();
    let stored = super::sub_agents::made_stable(
        &serde_json::to_string_pretty(&snapshot).expect("it serializes"),
    );
    if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
        std::fs::write(STORED, format!("{stored}\n")).expect("the file is written");
    }
    let kept = std::fs::read_to_string(STORED).expect(
        "the stored history; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-chat-host --lib host_script::codex_background",
    );
    assert!(
        kept.trim_end() == stored,
        "the stored history changed; if that is intended, regenerate {STORED} with TICKETD_UPDATE_VIEW_FIXTURES=1"
    );
    h.play_all().await;
    h.finish().await;
}
