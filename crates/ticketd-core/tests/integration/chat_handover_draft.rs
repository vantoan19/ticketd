#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! What the person writes for the next Agent: it waits for Continue through a running
//! Turn, a restart, Cancel and another destination, and nothing else sends it.

use ticketd_core::{
    AgentChanges, AgentHarness, BeginHandover, ChatAttachmentContent, ContinueHandover, Error,
    HandoverPhase, HandoverTiming, HandoverTo, OutgoingEnd, RunsWith, Workspace,
};

use crate::chat_handover_continue::{Fixture, acknowledged, ended, fixture, identified, started};

fn file(name: &str) -> ChatAttachmentContent {
    ChatAttachmentContent::from_data_url(name, "data:text/plain;base64,c25hcHNob3Q=", 100).unwrap()
}

fn to_agent(agent: &str) -> HandoverTo {
    HandoverTo {
        agent_id: Some(agent.to_owned()),
        ..HandoverTo::default()
    }
}

fn request(f: &Fixture, id: &str, timing: HandoverTiming) -> BeginHandover {
    BeginHandover {
        cancel_restart: None,
        request_id: id.to_owned(),
        chat_id: f.chat.clone(),
        to: to_agent(&f.reviewer),
        timing,
    }
}

/// A handover begun while a Turn runs.
fn waiting(f: &mut Fixture, id: &str) -> String {
    let request = request(f, id, HandoverTiming::AfterTurn);
    f.workspace.begin_chat_handover(&request).unwrap().id
}

fn running(f: &mut Fixture) {
    f.observe(vec![identified("ordinary"), started("t")]);
}

/// Released, which the host proves.
fn released(f: &mut Fixture, id: &str) {
    f.observe(vec![ended("t")]);
    f.workspace.record_chat_release(id).unwrap();
}

fn draft_names(f: &Fixture, id: &str) -> Vec<String> {
    let draft = f.workspace.chat_handover_draft(id).unwrap();
    draft.files.into_iter().map(|file| file.name).collect()
}

fn write(f: &mut Fixture, id: &str, text: &str) {
    f.workspace.save_chat_handover_draft(id, text).unwrap();
    f.workspace
        .add_chat_handover_draft_files(id, &[file("notes.txt")])
        .unwrap();
}

fn go_on(f: &Fixture, id: &str, request_id: &str) -> ContinueHandover {
    let draft = f.workspace.chat_handover_draft(id).unwrap();
    ContinueHandover {
        handover_id: id.to_owned(),
        request_id: request_id.to_owned(),
        text: draft.text,
        draft_revision: draft.revision,
        seen: f.workspace.chat_handover_review(id).unwrap().parts,
        ..ContinueHandover::default()
    }
}

#[test]
fn a_chat_that_runs_is_handed_off_after_its_turn_never_now() {
    let mut f = fixture();
    running(&mut f);
    assert!(f.workspace.chat_running(&f.chat).unwrap());
    let to = to_agent(&f.reviewer);
    assert_eq!(
        f.workspace.chat_handover_blocker(&f.chat, &to).unwrap(),
        None
    );

    let now = request(&f, "no", HandoverTiming::Now);
    let refused = f.workspace.begin_chat_handover(&now).unwrap_err();
    assert!(refused.to_string().contains("running"), "{refused}");
    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);

    // Stop and review holds first; the Chat host then stops the work.
    let stop = request(&f, "stop", HandoverTiming::Stop);
    let id = f.workspace.begin_chat_handover(&stop).unwrap().id;
    assert_eq!(f.phase(&id), HandoverPhase::Waiting);
    f.workspace.cancel_chat_handover(&id).unwrap();

    let id = waiting(&mut f, "after");
    assert_eq!(f.phase(&id), HandoverPhase::Waiting);

    // The Turn may end between the choice and the request: both timings are fine then.
    f.workspace.cancel_chat_handover(&id).unwrap();
    f.observe(vec![ended("t")]);
    assert!(!f.workspace.chat_running(&f.chat).unwrap());
    waiting(&mut f, "after, already ended");
}

#[test]
fn the_draft_and_its_files_wait_through_a_restart_and_only_continue_sends_them() {
    let mut f = fixture();
    running(&mut f);
    let id = waiting(&mut f, "one");
    write(&mut f, &id, "Check duplicate charges.");
    let saved = f.workspace.chat_handover_draft(&id).unwrap();

    f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();

    assert_eq!(f.workspace.chat_handover_draft(&id).unwrap(), saved);
    assert!(f.workspace.chat_queue(&f.chat).unwrap().is_empty());
    released(&mut f, &id);
    assert!(f.history().is_empty(), "nothing was sent by itself");

    let request = go_on(&f, &id, "continue");
    let claimed = f.workspace.claim_chat_handover(&request).unwrap();
    let message = claimed.message_id.unwrap();
    let sent = f
        .workspace
        .chat_message_attachment_contents(&f.chat, &message)
        .unwrap();
    assert_eq!(sent, [file("notes.txt")]);

    // Given back unsent, the files are still the draft's.
    f.workspace.record_chat_release(&id).unwrap();
    f.workspace.return_chat_handover(&id, "No sign-in").unwrap();
    assert_eq!(draft_names(&f, &id), ["notes.txt"]);
}

