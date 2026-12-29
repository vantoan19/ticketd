//! Codex sub-agents through the whole host: recorded app-server traffic from a fixture,
//! the real Codex runtime, supervisor and core, and what the Chat's history says after.
//! The traffic is converted from live codex-cli 0.172.0 captures (see each fixture's
//! first line); the nested and multi-agent v1 cases are hand-built from the same shapes.

use super::{HostScript, fixture};
use crate::attention::Rank;
use ticketd_core::{
    ChatInteractionState, ChatItem, ChatOwner, ChatSubAgent, ChatSubAgentRun, ChatSubAgentState,
    ChatSubAgentStopper, ChatTurnStarter, ChatTurnState,
};

/// The child thread of the first fixture, as the fixtures name it.
fn only_sub_agent(h: &HostScript) -> ChatSubAgent {
    let mut records = h.sub_agents();
    assert_eq!(records.len(), 1, "{records:?}");
    records.remove(0)
}

fn runs(record: &ChatSubAgent) -> Vec<(ChatSubAgentState, Option<ChatSubAgentStopper>)> {
    record
        .runs
        .iter()
        .map(|run: &ChatSubAgentRun| (run.state, run.stopped_by))
        .collect()
}

fn latest(h: &HostScript) -> ChatSubAgentState {
    only_sub_agent(h).latest().expect("a run").state
}

#[tokio::test(start_paused = true)]
async fn a_child_thread_is_a_sub_agent_whose_steps_and_words_are_its_own() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent"),
        ])
        .start();
    h.send("Have a sub-agent run echo hi").await;
    h.play_to("the sub-agent runs its command").await;

    // While it runs: one record, started by the main agent, running, with what Codex said.
    let record = only_sub_agent(&h);
    assert_eq!(record.parent, None);
    assert_eq!(record.said("model").as_deref(), Some("gpt-test"));
    assert_eq!(
        record.said("agentPath").as_deref(),
        Some("/root/echo_retry")
    );
    assert_eq!(record.said("description").as_deref(), Some("Echo retry"));
    assert_eq!(latest(&h), ChatSubAgentState::Running);

    h.play_all().await;
    h.finish().await;

    // The main transcript has its own text and Steps and one row for the sub-agent; the
    // sub-agent's command and words are in its own view and nowhere else.
    let transcript = h.transcript();
    assert_eq!(
        transcript
            .iter()
            .filter(|line| line.starts_with("sub-agent"))
            .collect::<Vec<_>>(),
        ["sub-agent \"Echo retry\" completed"],
        "{transcript:?}"
    );
    assert!(
        !transcript.iter().any(|line| line.contains("echo hi'")),
        "{transcript:?}"
    );
    assert_eq!(h.turns().len(), 1, "a child's turn is not a Chat turn");
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);

    let own = h.sub_agent_transcript(&only_sub_agent(&h).native_id);
    assert_eq!(own.len(), 3, "{own:?}");
    assert_eq!(own[0], "agent: I’ll run `echo hi` and check its output.");
    assert!(
        own[1].starts_with("tool ") && own[1].ends_with(" completed"),
        "{own:?}"
    );
    assert_eq!(own[2], "agent: `hi`");
    assert!(h.notices().is_empty(), "{:?}", h.notices());
}

#[tokio::test(start_paused = true)]
async fn a_child_that_finishes_after_the_parents_turn_ended_is_still_followed() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_outlives_turn"),
        ])
        .start();
    h.send("Start one sub-agent on the slow check, do not wait for it, and end your turn")
        .await;
    h.play_to("the parent's turn ended while the sub-agent runs")
        .await;

    // The turn is over and the sub-agent is not.
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
    assert_eq!(latest(&h), ChatSubAgentState::Running);

    // Its command goes on after the turn ended, and the sub-agent is still not done.
    h.play_to("the sub-agent runs its command").await;
    assert_eq!(latest(&h), ChatSubAgentState::Running);
    assert_eq!(h.turns().len(), 1);

    h.play_all().await;
    h.finish().await;

    assert_eq!(latest(&h), ChatSubAgentState::Completed);
    // A child's turn is not a Chat turn: the second is the one ticketd starts to tell the
    // main agent it finished (codex_wake.rs).
    let turns = h.turns();
    assert_eq!(turns.len(), 2, "{:?}", h.transcript());
    assert_eq!(
        turns[1].origin.as_ref().map(|origin| origin.by),
        Some(ChatTurnStarter::Ticketd)
    );
    let record = only_sub_agent(&h);
    assert!(record.runs[0].ended_at.is_some());
    let own = h.sub_agent_transcript(&record.native_id);
    assert!(own.contains(&"agent: child-done".to_owned()), "{own:?}");
    assert!(h.notices().is_empty(), "{:?}", h.notices());
}

