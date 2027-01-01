//! Switching away from a Harness at its usage limit: the limited program is asked
//! nothing more, and a scheduled restart never runs beside what takes its place.

use std::time::{Duration, SystemTime};

use ticketd_chat_host::{
    EventKind, HostError, NativeItemId, OutstandingKind, Problem, ProblemKind, ProviderDetail,
    ToolStatus, TurnOutcome,
};
use ticketd_core::{
    BeginHandover, ChatDispatch, ChatObservation, ChatSubmissionIntent, ContinueHandover, Error,
    HandoverPhase, HandoverTiming, HandoverTo,
};
use ticketd_test_support::chat::Written;

use super::super::{held_error, settle, turn};
use super::agents::to;
use super::{Three, submissions, words};

/// Due long ago, so that any look by the timer would take it.
const DUE: &str = "2020-01-01T00:00:00Z";
const LATER: &str = "2099-01-01T00:00:00Z";

/// A moment by which [`LATER`] has come due.
fn after_later() -> SystemTime {
    SystemTime::now() + Duration::from_secs(200 * 365 * 24 * 60 * 60)
}

impl Three {
    /// The program takes the last message, starts a command, says half a sentence
    /// and reaches its usage limit.
    async fn hits_limit(&self, harness: &str) {
        let number = self.takes(harness).await;
        let native = turn(&format!("turn-{number}"));
        for kind in [
            EventKind::ToolUpdated {
                turn: native.clone(),
                item: NativeItemId::new("tests"),
                title: "Run".to_owned(),
                status: ToolStatus::Running,
                output: None,
                detail: Some(ProviderDetail::new(
                    "command",
                    r#"{"command":"cargo test"}"#,
                )),
            },
            EventKind::TextDelta {
                turn: native.clone(),
                item: NativeItemId::new("partial"),
                text: "Halfway through".to_owned(),
            },
            EventKind::TurnEnded {
                turn: native,
                outcome: TurnOutcome::Failed(Problem {
                    kind: ProblemKind::QuotaExhausted,
                    message: "out of quota".to_owned(),
                    detail: None,
                    resets_at: None,
                }),
                submissions: Vec::new(),
            },
        ] {
            self.emit(harness, kind).await;
        }
    }

    /// Saves a restart for `at` and answers with the time as a screen reads it.
    fn schedules(&self, at: &str) -> String {
        self.f
            .core()
            .set_chat_continue_at(&self.f.chat, Some(at))
            .unwrap()
            .continue_at
            .unwrap()
    }

    /// The Chats the desktop's timer finds due at `now`. Finding takes nothing.
    fn due_at(&self, now: SystemTime) -> Vec<String> {
        self.f.core().chat_continues_due_at(now.into()).unwrap()
    }

    fn due(&self) -> Vec<String> {
        self.due_at(SystemTime::now())
    }

    /// What the timer then asks of the Chat's host.
    async fn timer(&self, now: SystemTime) -> Result<(), HostError> {
        let asked = self.f.host.continue_after_limit(&self.f.chat, now).await;
        settle(&self.f.host).await;
        asked
    }

    fn restart_time(&self) -> Option<String> {
        self.f.core().chat(&self.f.chat).unwrap().continue_at
    }

    async fn switches(
        &self,
        to: &str,
        timing: HandoverTiming,
        cancel_restart: Option<String>,
    ) -> String {
        let handover = self
            .f
            .host
            .begin_handover(BeginHandover {
                request_id: "at-the-limit".to_owned(),
                chat_id: self.f.chat.clone(),
                to: HandoverTo {
                    harness: Some(to.to_owned()),
                    ..HandoverTo::default()
                },
                timing,
                cancel_restart,
            })
            .await
            .unwrap();
        settle(&self.f.host).await;
        handover.id
    }

