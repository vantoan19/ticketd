#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! A handover whose message may or may not have arrived: setting it aside, and what
//! that message and the next handover are from then on.

use ticketd_core::{
    BeginHandover, ChatDispatch, ChatItem, ChatMessage, ChatObservation, ChatSubmissionIntent,
    ContinueHandover, HandoverOutcome, HandoverPhase, HandoverTiming, HandoverTo, NewBranchChat,
    NewChat, Workspace,
};

use crate::chat_handover_continue::{Fixture, acknowledged, fixture};

const TEXT: &str = "Check duplicate charges.";

/// Sent, and contact lost before anything said it arrived.
fn unconfirmed() -> (Fixture, String, String) {
    let mut f = fixture();
    let (id, message) = f.sent();
    f.observe(vec![ChatObservation::SubmissionUncertain {
        attempt_id: "opening".into(),
        detail: None,
    }]);
    (f, id, message)
}

/// Set aside and the destination's program proven gone.
fn finish(f: &mut Fixture, id: &str) {
    f.workspace.record_chat_release(id).unwrap();
    f.workspace.finish_set_aside_chat_handover(id).unwrap();
}

fn in_history(workspace: &Workspace, chat: &str, message: &str) -> Option<ChatMessage> {
    workspace
        .chat_snapshot(chat, 100)
        .unwrap()
        .items
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(found) if found.id == message => Some(found),
            _ => None,
        })
}

fn outcome(f: &Fixture, message: &str) -> Option<HandoverOutcome> {
    in_history(&f.workspace, &f.chat, message)?
        .handover
        .map(|handover| handover.outcome)
}

#[test]
fn setting_aside_holds_the_chat_until_the_program_is_proven_gone() {
    let (mut f, id, message) = unconfirmed();

    let decided = f.workspace.set_aside_chat_handover(&id).unwrap();
    assert_eq!(decided.phase, HandoverPhase::Unknown);
    assert!(decided.set_aside_at.is_some());
    assert!(
        f.workspace.finish_set_aside_chat_handover(&id).is_err(),
        "nothing has proven the program gone"
    );
    assert_eq!(f.workspace.set_aside_chat_handover(&id).unwrap(), decided);

    finish(&mut f, &id);

    assert_eq!(f.phase(&id), HandoverPhase::SetAside);
    assert_eq!(f.owner(), None);
    assert!(f.workspace.open_chat_handover(&f.chat).unwrap().is_none());
    assert!(f.workspace.chat(&f.chat).unwrap().queue_paused);
    assert_eq!(outcome(&f, &message), Some(HandoverOutcome::SetAside));
    let again = f.workspace.set_aside_chat_handover(&id).unwrap();
    assert_eq!(again.phase, HandoverPhase::SetAside);
}

#[test]
fn a_receipt_after_the_decision_stays_on_the_message_and_changes_nothing_else() {
    let (mut f, id, message) = unconfirmed();
    f.workspace.set_aside_chat_handover(&id).unwrap();

    f.observe(vec![acknowledged("opening")]);
    assert_eq!(f.phase(&id), HandoverPhase::Unknown);
    finish(&mut f, &id);

    assert_eq!(f.phase(&id), HandoverPhase::SetAside);
    assert_eq!(f.owner(), None);
    let kept = in_history(&f.workspace, &f.chat, &message).unwrap();
    assert_eq!(kept.text, TEXT);
    assert!(kept.attempts[0].received());
}

#[test]
fn a_receipt_saved_first_wins() {
    let (mut f, id, _) = unconfirmed();
    f.observe(vec![acknowledged("opening")]);

    let answer = f.workspace.set_aside_chat_handover(&id).unwrap();

    assert_eq!(answer.phase, HandoverPhase::Accepted);
    assert_eq!(answer.set_aside_at, None);
    assert_eq!(f.owner().as_deref(), Some("Reviewer"));
}