#[tokio::test(start_paused = true)]
async fn a_new_parent_turn_while_a_child_runs_leaves_the_child_alone() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_new_parent_turn"),
        ])
        .start();
    h.send("Start one sub-agent on the slow check, do not wait for it, and end your turn")
        .await;
    h.play_to("the first turn ended while the sub-agent runs")
        .await;
    assert_eq!(latest(&h), ChatSubAgentState::Running);

    h.send("Reply with PONG").await;
    h.play_all().await;
    h.finish().await;

    // The person's two turns, then the one ticketd starts to tell the main agent the
    // sub-agent finished (codex_wake.rs).
    let turns = h.turns();
    assert_eq!(turns.len(), 3, "{turns:?}");
    assert!(
        turns
            .iter()
            .all(|turn| turn.state == ChatTurnState::Completed)
    );
    assert_eq!(
        turns
            .iter()
            .map(|turn| turn.origin.is_some())
            .collect::<Vec<_>>(),
        [false, false, true]
    );
    // One run, which ended on its own, whatever the parent's turns did.
    let record = only_sub_agent(&h);
    assert_eq!(runs(&record), [(ChatSubAgentState::Completed, None)]);
    let own = h.sub_agent_transcript(&record.native_id);
    assert!(own.iter().any(|line| line.starts_with("tool ")), "{own:?}");
    assert!(
        h.transcript()
            .iter()
            .all(|line| !line.starts_with("tool sleep")),
        "{:?}",
        h.transcript()
    );
}

#[tokio::test(start_paused = true)]
async fn a_childs_new_turn_is_a_new_run_of_the_same_sub_agent() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_rerun"),
        ])
        .start();
    h.send("Start one sub-agent on the sleep check and wait for it")
        .await;
    h.play_to("the sub-agent's turn was interrupted").await;
    // Nobody at ticketd asked for it: Codex closed the child's turn, which is the main
    // agent's doing.
    assert_eq!(
        runs(&only_sub_agent(&h)),
        [(
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::MainAgent)
        )]
    );

    h.play_to("the main agent asked the sub-agent to go on")
        .await;
    h.play_all().await;
    h.finish().await;

    let record = only_sub_agent(&h);
    assert_eq!(
        runs(&record),
        [
            (
                ChatSubAgentState::Stopped,
                Some(ChatSubAgentStopper::MainAgent)
            ),
            (ChatSubAgentState::Completed, None)
        ]
    );
    assert_eq!(h.turns().len(), 1, "a child's turn is not a Chat turn");
    let rows: Vec<_> = h
        .transcript()
        .into_iter()
        .filter(|line| line.starts_with("sub-agent"))
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows[0].ends_with("stopped"), "{rows:?}");
    assert!(
        rows[1].contains("(resumed)") && rows[1].ends_with("completed"),
        "{rows:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn stop_interrupts_the_turn_and_every_live_child_turn() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_stop"),
        ])
        .start();
    h.send("Start one sub-agent on the slow check and wait for it")
        .await;
    h.play_to("the sub-agent runs its command").await;

    h.stop().await;
    h.play_all().await;
    h.finish().await;

    let turns = h.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, ChatTurnState::Interrupted);
    assert_eq!(
        runs(&only_sub_agent(&h)),
        [(
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Person)
        )]
    );
}

#[tokio::test(start_paused = true)]
async fn stop_with_no_turn_running_still_interrupts_the_children() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_stop_at_rest"),
        ])
        .start();
    h.send("Start one sub-agent on the slow check, do not wait for it, and end your turn")
        .await;
    h.play_to("the parent's turn ended while the sub-agent runs")
        .await;
    assert_eq!(latest(&h), ChatSubAgentState::Running);

    h.stop().await;
    h.play_all().await;
    // With no turn running Stop also ends the harness process, once the children were told.
    h.lose_process(0).await;
    h.finish().await;

    assert_eq!(
        runs(&only_sub_agent(&h)),
        [(
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Person)
        )]
    );
    assert_eq!(h.notices(), ["You stopped 1 sub-agent."]);
    // The parent's turn was over: it stays as it ended.
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
}

/// F-X1 and F-X2 of the live Codex run: Stop with only a child running and no turn. The
/// app-server ends, and the child's last frames still reach ticketd after it closed it.
/// Nothing of that is lost contact, and the Chat is idle with its queue as it was.
#[tokio::test(start_paused = true)]
async fn stop_at_rest_leaves_the_chat_idle_and_the_exit_it_caused_is_not_contact_loss() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_stop_at_rest"),
        ])
        .start();
    h.send("Start one sub-agent on the slow check, do not wait for it, and end your turn")
        .await;
    h.play_to("the parent's turn ended while the sub-agent runs")
        .await;
    assert_eq!(latest(&h), ChatSubAgentState::Running);

    h.stop().await;
    h.play_to("the sub-agent was told to stop").await;
    h.play_all().await;
    h.lose_process(0).await;
    h.finish().await;

    // One run, stopped by the person: no second run, nothing lost.
    assert_eq!(
        runs(&only_sub_agent(&h)),
        [(
            ChatSubAgentState::Stopped,
            Some(ChatSubAgentStopper::Person)
        )]
    );
    assert_eq!(h.notices(), ["You stopped 1 sub-agent."]);
    let chat = h.chat_id().to_owned();
    assert!(
        h.core().chat_restart_notice(&chat).unwrap().is_empty(),
        "no sub-agent is held for a note on the next message"
    );
    // The Chat is idle, not working, and Stop did not pause its queue.
    assert!(!h.core().chat(&chat).unwrap().queue_paused);
    let live = h.live().await;
    assert_eq!(live.activity, crate::Activity::Idle);
    assert_eq!(live.sub_agents, 0);
    assert_ne!(h.attention().await.rank, Rank::Working);
}

