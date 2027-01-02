#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Messages that waited when a Chat was handed over: they stay, under the name of
//! whoever they were written for, until the person sends, edits or removes each one.

use std::fs;

use rusqlite::params;
use ticketd_core::app_channel::AppCaller;
use ticketd_core::{
    Addressing, ArtifactPin, ArtifactSource, ArtifactType, BeginHandover, ChatAttachmentContent,
    ChatCatchUp, ChatDispatch, ChatItem, ChatObservation, ChatQueueEdit, ChatSubmissionIntent,
    ChatTurnOrigin, ChatTurnStarter, DesignAnswer, DesignChanges, DesignCommand, DesignDraft,
    DesignSpot, Error, FileLocator, HandoverTiming, HandoverTo, HandoverWait, HeldChatMessage,
    HeldMessageKind, NewArtifact, NewArtifactMember, Workspace,
};

use crate::chat_handover_continue::{Fixture, acknowledged, ended, fixture, identified, started};

fn direct() -> ChatDispatch<'static> {
    ChatDispatch::Direct(ChatSubmissionIntent::NewTurn)
}

/// A message saved for `to` and left waiting.
fn wait(f: &mut Fixture, request: &str, to: Option<&str>, text: &str) -> String {
    let chat = f.chat.clone();
    f.workspace
        .prepare_chat_input(request, &chat, to, &[])
        .unwrap();
    f.workspace
        .save_chat_input(Some(request), &chat, text)
        .unwrap()
        .id
}

