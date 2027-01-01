//! A handoff moves a Chat on by itself: the hold is released once nothing is left, the
//! reviewed message goes to a fresh program once, and every way out gives the Chat back.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ticketd_chat_host::{
    BackgroundTaskEnd, BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskStart,
    Capabilities, Capability, ChatHost, ChatUpdate, CloseOutcome, EventKind,
    NativeBackgroundTaskId, NativeSessionId, OpenRequest, OutstandingKind, Problem, ProblemKind,
    SessionStart, SettingKey, SettingOutcome, SteeringBehavior, Submission, TurnOutcome,
};
use ticketd_core::{
    AgentChanges, BeginHandover, ChatHandover, ChatItem, ContinueHandover, HandoverPhase,
    HandoverTiming, HandoverTo, RunsWith,
};
use ticketd_test_support::chat::{FakeAdapter, SubmitReply, Written};

use super::{
    Fixture, address_as_the_desktop_does, host_with, opener, recorded, settings, settle, turn,
};

#[path = "recovery.rs"]
mod recovery;

pub(super) fn problem(message: &str) -> Problem {
    Problem {
        kind: ProblemKind::Other,
        message: message.to_owned(),
        detail: None,
        resets_at: None,
    }
}

impl Fixture {
    fn phase(&self, id: &str) -> HandoverPhase {
        self.core().chat_handover(id).unwrap().phase
    }
}

#[tokio::test(start_paused = true)]
async fn an_idle_chat_is_released_into_review_by_itself() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;
    f.end_turn().await;

    let handover = f.begin().await;

    assert_eq!(f.phase(&handover.id), HandoverPhase::Review);
    assert_eq!(f.closes(), 1);
    let live = f.live().await;
    assert!(live.held);
    assert_eq!(live.outstanding, []);
}

#[tokio::test(start_paused = true)]
async fn a_running_turn_is_named_and_released_once_it_has_ended() {
    let f = Fixture::new(FakeAdapter::codex());
    f.send("first").await;

    let handover = f.begin().await;

    assert_eq!(f.phase(&handover.id), HandoverPhase::Waiting);
    let outstanding = f.live().await.outstanding;
    assert_eq!(outstanding.len(), 1, "{outstanding:?}");
    assert_eq!(outstanding[0].kind, OutstandingKind::Turn);
    assert_eq!(f.closes(), 0);

    f.end_turn().await;
    settle(&f.host).await;

    assert_eq!(f.phase(&handover.id), HandoverPhase::Review);
    assert_eq!(f.live().await.outstanding, []);
    assert_eq!(f.closes(), 1);
}

/// A Chat on one Harness with a Reviewer to hand it to, who runs on another.
struct Handoff {
    f: Fixture,
    to: FakeAdapter,
    reviewer: String,
}

pub(super) fn antigravity() -> FakeAdapter {
    FakeAdapter::new(
        &ticketd_core::harnesses::ANTIGRAVITY,
        Capabilities {
            steering: Capability::Supported {
                behavior: SteeringBehavior {
                    interrupts_tools: false,
                },
                evidence: "fake".to_owned(),
            },
        },
    )
}