/// F-X2: what the main agent does after a Stop at rest is not held back. The next message
/// opens the session again, carries no note about lost sub-agents (the exit was the Stop's
/// own), and when a sub-agent it starts then finishes at rest, the main agent is woken.
#[tokio::test(start_paused = true)]
async fn after_stop_at_rest_the_next_message_goes_out_plain_and_a_later_wake_still_starts() {
    const PROMPT: &str =
        "Start one sub-agent on the slow check, do not wait for it, and end your turn";
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_stop_at_rest"),
        ])
        .process([fixture!("codex", "sub_agent_after_stop")])
        .start();
    h.send(PROMPT).await;
    h.play_to("the parent's turn ended while the sub-agent runs")
        .await;
    h.stop().await;
    h.play_all().await;
    h.lose_process(0).await;

    h.send(PROMPT).await;
    h.play_to("the parent's turn ended while the sub-agent runs")
        .await;
    h.play_to("the sub-agent runs its command").await;
    h.play_to("the sub-agent finished").await;
    h.pass(std::time::Duration::from_secs(5)).await;
    h.play_to("the woken turn ended").await;
    h.finish().await;

    let turns = h.turns();
    assert_eq!(turns.len(), 3, "{:?}", h.transcript());
    let woken = turns[2].origin.clone().expect("the woken turn is labelled");
    assert_eq!(woken.by, ChatTurnStarter::Ticketd);
    assert!(!h.core().chat(h.chat_id()).unwrap().queue_paused);
}

/// Everything a sub-agent owns is stored with its owner.
#[tokio::test(start_paused = true)]
async fn what_a_child_does_is_stored_with_its_owner_and_opens_no_turn() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent"),
        ])
        .start();
    h.send("Have a sub-agent run echo hi").await;
    h.play_all().await;
    h.finish().await;
    let child = only_sub_agent(&h).native_id;
    let owned = h
        .items()
        .into_iter()
        .filter(|item| {
            let owner = match item {
                ChatItem::Tool(tool) => &tool.owner,
                ChatItem::Message(message) => &message.owner,
                _ => return false,
            };
            *owner
                == ChatOwner::SubAgent {
                    native_id: child.clone(),
                }
        })
        .count();
    assert_eq!(owned, 3);
    assert_eq!(h.turns().len(), 1);
    // Its words are messages it owns: the main transcript does not show them.
    let words = h.sub_agent_transcript(&child);
    assert!(
        words.iter().any(|line| line.starts_with("agent: ")),
        "{words:?}"
    );
    assert!(
        !h.transcript().iter().any(|line| words
            .iter()
            .any(|own| own.starts_with("agent: ") && own == line)),
        "{:?}",
        h.transcript()
    );
}

