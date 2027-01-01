//! When nobody can say whether the destination got the message, or the way to it broke
//! down: the request is never sent twice, and the person gets the Chat back.

use std::time::Duration;

use ticketd_core::{ChatDispatch, ChatSubmissionIntent, HandoverPhase, Workspace};
use ticketd_test_support::chat::SubmitReply;

use super::*;

const TEXT: &str = "Check duplicate charges.";

/// The destination's program runs and never says whether it took the message.
async fn unconfirmed() -> (Handoff, String) {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::Timeout);
    h.continue_with(&id, TEXT).await;
    wait().await;
    settle(&h.f.host).await;
    assert_eq!(h.row(&id).phase, HandoverPhase::Unknown);
    (h, id)
}

/// Longer than every limit ticketd puts on an answer.
async fn wait() {
    tokio::time::sleep(Duration::from_secs(600)).await;
}

fn busy(h: &Handoff) -> rusqlite::Connection {
    let writer = rusqlite::Connection::open(&h.f.path).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    writer
}

fn free(writer: &rusqlite::Connection) {
    writer.execute_batch("ROLLBACK").unwrap();
}

impl Handoff {
    async fn set_aside(&self, id: &str) -> ChatHandover {
        let handover = self.f.host.set_aside_handover(id).await.unwrap();
        settle(&self.f.host).await;
        handover
    }

    async fn check(&self) -> Vec<OutstandingKind> {
        let release = self.f.host.check_handover(&self.f.chat).await.unwrap();
        settle(&self.f.host).await;
        release
            .outstanding
            .into_iter()
            .map(|work| work.kind)
            .collect()
    }

