//! "Stop leaves nothing running", the third cross-harness property of the sub-agent
//! conformance suite, written once for every harness.
//!
//! Which frames leave a harness cannot say whether anything still runs: the Chat's history
//! can. So this property is checked through the whole Chat host (the real adapter, the real
//! supervisor and the real core, as `host_script` plays them) and asserts what a person
//! sees after Stop: no sub-agent running, no approval waiting, no turn active, and the Chat
//! not working. A Step the history still holds as running belongs to a turn or a sub-agent
//! run that ended, which the Chat shows as "not finished", so it is the end of its owner
//! that is asserted; that the harness was told to end the commands themselves (Codex cleans
//! the terminals of a child it interrupts) is held by the fixtures, which fail if the adapter
//! does not write those frames.
//!
//! Each harness declares what its Stop is: the fixture that plays it, when the person
//! presses Stop, and where its protocol makes a case meaningless (Antigravity's sub-agents
//! exist only inside a prompt, and it cannot stop one alone). The declaration is data; the
//! assertions are the same for every harness, so a harness that leaves something running
//! fails here whatever its protocol looks like.

use std::time::Duration;

use ticketd_core::{
    BackgroundTaskState, BeginHandover, ChatInteractionState, ChatItem, ChatSubAgentState,
    ChatSubAgentStopper, ChatToolState, ChatTurnState, HandoverPhase, HandoverTiming, HandoverTo,
};

use crate::host_script::{Builder, Fixture, HostScript, fixture};
use crate::{HostError, InteractionAnswer, OutstandingKind, Release};