#[tokio::test(start_paused = true)]
async fn a_child_of_a_child_is_nested_under_it() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_nested"),
        ])
        .start();
    h.send("Review the refund calls with sub-agents").await;
    h.play_to("the nested sub-agent runs its command").await;
    let records = h.sub_agents();
    let native = |path: &str| {
        records
            .iter()
            .find(|record| record.said("agentPath").as_deref() == Some(path))
            .unwrap_or_else(|| panic!("no sub-agent at {path}: {records:?}"))
            .clone()
    };
    let outer = native("/root/refund_calls");
    let inner = native("/root/refund_calls/payment_tests");
    assert_eq!(outer.parent, None);
    assert_eq!(inner.parent.as_deref(), Some(outer.native_id.as_str()));
    assert_eq!(inner.said("description").as_deref(), Some("Payment tests"));

    h.play_all().await;
    h.finish().await;

    // The Chat shows the one it started; the nested one is in its parent's view.
    assert_eq!(
        h.transcript()
            .iter()
            .filter(|line| line.starts_with("sub-agent"))
            .collect::<Vec<_>>(),
        ["sub-agent \"Refund calls\" completed"]
    );
    let outer_view = h.sub_agent_transcript(&outer.native_id);
    assert_eq!(
        outer_view,
        [
            "sub-agent \"Payment tests\" completed",
            "agent: The refund calls are updated and the payment tests pass."
        ]
    );
    let inner_view = h.sub_agent_transcript(&inner.native_id);
    assert_eq!(inner_view.len(), 2, "{inner_view:?}");
    assert_eq!(inner_view[1], "agent: The payment tests pass.");
    assert_eq!(h.turns().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn multi_agent_v1_names_the_child_in_the_spawn_call() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_v1"),
        ])
        .start();
    h.send("Run the payment tests with a sub-agent").await;
    h.play_to("the sub-agent runs its command").await;

    let record = only_sub_agent(&h);
    assert_eq!(record.native_id, "thr_a");
    assert_eq!(record.parent, None);
    assert_eq!(
        record.said("description").as_deref(),
        Some("Run the payment tests and report what fails")
    );
    assert_eq!(record.said("model").as_deref(), Some("gpt-test"));
    // The spawn call is the Step the row stands for.
    assert!(
        record
            .tool_id
            .as_deref()
            .is_some_and(|tool| tool.ends_with(":call_1"))
    );
    assert_eq!(latest(&h), ChatSubAgentState::Running);

    h.play_all().await;
    h.finish().await;
    assert_eq!(latest(&h), ChatSubAgentState::Completed);
    assert_eq!(
        h.sub_agent_transcript("thr_a"),
        [
            "tool /bin/zsh -lc 'npm test' completed",
            "agent: Two payment tests fail."
        ]
    );
    assert_eq!(h.turns().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_child_that_fails_says_why_and_the_parents_turn_carries_on() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_failed"),
        ])
        .start();
    h.send("Review the retry backoff with a sub-agent").await;
    h.play_all().await;
    h.finish().await;

    let record = only_sub_agent(&h);
    assert_eq!(runs(&record), [(ChatSubAgentState::Failed, None)]);
    assert_eq!(
        record.runs[0].detail.as_deref(),
        Some("The usage limit was reached.")
    );
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
}

fn asked_by_the_child() -> ChatOwner {
    ChatOwner::SubAgent {
        native_id: "thr_a".to_owned(),
    }
}

#[tokio::test(start_paused = true)]
async fn a_child_s_approval_is_shown_while_the_main_agent_works_and_is_answered_on_its_own_request()
{
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_approval"),
        ])
        .start();
    h.send("Have a sub-agent change a file").await;
    h.play_to("the sub-agent asks for approval").await;

    // It is offered, it names the child that asked, and it opened no turn.
    assert_eq!(h.live().await.interactions.len(), 1);
    assert_eq!(
        h.requests(),
        [(asked_by_the_child(), ChatInteractionState::Pending)]
    );
    assert!(h.notices().is_empty(), "{:?}", h.notices());
    assert_eq!(h.attention().await.rank, Rank::Approval);

    // The answer goes back on the child's request: the fixture holds the frame it must be.
    h.approve().await;
    h.play_to("the sub-agent's approval was answered").await;
    assert_eq!(
        h.requests(),
        [(asked_by_the_child(), ChatInteractionState::Answered)]
    );
    h.play_all().await;
    h.finish().await;
    assert_eq!(h.turns().len(), 1, "a child's request opens no turn");
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
}

#[tokio::test(start_paused = true)]
async fn a_child_s_approval_outlives_the_main_agent_s_turn_and_can_still_be_answered() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_approval_outlives_turn"),
        ])
        .start();
    h.send("Have a sub-agent change a file").await;
    h.play_to("the main agent's turn ended while the sub-agent waits")
        .await;

    // The turn is over; the request is not.
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
    assert_eq!(
        h.requests(),
        [(asked_by_the_child(), ChatInteractionState::Pending)]
    );
    assert_eq!(h.live().await.interactions.len(), 1);
    let status = h.attention().await;
    assert_eq!(status.rank, Rank::Approval);
    super::sub_agents::approvals::pinned(&h, "codex/sub_agent_approval.stored.json");

    h.approve().await;
    h.play_all().await;
    h.finish().await;
    assert_eq!(
        h.requests(),
        [(asked_by_the_child(), ChatInteractionState::Answered)]
    );
    // The child's finish wakes the main agent: the second turn is ticketd's (codex_wake.rs).
    let turns = h.turns();
    assert_eq!(turns.len(), 2, "{:?}", h.transcript());
    assert_eq!(
        turns[1].origin.as_ref().map(|origin| origin.by),
        Some(ChatTurnStarter::Ticketd)
    );
}

#[tokio::test(start_paused = true)]
async fn a_child_s_approval_goes_when_the_child_ends_and_not_before() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_approval_asker_ends"),
        ])
        .start();
    h.send("Have a sub-agent change a file").await;
    h.play_to("the main agent's turn ended while the sub-agent waits")
        .await;
    assert_eq!(
        h.requests(),
        [(asked_by_the_child(), ChatInteractionState::Pending)]
    );

    h.play_all().await;
    h.finish().await;
    assert_eq!(
        h.requests(),
        [(asked_by_the_child(), ChatInteractionState::Expired)]
    );
    assert!(h.live().await.interactions.is_empty());
}