    /// What a supervisor leaves that claimed and recorded the message, and then ended.
    fn claim_and_record(&self, id: &str, record: bool) {
        let request = self.request(id, "continue", TEXT);
        let mut core: Workspace = self.f.core();
        let message = core
            .claim_chat_handover(&request)
            .unwrap()
            .message_id
            .unwrap();
        if record {
            core.record_chat_dispatch(
                &self.f.chat,
                &message,
                "lost",
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        }
    }
}

#[tokio::test(start_paused = true)]
async fn looking_again_names_the_program_that_still_runs_and_sends_nothing() {
    let (h, id) = unconfirmed().await;

    assert_eq!(h.check().await, [OutstandingKind::Program]);

    assert_eq!(h.row(&id).phase, HandoverPhase::Unknown);
    assert!(h.to.runtime_is_live(), "looking closes nothing that runs");
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_lost_program_is_not_named_and_the_delivery_stays_unknown() {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::LoseProcess);
    h.continue_with(&id, TEXT).await;

    assert_eq!(h.check().await, []);

    assert_eq!(h.row(&id).phase, HandoverPhase::Unknown);
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn set_aside_closes_the_destination_and_the_source_has_the_chat_again() {
    let (h, id) = unconfirmed().await;

    let answer = h.set_aside(&id).await;

    assert_eq!(answer.phase, HandoverPhase::SetAside);
    assert!(!h.to.runtime_is_live());
    assert_eq!(h.harness(), "codex");
    assert!(!h.f.live().await.held);
    h.f.send("Carry on.").await;
    assert_eq!(h.f.sent().last().unwrap(), "Carry on.");
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn set_aside_waits_until_the_destinations_program_is_proven_gone() {
    let (h, id) = unconfirmed().await;
    h.to.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "child processes may remain".to_owned(),
    });

    let answer = h.set_aside(&id).await;

    assert_eq!(answer.phase, HandoverPhase::Unknown);
    assert!(answer.set_aside_at.is_some());
    assert_eq!(h.check().await, [OutstandingKind::Program]);
    h.f.send("Written meanwhile.").await;
    assert_eq!(h.f.sent(), ["Build the refund page."]);
    assert_eq!(h.received().len(), 1);

    h.to.set_close_outcome(CloseOutcome::Confirmed { exit_code: Some(0) });
    h.check().await;

    assert_eq!(h.row(&id).phase, HandoverPhase::SetAside);
    assert_eq!(h.harness(), "codex");
    assert_eq!(
        h.f.sent(),
        ["Build the refund page."],
        "what was meant for the destination never goes to the source by itself"
    );
}

#[tokio::test(start_paused = true)]
async fn a_crash_after_the_decision_is_finished_after_the_next_start() {
    let (mut h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::LoseProcess);
    h.continue_with(&id, TEXT).await;
    h.check().await;
    h.f.core().set_aside_chat_handover(&id).unwrap();

    h.restart();
    h.check().await;

    assert_eq!(h.row(&id).phase, HandoverPhase::SetAside);
    assert_eq!(h.harness(), "codex");
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_restart_does_not_prove_an_unconfirmed_program_gone() {
    let (mut h, id) = unconfirmed().await;
    h.to.set_close_outcome(CloseOutcome::Unconfirmed {
        reason: "child processes may remain".to_owned(),
    });
    h.set_aside(&id).await;

    h.restart();

    assert_eq!(h.check().await, [OutstandingKind::Program]);
    assert_eq!(h.row(&id).phase, HandoverPhase::Unknown);
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn two_windows_that_set_aside_get_one_result() {
    let (h, id) = unconfirmed().await;

    let (one, two) = tokio::join!(
        h.f.host.set_aside_handover(&id),
        h.f.host.set_aside_handover(&id)
    );

    assert_eq!(one.unwrap().phase, HandoverPhase::SetAside);
    assert_eq!(two.unwrap().phase, HandoverPhase::SetAside);
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn set_aside_after_a_receipt_answers_with_the_accepted_handoff() {
    let (h, id) = unconfirmed().await;
    assert!(
        h.to.emit(EventKind::TurnStarted {
            turn: turn("turn-1"),
            origin: None,
        })
        .await
    );
    settle(&h.f.host).await;

    let answer = h.set_aside(&id).await;

    assert_eq!(answer.phase, HandoverPhase::Accepted);
    assert_eq!(h.harness(), "antigravity");
    assert!(h.to.runtime_is_live());
}

#[tokio::test(start_paused = true)]
async fn a_message_nobody_is_sending_becomes_unknown_so_the_person_can_act() {
    let (h, id) = Handoff::reviewing().await;
    h.claim_and_record(&id, true);

    h.check().await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Unknown);
    assert!(h.received().is_empty());
    assert_eq!(h.set_aside(&id).await.phase, HandoverPhase::SetAside);
    assert!(h.received().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_restart_after_the_claim_gives_the_chat_back_and_after_the_attempt_leaves_it_unknown() {
    for recorded in [false, true] {
        let (mut h, id) = Handoff::reviewing().await;
        h.claim_and_record(&id, recorded);

        h.restart();
        h.check().await;

        let row = h.row(&id);
        assert_eq!(row.draft, TEXT);
        if recorded {
            assert_eq!(row.phase, HandoverPhase::Unknown);
            assert_eq!(h.harness(), "antigravity");
        } else {
            assert_eq!(row.phase, HandoverPhase::Review);
            assert_eq!(h.harness(), "codex");
        }
        assert!(h.received().is_empty());
        assert!(h.to.opens().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_busy_workspace_refuses_continue_and_set_aside_and_loses_nothing() {
    let (h, id) = Handoff::reviewing().await;
    let request = h.request(&id, "continue", TEXT);
    let writer = busy(&h);
    assert!(h.f.host.continue_handover(request.clone()).await.is_err());
    free(&writer);
    assert_eq!(h.row(&id).draft, TEXT);
    assert!(h.received().is_empty());

    h.to.script_submit(SubmitReply::Timeout);
    h.go_on(request).await;
    wait().await;
    settle(&h.f.host).await;
    let writer = busy(&h);
    assert!(h.f.host.set_aside_handover(&id).await.is_err());
    free(&writer);
    wait().await;
    assert_eq!(h.row(&id).set_aside_at, None);

    assert_eq!(h.set_aside(&id).await.phase, HandoverPhase::SetAside);
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_busy_workspace_before_the_attempt_delays_the_one_send() {
    let (h, id) = Handoff::reviewing().await;
    let open = h.to.hold_next_open();
    h.continue_with(&id, TEXT).await;
    let writer = busy(&h);
    let _ = open.send(());
    tokio::time::sleep(Duration::from_secs(10)).await;

    free(&writer);
    wait().await;
    settle(&h.f.host).await;

    assert_eq!(h.received_text(), [TEXT]);
    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
}

#[tokio::test(start_paused = true)]
async fn a_receipt_that_arrives_while_the_workspace_is_busy_is_not_lost() {
    let (h, id) = Handoff::reviewing().await;
    h.to.script_submit(SubmitReply::Timeout);
    h.continue_with(&id, TEXT).await;
    let writer = busy(&h);
    assert!(
        h.to.emit(EventKind::TurnStarted {
            turn: turn("turn-1"),
            origin: None,
        })
        .await
    );
    tokio::time::sleep(Duration::from_secs(10)).await;

    free(&writer);
    wait().await;
    settle(&h.f.host).await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
    assert_eq!(h.received().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_destination_lost_after_it_took_the_message_keeps_the_chat() {
    let (h, id) = Handoff::reviewing().await;
    h.continue_with(&id, TEXT).await;
    h.end_destination_turn().await;

    h.to.script_submit(SubmitReply::LoseProcess);
    h.f.send("A follow-up.").await;
    h.f.send("And another.").await;
    h.check().await;

    assert_eq!(h.row(&id).phase, HandoverPhase::Accepted);
    assert_eq!(h.harness(), "antigravity");
    let sent = h.received_text();
    assert_eq!(&sent[..2], [TEXT, "A follow-up."], "nothing is replayed");
    assert_eq!(sent.iter().filter(|text| *text == TEXT).count(), 1);
    assert_eq!(h.f.sent(), ["Build the refund page."]);
}

#[tokio::test(start_paused = true)]
async fn a_replaced_workspace_gets_nothing_from_an_opening_under_way() {
    let (h, id) = Handoff::reviewing().await;
    let backup = h.f.path.with_file_name("backup.sqlite3");
    h.f.core().backup(&backup).unwrap();
    let open = h.to.hold_next_open();
    h.continue_with(&id, TEXT).await;

    Workspace::restore(&h.f.path, &backup).unwrap();
    let _ = open.send(());
    wait().await;
    h.f.host.notify_changed(&h.f.chat).await.unwrap();
    settle(&h.f.host).await;

    assert!(h.received().is_empty());
    let core = h.f.core();
    assert_eq!(core.open_chat_handover(&h.f.chat).unwrap(), None);
    assert_eq!(core.chat(&h.f.chat).unwrap().harness, "codex");
    assert!(core.chat_queue(&h.f.chat).unwrap().is_empty());
}