#[test]
fn a_window_that_has_not_seen_the_last_save_does_not_send_over_it() {
    let mut f = fixture();
    let id = waiting(&mut f, "one");
    f.workspace.record_chat_release(&id).unwrap();
    f.workspace
        .save_chat_handover_draft(&id, "First words.")
        .unwrap();
    let stale = go_on(&f, &id, "stale");
    f.workspace
        .save_chat_handover_draft(&id, "Better words.")
        .unwrap();

    let refused = f.workspace.claim_chat_handover(&stale);

    assert!(
        matches!(&refused, Err(Error::HandoverChanged { changed }) if changed == &["draft"]),
        "{refused:?}"
    );
    let draft = f.workspace.chat_handover_draft(&id).unwrap();
    assert_eq!(draft.text, "Better words.");
}

#[test]
fn cancel_keeps_the_draft_for_the_next_handoff_and_acceptance_does_not() {
    let mut f = fixture();
    let id = waiting(&mut f, "one");
    write(&mut f, &id, "Check duplicate charges.");
    f.workspace.cancel_chat_handover(&id).unwrap();

    let next = waiting(&mut f, "two");

    let draft = f.workspace.chat_handover_draft(&next).unwrap();
    assert_eq!(draft.text, "Check duplicate charges.");
    assert_eq!(draft_names(&f, &next), ["notes.txt"]);
    let notes = draft.files[0].id.clone();
    f.workspace
        .remove_chat_handover_draft_file(&next, &notes)
        .unwrap();
    assert_eq!(draft_names(&f, &next), [""; 0]);
    f.workspace
        .add_chat_handover_draft_files(&next, &[file("notes.txt")])
        .unwrap();

    f.workspace.record_chat_release(&next).unwrap();
    let request = go_on(&f, &next, "continue");
    let message = f
        .workspace
        .claim_chat_handover(&request)
        .unwrap()
        .message_id;
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message.unwrap(),
            "opening",
            ticketd_core::ChatDispatch::Direct(ticketd_core::ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![crate::chat_handover_continue::acknowledged("opening")]);
    assert_eq!(f.phase(&next), HandoverPhase::Accepted);

    let after = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "three".to_owned(),
            chat_id: f.chat.clone(),
            to: to_agent(&f.security),
            timing: HandoverTiming::AfterTurn,
        })
        .unwrap();
    let draft = f.workspace.chat_handover_draft(&after.id).unwrap();
    assert_eq!((draft.text.as_str(), draft.files.len()), ("", 0));
}

#[test]
fn a_restored_backup_keeps_the_draft_for_the_next_handoff_and_an_export_leaves_it_out() {
    let mut f = fixture();
    let id = waiting(&mut f, "one");
    write(&mut f, &id, "zz-draft-words");
    let backup = f.dir.path().join("backup.sqlite3");
    f.workspace.backup(&backup).unwrap();
    assert!(
        !f.workspace
            .export()
            .unwrap()
            .to_string()
            .contains("zz-draft-words")
    );

    let target = f.dir.path().join("restored.sqlite3");
    Workspace::restore(&target, &backup).unwrap();
    f.workspace = Workspace::open(&target).unwrap();

    let next = waiting(&mut f, "two");
    let draft = f.workspace.chat_handover_draft(&next).unwrap();
    assert_eq!(draft.text, "zz-draft-words");
    assert_eq!(draft_names(&f, &next), ["notes.txt"]);
}

#[test]
fn another_destination_keeps_the_draft_and_needs_a_new_review() {
    let mut f = fixture();
    running(&mut f);
    let id = waiting(&mut f, "one");
    write(&mut f, &id, "Check duplicate charges.");
    let to = to_agent(&f.security);

    let changed = f
        .workspace
        .change_chat_handover_destination(&id, "to security", &to)
        .unwrap();

    assert_eq!(changed.to.agent_name.as_deref(), Some("Security"));
    assert_eq!(changed.phase, HandoverPhase::Waiting);
    assert_eq!(draft_names(&f, &id), ["notes.txt"]);
    assert_eq!(
        f.workspace
            .change_chat_handover_destination(&id, "to security", &to)
            .unwrap(),
        changed
    );
    assert!(matches!(
        f.workspace
            .change_chat_handover_destination(&id, "to security", &to_agent(&f.reviewer)),
        Err(Error::RequestConflict(_))
    ));

    released(&mut f, &id);
    let read = go_on(&f, &id, "continue");
    f.workspace
        .change_chat_handover_destination(&id, "back", &to_agent(&f.reviewer))
        .unwrap();
    let refused = f.workspace.claim_chat_handover(&read);
    assert!(
        matches!(&refused, Err(Error::HandoverChanged { changed }) if changed.iter().any(|part| part == "destination")),
        "{refused:?}"
    );

    let fresh = go_on(&f, &id, "continue again");
    f.workspace.claim_chat_handover(&fresh).unwrap();
    assert!(
        f.workspace
            .change_chat_handover_destination(&id, "late", &to)
            .is_err()
    );
}