// --- The stored history, pinned for the desktop ----------------------------------------

/// The stored history of the nested fixture while both sub-agents run, with ids and times
/// made stable: the file the desktop's view of it is built from
/// (`apps/desktop/src-tauri/src/chat_view.rs` reads it and writes the view the interface's
/// tests parse). Regenerated only with `TICKETD_UPDATE_VIEW_FIXTURES=1`.
const STORED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/codex/sub_agent_nested.stored.json"
);

#[tokio::test(start_paused = true)]
async fn the_stored_history_of_nested_codex_sub_agents_is_the_file_the_desktop_builds_its_view_from()
 {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_nested"),
        ])
        .start();
    h.send("Review the refund calls with sub-agents").await;
    h.play_to("the nested sub-agent runs its command").await;

    let snapshot = h.snapshot_for_fixture();
    let stored = super::sub_agents::made_stable(
        &serde_json::to_string_pretty(&snapshot).expect("it serializes"),
    );
    if std::env::var_os("TICKETD_UPDATE_VIEW_FIXTURES").is_some() {
        std::fs::write(STORED, format!("{stored}\n")).expect("the file is written");
    }
    let kept = std::fs::read_to_string(STORED).expect(
        "the stored history; regenerate it with TICKETD_UPDATE_VIEW_FIXTURES=1 cargo test -p ticketd-chat-host --lib host_script::codex_sub_agents",
    );
    assert!(
        kept.trim_end() == stored,
        "the stored history changed; if that is intended, regenerate {STORED} with TICKETD_UPDATE_VIEW_FIXTURES=1"
    );
    h.play_all().await;
    h.finish().await;
}

fn run_codex_ticketd(
    h: &HostScript,
    call_key: Option<&str>,
    arguments: &[&str],
) -> std::process::Output {
    let test = std::env::current_exe().expect("the test executable");
    let binary = test
        .parent()
        .and_then(std::path::Path::parent)
        .expect("target/debug")
        .join(if cfg!(windows) {
            "ticketd.exe"
        } else {
            "ticketd"
        });
    assert!(
        binary.exists(),
        "{} is missing: run `cargo build -p ticketd-cli` first",
        binary.display()
    );
    let path = h.workspace_path();
    let mut command = std::process::Command::new(binary);
    command
        .args(arguments)
        .env("TICKETD_TEST_WORKSPACE", path)
        .env("XDG_DATA_HOME", path.parent().expect("a folder"))
        .env(ticketd_core::CHAT_ID_VARIABLE, h.chat_id())
        .env_remove("CODEX_TOOL_CALL_ID")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("ANTIGRAVITY_SOURCE_METADATA");
    if let Some(key) = call_key {
        command.env("CODEX_TOOL_CALL_ID", key);
    }
    command.output().expect("ticketd runs")
}

#[tokio::test(start_paused = true)]
async fn codex_sub_agent_attributes_explicit_links_writes_and_resumed_runs() {
    const CHILD_ID: &str = "00000000-0000-4000-8000-000000000003";
    const RUN_1_CALL: &str = "exec-00000000-0000-4000-8000-000000000005";
    const RUN_2_CALL: &str = "exec-00000000-0000-4000-8000-000000000007";

    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_rerun"),
        ])
        .start();
    let mut core = h.core();
    let t_link = core.create_ticket("Explicit review ticket").unwrap();
    let t_write = core.create_ticket("Write ticket").unwrap();
    let t_resumed = core.create_ticket("Resumed write ticket").unwrap();
    let t_show = core.create_ticket("Read-only show ticket").unwrap();
    let plan = core.create_plan("Codex Plan").unwrap();

    h.send("Start one sub-agent on the sleep check and wait for it")
        .await;
    h.play_to("the sub-agent's turn was interrupted").await;

    // Run 1: explicit link, non-Ticket refusal (exit 2), write, and read-only show.
    assert_eq!(
        run_codex_ticketd(&h, Some(RUN_1_CALL), &["chat", "link", "--plan", &plan.id])
            .status
            .code(),
        Some(2)
    );
    let link_out = run_codex_ticketd(&h, Some(RUN_1_CALL), &["chat", "link", &t_link.reference]);
    assert!(link_out.status.success());
    let link_json: serde_json::Value = serde_json::from_slice(&link_out.stdout).unwrap();
    assert_eq!(link_json["scope"], "sub_agent");
    assert_eq!(link_json["sub_agent_id"], CHILD_ID);

    assert!(
        run_codex_ticketd(
            &h,
            Some(RUN_1_CALL),
            &["change", &t_write.reference, "--title", "Updated in run 1"],
        )
        .status
        .success()
    );
    assert!(
        run_codex_ticketd(&h, Some(RUN_1_CALL), &["show", &t_show.reference])
            .status
            .success()
    );

    // Run 2 (resumed): finishes, retains run 1 links, and accumulates run 2 write.
    h.play_to("the main agent asked the sub-agent to go on")
        .await;
    h.play_all().await;
    h.finish().await;

    assert!(
        run_codex_ticketd(
            &h,
            Some(RUN_2_CALL),
            &[
                "evidence",
                "add",
                &t_resumed.reference,
                "--kind",
                "verification",
                "--name",
                "ci",
                "--value",
                "green",
            ],
        )
        .status
        .success()
    );

    assert!(core.chat(h.chat_id()).unwrap().links.is_empty());
    let linked_ids: Vec<String> = core.sub_agent_linked_tickets(h.chat_id()).unwrap()[CHILD_ID]
        .iter()
        .map(|ticket| ticket.id.clone())
        .collect();
    assert_eq!(linked_ids, vec![t_link.id, t_write.id, t_resumed.id]);
    assert!(!linked_ids.contains(&t_show.id));
}