    async fn cancels(&self, id: &str) {
        self.f.host.cancel_handover(id).await.unwrap();
        settle(&self.f.host).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_switch_at_a_limit_asks_the_limited_program_nothing() {
    for (from, over) in [("codex", "claude-code"), ("claude-code", "codex")] {
        for with_builder in [false, true] {
            let h = Three::new(from);
            let builder = with_builder.then(|| h.agent("Builder", from, "BUILDER"));
            if let Some(builder) = &builder {
                h.hands("take", to(builder, None), from).await;
            }
            h.says(from, "Build the refund page.").await;
            h.f.send("Run the tests.").await;
            h.hits_limit(from).await;
            let written = h.fake(from).written().len();

            let id = match &builder {
                Some(builder) => h.begin_to("switch", to(builder, Some(over))).await,
                None => h.begin("switch", over).await,
            };
            h.go_on(&id, "continue-switch").await;
            h.works(over, "Carried on.").await;

            assert_eq!(h.phase(&id), HandoverPhase::Accepted, "{from} to {over}");
            let asked = h.fake(from).written().split_off(written);
            assert!(
                asked.iter().all(|sent| matches!(sent, Written::Close(_))),
                "{from} was asked: {asked:?}"
            );
            let sent = submissions(h.fake(over));
            assert_eq!(sent.len(), 1);
            let told = words(&sent[0]);
            assert!(
                told.contains("`cargo test`: No result was recorded."),
                "{told}"
            );
            assert!(!told.contains("Halfway through"), "{told}");
            assert_eq!(told.contains("BUILDER-ROLE"), with_builder, "{told}");
            assert_eq!(h.f.live().await.problem, None);
        }
    }
}

/// A `begin` caught while it is being saved: the Chat is marked held and another
/// writer keeps the row from being written. `meanwhile` runs before it is let through.
/// With `to` the Harness the Chat already has, the save then refuses it.
async fn during_begin(
    h: &Three,
    to: &str,
    cancel_restart: Option<String>,
    meanwhile: impl AsyncFnOnce(),
) -> Result<String, HostError> {
    let writer = rusqlite::Connection::open(&h.f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    // SQLite waits by the wall clock, so this part does too.
    tokio::time::resume();
    let host = h.f.host.clone();
    let request = BeginHandover {
        request_id: "at-the-limit".to_owned(),
        chat_id: h.f.chat.clone(),
        to: HandoverTo {
            harness: Some(to.to_owned()),
            ..HandoverTo::default()
        },
        timing: HandoverTiming::Now,
        cancel_restart,
    };
    let begin = tokio::spawn(async move { host.begin_handover(request).await });
    // Refused as held from the moment the mark is set, and changes nothing before.
    while !held_error(h.f.host.continue_interrupted(&h.f.chat, "none").await) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    meanwhile().await;
    assert!(!begin.is_finished());

    writer.execute_batch("ROLLBACK").unwrap();
    let begun = begin.await.unwrap();
    tokio::time::pause();
    settle(&h.f.host).await;
    begun.map(|handover| handover.id)
}

/// The timer fires for this Chat while it is held.
async fn due_while_held(h: &Three) {
    let asked =
        h.f.host
            .continue_after_limit(&h.f.chat, after_later())
            .await;
    assert!(held_error(asked));
}

#[tokio::test(start_paused = true)]
async fn a_restart_due_while_begin_is_saved_is_kept_by_the_handoff() {
    let h = Three::new("codex");
    h.f.send("Run the tests.").await;
    h.hits_limit("codex").await;
    let at = h.schedules(LATER);
    // The timer has found it and asks next.
    assert_eq!(h.due_at(after_later()), std::slice::from_ref(&h.f.chat));

    let id = during_begin(&h, "claude-code", Some(at.clone()), async || {
        due_while_held(&h).await;
    })
    .await
    .unwrap();

    h.cancels(&id).await;
    assert_eq!(h.restart_time(), Some(at));
    assert_eq!(submissions(&h.codex).len(), 1);
    assert!(submissions(&h.claude).is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_restart_due_while_a_refused_begin_is_saved_runs_once_afterwards() {
    let h = Three::new("codex");
    h.f.send("Run the tests.").await;
    h.hits_limit("codex").await;
    let at = h.schedules(LATER);
    // The timer has found it and asks next.
    assert_eq!(h.due_at(after_later()), std::slice::from_ref(&h.f.chat));

    let refused = during_begin(&h, "codex", Some(at.clone()), async || {
        due_while_held(&h).await;
    })
    .await;

    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(h.restart_time(), Some(at));
    h.timer(after_later()).await.unwrap();
    h.timer(after_later()).await.unwrap();
    assert_eq!(h.restart_time(), None);
    let sent = submissions(&h.codex);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].text, "Continue where you left off.");
    assert!(submissions(&h.claude).is_empty());
}

/// The timer lists every due Chat before it asks each in turn, and this Chat can be
/// handed over while an earlier one is being asked.
#[tokio::test(start_paused = true)]
async fn a_chat_handed_over_after_the_timer_listed_it_is_not_continued() {
    let h = Three::new("codex");
    h.f.send("Run the tests.").await;
    h.hits_limit("codex").await;
    let at = h.schedules(DUE);
    assert_eq!(h.due(), std::slice::from_ref(&h.f.chat));

    let id = h
        .switches("claude-code", HandoverTiming::Now, Some(at))
        .await;
    h.go_on(&id, "continue").await;
    h.works("claude-code", "Carried on.").await;
    assert_eq!(h.phase(&id), HandoverPhase::Accepted);

    h.timer(SystemTime::now()).await.unwrap();

    let sent = submissions(&h.claude);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(submissions(&h.codex).len(), 1);
    assert_eq!(h.restart_time(), None);
}

/// The restart is taken and its prompt is on the way when a `begin` marks the Chat.
#[tokio::test(start_paused = true)]
async fn a_restart_prompt_held_back_by_a_refused_begin_is_sent_once() {
    let h = Three::new("claude-code");
    h.f.send("Run the tests.").await;
    h.hits_limit("claude-code").await;
    h.schedules(DUE);
    let (refused, release) = h.claude.hold_next_prompt_refusal();
    let (boundary, write) = h.claude.hold_next_submit_write();
    h.f.host
        .continue_after_limit(&h.f.chat, SystemTime::now())
        .await
        .unwrap();
    boundary.await.unwrap();

    let begun = during_begin(&h, "claude-code", None, async || {
        write.send(()).unwrap();
        refused.await.unwrap();
        release.send(()).unwrap();
        // The refusal reaches the Chat while it is still held.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(submissions(&h.claude).len(), 1);
    })
    .await;

    assert!(begun.is_err(), "{begun:?}");
    let sent = submissions(&h.claude);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[1].text, "Continue where you left off.");
}

#[tokio::test(start_paused = true)]
async fn a_restart_prompt_held_back_by_a_saved_handoff_is_not_sent_later() {
    let h = Three::new("claude-code");
    h.f.send("Run the tests.").await;
    h.hits_limit("claude-code").await;
    h.schedules(DUE);
    let (refused, release) = h.claude.hold_next_prompt_refusal();
    let (boundary, write) = h.claude.hold_next_submit_write();
    h.f.host
        .continue_after_limit(&h.f.chat, SystemTime::now())
        .await
        .unwrap();
    boundary.await.unwrap();

    let id = h.switches("codex", HandoverTiming::Now, None).await;
    write.send(()).unwrap();
    refused.await.unwrap();
    release.send(()).unwrap();
    settle(&h.f.host).await;
    h.cancels(&id).await;

    assert_eq!(submissions(&h.claude).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_restart_prompt_being_written_is_waited_for_like_a_running_turn() {
    let h = Three::new("claude-code");
    h.f.send("Run the tests.").await;
    h.hits_limit("claude-code").await;
    h.schedules(DUE);
    let (boundary, release) = h.claude.hold_next_admitted_submit_write();
    h.f.host
        .continue_after_limit(&h.f.chat, SystemTime::now())
        .await
        .unwrap();
    boundary.await.unwrap();

    let id = h.switches("codex", HandoverTiming::Now, None).await;
    release.send(()).unwrap();
    settle(&h.f.host).await;

    assert_eq!(h.phase(&id), HandoverPhase::Waiting);
    let outstanding = h.f.live().await.outstanding;
    assert_eq!(outstanding.len(), 1, "{outstanding:?}");
    assert_eq!(outstanding[0].kind, OutstandingKind::Turn);
    assert_eq!(h.f.closes(), 0);
    assert!(submissions(&h.codex).is_empty());

    let number = h.takes("claude-code").await;
    h.ends("claude-code", number).await;

    assert_eq!(h.phase(&id), HandoverPhase::Review);
    assert_eq!(h.f.closes(), 1);
    assert!(!h.claude.runtime_is_live());
}

#[tokio::test(start_paused = true)]
async fn a_restart_that_falls_due_during_the_handoff_never_runs() {
    let h = Three::new("codex");
    h.f.send("Run the tests.").await;
    let at = h.schedules(DUE);

    let id = h
        .switches("claude-code", HandoverTiming::AfterTurn, Some(at))
        .await;
    assert_eq!(h.phase(&id), HandoverPhase::Waiting);
    assert!(h.due().is_empty());

    let number = h.takes("codex").await;
    h.ends("codex", number).await;
    assert_eq!(h.phase(&id), HandoverPhase::Review);
    assert!(h.due().is_empty());

    let open = h.claude.hold_next_open();
    // Continue and the timer at the same moment.
    let (_, asked) = tokio::join!(h.go_on(&id, "continue"), h.timer(SystemTime::now()));
    // Refused while held; the row that could still run it has none.
    assert!(held_error(asked));
    assert_eq!(h.phase(&id), HandoverPhase::Starting);
    assert!(h.due().is_empty());

    open.send(()).unwrap();
    settle(&h.f.host).await;
    h.works("claude-code", "Done.").await;

    assert_eq!(h.phase(&id), HandoverPhase::Accepted);
    assert_eq!(h.restart_time(), None);
    assert_eq!(submissions(&h.codex).len(), 1);
    assert_eq!(submissions(&h.claude).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn ticketd_restarting_during_the_hold_starts_nothing_and_cancel_keeps_only_a_time_ahead() {
    for (scheduled, ahead) in [(DUE, false), (LATER, true)] {
        let mut h = Three::new("codex");
        h.f.send("Run the tests.").await;
        h.hits_limit("codex").await;
        let at = h.schedules(scheduled);
        let id = h
            .switches("claude-code", HandoverTiming::Now, Some(at.clone()))
            .await;

        h.restart();
        settle(&h.f.host).await;

        assert!(h.due().is_empty());
        assert_eq!(h.phase(&id), HandoverPhase::Review);
        assert_eq!(submissions(&h.codex).len(), 1);
        assert!(submissions(&h.claude).is_empty());
        h.cancels(&id).await;
        assert_eq!(h.restart_time(), ahead.then_some(at));
    }
}

#[tokio::test(start_paused = true)]
async fn a_turn_from_before_the_switch_is_not_continued_by_the_new_harness() {
    let mut h = Three::new("codex");
    h.f.send("Run the tests.").await;
    let number = h.takes("codex").await;
    h.codex.lose_process().await;
    settle(&h.f.host).await;
    let old = h.f.core().chat_latest_turn(&h.f.chat).unwrap().unwrap();
    assert_eq!(number, 1);
    let id = h.switches("claude-code", HandoverTiming::Now, None).await;

    // Accepted by an acknowledgement alone: no Turn of the new Harness is saved yet.
    let mut core = h.f.core();
    let saved = core.save_chat_handover_draft(&id, "Carry on.").unwrap();
    let claimed = core
        .claim_chat_handover(&ContinueHandover {
            draft_revision: saved.draft_revision,
            handover_id: id.clone(),
            request_id: "continue".to_owned(),
            text: "Carry on.".to_owned(),
            seen: core.chat_handover_review(&id).unwrap().parts,
            ..ContinueHandover::default()
        })
        .unwrap();
    core.record_chat_dispatch(
        &h.f.chat,
        &claimed.message_id.unwrap(),
        "opening",
        ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
        None,
    )
    .unwrap();
    core.record_chat_observations(
        &h.f.chat,
        vec![ChatObservation::SubmissionAcknowledged {
            attempt_id: "opening".to_owned(),
        }],
    )
    .unwrap();
    assert_eq!(h.phase(&id), HandoverPhase::Accepted);
    h.restart();

    let refused = h.f.host.continue_interrupted(&h.f.chat, &old.id).await;

    assert!(
        matches!(refused, Err(HostError::Core(Error::Chat(_)))),
        "{refused:?}"
    );
    settle(&h.f.host).await;
    assert!(submissions(&h.claude).is_empty());
}