/// What the person does, in order, to bring a Chat to the moment they press Stop.
#[derive(Clone, Copy)]
enum Until {
    /// Play the fixture to this mark.
    Mark(&'static str),
    /// Allow the approval that waits (Antigravity asks before it runs a command).
    Allow,
}

/// One moment at which the person can press Stop, as a harness's fixture plays it.
struct Moment {
    harness: fn() -> Builder,
    process: &'static [Fixture],
    /// What the person sends first.
    prompt: &'static str,
    /// The steps that bring the Chat to the moment.
    until: &'static [Until],
    /// How many sub-agents run at that moment.
    running: usize,
    /// How many Steps are under way at least (a sub-agent's command).
    steps: usize,
}

/// What Stop does when no turn runs but sub-agents do.
enum AtRest {
    /// The harness keeps sub-agents running with no turn (Claude Code, Codex): Stop stops
    /// them and ends the harness process.
    Moment(Moment),
    /// The harness's sub-agents exist only inside a prompt and end with it (Antigravity):
    /// there is nothing to stop with no turn.
    NothingRuns,
}

/// What Stop one sub-agent does.
enum StopOne {
    /// The harness stops one sub-agent and leaves the rest: the moment two run, the mark
    /// the fixture reaches once the first was stopped.
    Stops {
        moment: Moment,
        stopped_mark: &'static str,
    },
    /// The harness cannot (Antigravity: its sub-agents run in the foreground, with the
    /// prompt): the host refuses, and the sub-agent runs on until the person stops the
    /// whole Chat.
    Unsupported(Moment),
}

/// What a harness declares of its Stop.
struct Declared {
    /// Stop pressed while the turn that started the sub-agents runs.
    in_turn: Moment,
    at_rest: AtRest,
    one: StopOne,
}

const CLAUDE_PROMPT: &str = "Before I merge, review the rate limiter on this branch. In parallel: look for ways around it, check that the tests cover the edge cases, and proofread the API docs.";

fn claude() -> Declared {
    Declared {
        in_turn: Moment {
            harness: HostScript::claude,
            process: &[
                fixture!("claude", "handshake"),
                fixture!("claude", "sub_agent_stop_in_turn"),
            ],
            prompt: CLAUDE_PROMPT,
            until: &[
                Until::Mark("the SDK took the input"),
                Until::Mark("two sub-agents run in the turn"),
            ],
            running: 2,
            steps: 1,
        },
        at_rest: AtRest::Moment(Moment {
            harness: HostScript::claude,
            process: &[
                fixture!("claude", "handshake"),
                fixture!("claude", "sub_agent_background_at_rest"),
            ],
            prompt: CLAUDE_PROMPT,
            until: &[
                Until::Mark("the SDK took the input"),
                Until::Mark("the turn ended"),
                Until::Mark("a sub-agent works after the turn ended"),
                Until::Mark("both sub-agents work"),
            ],
            running: 2,
            steps: 1,
        }),
        one: StopOne::Stops {
            moment: Moment {
                harness: HostScript::claude,
                process: &[
                    fixture!("claude", "handshake"),
                    fixture!("claude", "sub_agent_stop_one"),
                ],
                prompt: CLAUDE_PROMPT,
                until: &[
                    Until::Mark("the SDK took the input"),
                    Until::Mark("the turn ended"),
                    Until::Mark("a sub-agent works after the turn ended"),
                    Until::Mark("both sub-agents work"),
                ],
                running: 2,
                steps: 1,
            },
            stopped_mark: "the person stopped the first sub-agent",
        },
    }
}

fn codex() -> Declared {
    Declared {
        in_turn: Moment {
            harness: HostScript::codex,
            process: &[
                fixture!("codex", "handshake"),
                fixture!("codex", "sub_agent_stop"),
            ],
            prompt: "Start one sub-agent on the slow check and wait for it",
            until: &[Until::Mark("the sub-agent runs its command")],
            running: 1,
            steps: 1,
        },
        at_rest: AtRest::Moment(Moment {
            harness: HostScript::codex,
            process: &[
                fixture!("codex", "handshake"),
                fixture!("codex", "sub_agent_stop_at_rest"),
            ],
            prompt: "Start one sub-agent on the slow check, do not wait for it, and end your turn",
            until: &[Until::Mark(
                "the parent's turn ended while the sub-agent runs",
            )],
            running: 1,
            // The capture's child has not started a command yet; Codex still cleans its terminals.
            steps: 0,
        }),
        one: StopOne::Stops {
            moment: Moment {
                harness: HostScript::codex,
                process: &[
                    fixture!("codex", "handshake"),
                    fixture!("codex", "sub_agent_stop_one"),
                ],
                prompt: "Start two sub-agents on the slow checks and wait for them",
                until: &[Until::Mark("two sub-agents run commands")],
                running: 2,
                steps: 1,
            },
            stopped_mark: "the first sub-agent was stopped",
        },
    }
}

fn antigravity() -> Declared {
    let moment = || Moment {
        harness: HostScript::antigravity,
        process: &[fixture!("antigravity", "sub_agent_stop")],
        prompt: "Run the slow check in a sub-agent",
        until: &[
            Until::Mark("the prompt was written"),
            Until::Mark("the sub-agent's command asks to run"),
            Until::Allow,
            Until::Mark("the sub-agent's command runs"),
        ],
        running: 1,
        steps: 1,
    };
    Declared {
        in_turn: moment(),
        at_rest: AtRest::NothingRuns,
        one: StopOne::Unsupported(moment()),
    }
}

// ---------------------------------------------------------------------------
// The property
// ---------------------------------------------------------------------------

/// Plays the moment's fixture until the person would press Stop, and checks that the
/// sub-agents it names run, so a Stop that finds nothing running proves nothing.
async fn reach(moment: &Moment) -> HostScript {
    let mut builder = (moment.harness)();
    builder = builder.process(moment.process.iter().copied());
    let mut h = builder.start();
    h.send(moment.prompt).await;
    for step in moment.until {
        match step {
            Until::Mark(mark) => h.play_to(mark).await,
            Until::Allow => {
                h.answer(InteractionAnswer::NativeApproval("allow".to_owned()))
                    .await;
            }
        }
    }
    assert_eq!(
        h.live().await.sub_agents,
        moment.running,
        "the sub-agents that run before Stop"
    );
    // The Chats list says so, in words, whatever the harness is.
    assert_eq!(
        h.attention().await.line(),
        format!("Working · {}", count_of_sub_agents(moment.running))
    );
    assert!(
        running_steps(&h) >= moment.steps,
        "the Steps under way before Stop"
    );
    h
}

fn count_of_sub_agents(count: usize) -> String {
    match count {
        1 => "1 sub-agent".to_owned(),
        count => format!("{count} sub-agents"),
    }
}

fn running_steps(h: &HostScript) -> usize {
    h.items()
        .iter()
        .filter(|item| matches!(item, ChatItem::Tool(tool) if tool.state == ChatToolState::Running))
        .count()
}

/// What "nothing runs" means for the Chat's history, whatever the harness is: no
/// sub-agent run or turn in progress and no approval waiting, and the Chat does not say it
/// works.
async fn assert_nothing_runs(h: &HostScript) {
    assert_eq!(h.live().await.sub_agents, 0, "a sub-agent still runs");
    for item in h.items() {
        match item {
            ChatItem::SubAgentRun(run) => assert_ne!(
                run.state,
                ChatSubAgentState::Running,
                "a sub-agent's run is still going: {run:?}"
            ),
            ChatItem::Turn(turn) => assert_ne!(
                turn.state,
                ChatTurnState::Active,
                "a turn is still active: {turn:?}"
            ),
            ChatItem::Interaction(request) => assert_ne!(
                request.state,
                ChatInteractionState::Pending,
                "an approval still waits: {request:?}"
            ),
            _ => {}
        }
    }
    for record in h.sub_agents() {
        let run = record.latest().expect("a run");
        assert_ne!(
            run.state,
            ChatSubAgentState::Running,
            "{} still runs",
            record.native_id
        );
    }
    let status = h.attention().await;
    assert!(
        !matches!(status.word.as_str(), "Working" | "Stopping"),
        "the Chat still says it works: {status:?}"
    );
}

/// Every sub-agent that ran was stopped by the person, or had finished before.
fn assert_stopped_by_the_person(h: &HostScript) {
    for record in h.sub_agents() {
        let run = record.latest().expect("a run");
        match run.state {
            ChatSubAgentState::Completed => {}
            ChatSubAgentState::Stopped => assert_eq!(
                run.stopped_by,
                Some(ChatSubAgentStopper::Person),
                "{} was stopped by someone else",
                record.native_id
            ),
            other => panic!("{} ended as {other:?}", record.native_id),
        }
    }
}

/// Stop with the turn that started the sub-agents running ends the turn and with it
/// everything that ran.
async fn stop_in_a_turn_leaves_nothing_running(declared: Declared) {
    let mut h = reach(&declared.in_turn).await;
    let working = h.turns().last().map(|turn| turn.state);
    assert_eq!(working, Some(ChatTurnState::Active), "a turn runs");

    h.stop().await;
    h.play_all().await;
    h.finish().await;

    assert_nothing_runs(&h).await;
    assert_stopped_by_the_person(&h);
    assert_eq!(
        h.turns().last().map(|turn| turn.state),
        Some(ChatTurnState::Interrupted)
    );
}

/// Stop with no turn running but sub-agents running stops them, says how many, and ends
/// the harness process, which the next message opens again.
async fn stop_with_no_turn_leaves_nothing_running(declared: Declared) {
    let AtRest::Moment(moment) = declared.at_rest else {
        // Declared: with no prompt in flight no sub-agent of this harness exists.
        return;
    };
    let mut h = reach(&moment).await;
    let before = h.turns();
    assert!(
        before
            .iter()
            .all(|turn| turn.state != ChatTurnState::Active),
        "no turn runs: {before:?}"
    );

    h.stop().await;
    h.play_all().await;
    // The Chat ends the harness process too: nothing runs in it any more.
    assert!(
        h.harness_input_closed().await,
        "Stop did not close the harness's input"
    );
    h.lose_process(0).await;
    h.finish().await;

    assert_nothing_runs(&h).await;
    assert_stopped_by_the_person(&h);
    assert!(!h.live().await.running, "the harness process still runs");
    // The process that ended is the Stop's own doing, not lost contact: every sub-agent has
    // its one run, no note waits for the person's next message, and the queue is as it was,
    // so a later message or wake is dispatched.
    for record in h.sub_agents() {
        assert_eq!(
            record.runs.len(),
            1,
            "{} ran again: {record:?}",
            record.native_id
        );
    }
    let chat = h.chat_id().to_owned();
    assert!(
        h.core().chat_restart_notice(&chat).unwrap().is_empty(),
        "a note on lost sub-agents waits for the next message"
    );
    assert!(
        !h.core().chat(&chat).unwrap().queue_paused,
        "Stop at rest paused the queue"
    );
    // What stopped is said once, with a plural that fits.
    let stopped = h
        .sub_agents()
        .iter()
        .filter(|record| {
            record
                .latest()
                .is_some_and(|run| run.state == ChatSubAgentState::Stopped)
        })
        .count();
    let noun = if stopped == 1 {
        "sub-agent"
    } else {
        "sub-agents"
    };
    assert_eq!(h.notices(), [format!("You stopped {stopped} {noun}.")]);
    // The turn that started them ended long before and is not touched.
    assert_eq!(h.turns(), before);
}

/// Stop one sub-agent, where the harness can, leaves the other and the main agent
/// running; where it cannot, the host says so and leaves everything as it was.
async fn stop_one_leaves_only_that_one_stopped(declared: Declared) {
    match declared.one {
        StopOne::Stops {
            moment,
            stopped_mark,
        } => {
            let mut h = reach(&moment).await;
            let mut ids: Vec<String> = h
                .sub_agents()
                .into_iter()
                .filter(|record| {
                    record
                        .latest()
                        .is_some_and(|run| run.state == ChatSubAgentState::Running)
                })
                .map(|record| record.native_id)
                .collect();
            ids.sort();
            assert_eq!(ids.len(), moment.running, "{ids:?}");
            let (first, others) = ids.split_first().expect("a sub-agent runs");

            h.stop_sub_agent(first).await;
            h.play_to(stopped_mark).await;

            let record = h
                .sub_agents()
                .into_iter()
                .find(|record| &record.native_id == first)
                .expect("the sub-agent");
            let run = record.latest().expect("a run");
            assert_eq!(
                (run.state, run.stopped_by),
                (
                    ChatSubAgentState::Stopped,
                    Some(ChatSubAgentStopper::Person)
                )
            );
            // The rest goes on, and the Chat is still working for it.
            assert_eq!(h.live().await.sub_agents, others.len());
            for other in others {
                let state = h
                    .sub_agents()
                    .into_iter()
                    .find(|record| &record.native_id == other)
                    .and_then(|record| record.latest().map(|run| run.state));
                assert_eq!(state, Some(ChatSubAgentState::Running), "{other}");
            }
            assert_eq!(
                h.attention().await.line(),
                format!("Working · {}", count_of_sub_agents(others.len()))
            );

            h.play_all().await;
            h.finish().await;
            assert_nothing_runs(&h).await;
        }
        StopOne::Unsupported(moment) => {
            let mut h = reach(&moment).await;
            let mut ids: Vec<String> = h
                .sub_agents()
                .into_iter()
                .map(|record| record.native_id)
                .collect();
            ids.sort();
            let first = ids.first().expect("a sub-agent runs").clone();

            let refused = h.stop_sub_agent_refused(&first).await;
            assert!(
                matches!(
                    refused,
                    HostError::SubAgentGone | HostError::SubAgentNotStopped(_)
                ),
                "{refused:?}"
            );
            // Nothing changed, and nothing was written to the harness: the fixture does not
            // expect it (the Chat's Stop, which it does, comes next).
            assert_eq!(h.live().await.sub_agents, moment.running);
            assert_eq!(running_steps(&h), 1);

            h.stop().await;
            h.play_all().await;
            h.finish().await;
            assert_nothing_runs(&h).await;
            assert_stopped_by_the_person(&h);
        }
    }
}

/// What the person does to release the Chat for someone else.
async fn hold(h: &HostScript, request: &str) {
    hand_off(h, request, HandoverTiming::AfterTurn).await;
}

/// The same, with the timing the person picked.
async fn hand_off(h: &HostScript, request: &str, timing: HandoverTiming) {
    let harness = h.core().chat(h.chat_id()).unwrap().harness;
    let other = if harness == "codex" {
        "antigravity"
    } else {
        "codex"
    };
    h.host()
        .begin_handover(BeginHandover {
            cancel_restart: None,
            request_id: request.to_owned(),
            chat_id: h.chat_id().to_owned(),
            to: HandoverTo {
                harness: Some(other.to_owned()),
                ..HandoverTo::default()
            },
            timing,
        })
        .await
        .unwrap();
}

/// Asks for the release. A program that is closed exits once its input does.
async fn release(h: &mut HostScript) -> Release {
    let (host, chat) = (h.host().clone(), h.chat_id().to_owned());
    let mut answer = tokio::spawn(async move { host.release(&chat).await });
    let answer = tokio::select! {
        answer = &mut answer => answer,
        true = h.harness_input_closed() => {
            h.lose_process(0).await;
            answer.await
        }
    };
    h.settle().await;
    answer.unwrap().unwrap()
}

fn outstanding(release: &Release, kind: OutstandingKind) -> usize {
    release
        .outstanding
        .iter()
        .filter(|work| work.kind == kind)
        .count()
}

/// Release names the Turn and every sub-agent while they run, closing nothing. The
/// person's Stop ends them and the handoff that waited; the next one closes the program
/// and leaves nothing running.
async fn release_names_what_runs_then_leaves_nothing_running(declared: Declared) {
    let mut h = reach(&declared.in_turn).await;
    hold(&h, "while it runs").await;

    let running = release(&mut h).await;
    assert_eq!(
        outstanding(&running, OutstandingKind::Turn),
        1,
        "{running:?}"
    );
    assert_eq!(
        outstanding(&running, OutstandingKind::SubAgent),
        declared.in_turn.running,
        "{running:?}"
    );
    assert!(
        running
            .outstanding
            .iter()
            .all(|work| !work.title.is_empty())
    );
    assert!(h.live().await.running);

    h.stop().await;
    h.play_all().await;
    // Claude Code may go on by itself for a moment after a sub-agent ends.
    h.pass(Duration::from_secs(15)).await;
    hold(&h, "after the Stop").await;

    assert_eq!(release(&mut h).await.outstanding, []);
    h.finish().await;
    assert_nothing_runs(&h).await;
    assert!(!h.live().await.running, "the harness process still runs");
}

/// A child and a Background task at once, both named, then ending on their own.
#[tokio::test(start_paused = true)]
async fn release_waits_for_sub_agents_and_a_background_task_of_claude() {
    let mut h = HostScript::claude()
        .process([
            fixture!("claude", "handshake"),
            fixture!("claude", "release_with_background"),
        ])
        .start();
    h.send(CLAUDE_PROMPT).await;
    for mark in [
        "the SDK took the input",
        "the turn ended",
        "a sub-agent works after the turn ended",
        "two sub-agents and a command work",
    ] {
        h.play_to(mark).await;
    }
    hold(&h, "after the Turn").await;

    let running = release(&mut h).await;
    assert_eq!(
        outstanding(&running, OutstandingKind::SubAgent),
        2,
        "{running:?}"
    );
    let task = running
        .outstanding
        .iter()
        .find(|work| work.kind == OutstandingKind::BackgroundTask)
        .expect("the command");
    assert_eq!((task.title.as_str(), task.stoppable), ("npm test", true));

    h.play_to("everything ended").await;
    h.pass(Duration::from_secs(15)).await;

    assert_eq!(release(&mut h).await.outstanding, []);
    h.finish().await;
    assert_nothing_runs(&h).await;
    assert!(!h.live().await.running);
}

/// Stop and review: the handoff stops what runs by itself, and once that has ended
/// the program is closed and the review is open.
async fn stop_and_review_ends_what_runs(declared: Declared) {
    let mut h = reach(&declared.in_turn).await;
    hand_off(&h, "stop", HandoverTiming::Stop).await;

    h.play_all().await;
    h.pass(Duration::from_secs(15)).await;

    assert_eq!(release(&mut h).await.outstanding, []);
    h.finish().await;
    assert_nothing_runs(&h).await;
    assert_stopped_by_the_person(&h);
    assert_in_review(&h);
}

fn assert_in_review(h: &HostScript) {
    let open = h.core().open_chat_handover(h.chat_id()).unwrap();
    assert_eq!(
        open.map(|handover| handover.phase),
        Some(HandoverPhase::Review)
    );
}

fn task_states(h: &HostScript) -> Vec<BackgroundTaskState> {
    h.core()
        .chat_background_tasks(h.chat_id())
        .unwrap()
        .into_iter()
        .map(|task| task.state)
        .collect()
}

/// A child and a Background task at once: one Stop asks both to end.
#[tokio::test(start_paused = true)]
async fn stop_and_review_ends_sub_agents_and_a_background_task_of_claude() {
    let mut h = HostScript::claude()
        .process([
            fixture!("claude", "handshake"),
            fixture!("claude", "stop_and_review"),
        ])
        .start();
    h.send(CLAUDE_PROMPT).await;
    h.play_to("the SDK took the input").await;
    h.play_to("two sub-agents run in the turn").await;

    hand_off(&h, "stop", HandoverTiming::Stop).await;
    h.play_all().await;

    assert_eq!(release(&mut h).await.outstanding, []);
    h.finish().await;
    assert_nothing_runs(&h).await;
    assert_stopped_by_the_person(&h);
    assert_eq!(task_states(&h), [BackgroundTaskState::Stopped]);
    assert_in_review(&h);
}

/// A child ended and left its command running: the Stop asks Codex to end it.
#[tokio::test(start_paused = true)]
async fn stop_and_review_ends_a_command_a_sub_agent_of_codex_left() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "background_child_chat_stop"),
        ])
        .start();
    h.send("Start a sub-agent to run the slow check, and wait for it")
        .await;
    h.play_to("the sub-agent ended while its command runs")
        .await;

    hand_off(&h, "stop", HandoverTiming::Stop).await;
    h.play_all().await;
    h.pass(Duration::from_secs(15)).await;

    assert_eq!(release(&mut h).await.outstanding, []);
    h.finish().await;
    assert_eq!(task_states(&h), [BackgroundTaskState::Stopped]);
    assert_in_review(&h);
}