#[tokio::test(start_paused = true)]
async fn a_person_can_start_and_steer_a_sub_agent_without_opening_a_chat_turn() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake_direct_input"),
            fixture!("codex", "sub_agent_direct_input"),
        ])
        .start();
    h.send("Delegate a check").await;
    h.play_to("the sub-agent is idle").await;
    assert_eq!(latest(&h), ChatSubAgentState::Stopped);

    let child = only_sub_agent(&h).native_id;
    let queued = h.queue("Check the main queue").await;
    let queued_before = h.core().chat_queue(h.chat_id()).unwrap();
    assert_eq!(queued_before, [queued]);
    assert!(h.live().await.sub_agent_direct_input.contains(&child));

    let host = h.host().clone();
    let chat = h.chat_id().to_owned();
    let native_id = child.clone();
    let refused = tokio::spawn(async move { host.send_sub_agent(&chat, &native_id, "Hold").await });
    h.settle().await;
    h.play_to("the harness refused the direct message").await;
    assert!(matches!(
        refused.await.unwrap(),
        Err(crate::HostError::SubAgentInputRejected(_))
    ));
    assert_eq!(h.core().chat_queue(h.chat_id()).unwrap(), queued_before);
    assert!(h.sub_agent_transcript(&child).is_empty());
    let host = h.host().clone();
    let chat = h.chat_id().to_owned();
    let native_id = child.clone();
    h.call("direct message", async move {
        host.send_sub_agent(&chat, &native_id, "Please check the result")
            .await
    })
    .await;
    h.play_to("the direct start is awaiting confirmation").await;
    assert_eq!(latest(&h), ChatSubAgentState::Stopped);
    assert!(matches!(
        h.host()
            .send_sub_agent(h.chat_id(), &child, "A second start")
            .await,
        Err(crate::HostError::SubAgentInputRefused(
            crate::Refusal::StartUnconfirmed
        ))
    ));
    h.play_to("the direct child turn is running").await;
    assert_eq!(latest(&h), ChatSubAgentState::Running);
    assert_eq!(h.live().await.activity, crate::Activity::Working);
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.turns()[0].state, ChatTurnState::Active);
    assert!(only_sub_agent(&h).latest().unwrap().turn_id.is_none());
    assert_eq!(h.core().chat_queue(h.chat_id()).unwrap(), queued_before);
    assert_eq!(
        h.sub_agent_transcript(&child),
        ["you: Please check the result"]
    );

    let host = h.host().clone();
    let chat = h.chat_id().to_owned();
    let native_id = child.clone();
    h.call("direct steer", async move {
        host.send_sub_agent(&chat, &native_id, "Include the summary")
            .await
    })
    .await;
    h.play_to("the wrong-run echo was ignored").await;
    let pending_steer = h
        .items()
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(message) if message.text == "Include the summary" => Some(message),
            _ => None,
        })
        .unwrap();
    assert!(pending_steer.native_sub_agent_run_id.is_none());
    assert!(!pending_steer.attempts[0].received());
    assert!(matches!(
        h.host()
            .send_sub_agent(h.chat_id(), &child, "A second steer")
            .await,
        Err(crate::HostError::SubAgentInputRefused(
            crate::Refusal::StartUnconfirmed
        ))
    ));
    h.play_to("the child was steered").await;
    assert_eq!(h.core().chat_queue(h.chat_id()).unwrap(), queued_before);
    assert_eq!(h.turns().len(), 1);
    h.play_to("the first main turn completed").await;
    h.play_to("the main queue finished while the child still worked")
        .await;
    assert_eq!(h.live().await.activity, crate::Activity::Working);
    assert_eq!(h.turns().len(), 2);
    assert!(h.core().chat_queue(h.chat_id()).unwrap().is_empty());
    h.play_all().await;
    h.finish().await;

    assert_eq!(latest(&h), ChatSubAgentState::Completed);
    assert_eq!(
        h.sub_agent_transcript(&child),
        [
            "you: Please check the result",
            "you: Include the summary",
            "agent: Checked."
        ]
    );
    let turns = h.turns();
    assert_eq!(turns.len(), 3);
    assert_eq!(
        turns[2].origin.as_ref().map(|origin| origin.by),
        Some(ChatTurnStarter::Ticketd)
    );
}

