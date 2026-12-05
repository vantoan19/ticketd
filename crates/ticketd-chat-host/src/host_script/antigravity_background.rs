//! Antigravity background tasks through the whole host: ACP traffic from a fixture, the
//! real Antigravity runtime, supervisor and core, and what the Chat's stored tasks say.
//! The fixtures are scripted from the shapes of `background_execute.jsonl`, not recorded
//! from a live agy (each one's first line says so).
//!
//! Antigravity names no background task: an `execute` call still running when the planner
//! moves on is one, and its updates go on after the Prompt replied, with no Prompt in
//! flight. It cannot stop one alone: `session/cancel` ends everything.

use super::{HostScript, fixture};
use crate::HostError;
use crate::attention::Rank;
use ticketd_core::{BackgroundTaskState, ChatBackgroundTask, ChatSubAgentState, ChatTurnState};

const CHILD: &str = "00000000-0000-4000-8000-0000000000c1";
/// Output is written with the next checkpoint, not frame by frame.
const CHECKPOINT: std::time::Duration = std::time::Duration::from_secs(2);
const SLOW: &str = "sleep 30; echo done";

fn only_task(h: &HostScript) -> ChatBackgroundTask {
    let mut tasks = h.background_tasks();
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    tasks.remove(0)
}

#[tokio::test(start_paused = true)]
async fn a_command_the_prompt_left_running_is_followed_to_its_end_with_no_turn_open() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "background_command")])
        .start();
    h.send("Start a slow command and carry on.").await;
    h.play_to("the prompt was written").await;
    h.play_to("the prompt replied while the command runs").await;

    // The Prompt replied and the task goes on: stored with its Step, command and output.
    let task = only_task(&h);
    assert_eq!(task.native_id, "tool-1");
    assert_eq!(task.state, BackgroundTaskState::Running);
    assert_eq!(task.owner, None);
    assert_eq!(task.command.as_deref(), Some(SLOW));
    assert!(task.tool_id.is_some(), "{task:?}");
    assert_eq!(task.output_preview, "started\n");
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
    let attention = h.attention().await;
    assert_eq!(attention.rank, Rank::Monitoring, "{attention:?}");
    let transcript = h.transcript();

    // It prints with no Prompt in flight: the task takes it and nothing else opens.
    h.play_to("the command printed after the reply").await;
    h.pass(CHECKPOINT).await;
    assert_eq!(only_task(&h).output_preview, "started\ntick\n");
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);
    assert_eq!(h.turns().len(), 1, "a late update opened a turn");
    assert_eq!(h.transcript(), transcript);
    assert_eq!(h.attention().await.rank, Rank::Monitoring);

    h.play_to("the command ended").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Completed);
    assert_eq!(task.exit_code, Some(0));
    assert_eq!(task.output_preview, "started\ntick\ndone\n");
    assert!(task.ended_at.is_some());
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.transcript(), transcript);
    assert_ne!(h.attention().await.rank, Rank::Monitoring);
    assert!(h.notices().is_empty(), "{:?}", h.notices());
}

#[tokio::test(start_paused = true)]
async fn a_command_that_exits_non_zero_after_the_prompt_is_a_failed_task() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "background_command_failed")])
        .start();
    h.send("Start a slow command and carry on.").await;
    h.play_to("the prompt was written").await;
    h.play_to("the prompt replied while the command runs").await;
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);
    h.play_to("the command failed").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Failed);
    assert_eq!(task.exit_code, Some(2));
    assert_eq!(h.turns().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_sub_agents_command_belongs_to_that_sub_agent_and_outlives_it() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "background_child")])
        .start();
    h.send("Run the slow check in a sub-agent").await;
    h.play_to("the prompt was written").await;
    h.play_to("the prompt replied while the sub-agent's command runs")
        .await;

    // The sub-agent ended with the Prompt; its command did not.
    let records = h.sub_agents();
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(records[0].native_id, CHILD);
    assert_eq!(
        records[0].latest().map(|run| run.state),
        Some(ChatSubAgentState::Completed)
    );
    let task = only_task(&h);
    assert_eq!(task.owner.as_deref(), Some(CHILD));
    assert_eq!(task.native_id, format!("{CHILD}:call_1"));
    assert_eq!(task.state, BackgroundTaskState::Running);
    assert_eq!(task.output_preview, "child started\n");
    assert_eq!(h.attention().await.rank, Rank::Monitoring);

    h.play_to("the sub-agent's command printed after the reply")
        .await;
    h.pass(CHECKPOINT).await;
    assert_eq!(only_task(&h).output_preview, "child started\nchild tick\n");
    assert_eq!(h.sub_agents().len(), 1);
    assert_eq!(h.turns().len(), 1, "a late update opened a turn");

    h.play_to("the sub-agent's command ended").await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Completed);
    assert_eq!(task.owner.as_deref(), Some(CHILD));
    assert_eq!(h.sub_agents().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn stopping_one_task_is_refused_and_nothing_reaches_agy() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "background_command")])
        .start();
    h.send("Start a slow command and carry on.").await;
    h.play_to("the prompt was written").await;
    h.play_to("the prompt replied while the command runs").await;

    let error = h.stop_background_task_refused("tool-1").await;
    assert!(
        matches!(error, HostError::BackgroundTaskNotStopped(_)),
        "{error:?}"
    );
    assert!(matches!(
        h.stop_background_task_refused("nope").await,
        HostError::BackgroundTaskGone
    ));
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);

    // `finish` fails on any frame the fixture does not expect: no `session/cancel` was written.
    h.play_all().await;
    h.finish().await;
    assert_eq!(only_task(&h).state, BackgroundTaskState::Completed);
}

#[tokio::test(start_paused = true)]
async fn a_command_cancelled_with_its_prompt_leaves_no_task() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "background_interrupted")])
        .start();
    h.send("Start a slow command and carry on.").await;
    h.play_to("the prompt was written").await;
    h.play_to("the command runs inside the prompt").await;
    assert!(h.background_tasks().is_empty());

    h.stop().await;
    h.play_to("the prompt was cancelled").await;
    assert!(h.background_tasks().is_empty());
    // The cancelled command's last report comes after the reply.
    h.play_all().await;
    h.finish().await;
    assert!(
        h.background_tasks().is_empty(),
        "{:?}",
        h.background_tasks()
    );
    assert_ne!(h.attention().await.rank, Rank::Monitoring);
}

#[tokio::test(start_paused = true)]
async fn losing_the_harness_settles_a_task_that_was_running() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "background_runtime_loss")])
        .start();
    h.send("Start a slow command and carry on.").await;
    h.play_to("the prompt was written").await;
    h.play_to("the prompt replied while the command runs").await;
    assert_eq!(only_task(&h).state, BackgroundTaskState::Running);

    h.lose_process(1).await;
    h.finish().await;
    let task = only_task(&h);
    assert_eq!(task.state, BackgroundTaskState::Lost, "{task:?}");
    assert!(task.ended_at.is_some());
    assert_ne!(h.attention().await.rank, Rank::Monitoring);
}