/// Antigravity cannot stop a task alone: it is named until the person stops
/// everything, which closes the program.
#[tokio::test(start_paused = true)]
async fn stop_everything_ends_a_task_of_antigravity() {
    let mut h = HostScript::antigravity()
        .process([fixture!("antigravity", "background_command")])
        .start();
    h.send("Start a slow command and carry on.").await;
    h.play_to("the prompt was written").await;
    h.play_to("the prompt replied while the command runs").await;

    hand_off(&h, "stop", HandoverTiming::Stop).await;
    let running = release(&mut h).await;
    assert_eq!(
        running
            .outstanding
            .iter()
            .map(|work| (work.kind, work.stoppable))
            .collect::<Vec<_>>(),
        [(OutstandingKind::BackgroundTask, false)]
    );

    let (host, chat) = (h.host().clone(), h.chat_id().to_owned());
    let mut answer = tokio::spawn(async move { host.stop_handover_work(&chat, "all").await });
    let left = tokio::select! {
        left = &mut answer => left,
        true = h.harness_input_closed() => {
            h.lose_process(0).await;
            answer.await
        }
    };
    h.settle().await;

    assert_eq!(left.unwrap().unwrap().outstanding, []);
    assert_eq!(task_states(&h), [BackgroundTaskState::Stopped]);
    assert_in_review(&h);
}

macro_rules! stops {
    ($harness:ident) => {
        mod $harness {
            #[tokio::test(start_paused = true)]
            async fn stop_and_review_ends_what_runs() {
                super::stop_and_review_ends_what_runs(super::$harness()).await;
            }

            #[tokio::test(start_paused = true)]
            async fn release_names_what_runs_then_leaves_nothing_running() {
                super::release_names_what_runs_then_leaves_nothing_running(super::$harness()).await;
            }

            #[tokio::test(start_paused = true)]
            async fn stop_in_a_turn_leaves_nothing_running() {
                super::stop_in_a_turn_leaves_nothing_running(super::$harness()).await;
            }

            #[tokio::test(start_paused = true)]
            async fn stop_with_no_turn_leaves_nothing_running() {
                super::stop_with_no_turn_leaves_nothing_running(super::$harness()).await;
            }

            #[tokio::test(start_paused = true)]
            async fn stop_one_leaves_only_that_one_stopped() {
                super::stop_one_leaves_only_that_one_stopped(super::$harness()).await;
            }
        }
    };
}

stops!(claude);
stops!(codex);
stops!(antigravity);