#[test]
fn a_receipt_that_could_not_settle_is_settled_when_looked_at_again() {
    let mut f = fixture();
    let (id, _) = f.sent();
    let database = f.database();
    database
        .execute_batch(
            "CREATE TRIGGER no_accept BEFORE UPDATE ON chat_handovers
             WHEN NEW.phase = 'accepted' BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .unwrap();
    f.observe(vec![acknowledged("opening")]);
    database.execute_batch("DROP TRIGGER no_accept").unwrap();

    let found = f.workspace.reconcile_chat_handover(&id).unwrap();

    assert_eq!(found.phase, HandoverPhase::Accepted);
}

#[test]
fn only_a_message_that_may_have_arrived_can_be_set_aside() {
    let mut f = fixture();
    let (id, _) = f.sent();
    let refused = f.workspace.set_aside_chat_handover(&id).unwrap_err();
    assert!(refused.to_string().contains("still being sent"));

    let mut f = fixture();
    let id = f.begin();
    let refused = f.workspace.set_aside_chat_handover(&id).unwrap_err();
    assert!(refused.to_string().contains("Cancel the handoff"));
    assert_eq!(f.phase(&id), HandoverPhase::Review);
}

#[test]
fn a_set_aside_message_is_never_sent_again() {
    for late_receipt in [false, true] {
        let (mut f, id, message) = unconfirmed();
        f.workspace.set_aside_chat_handover(&id).unwrap();
        finish(&mut f, &id);
        if late_receipt {
            f.observe(vec![acknowledged("opening")]);
        }
        let chat = f.chat.clone();

        let branch = NewBranchChat {
            chat: NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
            source_chat_id: &chat,
            source_message_id: &message,
            forked_native_session_id: None,
            codex_account: None,
            effective_settings: None,
            worktree_id: None,
        };
        let refusals = [
            f.workspace
                .record_chat_resubmission(&chat, &message, "again")
                .map(drop),
            f.workspace
                .discard_uncertain_chat_submission(&chat, &message)
                .map(drop),
            f.workspace
                .undo_discard_uncertain_chat_submission(&chat, &message),
            f.workspace
                .create_chat_for_branch("branch", branch)
                .map(drop),
        ];

        for refused in refusals {
            let refused = refused.unwrap_err().to_string();
            assert!(refused.contains("cannot be sent again"), "{refused}");
        }
        assert!(f.workspace.chat_queue(&chat).unwrap().is_empty());
        assert!(
            !f.workspace
                .chat_branch_targets(&chat)
                .unwrap()
                .contains_key(&message)
        );
    }
}

fn begin_again(f: &mut Fixture) -> String {
    let id = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "second".into(),
            chat_id: f.chat.clone(),
            to: HandoverTo {
                agent_id: Some(f.reviewer.clone()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    f.workspace.record_chat_release(&id).unwrap();
    id
}

#[test]
fn the_next_handoff_starts_fresh_and_says_the_earlier_request_may_have_arrived() {
    let (mut f, id, _) = unconfirmed();
    f.workspace.set_aside_chat_handover(&id).unwrap();
    finish(&mut f, &id);

    let next = begin_again(&mut f);

    assert_eq!(f.workspace.chat_handover(&next).unwrap().draft, "");
    let review = f.workspace.chat_handover_review(&next).unwrap();
    assert!(
        review
            .sections
            .iter()
            .any(|section| section.body.contains("may have reached Reviewer")),
        "{:?}",
        review.sections
    );
    let request: ContinueHandover = f.request(&next, "continue-again", "Look once more.");
    let claimed = f.workspace.claim_chat_handover(&request).unwrap();
    assert_eq!(claimed.phase, HandoverPhase::Starting);
}

#[test]
fn a_restored_backup_of_any_phase_carries_no_handoff_on() {
    for phase in [
        "waiting",
        "review",
        "starting",
        "sending",
        "unknown",
        "setting aside",
    ] {
        let mut f = fixture();
        f.said(None, "Fix the retry", "ordinary");
        let message = match phase {
            "waiting" => {
                f.workspace
                    .begin_chat_handover(&BeginHandover {
                        cancel_restart: None,
                        request_id: "waiting".into(),
                        chat_id: f.chat.clone(),
                        to: HandoverTo {
                            agent_id: Some(f.reviewer.clone()),
                            ..HandoverTo::default()
                        },
                        timing: HandoverTiming::Now,
                    })
                    .unwrap();
                None
            }
            "review" => {
                f.begin();
                None
            }
            "starting" => {
                let id = f.begin();
                let request = f.request(&id, "continue", TEXT);
                f.workspace
                    .claim_chat_handover(&request)
                    .unwrap()
                    .message_id
            }
            _ => {
                let (id, message) = f.sent();
                if phase != "sending" {
                    f.observe(vec![ChatObservation::SubmissionUncertain {
                        attempt_id: "opening".into(),
                        detail: None,
                    }]);
                }
                if phase == "setting aside" {
                    f.workspace.set_aside_chat_handover(&id).unwrap();
                }
                Some(message)
            }
        };
        let backup = f.dir.path().join("backup.sqlite3");
        f.workspace.backup(&backup).unwrap();
        let target = f.dir.path().join("restored.sqlite3");
        Workspace::restore(&target, &backup).unwrap();
        let restored = Workspace::open(&target).unwrap();

        assert_eq!(restored.open_chat_handover(&f.chat).unwrap(), None);
        assert_eq!(restored.chat_owner(&f.chat).unwrap().agent, None, "{phase}");
        assert!(restored.chat(&f.chat).unwrap().queue_paused, "{phase}");
        assert!(restored.chat_queue(&f.chat).unwrap().is_empty(), "{phase}");
        // A message that may have arrived is kept; one that never left is removed.
        if let Some(message) = message {
            let kept = in_history(&restored, &f.chat, &message);
            assert_eq!(
                kept.map(|kept| kept.text),
                (phase != "starting").then(|| TEXT.to_owned()),
                "{phase}"
            );
        }
    }
}

#[test]
fn trash_keeps_a_set_aside_message_that_turned_out_to_have_arrived() {
    let (mut f, id, message) = unconfirmed();
    f.workspace.set_aside_chat_handover(&id).unwrap();
    f.observe(vec![acknowledged("opening")]);

    f.workspace.set_chat_trashed(&f.chat, true).unwrap();
    f.workspace.set_chat_trashed(&f.chat, false).unwrap();

    assert_eq!(f.phase(&id), HandoverPhase::SetAside);
    assert_eq!(outcome(&f, &message), Some(HandoverOutcome::SetAside));
}

#[test]
fn a_claimed_message_is_recorded_once_however_the_attempt_is_repeated() {
    let mut f = fixture();
    let (id, message) = f.sent();

    let second = f.workspace.record_chat_dispatch(
        &f.chat,
        &message,
        "another",
        ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
        None,
    );

    assert!(second.is_err());
    assert_eq!(f.phase(&id), HandoverPhase::Sending);
}

#[test]
fn a_set_aside_message_stays_out_of_a_guest_continuation_after_a_late_receipt() {
    use ticketd_core::{Addressing, AgentChanges, AgentHarness, RunsWith};

    let mut f = fixture();
    let valid = "KEEP-EARLIER-REQUEST";
    f.said(None, valid, "original");
    let (id, message) = f.sent();
    f.observe(vec![ChatObservation::SubmissionUncertain {
        attempt_id: "opening".into(),
        detail: None,
    }]);
    f.workspace.set_aside_chat_handover(&id).unwrap();
    finish(&mut f, &id);
    let guest = f.security.clone();
    f.workspace
        .update_agent(
            &guest,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: None,
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();

    let check = |sections: &[ticketd_core::ContextSection]| {
        assert!(sections.iter().any(|section| section.body.contains(valid)));
        assert!(!sections.iter().any(|section| section.body.contains(TEXT)));
    };
    let preview = |f: &Fixture| {
        f.workspace
            .preview_chat_follow_up(&f.chat, &guest, "Review this.", &[], &[])
            .unwrap()
    };
    check(&preview(&f));
    f.observe(vec![acknowledged("opening")]);
    assert!(
        in_history(&f.workspace, &f.chat, &message)
            .unwrap()
            .attempts[0]
            .received()
    );
    check(&preview(&f));

    let continuation = f
        .workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: f.dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let request = "guest-follow-up";
    f.workspace
        .begin_chat_follow_up(request, &continuation.id, &f.chat, Some(&guest), &[])
        .unwrap();
    let first = f
        .workspace
        .save_chat_input(Some(request), &continuation.id, "Review this.")
        .unwrap();
    let Addressing::Addressed(input) = f
        .workspace
        .address_chat_input(&continuation.id, &first.id)
        .unwrap()
    else {
        panic!("the continuation's opening is addressed to the guest");
    };
    check(&input.sections);
}