#[tokio::test(start_paused = true)]
async fn a_direct_input_that_ended_during_a_parent_run_keeps_its_outcome_and_the_live_approval() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake_direct_input"),
            fixture!("codex", "sub_agent_direct_input_while_resumed"),
        ])
        .start();
    h.send("Delegate a check").await;
    h.play_to("the sub-agent is idle").await;
    let child = only_sub_agent(&h).native_id;
    let host = h.host().clone();
    let chat = h.chat_id().to_owned();
    h.call("direct message", async move {
        host.send_sub_agent(&chat, &child, "Check again").await
    })
    .await;
    h.play_to("the direct turn ended before it was acknowledged")
        .await;
    assert_eq!(only_sub_agent(&h).runs.len(), 2);
    h.play_to("the accepted input and its terminal run are saved")
        .await;

    let record = only_sub_agent(&h);
    let current = record.latest().unwrap();
    assert_eq!(current.native_run_id.as_deref(), Some("child-parent"));
    assert_eq!(current.state, ChatSubAgentState::Running);
    assert_eq!(record.runs.len(), 3);
    let ended = record
        .runs
        .iter()
        .find(|run| run.native_run_id.as_deref() == Some("child-direct"))
        .expect("the accepted message's run");
    assert_eq!(ended.state, ChatSubAgentState::Failed);
    assert_eq!(ended.detail.as_deref(), Some("The check failed"));
    assert!(ended.ended_at.is_some());
    assert!(ended.turn_id.is_none());
    let history = h.items();
    assert!(history.iter().any(|item| matches!(
        item,
        ChatItem::Message(message) if message.text == "Check again"
            && message.owner == ChatOwner::SubAgent { native_id: record.native_id.clone() }
            && message.native_sub_agent_run_id.as_deref() == Some("child-direct")
    )));
    assert!(history.iter().any(|item| matches!(
        item,
        ChatItem::Interaction(approval) if approval.native_request_id.as_deref() == Some("90")
            && approval.state == ChatInteractionState::Pending
    )));
    assert_eq!(h.live().await.interactions.len(), 1);
    h.play_to("the Main Chat is idle while the child still runs")
        .await;
    assert_eq!(h.turns().len(), 1);
    assert_eq!(h.live().await.interactions.len(), 1);
    h.play_to("the current child run ended").await;
    assert_eq!(latest(&h), ChatSubAgentState::Completed);
    assert!(h.live().await.interactions.is_empty());
    h.play_all().await;
    h.finish().await;
    let turns = h.turns();
    assert_eq!(turns.len(), 2);
    assert_eq!(
        turns[1].origin.as_ref().map(|origin| origin.by),
        Some(ChatTurnStarter::Ticketd)
    );
}

#[tokio::test(start_paused = true)]
async fn a_v2_child_with_failed_or_negative_metadata_stays_read_only() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake_direct_input"),
            fixture!("codex", "sub_agent_direct_input_v2_read_only"),
        ])
        .start();
    h.send("Delegate a check").await;
    for mark in [
        "the first metadata read failed",
        "the loaded v2 child explicitly refused direct input",
    ] {
        h.play_to(mark).await;
        let child = only_sub_agent(&h).native_id;
        assert!(!h.live().await.sub_agent_direct_input.contains(&child));
        assert!(matches!(
            h.host()
                .send_sub_agent(h.chat_id(), &child, "Read this")
                .await,
            Err(crate::HostError::SubAgentInputRefused(
                crate::Refusal::Unsupported
            ))
        ));
        assert!(h.sub_agent_transcript(&child).is_empty());
        assert!(h.core().chat_queue(h.chat_id()).unwrap().is_empty());
    }
    h.play_all().await;
    h.finish().await;
}