/// Claimed to `agent` and recorded as possibly sent, under `attempt`.
fn claim_to(f: &mut Fixture, agent: &str, attempt: &str) -> (String, String) {
    let id = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: format!("begin-{attempt}"),
            chat_id: f.chat.clone(),
            to: HandoverTo {
                agent_id: Some(agent.to_owned()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    f.released(&id);
    let request = f.request(&id, &format!("continue-{attempt}"), "Take over.");
    let claimed = f.workspace.claim_chat_handover(&request).unwrap();
    (id, claimed.message_id.unwrap())
}

fn hand_over_to(f: &mut Fixture, agent: &str, attempt: &str) {
    let (_, opening) = claim_to(f, agent, attempt);
    f.workspace
        .record_chat_dispatch(&f.chat, &opening, attempt, direct(), None)
        .unwrap();
    f.observe(vec![
        identified(&format!("{attempt}-session")),
        acknowledged(attempt),
    ]);
}

fn hand_over(f: &mut Fixture) {
    let reviewer = f.reviewer.clone();
    hand_over_to(f, &reviewer, "opening");
}

fn held(f: &Fixture) -> Vec<HeldChatMessage> {
    f.workspace.chat_held_messages(&f.chat).unwrap()
}

/// Each held message as its words and the Agent it was written for.
fn waiting_for(f: &Fixture) -> Vec<(String, Option<String>)> {
    held(f)
        .into_iter()
        .map(|held| (held.message.text, held.to.agent_name))
        .collect()
}

fn queue(f: &Fixture) -> Vec<String> {
    f.workspace
        .chat_queue(&f.chat)
        .unwrap()
        .into_iter()
        .map(|message| message.text)
        .collect()
}

fn pair(text: &str, to: Option<&str>) -> (String, Option<String>) {
    (text.to_owned(), to.map(str::to_owned))
}

fn recipient(f: &Fixture, message: &str) -> Option<String> {
    match f.workspace.address_chat_input(&f.chat, message).unwrap() {
        Addressing::Addressed(input) => input.participant,
        Addressing::Ordinary => None,
        Addressing::Held { reason } => panic!("held: {reason}"),
    }
}

#[test]
fn each_waiting_message_is_held_in_queue_order_for_whom_it_was_written() {
    let mut f = fixture();
    let security = f.security.clone();
    let first = wait(&mut f, "one", None, "publish the branch");
    let second = wait(&mut f, "two", Some(&security), "look for leaks");
    let chat = f.chat.clone();
    let file =
        ChatAttachmentContent::from_data_url("plan.txt", "data:text/plain;base64,cGxhbg==", 100)
            .unwrap();
    let note = f.workspace.create_note("Retry rules").unwrap();
    f.workspace
        .prepare_chat_input_notes("three", &chat, &[note.id])
        .unwrap();
    let third = f
        .workspace
        .save_chat_input_with_attachments(Some("three"), &chat, "with a plan", &[file])
        .unwrap()
        .id;
    f.workspace
        .reorder_queued_message(
            &chat,
            &[first.clone(), second.clone(), third.clone()],
            &[third.clone(), first.clone(), second.clone()],
            &[],
        )
        .unwrap();

    hand_over(&mut f);

    assert_eq!(
        waiting_for(&f),
        [
            pair("with a plan", None),
            pair("publish the branch", None),
            pair("look for leaks", Some("Security")),
        ]
    );
    let list = held(&f);
    assert!(list.iter().all(|held| {
        held.message.held
            && !held.message.queued
            && held.kind == HeldMessageKind::Message
            && held.to.harness == "claude-code"
            && held.cannot_send.is_none()
    }));
    assert_eq!(list[0].message.attachments.len(), 1);
    assert_eq!(
        f.workspace.chat_shared_notes(&chat).unwrap()[0].message_id,
        third
    );
    assert!(queue(&f).is_empty());
    assert!(!f.workspace.chat(&chat).unwrap().queue_paused);
    for message in [&first, &second, &third] {
        assert!(matches!(
            f.workspace
                .record_chat_dispatch(&chat, message, "stray", direct(), None),
            Err(Error::ChatSubmissionUnresolved(_))
        ));
    }

    // Pausing, resuming and reopening move none of them.
    f.workspace.set_chat_queue_paused(&chat, true).unwrap();
    f.workspace.set_chat_queue_paused(&chat, false).unwrap();
    f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(held(&f).len(), 3);
    assert!(queue(&f).is_empty());
    wait(&mut f, "new", None, "and refunds?");
    assert_eq!(queue(&f), ["and refunds?"]);
}

#[test]
fn a_held_message_is_not_part_of_the_conversation_anywhere() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let id = wait(&mut f, "one", None, "zanzibar");
    let chat = f.chat.clone();
    let ChatCatchUp::Changes { sequence, .. } = f.workspace.chat_changes(&chat, 0, 500).unwrap()
    else {
        panic!("a new Chat keeps every change");
    };

    hand_over(&mut f);

    assert!(!f.history().contains(&"zanzibar".to_owned()));
    assert_eq!(f.workspace.chat_history_item(&chat, &id).unwrap(), None);
    match f.workspace.chat_changes(&chat, sequence, 500).unwrap() {
        ChatCatchUp::Changes { changes, .. } => {
            assert!(!format!("{changes:?}").contains("zanzibar"))
        }
        ChatCatchUp::Resync => {}
    }
    // The next handover's brief is made from the history.
    let security = f.security.clone();
    f.said(None, "Check the refunds", "reviewer");
    let next = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "next".into(),
            chat_id: chat,
            to: HandoverTo {
                agent_id: Some(security),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    let brief = f.workspace.chat_handover_brief(&next).unwrap();
    assert!(format!("{brief:?}").contains("Check the refunds"));
    assert!(!format!("{brief:?}").contains("zanzibar"));
}

#[test]
fn a_message_keeps_its_first_recipient_through_later_handovers_and_back() {
    let mut f = fixture();
    let (reviewer, security) = (f.reviewer.clone(), f.security.clone());
    wait(&mut f, "one", None, "from the start");
    hand_over_to(&mut f, &reviewer, "first");
    wait(&mut f, "two", None, "for the reviewer");
    hand_over_to(&mut f, &security, "second");
    wait(&mut f, "three", None, "for security");
    hand_over_to(&mut f, &reviewer, "third");

    assert_eq!(
        waiting_for(&f),
        [
            pair("from the start", None),
            pair("for the reviewer", Some("Reviewer")),
            pair("for security", Some("Security")),
        ]
    );
    assert!(queue(&f).is_empty());
}

#[test]
fn sending_one_puts_only_it_back_in_the_queue_for_the_one_chosen() {
    let mut f = fixture();
    let (reviewer, security) = (f.reviewer.clone(), f.security.clone());
    let a = wait(&mut f, "a", None, "to whoever now");
    let b = wait(&mut f, "b", Some(&security), "to its own");
    let c = wait(&mut f, "c", None, "to a third");
    let stays = wait(&mut f, "d", None, "stays");
    hand_over(&mut f);
    wait(&mut f, "e", None, "already waiting");
    let chat = f.chat.clone();

    let sent = f
        .workspace
        .release_held_chat_input("release-a", &chat, &a, None)
        .unwrap();
    assert!(sent.queued && !sent.held && sent.attempts.is_empty());
    let again = f
        .workspace
        .release_held_chat_input("release-a", &chat, &a, None)
        .unwrap();
    assert_eq!(again.id, sent.id);
    assert_eq!(queue(&f), ["already waiting", "to whoever now"]);
    // A second window, with a command of its own.
    assert!(matches!(
        f.workspace
            .release_held_chat_input("release-a-again", &chat, &a, None),
        Err(Error::Chat(_))
    ));

    f.workspace
        .release_held_chat_input("release-b", &chat, &b, Some(&security))
        .unwrap();
    f.workspace
        .release_held_chat_input("release-c", &chat, &c, Some(&security))
        .unwrap();
    assert_eq!(recipient(&f, &a), Some(reviewer));
    assert_eq!(recipient(&f, &b), Some(security.clone()));
    assert_eq!(recipient(&f, &c), Some(security));
    assert_eq!(waiting_for(&f), [pair("stays", None)]);
    assert!(!queue(&f).contains(&"stays".to_owned()));
    let asked: Vec<(String, String)> = f
        .workspace
        .chat_agent_inputs(&chat)
        .unwrap()
        .into_iter()
        .filter(|input| input.message_id != stays)
        .map(|input| (input.message_id, input.agent_name))
        .collect();
    assert!(asked.contains(&(a, "Reviewer".to_owned())));
    assert!(asked.contains(&(c, "Security".to_owned())));
}

#[test]
fn a_send_that_is_refused_writes_nothing() {
    let mut f = fixture();
    let security = f.security.clone();
    let a = wait(&mut f, "a", None, "publish");
    hand_over(&mut f);
    let chat = f.chat.clone();
    let refused = |f: &mut Fixture, to: Option<&str>| {
        let before = held(f);
        let result = f
            .workspace
            .release_held_chat_input("release", &chat, &a, to);
        assert!(queue(f).is_empty());
        assert_eq!(held(f).len(), before.len());
        result.unwrap_err()
    };

    assert!(matches!(refused(&mut f, Some("missing")), Error::Chat(_)));
    f.workspace
        .update_agent(
            &security,
            ticketd_core::AgentChanges {
                runs_with: Some(ticketd_core::RunsWith {
                    harness: ticketd_core::AgentHarness::Codex,
                    model: None,
                }),
                ..ticketd_core::AgentChanges::default()
            },
        )
        .unwrap();
    assert!(matches!(
        refused(&mut f, Some(&security)),
        Error::Chat(reason) if reason.contains("runs with codex")
    ));

    f.workspace
        .confirm_chat_queue_edit(&chat, &a, "edit")
        .unwrap();
    assert!(held(&f)[0].cannot_send.is_some());
    assert!(matches!(refused(&mut f, None), Error::Chat(_)));

    let pending = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "pending".into(),
            chat_id: chat.clone(),
            to: HandoverTo {
                agent_id: Some(security),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap();
    assert!(matches!(
        refused(&mut f, None),
        Error::ChatHandoverPending(_)
    ));
    f.workspace.cancel_chat_handover(&pending.id).unwrap();

    f.workspace.set_chat_trashed(&chat, true).unwrap();
    assert!(held(&f)[0].cannot_send.is_some());
    assert!(matches!(refused(&mut f, None), Error::ChatTrashed(_)));
    f.workspace.set_chat_trashed(&chat, false).unwrap();
    assert_eq!(held(&f).len(), 1);
}

#[test]
fn editing_or_removing_one_leaves_the_others_held() {
    let mut f = fixture();
    let a = wait(&mut f, "a", None, "first");
    let b = wait(&mut f, "b", None, "second");
    wait(&mut f, "c", None, "third");
    let d = wait(&mut f, "d", None, "fourth");
    hand_over(&mut f);
    let chat = f.chat.clone();

    f.workspace.withdraw_chat_input(&chat, &a).unwrap();
    assert!(
        f.workspace
            .confirm_chat_queue_edit(&chat, &b, "edit")
            .unwrap()
    );
    f.workspace
        .prepare_chat_input("rewritten", &chat, None, &[])
        .unwrap();
    let (receipt, _) = f
        .workspace
        .save_chat_input_with_edit(
            Some("rewritten"),
            &chat,
            "second, rewritten",
            &[],
            Some(&ChatQueueEdit {
                replaces: vec![b],
                links: Vec::new(),
            }),
        )
        .unwrap();

    let message = receipt.message.unwrap();
    assert!(message.queued && !message.held);
    assert_eq!(recipient(&f, &message.id), Some(f.reviewer.clone()));
    assert_eq!(queue(&f), ["second, rewritten"]);
    assert_eq!(waiting_for(&f), [pair("third", None), pair("fourth", None)]);
    f.workspace.withdraw_chat_input(&chat, &d).unwrap();
    assert_eq!(waiting_for(&f), [pair("third", None)]);
}

#[test]
fn what_is_written_after_continue_is_the_new_agents_and_never_reaches_the_source() {
    for returned in [false, true] {
        let mut f = fixture();
        f.said(None, "Fix the retry", "ordinary");
        wait(&mut f, "old", None, "written before");
        let reviewer = f.reviewer.clone();
        let (id, opening) = claim_to(&mut f, &reviewer, "opening");
        wait(&mut f, "new", None, "written after");
        f.workspace
            .record_chat_dispatch(&f.chat, &opening, "opening", direct(), None)
            .unwrap();

        if returned {
            f.observe(vec![ChatObservation::SubmissionRejected {
                attempt_id: "opening".into(),
                detail: None,
            }]);
            f.released(&id);
            f.workspace
                .return_chat_handover(&id, HandoverWait::Refused, Some("Too long"))
                .unwrap();
            // The handoff is still open, so what came after goes on waiting behind it.
            assert_eq!(queue(&f), ["written before", "written after"]);
            assert!(waiting_for(&f).is_empty());
            // Queued behind it, it is in nothing that tells an Agent what was said here.
            let follow_up = f
                .workspace
                .preview_chat_follow_up(&f.chat, &reviewer, "Go on", &[], &[])
                .unwrap();
            let brief = f.workspace.chat_handover_brief(&id).unwrap();
            for told in [format!("{follow_up:?}"), format!("{brief:?}")] {
                assert!(told.contains("Fix the retry"));
                assert!(!told.contains("written after"));
            }
        } else {
            f.observe(vec![acknowledged("opening")]);
            assert_eq!(queue(&f), ["written after"]);
            assert_eq!(waiting_for(&f), [pair("written before", None)]);
            assert!(!f.workspace.chat(&f.chat).unwrap().queue_paused);
        }
    }
}

#[test]
fn a_cancelled_or_trashed_claim_holds_what_was_written_for_the_destination() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    claim_to(&mut f, &reviewer, "opening");
    wait(&mut f, "new", None, "written after");
    let chat = f.chat.clone();

    f.workspace.set_chat_trashed(&chat, true).unwrap();
    f.workspace.set_chat_trashed(&chat, false).unwrap();

    assert!(queue(&f).is_empty());
    assert_eq!(waiting_for(&f), [pair("written after", Some("Reviewer"))]);
}

#[test]
fn a_stop_after_continue_keeps_the_queue_paused() {
    let mut f = fixture();
    let reviewer = f.reviewer.clone();
    let (_, opening) = claim_to(&mut f, &reviewer, "opening");
    wait(&mut f, "new", None, "written after");
    let chat = f.chat.clone();
    f.workspace
        .record_chat_dispatch(&chat, &opening, "opening", direct(), None)
        .unwrap();

    f.workspace.set_chat_queue_paused(&chat, true).unwrap();
    f.observe(vec![acknowledged("opening")]);

    assert!(f.workspace.chat(&chat).unwrap().queue_paused);
    assert_eq!(queue(&f), ["written after"]);
}

#[test]
fn a_delivery_that_is_unknown_is_set_aside_before_the_handover_and_never_sent() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let chat = f.chat.clone();
    let lost = wait(&mut f, "lost", None, "did this arrive");
    f.workspace
        .record_chat_submission(&chat, &lost, "lost", ChatSubmissionIntent::NewTurn)
        .unwrap();
    f.observe(vec![ChatObservation::SubmissionUncertain {
        attempt_id: "lost".into(),
        detail: None,
    }]);
    let id = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "begin".into(),
            chat_id: chat.clone(),
            to: HandoverTo {
                agent_id: Some(f.reviewer.clone()),
                ..HandoverTo::default()
            },
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    assert!(
        f.workspace.record_chat_release(&id).is_err(),
        "nobody takes over while it is undecided"
    );

    f.workspace
        .discard_uncertain_chat_submission(&chat, &lost)
        .unwrap();
    f.workspace.record_chat_release(&id).unwrap();
    let request = f.request(&id, "continue", "Take over.");
    let opening = f
        .workspace
        .claim_chat_handover(&request)
        .unwrap()
        .message_id
        .unwrap();
    f.workspace
        .record_chat_dispatch(&chat, &opening, "opening", direct(), None)
        .unwrap();
    f.observe(vec![identified("opening-session"), acknowledged("opening")]);

    assert!(held(&f).is_empty(), "it is not waiting");
    assert!(queue(&f).is_empty());
    assert!(f.history().contains(&"did this arrive".to_owned()));
}

#[test]
fn a_ticket_sent_back_becomes_ordinary_words_once_it_is_sent_to_somebody() {
    let mut f = fixture();
    let chat = f.chat.clone();
    let review = wait(&mut f, "review", None, "Review feedback");
    f.database()
        .execute(
            "INSERT INTO request_outcomes (id, request, outcome) VALUES (?1, ?2, ?3)",
            params![
                format!("review-handoff:{review}"),
                format!(r#"{{"chat_id":"{chat}","native_session_id":"ordinary"}}"#),
                format!(r#""{review}""#),
            ],
        )
        .unwrap();
    hand_over(&mut f);
    assert_eq!(held(&f)[0].kind, HeldMessageKind::Review);
    assert!(!f.workspace.has_queued_review_handoff(&chat).unwrap());

    f.workspace
        .release_held_chat_input("release", &chat, &review, None)
        .unwrap();

    assert!(!f.workspace.is_review_handoff(&review).unwrap());
    assert!(!f.workspace.has_queued_review_handoff(&chat).unwrap());
    f.workspace
        .record_chat_dispatch(&chat, &review, "feedback", direct(), None)
        .unwrap();
}

#[test]
fn a_question_saved_for_a_discussion_cannot_be_sent_from_here_yet() {
    // A question's message is saved under the request's ID, and once it was resumed
    // under the command that did so.
    for (saved_as, resumed) in [("asked", None), ("resumed", Some("resumed"))] {
        let mut f = fixture();
        let chat = f.chat.clone();
        let question = wait(&mut f, saved_as, None, "What did you find?");
        f.database()
            .execute(
                "INSERT INTO agent_requests
                     (id, discussion_id, agent_id, agent_name, chat_id, question, excluded,
                      approved, question_entry_id, generation, resume_command)
                 VALUES ('asked', 'd', ?1, 'Security', ?2, 'What did you find?', '[]', '[]',
                      'e', 'g', ?3)",
                params![f.security, chat, resumed],
            )
            .unwrap();
        hand_over(&mut f);

        let list = held(&f);
        assert_eq!(list[0].kind, HeldMessageKind::Reply);
        assert!(list[0].cannot_send.is_some());
        assert!(matches!(
            f.workspace
                .release_held_chat_input("release", &chat, &question, None),
            Err(Error::Chat(_))
        ));
        f.workspace.withdraw_chat_input(&chat, &question).unwrap();
    }
}

#[test]
fn a_backup_keeps_held_messages_held() {
    let mut f = fixture();
    wait(&mut f, "a", None, "publish");
    hand_over(&mut f);
    let backup = f.dir.path().join("backup.sqlite3");
    f.workspace.backup(&backup).unwrap();
    let target = f.dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();

    let restored = Workspace::open(&target).unwrap();

    assert_eq!(restored.chat_held_messages(&f.chat).unwrap().len(), 1);
    assert!(restored.chat_queue(&f.chat).unwrap().is_empty());
    assert!(!restored.chat(&f.chat).unwrap().queue_paused);
}

#[test]
fn a_backup_from_before_held_messages_restores_with_its_queue_paused() {
    let mut f = fixture();
    wait(&mut f, "a", None, "publish");
    let backup = f.dir.path().join("backup.sqlite3");
    f.workspace.backup(&backup).unwrap();
    rusqlite::Connection::open(&backup)
        .unwrap()
        .execute_batch(
            "DROP TABLE chat_held_messages;
             DROP TABLE chat_handovers;
             DROP TABLE chat_handover_briefs;
             DROP TABLE chat_handover_files;
             ALTER TABLE chats DROP COLUMN binding;
             DELETE FROM workspace_migrations
             WHERE id IN ('chats.handover', 'chats.handover-access-history',
                          'chats.handover-approval-notice', 'chats.handover-wait-revision',
                          'chats.handover-account-binding');",
        )
        .unwrap();
    let target = f.dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();

    let restored = Workspace::open(&target).unwrap();

    assert!(restored.chat(&f.chat).unwrap().queue_paused);
    assert_eq!(restored.chat_queue(&f.chat).unwrap().len(), 1);
    assert!(restored.chat_held_messages(&f.chat).unwrap().is_empty());
}

#[test]
fn an_item_that_is_history_is_still_found() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let chat = f.chat.clone();
    let first = f
        .workspace
        .chat_snapshot(&chat, 100)
        .unwrap()
        .items
        .into_iter()
        .find_map(|item| match item {
            ChatItem::Message(message) => Some(message.id),
            _ => None,
        })
        .unwrap();
    hand_over(&mut f);
    assert!(
        f.workspace
            .chat_history_item(&chat, &first)
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_design_send_stays_held_for_its_recipient_and_passes_no_design_authority() {
    let mut f = fixture();
    let chat = f.chat.clone();
    let security = f.security.clone();
    hand_over_to(&mut f, &security, "security-opening");

    let path = f.dir.path().join("checkout.html");
    fs::write(&path, "<h1>Checkout</h1>").unwrap();
    let design = f
        .workspace
        .save_artifact(
            "design",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: Some("checkout.html".into()),
                    role: "page".into(),
                    source: ArtifactSource::Path(path),
                }],
                primary: Some("checkout.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let changes = DesignChanges {
        artifact_id: design.id.clone(),
        version_id: design.current_version_id.clone(),
        words: Some("Improve the total".into()),
        ..DesignChanges::default()
    };
    let post = |f: &mut Fixture, request: &str, changes: &DesignChanges| {
        f.workspace
            .prepare_design_changes(request, &chat, changes)
            .unwrap();
        let text = f
            .workspace
            .design_changes_message(request, changes)
            .unwrap();
        f.workspace
            .save_chat_input(Some(request), &chat, &text)
            .unwrap()
            .id
    };
    let first = post(&mut f, "first-design-ask", &changes);
    let security_participant = recipient(&f, &first).unwrap();
    let scratchpad = f.dir.path().join("scratchpad");
    fs::create_dir(&scratchpad).unwrap();
    f.workspace
        .record_chat_dispatch(&chat, &first, "design-attempt", direct(), None)
        .unwrap();
    f.observe(vec![
        started("source-turn"),
        ChatObservation::SubmissionProcessing {
            attempt_id: "design-attempt".into(),
            turn_id: "source-turn".into(),
        },
    ]);
    let open = |f: &mut Fixture, turn: &str, participant: String| {
        let answer = f
            .workspace
            .design_command(
                DesignCommand::Open {
                    design: design.id.clone(),
                    new: None,
                },
                &AppCaller {
                    chat_id: chat.clone(),
                    turn_id: Some(turn.into()),
                    participant_id: Some(participant),
                    ..AppCaller::default()
                },
                &scratchpad,
                &|| Ok(()),
            )
            .unwrap();
        let DesignAnswer::Open(opened) = answer else {
            panic!("expected a Design");
        };
        opened.may_save
    };
    assert!(open(&mut f, "source-turn", security_participant.clone()));
    f.observe(vec![ended("source-turn")]);

    let waiting = f
        .workspace
        .keep_design_comment(&DesignDraft {
            artifact_id: design.id.clone(),
            version_id: design.current_version_id.clone(),
            discussion_id: None,
            spot: Some(DesignSpot {
                member: "checkout.html".into(),
                locator: FileLocator::Whole,
            }),
            words: "Enlarge the total".into(),
            note: false,
            revision: 0,
        })
        .unwrap();
    let queued = post(
        &mut f,
        "queued-design-send",
        &DesignChanges {
            discussion_ids: vec![waiting.discussion_id.clone()],
            words: None,
            ..changes.clone()
        },
    );
    let link = f
        .workspace
        .artifact_uri(&design.id, &ArtifactPin::Current)
        .unwrap();
    let mention = wait(&mut f, "mention", None, &format!("Read {link}"));

    hand_over(&mut f);
    assert_eq!(
        f.workspace.chat_owner(&chat).unwrap().agent.unwrap().id,
        f.reviewer
    );
    assert!(queue(&f).is_empty());
    let held = held(&f);
    let design_held = held
        .iter()
        .find(|entry| entry.message.id == queued)
        .unwrap();
    assert_eq!(design_held.to.agent_id.as_deref(), Some(security.as_str()));
    assert!(design_held.from_design);
    assert!(design_held.cannot_send.is_some());
    assert!(
        !held
            .iter()
            .find(|entry| entry.message.id == mention)
            .unwrap()
            .from_design
    );
    assert!(
        f.workspace
            .design_requests(&design.id)
            .unwrap()
            .requests
            .iter()
            .any(|request| request.message_id == queued && request.paused)
    );
    assert!(
        f.workspace
            .confirm_chat_queue_edit(&chat, &queued, "edit-design")
            .is_err()
    );
    assert!(
        f.workspace
            .confirm_chat_queue_edit(&chat, &mention, "edit-mention")
            .unwrap()
    );
    assert!(
        f.workspace
            .release_held_chat_input("send-held-design", &chat, &queued, None)
            .is_err()
    );

    // Even a wake of the destination that reports no starting message cannot work on
    // an earlier Design request. This also guards a switch that keeps the same Agent.
    f.observe(vec![ChatObservation::TurnStarted {
        turn_id: "destination-turn".into(),
        native_turn_id: None,
        origin: Some(ChatTurnOrigin {
            by: ChatTurnStarter::Harness,
            sub_agent: None,
        }),
        harness: None,
        native_session_id: None,
    }]);
    assert!(!open(&mut f, "destination-turn", security_participant));

    f.workspace.withdraw_chat_input(&chat, &queued).unwrap();
    assert!(
        f.workspace
            .design_waiting(&design.id)
            .unwrap()
            .iter()
            .any(|comment| comment.discussion_id == waiting.discussion_id
                && comment.sending.is_none())
    );
    let fresh = post(&mut f, "new-design-ask", &changes);
    let next = recipient(&f, &fresh).unwrap();
    assert_eq!(next.split('/').next(), Some(f.reviewer.as_str()));
}