impl Handoff {
    async fn new() -> Self {
        let mut f = Fixture::new(FakeAdapter::codex());
        let to = antigravity();
        f.host = Self::host(&f, &to);
        let reviewer = f
            .core()
            .create_agent(AgentChanges {
                name: Some("Reviewer".into()),
                instructions: Some("REVIEWER-DEFAULTS".into()),
                runs_with: Some(RunsWith {
                    harness: ticketd_core::harnesses::ANTIGRAVITY.key.clone(),
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id;
        Self { f, to, reviewer }
    }

    fn agent(&self, name: &str, harness: ticketd_core::harnesses::HarnessKey) -> String {
        self.f
            .core()
            .create_agent(AgentChanges {
                name: Some(name.into()),
                runs_with: Some(RunsWith {
                    harness,
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id
    }

    /// What codex says of its session, as it does when a thread starts.
    async fn report(&self, session: &str, permission: &str) {
        self.f
            .emit(EventKind::SessionIdentified {
                native_session: NativeSessionId::new(session),
            })
            .await;
        self.f.emit(recorded(permission)).await;
        self.f
            .emit(EventKind::SettingsState(settings(permission)))
            .await;
    }

    fn host(f: &Fixture, to: &FakeAdapter) -> ChatHost {
        host_with(&f.path, &[&f.fake, to])
    }

    fn restart(&mut self) {
        self.f.host = Self::host(&self.f, &self.to);
    }

    async fn begin(&self, request: &str) -> String {
        self.begin_when(request, HandoverTiming::Now).await
    }

    async fn begin_when(&self, request: &str, timing: HandoverTiming) -> String {
        let handover = self
            .f
            .host
            .begin_handover(BeginHandover {
                cancel_restart: None,
                request_id: request.to_owned(),
                chat_id: self.f.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(self.reviewer.clone()),
                    ..HandoverTo::default()
                },
                timing,
            })
            .await
            .unwrap();
        settle(&self.f.host).await;
        handover.id
    }

    /// The Chat has had one finished Turn and is in review.
    async fn reviewing() -> (Self, String) {
        let h = Self::new().await;
        h.f.send("Build the refund page.").await;
        h.f.end_turn().await;
        let id = h.begin("handover").await;
        (h, id)
    }

    fn request(&self, id: &str, request: &str, text: &str) -> ContinueHandover {
        let mut core = self.f.core();
        let saved = core.save_chat_handover_draft(id, text).unwrap();
        ContinueHandover {
            draft_revision: saved.draft_revision,
            handover_id: id.to_owned(),
            request_id: request.to_owned(),
            text: text.to_owned(),
            seen: core.chat_handover_review(id).unwrap().parts,
            ..ContinueHandover::default()
        }
    }

    async fn go_on(&self, request: ContinueHandover) -> ChatHandover {
        let handover = self.f.host.continue_handover(request).await.unwrap();
        settle(&self.f.host).await;
        handover
    }

    async fn continue_with(&self, id: &str, text: &str) -> ChatHandover {
        self.go_on(self.request(id, "continue", text)).await
    }

    /// Waits for the message itself: with somebody else writing to the Workspace it
    /// goes out a moment later, and nothing is being saved until then.
    async fn arrives(&self, id: &str) {
        let arrived = self.to.wait_for_submissions(1);
        if tokio::time::timeout(Duration::from_secs(10), arrived)
            .await
            .is_err()
        {
            panic!("nothing reached the destination: {:?}", self.row(id));
        }
        settle(&self.f.host).await;
    }

    fn received(&self) -> Vec<Submission> {
        self.to
            .written()
            .into_iter()
            .filter_map(|written| match written {
                Written::Submit(submission) => Some(submission),
                _ => None,
            })
            .collect()
    }

    fn received_text(&self) -> Vec<String> {
        self.received()
            .into_iter()
            .map(|submission| submission.text)
            .collect()
    }

    async fn end_destination_turn(&self) {
        assert!(
            self.to
                .emit(EventKind::TurnEnded {
                    // The fake numbers the Turns its program starts.
                    turn: turn(&format!("turn-{}", self.received().len())),
                    outcome: TurnOutcome::Completed,
                    submissions: Vec::new(),
                })
                .await
        );
        settle(&self.f.host).await;
    }

    fn harness(&self) -> String {
        self.f.core().chat(&self.f.chat).unwrap().harness
    }

    fn row(&self, id: &str) -> ChatHandover {
        self.f.core().chat_handover(id).unwrap()
    }

    /// The source has the Chat again, nothing was sent, and the review waits with the
    /// text and the reason.
    async fn assert_given_back(&self, id: &str, reason: &str) {
        let row = self.row(id);
        assert_eq!(row.phase, HandoverPhase::Review, "{row:?}");
        assert_eq!(row.draft, "Check duplicate charges.");
        assert_eq!(row.message_id, None);
        let kept = row.refusal.unwrap_or_default();
        assert!(kept.contains(reason), "{kept}");
        assert_eq!(self.harness(), "codex");
        assert!(self.f.live().await.held);
        assert!(
            !self.to.runtime_is_live(),
            "the destination's program is left"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn the_reviewed_message_goes_once_to_a_fresh_program_and_nothing_else() {
    let (h, id) = Handoff::reviewing().await;

    h.continue_with(&id, "Check duplicate charges.").await;
    settle(&h.f.host).await;

    let received = h.received();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].text, "Check duplicate charges.");
    let context = received[0].context.concat();
    assert!(context.contains("REVIEWER-DEFAULTS"), "{context}");
    assert!(context.contains("Build the refund page."), "{context}");
    assert_eq!(h.to.opens().len(), 1);
    assert_eq!(h.to.opens()[0].session, SessionStart::New);
    assert_eq!(h.f.sent(), ["Build the refund page."]);
    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
    assert_eq!(h.harness(), "antigravity");
    let live = h.f.live().await;
    assert!(!live.held);
    assert_eq!(live.problem, None);
}

#[tokio::test(start_paused = true)]
async fn later_messages_go_to_the_destination_also_after_a_restart() {
    let (mut h, id) = Handoff::reviewing().await;
    h.continue_with(&id, "Check duplicate charges.").await;
    h.end_destination_turn().await;

    h.f.send("And the totals.").await;
    assert_eq!(h.received_text()[1], "And the totals.");
    h.end_destination_turn().await;

    h.restart();
    h.f.send("Once more.").await;
    // A restarted host opens the program first, so the message can arrive later.
    tokio::time::timeout(Duration::from_secs(10), h.to.wait_for_submissions(3))
        .await
        .expect("the message reaches the destination");

    assert_eq!(h.received_text().last().unwrap(), "Once more.");
    assert_eq!(h.f.sent(), ["Build the refund page."]);
}

#[tokio::test(start_paused = true)]
async fn records_are_not_told_again_until_they_change() {
    let mut h = Handoff::new().await;
    let links = Arc::new(Mutex::new("LINKED-ONE".to_owned()));
    let source = links.clone();
    h.f.host = ChatHost::with_context(
        opener(&h.f.path),
        vec![Arc::new(h.f.fake.clone()), Arc::new(h.to.clone())],
        Some(Arc::new(move |_: &str| {
            Ok(Some(source.lock().unwrap().clone()))
        })),
    )
    .unwrap();
    address_as_the_desktop_does(&h.f.host);
    h.f.send("Build the refund page.").await;
    h.f.end_turn().await;
    let id = h.begin("handover").await;
    h.continue_with(&id, "Check duplicate charges.").await;
    h.end_destination_turn().await;

    h.f.send("And the totals.").await;
    h.end_destination_turn().await;
    "LINKED-TWO".clone_into(&mut links.lock().unwrap());
    h.f.host.links_changed(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;
    h.f.send("Once more.").await;

    let received = h.received();
    assert_eq!(received[1].text, "And the totals.");
    assert!(!received[1].context.concat().contains("LINKED-ONE"));
    assert!(
        received[2].context.concat().contains("LINKED-TWO"),
        "{received:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_follow_up_typed_while_the_destination_opens_waits_for_the_person() {
    let (h, id) = Handoff::reviewing().await;
    let open = h.to.hold_next_open();
    h.continue_with(&id, "Check duplicate charges.").await;

    h.f.send("A follow-up.").await;
    open.send(()).unwrap();
    settle(&h.f.host).await;
    assert_eq!(h.received_text(), ["Check duplicate charges."]);
    assert_eq!(h.f.queued(), ["A follow-up."]);

    // Written for the one who took over: it goes once that one's first Turn has ended.
    h.end_destination_turn().await;
    assert_eq!(
        h.received_text(),
        ["Check duplicate charges.", "A follow-up."]
    );
}

#[tokio::test(start_paused = true)]
async fn a_stop_after_the_write_keeps_the_queue_paused_after_acceptance() {
    let (h, id) = Handoff::reviewing().await;
    let submit = h.to.hold_next_submit();
    h.continue_with(&id, "Check duplicate charges.").await;
    h.f.send("A follow-up.").await;

    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let stopped = tokio::spawn(async move { host.stop(&chat).await });
    settle(&h.f.host).await;
    let _ = submit.send(SubmitReply::Acknowledge);
    stopped.await.unwrap().unwrap();
    settle(&h.f.host).await;
    h.end_destination_turn().await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
    assert_eq!(h.received_text(), ["Check duplicate charges."]);
    assert_eq!(h.f.queued(), ["A follow-up."]);
}

#[tokio::test(start_paused = true)]
async fn repeating_continue_sends_nothing_more_also_after_the_chat_was_given_back() {
    let (h, id) = Handoff::reviewing().await;
    let request = h.request(&id, "continue", "Check duplicate charges.");

    h.go_on(request.clone()).await;
    h.go_on(request.clone()).await;

    assert_eq!(h.received().len(), 1);
    assert_eq!(h.to.opens().len(), 1);

    let (h, id) = Handoff::reviewing().await;
    h.to.fail_next_open(problem("The program is missing."));
    let request = h.request(&id, "continue", "Check duplicate charges.");
    h.go_on(request.clone()).await;
    h.go_on(request).await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Review);
    assert_eq!(h.received().len(), 0);
}

#[tokio::test(start_paused = true)]
async fn of_two_windows_only_one_sends() {
    let (h, id) = Handoff::reviewing().await;
    let one = h.request(&id, "one", "Check duplicate charges.");
    let mut two = one.clone();
    two.request_id = "two".to_owned();

    let (one, two) = tokio::join!(
        h.f.host.continue_handover(one),
        h.f.host.continue_handover(two)
    );
    h.arrives(&id).await;

    assert!(one.is_ok() != two.is_ok(), "{one:?} {two:?}");
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn cancel_and_continue_at_once_leave_one_of_them_done() {
    let (h, id) = Handoff::reviewing().await;
    let request = h.request(&id, "continue", "Check duplicate charges.");

    let (continued, cancelled) = tokio::join!(
        h.f.host.continue_handover(request),
        h.f.host.cancel_handover(&id)
    );
    assert!(continued.is_ok() != cancelled.is_ok());
    let sent = usize::from(continued.is_ok());
    if sent == 1 {
        h.arrives(&id).await;
    }
    settle(&h.f.host).await;

    assert_eq!(h.received().len(), sent);
    assert_eq!(h.harness(), if sent == 1 { "antigravity" } else { "codex" });
    assert_eq!(h.f.live().await.problem, None);
}

#[tokio::test(start_paused = true)]
async fn an_attached_view_ends_quietly_and_can_attach_again() {
    let (h, id) = Handoff::reviewing().await;
    let (_, mut feed) = h.f.host.attach(&h.f.chat).await.unwrap();

    h.continue_with(&id, "Check duplicate charges.").await;

    loop {
        match feed.next().await {
            Some(ChatUpdate::Live(live)) => assert_eq!(live.problem, None),
            Some(ChatUpdate::Resync) | None => break,
            Some(_) => {}
        }
    }
    assert_eq!(h.f.live().await.problem, None);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_the_destination_opens_gives_the_chat_back_and_it_can_continue_again() {
    let (h, id) = Handoff::reviewing().await;
    let open = h.to.hold_next_open();
    h.continue_with(&id, "Check duplicate charges.").await;

    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let stopped = tokio::spawn(async move { host.stop(&chat).await });
    settle(&h.f.host).await;
    let _ = open.send(());
    stopped.await.unwrap().unwrap();
    settle(&h.f.host).await;

    assert!(h.received().is_empty());
    h.assert_given_back(&id, "You stopped it before it was sent.")
        .await;

    h.go_on(h.request(&id, "again", "Check duplicate charges."))
        .await;
    assert_eq!(h.received_text(), ["Check duplicate charges."]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_after_the_attempt_and_before_the_write_gives_the_chat_back() {
    let (h, id) = Handoff::reviewing().await;
    let (at_write, write) = h.to.hold_next_submit_write();
    h.continue_with(&id, "Check duplicate charges.").await;
    at_write.await.unwrap();

    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let stopped = tokio::spawn(async move { host.stop(&chat).await });
    settle(&h.f.host).await;
    let _ = write.send(());
    stopped.await.unwrap().unwrap();
    settle(&h.f.host).await;

    assert!(h.received().is_empty());
    h.assert_given_back(&id, "").await;
}

#[tokio::test(start_paused = true)]
async fn a_destination_that_cannot_open_gives_the_chat_back_with_the_reason() {
    let (h, id) = Handoff::reviewing().await;
    h.to.fail_next_open(problem("No seat left."));

    h.continue_with(&id, "Check duplicate charges.").await;
    settle(&h.f.host).await;

    assert!(h.received().is_empty());
    h.assert_given_back(&id, "Reviewer couldn't start: No seat left.")
        .await;

    // Repaired, the next try is not told the old reason, and its follow-up goes out:
    // nobody pressed Stop.
    h.go_on(h.request(&id, "again", "Check duplicate charges."))
        .await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
    h.f.send("A follow-up.").await;
    h.end_destination_turn().await;
    assert_eq!(
        h.received_text(),
        ["Check duplicate charges.", "A follow-up."]
    );
}

#[tokio::test(start_paused = true)]
async fn a_follow_up_to_a_second_try_goes_out_by_itself() {
    let (h, id) = Handoff::reviewing().await;
    h.to.fail_next_open(problem("No seat left."));
    h.continue_with(&id, "Check duplicate charges.").await;
    let open = h.to.hold_next_open();
    h.go_on(h.request(&id, "again", "Check duplicate charges."))
        .await;

    h.f.send("A follow-up.").await;
    open.send(()).unwrap();
    settle(&h.f.host).await;
    h.end_destination_turn().await;

    assert_eq!(
        h.received_text(),
        ["Check duplicate charges.", "A follow-up."]
    );
}

#[tokio::test(start_paused = true)]
async fn a_refused_message_gives_the_chat_back_and_is_not_tried_again_by_itself() {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::Reject("Not today.".into()));

    h.continue_with(&id, "Check duplicate charges.").await;
    settle(&h.f.host).await;

    assert_eq!(h.received().len(), 1);
    h.assert_given_back(&id, "Not today.").await;

    // The window that asked repeats itself: that request has had its one try.
    let repeat = ContinueHandover {
        handover_id: id.clone(),
        request_id: "continue".to_owned(),
        text: "Check duplicate charges.".to_owned(),
        ..ContinueHandover::default()
    };
    h.go_on(repeat).await;
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn quitting_while_the_destination_opens_leaves_the_review_after_the_next_start() {
    let (mut h, id) = Handoff::reviewing().await;
    let open = h.to.hold_next_open();
    h.continue_with(&id, "Check duplicate charges.").await;

    let host = h.f.host.clone();
    let quit = tokio::spawn(async move { host.quit().await });
    settle(&h.f.host).await;
    let _ = open.send(());
    quit.await.unwrap();
    h.restart();
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    assert!(h.received().is_empty());
    h.assert_given_back(&id, "before it was sent.").await;
}

#[tokio::test(start_paused = true)]
async fn a_destination_that_starts_too_late_gives_the_chat_back_by_itself() {
    let (h, id) = Handoff::reviewing().await;
    let open = h.to.hold_next_open();
    h.continue_with(&id, "Check duplicate charges.").await;
    tokio::time::sleep(Duration::from_secs(46)).await;
    settle(&h.f.host).await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Starting);

    open.send(()).unwrap();
    settle(&h.f.host).await;

    assert!(h.received().is_empty());
    h.assert_given_back(&id, "did not finish starting in time.")
        .await;
}

#[tokio::test(start_paused = true)]
async fn an_unconfirmed_destination_exit_keeps_the_handoff_starting_until_checked_again() {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::Reject("Not today.".into()));
    h.to.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "child processes may remain".to_owned(),
    });

    h.continue_with(&id, "Check duplicate charges.").await;
    settle(&h.f.host).await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Starting);
    assert_eq!(h.harness(), "antigravity");

    h.to.set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    h.assert_given_back(&id, "Not today.").await;
}

#[tokio::test(start_paused = true)]
async fn a_delivery_nothing_can_confirm_stays_with_the_destination() {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::LoseProcess);

    h.continue_with(&id, "Check duplicate charges.").await;
    settle(&h.f.host).await;
    h.f.host.check_handover(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Unknown);
    assert_eq!(h.harness(), "antigravity");
    assert!(h.f.live().await.held);
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_late_receipt_accepts_a_delivery_that_was_not_acknowledged() {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::Timeout);
    h.continue_with(&id, "Check duplicate charges.").await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Sending);

    assert!(
        h.to.emit(EventKind::TurnStarted {
            turn: turn("turn-1"),
            origin: None,
        })
        .await
    );
    settle(&h.f.host).await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
    assert!(!h.f.live().await.held);
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn moving_the_chat_to_the_trash_while_it_opens_leaves_it_usable() {
    let (h, id) = Handoff::reviewing().await;
    let open = h.to.hold_next_open();
    h.continue_with(&id, "Check duplicate charges.").await;

    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let trashed = tokio::spawn(async move { host.trash(&chat).await });
    settle(&h.f.host).await;
    let _ = open.send(());
    trashed.await.unwrap().unwrap();
    settle(&h.f.host).await;
    h.f.core().set_chat_trashed(&h.f.chat, false).unwrap();
    h.f.host.notify_changed(&h.f.chat).await.unwrap();

    assert!(h.received().is_empty());
    assert_eq!(h.harness(), "codex");
    h.f.send("Carry on.").await;
    assert_eq!(h.f.sent().last().unwrap(), "Carry on.");
}

#[tokio::test(start_paused = true)]
async fn a_busy_workspace_does_not_leave_the_handoff_starting() {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::Reject("Not today.".into()));
    let close = h.to.hold_next_close();
    let request = h.request(&id, "continue", "Check duplicate charges.");
    h.f.host.continue_handover(request).await.unwrap();
    // Not `settle`: it can wait for a save that only shows after the close, and by then
    // the host has given the close up.
    let closing = async {
        while !matches!(h.to.written().last(), Some(Written::Close(_))) {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(4), closing)
        .await
        .unwrap();

    let writer = rusqlite::Connection::open(&h.f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    close.send(()).unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Starting);

    writer.execute_batch("ROLLBACK").unwrap();
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    settle(&h.f.host).await;

    h.assert_given_back(&id, "Not today.").await;

    // The source's own program answers next: nothing was left marked as broken.
    h.f.host.cancel_handover(&id).await.unwrap();
    h.f.send("Carry on.").await;
    assert_eq!(h.f.sent().last().unwrap(), "Carry on.");
}

#[tokio::test(start_paused = true)]
async fn an_earlier_agent_invited_back_gets_a_fresh_session_and_only_that_message() {
    let (mut h, id) = Handoff::reviewing().await;
    h.continue_with(&id, "Check duplicate charges.").await;
    h.end_destination_turn().await;
    let builder =
        h.f.core()
            .create_agent(AgentChanges {
                name: Some("Builder".into()),
                runs_with: Some(RunsWith {
                    harness: ticketd_core::harnesses::CODEX.key.clone(),
                    model: None,
                }),
                ..AgentChanges::default()
            })
            .unwrap()
            .agent
            .id;
    h.reviewer = builder;

    let back = h.begin("back").await;
    h.go_on(h.request(&back, "again", "Fix what was found."))
        .await;

    assert_eq!(
        h.f.sent(),
        ["Build the refund page.", "Fix what was found."]
    );
    assert_eq!(h.f.fake.opens().last().unwrap().session, SessionStart::New);
    assert_eq!(h.row(&back).phase, HandoverPhase::Accepted);
    assert_eq!(h.harness(), "codex");
}

#[tokio::test(start_paused = true)]
async fn what_a_trashed_destination_reports_while_closing_is_not_saved_as_the_sources() {
    let mut h = Handoff::new().await;
    // The same Harness on both sides.
    h.reviewer = h.agent("Second", ticketd_core::harnesses::CODEX.key.clone());
    h.f.send("Build the refund page.").await;
    h.report("builder-1", "full").await;
    h.f.end_turn().await;
    let id = h.begin("handover").await;
    let open = h.f.fake.hold_next_open();
    h.continue_with(&id, "Check duplicate charges.").await;
    h.f.fake.report_while_closing([
        EventKind::SessionIdentified {
            native_session: NativeSessionId::new("reviewer-1"),
        },
        recorded("ask"),
    ]);

    let host = h.f.host.clone();
    let chat = h.f.chat.clone();
    let trashed = tokio::spawn(async move { host.trash(&chat).await });
    settle(&h.f.host).await;
    let _ = open.send(());
    trashed.await.unwrap().unwrap();
    settle(&h.f.host).await;
    let sessions: Vec<_> =
        h.f.core()
            .chat_snapshot(&h.f.chat, 500)
            .unwrap()
            .items
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Session(session) => Some(session.native_session_id),
                _ => None,
            })
            .collect();
    assert_eq!(sessions, ["builder-1", "reviewer-1"]);

    h.f.core().set_chat_trashed(&h.f.chat, false).unwrap();
    h.f.host.notify_changed(&h.f.chat).await.unwrap();
    h.f.send("Carry on.").await;

    let opened = h.f.fake.opens().pop().unwrap();
    assert_eq!(
        opened.session,
        SessionStart::Resume(NativeSessionId::new("builder-1"))
    );
    assert_eq!(allowed(&opened), r#"{"permission":"full"}"#);
}

#[tokio::test(start_paused = true)]
async fn trash_then_continue_sends_nothing() {
    let (h, id) = Handoff::reviewing().await;
    let request = h.request(&id, "continue", "Check duplicate charges.");

    h.f.host.trash(&h.f.chat).await.unwrap();
    assert!(h.f.host.continue_handover(request).await.is_err());
    settle(&h.f.host).await;

    assert!(h.to.opens().is_empty());
    h.f.core().set_chat_trashed(&h.f.chat, false).unwrap();
    h.f.host.notify_changed(&h.f.chat).await.unwrap();
    h.f.send("Carry on.").await;
    assert_eq!(h.f.sent().last().unwrap(), "Carry on.");
}

/// What a program that is opened again is told it may do.
fn allowed(opened: &OpenRequest) -> &str {
    assert_eq!(opened.settings.permission, None);
    opened.recorded_settings.as_deref().unwrap_or_default()
}

/// The source runs with full access. A command it left running keeps the held Chat from
/// being released, and the person narrows the permission, which that program can only
/// take by opening again.
async fn narrowed_during_the_hold() -> (Handoff, String) {
    let h = Handoff::new().await;
    h.f.send("Build the refund page.").await;
    h.report("builder-1", "full").await;
    h.f.emit(EventKind::BackgroundTaskStarted(BackgroundTaskStart {
        task: NativeBackgroundTaskId::new("sh"),
        run: None,
        kind: BackgroundTaskKind::Command,
        owner: None,
        tool: None,
        title: Some("Watch the log".into()),
        command: None,
        output_file: None,
    }))
    .await;
    h.f.end_turn().await;
    let id = h.begin_when("handover", HandoverTiming::AfterTurn).await;
    h.f.fake
        .hold_next_setting()
        .send(SettingOutcome::ReopenSession)
        .unwrap();
    h.f.host
        .change_setting(&h.f.chat, SettingKey::Permission, "ask")
        .await
        .unwrap();
    settle(&h.f.host).await;

    // Saved while the program still runs, not only once it closes.
    assert_eq!(h.f.closes(), 0);
    let chat = h.f.core().chat(&h.f.chat).unwrap();
    assert_eq!(
        chat.effective_settings.as_deref(),
        Some(r#"{"permission":"ask"}"#)
    );
    (h, id)
}

#[tokio::test(start_paused = true)]
async fn a_permission_narrowed_during_the_hold_survives_a_handoff_that_comes_back() {
    let (h, id) = narrowed_during_the_hold().await;
    h.f.emit(EventKind::BackgroundTaskEnded(BackgroundTaskEnd {
        task: NativeBackgroundTaskId::new("sh"),
        run: None,
        outcome: BackgroundTaskOutcome::Completed,
        summary: None,
        output_file: None,
        exit_code: Some(0),
        detail: None,
    }))
    .await;
    settle(&h.f.host).await;
    h.to.script_submit(SubmitReply::Reject("Not today.".into()));
    h.continue_with(&id, "Check duplicate charges.").await;
    settle(&h.f.host).await;
    h.assert_given_back(&id, "Not today.").await;

    h.f.host.cancel_handover(&id).await.unwrap();
    h.f.send("Carry on.").await;

    let opened = h.f.fake.opens().pop().unwrap();
    assert_eq!(allowed(&opened), r#"{"permission":"ask"}"#);
}

#[tokio::test(start_paused = true)]
async fn a_permission_narrowed_during_the_hold_survives_a_restart() {
    let (mut h, id) = narrowed_during_the_hold().await;
    h.restart();
    settle(&h.f.host).await;

    h.f.host.cancel_handover(&id).await.unwrap();
    h.f.send("Carry on.").await;

    let opened = h.f.fake.opens().pop().unwrap();
    assert_eq!(allowed(&opened), r#"{"permission":"ask"}"#);
}

mod draft;
#[path = "guests.rs"]
mod guests;
#[path = "held.rs"]
mod held;

#[path = "shared.rs"]
mod shared;