#[test]
fn where_an_agent_works_another_destination_cannot_be_a_harness_alone() {
    let mut f = fixture();
    f.sent();
    f.observe(vec![
        acknowledged("opening"),
        started("reviewer's"),
        ended("reviewer's"),
    ]);
    let security = to_agent(&f.security);
    let id = f
        .workspace
        .begin_chat_handover(&BeginHandover {
            cancel_restart: None,
            request_id: "to security".to_owned(),
            chat_id: f.chat.clone(),
            to: security,
            timing: HandoverTiming::Now,
        })
        .unwrap()
        .id;
    let harness = HandoverTo {
        harness: Some("codex".to_owned()),
        ..HandoverTo::default()
    };

    let refused = f
        .workspace
        .change_chat_handover_destination(&id, "harness alone", &harness);

    assert!(
        matches!(&refused, Err(Error::Chat(message)) if message.contains("leave them out")),
        "{refused:?}"
    );
}

#[test]
fn a_changed_destination_keeps_track_of_who_chose_the_harness() {
    let picked = |agent: &str| HandoverTo {
        harness: Some("claude-code".to_owned()),
        ..to_agent(agent)
    };
    for (pick_first, pick_after) in [(true, false), (false, true)] {
        let mut f = fixture();
        let choose = |agent: &str, pick: bool| if pick { picked(agent) } else { to_agent(agent) };
        let id = f
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id: "one".to_owned(),
                chat_id: f.chat.clone(),
                to: choose(&f.security, pick_first),
                timing: HandoverTiming::Now,
            })
            .unwrap()
            .id;
        f.workspace
            .change_chat_handover_destination(&id, "other", &choose(&f.reviewer, pick_after))
            .unwrap();

        let reviewer = f.reviewer.clone();
        f.workspace
            .update_agent(
                &reviewer,
                AgentChanges {
                    runs_with: Some(RunsWith {
                        harness: AgentHarness::Codex,
                        model: None,
                    }),
                    ..AgentChanges::default()
                },
            )
            .unwrap();

        assert_eq!(
            f.workspace.chat_handover_review(&id).is_ok(),
            pick_after,
            "picked before: {pick_first}, after: {pick_after}"
        );
    }
}

#[test]
fn setting_a_handoff_aside_lets_its_draft_files_go() {
    use ticketd_core::{ChatDispatch, ChatObservation, ChatSubmissionIntent};

    let mut f = fixture();
    let id = f.begin();
    write(&mut f, &id, "Check duplicate charges.");
    let read = go_on(&f, &id, "continue");
    let message = f.workspace.claim_chat_handover(&read).unwrap().message_id;
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message.unwrap(),
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![ChatObservation::SubmissionUncertain {
        attempt_id: "opening".into(),
        detail: None,
    }]);
    f.workspace.set_aside_chat_handover(&id).unwrap();
    assert_eq!(draft_names(&f, &id), ["notes.txt"], "not before it ends");

    f.workspace.record_chat_release(&id).unwrap();
    let ended = f.workspace.finish_set_aside_chat_handover(&id).unwrap();

    assert_eq!(ended.phase, HandoverPhase::SetAside);
    assert!(draft_names(&f, &id).is_empty());
}

#[test]
fn the_review_says_how_the_outgoing_side_ended() {
    use ticketd_core::{ChatObservation, ChatTurnState};

    let mut f = fixture();
    assert_eq!(f.workspace.chat_outgoing_end(&f.chat).unwrap(), None);
    for (turn, state, problem, end) in [
        ("a", ChatTurnState::Completed, None, OutgoingEnd::Finished),
        ("b", ChatTurnState::Interrupted, None, OutgoingEnd::Stopped),
        (
            "c",
            ChatTurnState::Failed,
            Some("other"),
            OutgoingEnd::Failed,
        ),
        (
            "d",
            ChatTurnState::Failed,
            Some("quota_exhausted"),
            OutgoingEnd::Limit,
        ),
        ("e", ChatTurnState::Unknown, None, OutgoingEnd::Lost),
    ] {
        f.observe(vec![started(turn)]);
        assert_eq!(f.workspace.chat_outgoing_end(&f.chat).unwrap(), None);
        f.observe(vec![ChatObservation::TurnEnded {
            turn_id: turn.into(),
            state,
            detail: None,
            problem: problem.map(str::to_owned),
            problem_resets_at: None,
            ending: None,
        }]);
        assert_eq!(f.workspace.chat_outgoing_end(&f.chat).unwrap(), Some(end));
    }
}