#[tokio::test(start_paused = true)]
async fn an_idle_child_can_start_again_after_unloading_an_unconfirmed_start() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake_direct_input"),
            fixture!("codex", "sub_agent_direct_input_stop"),
            fixture!("codex", "sub_agent_direct_input_reload"),
        ])
        .start();
    h.send("Delegate a check").await;
    h.play_to("the main turn is finished").await;

    let host = h.host().clone();
    let chat = h.chat_id().to_owned();
    let child = only_sub_agent(&h).native_id;
    let target = child.clone();
    let sent =
        tokio::spawn(async move { host.send_sub_agent(&chat, &target, "Check again").await });
    h.settle().await;
    h.play_to("the child start is written without a reply")
        .await;
    h.pass(std::time::Duration::from_secs(31)).await;
    assert!(matches!(
        sent.await.unwrap(),
        Err(crate::HostError::SubAgentInputUnconfirmed)
    ));
    assert!(h.live().await.sub_agent_starting);

    h.play_to("after codex/sub_agent_direct_input_stop.jsonl")
        .await;
    h.play_to("the idle child unloaded").await;
    let live = h.live().await;
    assert!(!live.sub_agent_starting);
    assert!(!live.sub_agent_direct_input.contains(&child));
    assert!(h.items().iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.text == "Check again"
            && message.attempts[0].delivery == ticketd_core::ChatDelivery::Uncertain
    )));

    h.play_to("the child reported a fresh grant").await;
    assert!(h.live().await.sub_agent_direct_input.contains(&child));
    let host = h.host().clone();
    let chat = h.chat_id().to_owned();
    let target = child.clone();
    h.call("new direct message", async move {
        host.send_sub_agent(&chat, &target, "Follow up").await
    })
    .await;
    h.play_to("the old request received its reply").await;
    assert!(h.live().await.sub_agent_starting);
    assert!(h.items().iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.text == "Check again"
            && message.native_sub_agent_run_id.as_deref() == Some("old-direct")
    )));

    h.play_to("the new request received its reply").await;
    assert!(!h.live().await.sub_agent_starting);
    assert!(h.items().iter().any(|item| matches!(
        item, ChatItem::Message(message) if message.text == "Follow up"
            && message.native_sub_agent_run_id.as_deref() == Some("new-direct")
    )));
    h.finish().await;
}

#[tokio::test(start_paused = true)]
async fn stop_at_rest_closes_the_harness_with_an_unconfirmed_direct_start() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake_direct_input"),
            fixture!("codex", "sub_agent_direct_input_stop"),
        ])
        .start();
    h.send("Delegate a check").await;
    // Play the main turn to completion without waiting for the child's later input.
    h.play_to("the main turn is finished").await;
    assert_eq!(latest(&h), ChatSubAgentState::Stopped);
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);

    let proof = h.opens()[0].secret;
    let claims = ticketd_core::app_channel::CallerClaims::default();
    let original = h.host().admit_caller(proof, &claims).unwrap();
    h.stop().await;
    assert_eq!(original.check(), Err(crate::CallerError::Inactive));

    let host = h.host().clone();
    let chat = h.chat_id().to_owned();
    let child = only_sub_agent(&h).native_id;
    assert!(h.live().await.sub_agent_direct_input.contains(&child));
    let sent = tokio::spawn(async move { host.send_sub_agent(&chat, &child, "Check again").await });
    // The fixture binds its submission ID from durable history before reading the frame.
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while !h
            .items()
            .iter()
            .any(|item| matches!(item, ChatItem::Message(message) if message.text == "Check again"))
        {
            assert!(
                !sent.is_finished(),
                "the direct start ended before it was staged"
            );
            h.settle().await;
        }
    })
    .await
    .expect("the host staged the direct start");
    h.play_to("the child start is written without a reply")
        .await;
    assert!(!sent.is_finished());
    assert!(h.host().admit_caller(proof, &claims).is_ok());
    assert_eq!(original.check(), Err(crate::CallerError::Inactive));
    let live = h.live().await;
    assert_eq!(live.activity, crate::Activity::Working);
    assert!(live.sub_agent_starting);

    h.stop().await;
    assert!(h.harness_input_closed().await);
    h.lose_process(0).await;
    assert!(matches!(
        sent.await.unwrap(),
        Err(crate::HostError::SubAgentInputUnconfirmed)
    ));
    assert_eq!(latest(&h), ChatSubAgentState::Stopped);
    assert_eq!(h.turns()[0].state, ChatTurnState::Completed);
    assert!(!h.live().await.running);
    h.finish().await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_codex_open_revokes_the_proof_it_supplied_to_the_process() {
    let mut h = HostScript::codex()
        .process([super::Fixture {
            name: "codex/failed_initialize.jsonl",
            text: concat!(
                r#"{"client":{"id":1,"method":"initialize","params":{"clientInfo":{"name":"ticketd","title":"ticketd","version":"0.0.0-test"},"capabilities":{"experimentalApi":true}}}}"#,
                "\n",
                r#"{"server":{"id":1,"error":{"code":-32603,"message":"Could not initialize"}}}"#,
                "\n",
            ),
        }])
        .start();

    assert!(matches!(
        h.host()
            .resume(
                h.chat_id(),
                crate::ResumeMode::FreshSession {
                    history: String::new()
                }
            )
            .await,
        Err(crate::HostError::Harness(_))
    ));
    let proof = h.opens()[0].secret.unwrap();
    let wrong_chat = ticketd_core::app_channel::CallerClaims {
        chat_id: Some("another-chat".into()),
        ..Default::default()
    };
    assert!(matches!(
        h.host().admit_caller(Some(proof), &wrong_chat),
        Err(crate::CallerError::Inactive)
    ));
    h.finish().await;
}
