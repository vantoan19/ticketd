#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Sending is the approval: the message is saved with the hold, goes once by itself,
//! and waits for the person only for a reason saved on the row.

use ticketd_core::{
    BeginHandover, BriefEdit, ChatAttachmentContent, ChatDispatch, ChatObservation,
    ChatSubmissionIntent, ChatTurnState, DocumentPatch, Error, HandoverGroup, HandoverPhase,
    HandoverTiming, HandoverTo, HandoverWait, OutgoingEnd, SendHandover, Workspace, WriteRequest,
};

use crate::chat_handover_continue::{Fixture, acknowledged, ended, fixture, identified, started};

const WORDS: &str = "Check duplicate charges.";

fn file(name: &str) -> ChatAttachmentContent {
    ChatAttachmentContent::from_data_url(name, "data:text/plain;base64,c25hcHNob3Q=", 100).unwrap()
}

fn to_agent(agent: &str) -> HandoverTo {
    HandoverTo {
        agent_id: Some(agent.to_owned()),
        ..HandoverTo::default()
    }
}

fn message(f: &Fixture, request: &str) -> SendHandover {
    SendHandover {
        begin: BeginHandover {
            cancel_restart: None,
            request_id: request.to_owned(),
            chat_id: f.chat.clone(),
            to: to_agent(&f.reviewer),
            timing: HandoverTiming::AfterTurn,
        },
        text: WORDS.to_owned(),
        files: vec![file("notes.txt")],
        links: Vec::new(),
        left_out: Vec::new(),
        edits: Vec::new(),
        account: None,
        desktop_access: Default::default(),
    }
}

fn send(f: &mut Fixture, request: &str) -> String {
    let message = message(f, request);
    f.workspace.send_chat_handover(&message).unwrap().id
}

fn running(f: &mut Fixture) {
    f.observe(vec![identified("ordinary"), started("t")]);
}

/// Released, which the host proves.
fn released(f: &mut Fixture, id: &str) {
    f.observe(vec![ended("t")]);
    f.workspace.record_chat_release(id).unwrap();
}

fn waits(f: &Fixture, id: &str) -> Option<HandoverWait> {
    f.workspace.chat_handover(id).unwrap().waits
}

/// Starts the waiting revision read by this caller.
fn start_reviewed(workspace: &mut Workspace, id: &str) -> ticketd_core::ChatHandover {
    let shown = workspace.chat_handover(id).unwrap();
    workspace
        .start_chat_handover_with_access(id, shown.wait_revision.as_deref(), Default::default())
        .unwrap()
}

/// Claims what the host would, under `request`, and returns the message.
fn claim(f: &mut Fixture, id: &str, request: &str) -> String {
    let mut claim = f.workspace.chat_handover_to_claim(id).unwrap().unwrap();
    claim.request_id = request.to_owned();
    f.workspace
        .claim_chat_handover(&claim)
        .unwrap()
        .message_id
        .unwrap()
}

fn queued(f: &mut Fixture, request: &str, text: &str) -> String {
    let chat = f.chat.clone();
    f.workspace
        .prepare_chat_input(request, &chat, None, &[])
        .unwrap();
    f.workspace
        .save_chat_input(Some(request), &chat, text)
        .unwrap()
        .id
}

fn names(f: &Fixture, id: &str) -> Vec<String> {
    let files = f.workspace.chat_handover_files(id).unwrap();
    files.into_iter().map(|file| file.name).collect()
}

#[test]
fn a_running_chat_is_handed_off_after_its_turn_never_now() {
    let mut f = fixture();
    running(&mut f);

    let mut now = message(&f, "now");
    now.begin.timing = HandoverTiming::Now;
    let refused = f.workspace.send_chat_handover(&now).unwrap_err();
    assert!(refused.to_string().contains("running"), "{refused}");
    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);

    let id = send(&mut f, "after");
    assert_eq!(f.phase(&id), HandoverPhase::Waiting);
    assert_eq!(waits(&f, &id), None);
}

#[test]
fn a_send_saves_everything_once_and_a_refused_one_saves_nothing() {
    let mut f = fixture();
    running(&mut f);
    for text in ["/compact", "!rm -rf build"] {
        let mut command = message(&f, "command");
        command.text = text.to_owned();
        assert!(f.workspace.send_chat_handover(&command).is_err(), "{text}");
    }
    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);

    let sent = message(&f, "one");
    let saved = f.workspace.send_chat_handover(&sent).unwrap();
    assert_eq!(saved.draft, WORDS);
    assert_eq!(names(&f, &saved.id), ["notes.txt"]);
    assert_eq!(f.workspace.send_chat_handover(&sent).unwrap().id, saved.id);
    let mut other = sent.clone();
    other.text = "Something else.".to_owned();
    assert!(matches!(
        f.workspace.send_chat_handover(&other),
        Err(Error::RequestConflict(_))
    ));
    assert!(f.workspace.chat_queue(&f.chat).unwrap().is_empty());
}

#[test]
fn a_preview_writes_nothing_and_reads_like_the_review() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let to = to_agent(&f.reviewer);

    let preview = f
        .workspace
        .preview_chat_handover(&f.chat, &to, &[], WORDS, &[])
        .unwrap();

    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);
    assert!(f.workspace.chat_queue(&f.chat).unwrap().is_empty());
    let id = send(&mut f, "one");
    let review = f.workspace.chat_handover_review(&id).unwrap();
    let read = |sections: &[ticketd_core::HandoverSection]| -> Vec<(String, String)> {
        sections
            .iter()
            .map(|section| (section.title.clone(), section.body.clone()))
            .collect()
    };
    assert_eq!(read(&preview.review.sections), read(&review.sections));
}

#[test]
fn a_message_goes_by_itself_once_and_what_was_sent_can_be_read_again() {
    let mut f = fixture();
    running(&mut f);
    let id = send(&mut f, "one");
    released(&mut f, &id);
    assert_eq!(waits(&f, &id), None);
    assert!(f.workspace.chat_handover_sent(&id).unwrap().is_empty());

    let message = claim(&mut f, &id, "claim");

    assert_eq!(f.phase(&id), HandoverPhase::Starting);
    assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());
    let files = f
        .workspace
        .chat_message_attachment_contents(&f.chat, &message)
        .unwrap();
    assert_eq!(files, [file("notes.txt")]);
    let listed = f.workspace.chat_handover_sent(&id).unwrap();
    assert!(
        listed
            .iter()
            .any(|part| part.group == HandoverGroup::Always),
        "{listed:?}"
    );

    // Given back unsent, the files are still the handoff's.
    f.workspace.record_chat_release(&id).unwrap();
    f.workspace
        .return_chat_handover(&id, HandoverWait::Refused, Some("No room."))
        .unwrap();
    assert_eq!(waits(&f, &id), Some(HandoverWait::Refused));
    assert_eq!(names(&f, &id), ["notes.txt"]);
}

#[test]
fn a_changed_workflow_guide_holds_the_first_message_until_start() {
    let mut f = fixture();
    f.workspace
        .write(Some("guide"), WriteRequest::CreateWorkflowGuide)
        .unwrap();
    let guide = f.workspace.active_workflow_guide().unwrap().unwrap();
    // Until the first submission, the Chat follows the current guide choice.
    let id = send(&mut f, "sent");
    f.workspace
        .change_document(
            &guide.id,
            DocumentPatch {
                body: Some("Record which retry was checked.".into()),
                ..DocumentPatch::default()
            },
        )
        .unwrap();
    f.workspace.record_chat_release(&id).unwrap();

    let mut automatic = f.workspace.chat_handover_to_claim(&id).unwrap().unwrap();
    automatic.request_id = "automatic".into();
    let Error::HandoverWaits { why, message } =
        f.workspace.claim_chat_handover(&automatic).unwrap_err()
    else {
        panic!("the changed guide must hold the handoff");
    };
    assert_eq!(why, HandoverWait::Changed);
    assert_eq!(message, "The workflow guide changed since you sent this.");
    f.workspace
        .hold_chat_handover(&id, why, Some(&message))
        .unwrap();
    let waiting = f.workspace.chat_handover(&id).unwrap();
    assert_eq!(waiting.refusal.as_deref(), Some(message.as_str()));
    assert!(waiting.message_id.is_none());
    assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());

    start_reviewed(&mut f.workspace, &id);
    claim(&mut f, &id, "manual");

    let shared = f.workspace.chat_handover_sent(&id).unwrap();
    assert!(shared.iter().any(|section| {
        section.label.starts_with("Workflow guide:")
            && section.text.contains("Record which retry was checked.")
    }));
}

#[test]
fn an_end_that_went_wrong_waits_for_the_person_and_one_click_clears_it() {
    use ChatTurnState::{Failed, Interrupted, Unknown};

    for (state, problem, ending, why) in [
        (Failed, Some("other"), Some("failed"), HandoverWait::Failed),
        (
            Failed,
            Some("quota_exhausted"),
            Some("failed"),
            HandoverWait::Limit,
        ),
        (Unknown, None, Some("contact_lost"), HandoverWait::Failed),
        // A legacy interruption may have no saved Stop mark.
        (Interrupted, None, None, HandoverWait::Stopped),
        (
            Interrupted,
            None,
            Some("stopped_by_ticketd:quit"),
            HandoverWait::Reopened,
        ),
        (
            Unknown,
            None,
            Some("stopped_by_ticketd:quit"),
            HandoverWait::Reopened,
        ),
    ] {
        let mut f = fixture();
        running(&mut f);
        let id = send(&mut f, "one");
        f.observe(vec![ChatObservation::TurnEnded {
            turn_id: "t".into(),
            state,
            detail: None,
            problem: problem.map(str::to_owned),
            problem_resets_at: None,
            ending: ending.map(str::to_owned),
        }]);
        f.workspace.record_chat_release(&id).unwrap();
        assert_eq!(waits(&f, &id), Some(why));
        assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());

        f.workspace.start_chat_handover(&id).unwrap();
        f.workspace.start_chat_handover(&id).unwrap();

        assert_eq!(waits(&f, &id), None);
        claim(&mut f, &id, "claim");
        f.workspace.start_chat_handover(&id).unwrap();
        assert_eq!(f.phase(&id), HandoverPhase::Starting);
    }
}

#[test]
fn a_stop_holds_the_message_until_the_person_starts_it() {
    let mut f = fixture();
    running(&mut f);
    let id = send(&mut f, "one");
    f.workspace
        .hold_chat_handover(&id, HandoverWait::Stopped, None)
        .unwrap();
    // A Stop says more than anything that follows it.
    f.workspace
        .hold_chat_handover(&id, HandoverWait::Failed, None)
        .unwrap();
    released(&mut f, &id);

    assert_eq!(waits(&f, &id), Some(HandoverWait::Stopped));
    assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());
    f.workspace.start_chat_handover(&id).unwrap();
    claim(&mut f, &id, "claim");
}

#[test]
fn taking_over_now_stops_waiting_for_the_turn() {
    let mut f = fixture();
    running(&mut f);
    let id = send(&mut f, "one");

    let handover = f.workspace.take_over_chat_now(&id).unwrap();

    assert_eq!(handover.timing, HandoverTiming::Stop);
    assert_eq!(handover.waits, None);
    assert_eq!(handover.phase, HandoverPhase::Waiting);
}

#[test]
fn a_message_left_when_ticketd_closed_needs_a_click() {
    let mut f = fixture();
    running(&mut f);
    let id = send(&mut f, "one");

    f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    f.workspace.reopen_chat_handovers().unwrap();

    assert_eq!(waits(&f, &id), Some(HandoverWait::Reopened));
    released(&mut f, &id);
    assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());
    assert!(f.history().is_empty(), "nothing was sent by itself");
}

#[test]
fn a_message_taken_back_returns_as_it_was_and_not_once_it_was_sent() {
    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    let to = to_agent(&f.reviewer);
    let preview = f
        .workspace
        .preview_chat_handover(&f.chat, &to, &[], WORDS, &[])
        .unwrap();
    let excerpt = preview.brief.sections[0].id.clone();
    let mut sent = message(&f, "one");
    sent.edits = vec![BriefEdit::Text {
        id: excerpt,
        text: "Narrowed goal".into(),
    }];
    let id = f.workspace.send_chat_handover(&sent).unwrap().id;

    let taken = f.workspace.take_back_chat_handover(&id).unwrap();

    assert_eq!(taken.text, WORDS);
    assert_eq!(taken.files, [file("notes.txt")]);
    assert_eq!(taken.edits, sent.edits);
    assert_eq!(taken.to.agent_id, to.agent_id);
    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);

    let id = send(&mut f, "two");
    f.workspace.record_chat_release(&id).unwrap();
    claim(&mut f, &id, "claim");
    assert!(f.workspace.take_back_chat_handover(&id).is_err());
    assert_eq!(f.phase(&id), HandoverPhase::Starting);
}

#[test]
fn messages_written_after_sending_follow_the_opening_in_order() {
    let mut f = fixture();
    running(&mut f);
    let id = send(&mut f, "one");
    let first = queued(&mut f, "first", "Then the totals.");
    let second = queued(&mut f, "second", "Then the logs.");
    assert_eq!(
        f.workspace.chat_handover_behind(&id).unwrap(),
        [first.clone(), second.clone()]
    );
    released(&mut f, &id);

    let opening = claim(&mut f, &id, "claim");

    let place = |f: &Fixture, message: &str| -> i64 {
        f.database()
            .query_row(
                "SELECT position FROM chat_messages WHERE id = ?1",
                [message],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert!(place(&f, &opening) < place(&f, &first));
    assert!(place(&f, &first) < place(&f, &second));
}

#[test]
fn a_restored_backup_and_an_export_leave_the_message_out() {
    let mut f = fixture();
    let mut sent = message(&f, "one");
    sent.text = "zz-draft-words".to_owned();
    f.workspace.send_chat_handover(&sent).unwrap();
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

    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);
    assert!(f.workspace.chat_queue(&f.chat).unwrap().is_empty());
}

#[test]
fn setting_a_handoff_aside_lets_its_files_go() {
    let mut f = fixture();
    let id = send(&mut f, "one");
    f.workspace.record_chat_release(&id).unwrap();
    let message = claim(&mut f, &id, "claim");
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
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
    assert_eq!(names(&f, &id), ["notes.txt"], "not before it ends");

    f.workspace.record_chat_release(&id).unwrap();
    let ended = f.workspace.finish_set_aside_chat_handover(&id).unwrap();

    assert_eq!(ended.phase, HandoverPhase::SetAside);
    assert!(names(&f, &id).is_empty());
}

#[test]
fn an_accepted_message_keeps_no_files_of_its_own() {
    let mut f = fixture();
    let id = send(&mut f, "one");
    f.workspace.record_chat_release(&id).unwrap();
    let message = claim(&mut f, &id, "claim");
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![acknowledged("opening")]);

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    assert!(names(&f, &id).is_empty());
}

#[test]
fn the_review_says_how_the_outgoing_side_ended() {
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

#[test]
fn a_repeated_send_compares_the_original_choices_after_take_over_and_claim() {
    use ticketd_core::{
        AgentChanges, AgentHarness, ChatStartPicks, CodexAccount, NewChat, RunsWith,
    };

    let mut f = fixture();
    let account = CodexAccount {
        id: uuid::Uuid::new_v4(),
        name: "Work".into(),
        recovery: None,
    };
    f.chat = f
        .workspace
        .create_chat_for_first_message(
            "new",
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: f.dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: vec![],
            },
            ChatStartPicks {
                codex_account: Some(&account),
                ..ChatStartPicks::default()
            },
            "Review the checkout.",
            &[],
        )
        .unwrap()
        .id;
    f.workspace
        .update_agent(
            &f.reviewer,
            AgentChanges {
                runs_with: Some(RunsWith {
                    harness: AgentHarness::Codex,
                    model: Some("review-model".into()),
                }),
                ..AgentChanges::default()
            },
        )
        .unwrap();
    running(&mut f);
    let sent = message(&f, "one");
    let id = f.workspace.send_chat_handover(&sent).unwrap().id;
    f.workspace.take_over_chat_now(&id).unwrap();
    assert_eq!(f.workspace.send_chat_handover(&sent).unwrap().id, id);

    released(&mut f, &id);
    let opening = claim(&mut f, &id, "opening");
    let claimed = f.workspace.chat_handover(&id).unwrap();
    assert_eq!(claimed.to.model.as_deref(), Some("review-model"));
    assert_eq!(claimed.to.account_id, Some(account.id.to_string()));
    assert_eq!(
        f.workspace.send_chat_handover(&sent).unwrap().message_id,
        Some(opening),
    );

    let mut changed = sent;
    changed.begin.to.model = Some("review-model".into());
    assert!(matches!(
        f.workspace.send_chat_handover(&changed),
        Err(Error::RequestConflict(_))
    ));
}

#[test]
fn the_access_list_keeps_records_and_desktop_metadata_as_they_were_at_send() {
    use ticketd_core::{
        ChatLink, ChatLinkKind, HandoverDesktopAccess, HandoverTerminal,
        terminal_ipc::TerminalOwner,
    };

    let mut f = fixture();
    let plan = f.workspace.create_plan("Retry rollout").unwrap();
    let linked = ChatLink {
        kind: ChatLinkKind::Plan,
        id: plan.id.clone(),
    };
    f.workspace
        .set_chat_link(&f.chat, linked.clone(), true)
        .unwrap();
    let observed = HandoverDesktopAccess {
        terminal_observations: Some(vec![(
            TerminalOwner::Plan {
                id: plan.id.clone(),
            },
            HandoverTerminal {
                id: "terminal".to_owned(),
                title: "Planning terminal".to_owned(),
                shell_name: "sh".to_owned(),
                running: true,
            },
        )]),
        ..HandoverDesktopAccess::default()
    };
    let mut sent = message(&f, "one");
    sent.desktop_access = observed.clone();
    let id = f.workspace.send_chat_handover(&sent).unwrap().id;
    f.workspace.set_chat_link(&f.chat, linked, false).unwrap();

    let reopened = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    let (_, snapshot) = reopened.chat_handover_sent_details(&id).unwrap();
    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot.records.len(), 1);
    assert_eq!(snapshot.records[0].id, plan.id);
    assert_eq!(
        snapshot.desktop.terminals.unwrap()[0].title,
        "Planning terminal"
    );
    assert!(reopened.chat_linked_records(&f.chat).unwrap().is_empty());

    f.workspace
        .hold_chat_handover(&id, HandoverWait::Stopped, None)
        .unwrap();
    let unavailable = f.workspace.start_chat_handover(&id).unwrap();
    assert_eq!(unavailable.waits, Some(HandoverWait::Changed));
    assert!(
        unavailable
            .refusal
            .unwrap()
            .contains("Terminal access could not be checked")
    );

    // The Plan terminal still exists. The Chat loses access when its link is removed.
    let waiting = f
        .workspace
        .start_chat_handover_with_access(
            &id,
            unavailable.wait_revision.as_deref(),
            observed.clone(),
        )
        .unwrap();
    assert_eq!(waiting.waits, Some(HandoverWait::Changed));
    let notice = waiting.refusal.as_deref().unwrap();
    assert!(
        notice.contains("linked records") && notice.contains("terminal access"),
        "{notice}"
    );
    let (_, snapshot) = reopened.chat_handover_sent_details(&id).unwrap();
    assert_eq!(snapshot.unwrap().records[0].id, plan.id);

    let started = f
        .workspace
        .start_chat_handover_with_access(&id, waiting.wait_revision.as_deref(), observed)
        .unwrap();
    assert!(started.waits.is_none(), "{started:?}");
    let (_, snapshot) = reopened.chat_handover_sent_details(&id).unwrap();
    let snapshot = snapshot.unwrap();
    assert!(snapshot.records.is_empty());
    assert!(snapshot.desktop.terminals.unwrap().is_empty());
}

#[test]
fn planning_handoffs_include_only_the_persons_words_from_planning_prompts() {
    const PRIVATE: &str = "Synthetic private helper preferences";
    for authored in [None, Some("Arrange a checkout review.")] {
        let mut f = fixture();
        let db = rusqlite::Connection::open(f.dir.path().join("workspace.sqlite3")).unwrap();
        db.execute(
            "INSERT INTO today_planning_chats (chat_id, day, helper) VALUES (?1, '2999-01-01', ?2)",
            rusqlite::params![
                f.chat,
                serde_json::json!({ "kind": "agent", "id": f.security }).to_string()
            ],
        )
        .unwrap();
        let plan = match authored {
            Some(words) => f
                .workspace
                .begin_planning_message(&f.chat, words, true)
                .unwrap(),
            None => f.workspace.begin_planning_turn(&f.chat).unwrap(),
        };
        let prompt = format!(
            "Planning instructions. {}\nSaved helper. {PRIVATE}",
            authored.unwrap_or("")
        );
        let input = f
            .workspace
            .save_planning_prompt(&f.chat, &plan, &prompt)
            .unwrap();
        f.workspace
            .record_chat_submission(
                &f.chat,
                &input.id,
                "planning-attempt",
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        f.observe(vec![
            identified("planning-program"),
            started("t"),
            ChatObservation::SubmissionProcessing {
                attempt_id: "planning-attempt".into(),
                turn_id: "t".into(),
            },
        ]);

        let preview = f
            .workspace
            .preview_chat_handover(&f.chat, &to_agent(&f.reviewer), &[], WORDS, &[])
            .unwrap();
        let offered = preview
            .brief
            .sections
            .iter()
            .map(|part| part.body.as_str())
            .collect::<Vec<_>>();
        assert!(
            offered.iter().all(|text| !text.contains(PRIVATE)),
            "{offered:?}"
        );
        if let Some(words) = authored {
            assert!(offered.contains(&words), "{offered:?}");
        } else {
            assert!(
                offered
                    .iter()
                    .all(|text| !text.contains("Planning instructions.")),
                "{offered:?}"
            );
        }

        let id = send(&mut f, "one");
        f.workspace.finish_planning_turn(&plan, "finished").unwrap();
        released(&mut f, &id);
        claim(&mut f, &id, "open");
        let sent = f.workspace.chat_handover_sent(&id).unwrap();
        assert!(
            sent.iter().all(|part| !part.text.contains(PRIVATE)),
            "{sent:?}"
        );
        if let Some(words) = authored {
            assert!(sent.iter().any(|part| part.text == words), "{sent:?}");
        } else {
            assert!(
                sent.iter()
                    .all(|part| !part.text.contains("Planning instructions.")),
                "{sent:?}"
            );
        }
    }
}

#[test]
fn handoff_links_and_prior_omissions_change_only_on_the_first_successful_send() {
    use ticketd_core::{ChatLink, ChatLinkKind, HandoverTerminal, terminal_ipc::TerminalOwner};

    let mut f = fixture();
    let old = f.workspace.create_plan("Private rollout").unwrap();
    let new = f.workspace.create_plan("Payment retries").unwrap();
    let old_link = ChatLink {
        kind: ChatLinkKind::Plan,
        id: old.id.clone(),
    };
    let new_link = ChatLink {
        kind: ChatLinkKind::Plan,
        id: new.id.clone(),
    };
    f.workspace
        .set_chat_link(&f.chat, old_link.clone(), true)
        .unwrap();

    let mut first = message(&f, "earlier");
    let reviewed = f
        .workspace
        .preview_chat_handover(&f.chat, &first.begin.to, &[], WORDS, &[])
        .unwrap();
    let omitted = reviewed
        .review
        .sections
        .iter()
        .find(|part| part.removable && part.body.contains(&old.name))
        .unwrap()
        .id
        .clone();
    first.left_out.push(omitted.clone());
    let earlier = f.workspace.send_chat_handover(&first).unwrap().id;
    f.workspace.record_chat_release(&earlier).unwrap();
    let opening = claim(&mut f, &earlier, "claim-earlier");
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &opening,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    f.observe(vec![acknowledged("opening")]);
    assert_eq!(f.phase(&earlier), HandoverPhase::Accepted);

    let mut send = message(&f, "next");
    send.begin.to = to_agent(&f.security);
    send.links = vec![new_link.clone(), old_link];
    let terminal = |id: &str| HandoverTerminal {
        id: id.into(),
        title: id.into(),
        shell_name: "sh".into(),
        running: true,
    };
    send.desktop_access.terminal_observations = Some(vec![
        (
            TerminalOwner::Plan { id: new.id.clone() },
            terminal("retry"),
        ),
        (
            TerminalOwner::Plan {
                id: "another-plan".into(),
            },
            terminal("unlinked"),
        ),
    ]);
    let preview = f
        .workspace
        .preview_chat_handover(
            &f.chat,
            &send.begin.to,
            &send.edits,
            &send.text,
            &send.links,
        )
        .unwrap();
    assert!(
        preview
            .review
            .sections
            .iter()
            .any(|part| part.body.contains(&new.name))
    );
    assert!(
        preview
            .review
            .sections
            .iter()
            .any(|part| part.id == omitted)
    );
    assert!(
        preview
            .access
            .records
            .iter()
            .any(|record| record.id == new.id)
    );

    let linked = |f: &Fixture| {
        f.workspace
            .chat_linked_records(&f.chat)
            .unwrap()
            .into_iter()
            .map(|record| record.id)
            .collect::<Vec<_>>()
    };
    let prior_omissions = |f: &Fixture| f.workspace.chat_handover(&earlier).unwrap().left_out;
    assert_eq!(linked(&f), [old.id.as_str()]);
    assert_eq!(prior_omissions(&f), [omitted.as_str()]);

    // This refusal is checked after the prospective links have been added.
    let required = preview
        .review
        .sections
        .iter()
        .find(|part| !part.removable)
        .unwrap();
    send.left_out.push(required.id.clone());
    let refused = f.workspace.send_chat_handover(&send).unwrap_err();
    assert!(
        refused.to_string().contains("cannot be left out"),
        "{refused}"
    );
    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);
    assert_eq!(linked(&f), [old.id.as_str()]);
    assert_eq!(prior_omissions(&f), [omitted.as_str()]);

    send.left_out.clear();
    let saved = f.workspace.send_chat_handover(&send).unwrap().id;
    assert!(linked(&f).contains(&new.id));
    assert!(prior_omissions(&f).is_empty());
    let (_, access) = f.workspace.chat_handover_sent_details(&saved).unwrap();
    let access = access.unwrap();
    assert_eq!(access.records, preview.access.records);
    assert_eq!(
        access
            .desktop
            .terminals
            .unwrap()
            .into_iter()
            .map(|terminal| terminal.id)
            .collect::<Vec<_>>(),
        ["retry"]
    );

    f.workspace
        .set_chat_link(&f.chat, new_link.clone(), false)
        .unwrap();
    assert_eq!(f.workspace.send_chat_handover(&send).unwrap().id, saved);
    assert!(!linked(&f).contains(&new.id), "a retry never relinks");
    send.links.clear();
    assert!(matches!(
        f.workspace.send_chat_handover(&send),
        Err(Error::RequestConflict(_))
    ));
    first.links.push(new_link);
    assert!(matches!(
        f.workspace.send_chat_handover(&first),
        Err(Error::RequestConflict(_))
    ));
}

#[test]
fn a_link_change_waits_for_start_and_the_outgoing_answer_still_goes_with_it() {
    use ticketd_core::{Addressing, ChatLink, ChatLinkKind, ChatOwner};

    for added in [true, false] {
        let mut f = fixture();
        let plan = f.workspace.create_plan("ROLLOUT-PLAN").unwrap();
        let link = ChatLink {
            kind: ChatLinkKind::Plan,
            id: plan.id,
        };
        if !added {
            f.workspace
                .set_chat_link(&f.chat, link.clone(), true)
                .unwrap();
        }
        let source = queued(&mut f, "source", "Investigate the charge.");
        f.workspace
            .record_chat_submission(
                &f.chat,
                &source,
                "source-attempt",
                ChatSubmissionIntent::NewTurn,
            )
            .unwrap();
        running(&mut f);
        f.observe(vec![ChatObservation::SubmissionProcessing {
            attempt_id: "source-attempt".into(),
            turn_id: "t".into(),
        }]);
        let id = send(&mut f, "sent");
        f.workspace.set_chat_link(&f.chat, link, added).unwrap();
        f.observe(vec![ChatObservation::AssistantText {
            message_id: "final-answer".into(),
            turn_id: Some("t".into()),
            owner: ChatOwner::Main,
            text: "FINAL-ANSWER".into(),
            complete: true,
        }]);
        released(&mut f, &id);
        let mut automatic = f.workspace.chat_handover_to_claim(&id).unwrap().unwrap();
        automatic.request_id = "automatic".into();
        let Error::HandoverWaits { why, message } =
            f.workspace.claim_chat_handover(&automatic).unwrap_err()
        else {
            panic!("a link change must hold the handoff");
        };
        assert_eq!(why, HandoverWait::Changed);
        assert!(message.contains("linked record"), "{message}");
        f.workspace
            .hold_chat_handover(&id, why, Some(&message))
            .unwrap();
        assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());
        start_reviewed(&mut f.workspace, &id);
        let opening = claim(&mut f, &id, "manual");
        let Addressing::Addressed(input) =
            f.workspace.address_chat_input(&f.chat, &opening).unwrap()
        else {
            panic!("opening is addressed");
        };
        assert_eq!(
            input
                .sections
                .iter()
                .any(|s| s.body.contains("ROLLOUT-PLAN")),
            added
        );
        assert!(
            input
                .sections
                .iter()
                .any(|s| s.body.contains("FINAL-ANSWER"))
        );
    }
}

#[test]
fn a_plan_left_out_stays_out_of_later_openings_after_reopening() {
    use ticketd_core::{Addressing, ChatLink, ChatLinkKind};

    let mut f = fixture();
    let plan = f.workspace.create_plan("PRIVATE-PLAN").unwrap();
    let link = ChatLink {
        kind: ChatLinkKind::Plan,
        id: plan.id,
    };
    f.workspace
        .set_chat_link(&f.chat, link.clone(), true)
        .unwrap();

    for (index, to) in [f.reviewer.clone(), f.security.clone(), f.reviewer.clone()]
        .iter()
        .enumerate()
    {
        let mut sent = message(&f, &format!("send-{index}"));
        sent.begin.to = to_agent(to);
        if index == 0 {
            sent.left_out = vec![format!("chat:{}:record:plan:{}", f.chat, link.id)];
        }
        if index == 2 {
            f.workspace
                .set_chat_link(&f.chat, link.clone(), true)
                .unwrap();
        }

        let id = f.workspace.send_chat_handover(&sent).unwrap().id;
        f.workspace.record_chat_release(&id).unwrap();
        let opening = claim(&mut f, &id, &format!("claim-{index}"));
        let Addressing::Addressed(input) =
            f.workspace.address_chat_input(&f.chat, &opening).unwrap()
        else {
            panic!("opening is addressed");
        };
        assert_eq!(
            input
                .sections
                .iter()
                .any(|s| s.body.contains("PRIVATE-PLAN")),
            index == 2
        );
        let (_, access) = f.workspace.chat_handover_sent_details(&id).unwrap();
        assert_eq!(access.unwrap().records[0].id, link.id);
        let attempt = format!("opening-{index}");
        f.workspace
            .record_chat_dispatch(
                &f.chat,
                &opening,
                &attempt,
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        f.observe(vec![acknowledged(&attempt)]);
        f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    }
}

#[test]
fn the_opening_waits_if_memory_or_agent_is_revoked_during_harness_start() {
    use ticketd_core::{Addressing, MemoryScope, NewAgentMemory};

    for removed_agent in [false, true] {
        let mut f = fixture();
        let memory = f
            .workspace
            .save_agent_memory(
                &f.reviewer,
                NewAgentMemory {
                    text: "REVOKED-MARKER about duplicate charges".into(),
                    scope: MemoryScope::AllProjects,
                    source: None,
                },
            )
            .unwrap();
        let id = send(&mut f, "sent");
        f.workspace.record_chat_release(&id).unwrap();
        let opening = claim(&mut f, &id, "claim");
        let Addressing::Addressed(input) =
            f.workspace.address_chat_input(&f.chat, &opening).unwrap()
        else {
            panic!("opening is addressed while context is valid");
        };
        assert!(
            input
                .sections
                .iter()
                .any(|s| s.body.contains("REVOKED-MARKER"))
        );
        let mut other = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
        if removed_agent {
            other.delete_automation_agent(&f.reviewer).unwrap();
        } else {
            other.forget_agent_memory(&memory.id).unwrap();
        }
        assert!(matches!(
            f.workspace.address_chat_input(&f.chat, &opening).unwrap(),
            Addressing::Held { .. }
        ));
        let Err(Error::HandoverWaits { why, message }) = f.workspace.record_chat_dispatch(
            &f.chat,
            &opening,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        ) else {
            panic!("the opening is held for a context change");
        };
        assert_eq!(f.phase(&id), HandoverPhase::Starting);
        f.workspace.record_chat_release(&id).unwrap();
        f.workspace
            .return_chat_handover(&id, why, Some(&message))
            .unwrap();
        assert_eq!(f.workspace.chat_handover(&id).unwrap().draft, WORDS);
        if !removed_agent {
            start_reviewed(&mut f.workspace, &id);
            let opening = claim(&mut f, &id, "rechecked");
            let Addressing::Addressed(input) =
                f.workspace.address_chat_input(&f.chat, &opening).unwrap()
            else {
                panic!("opening is ready after Start");
            };
            assert!(
                input
                    .sections
                    .iter()
                    .all(|s| !s.body.contains("REVOKED-MARKER"))
            );
        }
    }
}

#[test]
fn approved_access_is_checked_again_during_harness_start() {
    use serde_json::json;
    use ticketd_core::{
        Addressing, ChatLink, ChatLinkKind,
        connector_calls::{ReviewedConnectorTool, ToolChoice},
        connector_setup::ToolKind,
    };

    for plain in [false, true] {
        let mut f = fixture();
        let plan = f.workspace.create_plan("ROLLOUT-PLAN").unwrap();
        let link = ChatLink {
            kind: ChatLinkKind::Plan,
            id: plan.id,
        };
        f.workspace
            .set_chat_link(&f.chat, link.clone(), true)
            .unwrap();
        let tools = f
            .workspace
            .review_connector_tools(
                "development",
                &[ReviewedConnectorTool::new(
                    "development",
                    "read_note",
                    "Read a test note.",
                    ToolKind::Read,
                    &json!({}),
                )],
            )
            .unwrap();
        let mut send = message(&f, "sent");
        if plain {
            send.begin.to = HandoverTo {
                harness: Some("codex".into()),
                ..HandoverTo::default()
            };
        }
        let id = f.workspace.send_chat_handover(&send).unwrap().id;
        f.workspace.record_chat_release(&id).unwrap();
        let opening = claim(&mut f, &id, "claim");
        let Addressing::Addressed(input) =
            f.workspace.address_chat_input(&f.chat, &opening).unwrap()
        else {
            panic!("the unchanged opening is addressed");
        };
        assert_eq!(input.participant.is_none(), plain);
        assert!(
            input
                .sections
                .iter()
                .any(|s| s.body.contains("ROLLOUT-PLAN"))
        );

        let mut other = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
        let subject = if plain {
            other
                .choose_connector_tools(&[tools[0].key.clone()], true, ToolChoice::Block)
                .unwrap();
            "connected service"
        } else {
            other.set_chat_link(&f.chat, link, false).unwrap();
            "linked records"
        };
        let addressing = f.workspace.address_chat_input(&f.chat, &opening).unwrap();
        let dispatch = f.workspace.record_chat_dispatch(
            &f.chat,
            &opening,
            "opening",
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        );
        assert!(
            matches!(&addressing, Addressing::Held { reason } if reason.contains(subject)),
            "changed {subject} must hold the opening"
        );
        let Err(Error::HandoverWaits {
            why: HandoverWait::Changed,
            message,
        }) = dispatch
        else {
            panic!("changed {subject} must refuse the dispatch");
        };
        assert!(message.contains(subject), "{message}");
        assert_eq!(f.phase(&id), HandoverPhase::Starting);
        f.workspace.record_chat_release(&id).unwrap();
        let returned = f
            .workspace
            .return_chat_handover(&id, HandoverWait::Changed, Some(&message))
            .unwrap();
        assert_eq!(returned.draft, WORDS);
        assert_eq!(names(&f, &id), ["notes.txt"]);
        assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());

        assert_eq!(start_reviewed(&mut f.workspace, &id).waits, None);
        let retry = claim(&mut f, &id, "reviewed-claim");
        let Addressing::Addressed(input) = f.workspace.address_chat_input(&f.chat, &retry).unwrap()
        else {
            panic!("the reviewed opening is addressed");
        };
        assert_eq!(
            input
                .sections
                .iter()
                .any(|s| s.body.contains("ROLLOUT-PLAN")),
            plain
        );
        f.workspace
            .record_chat_dispatch(
                &f.chat,
                &retry,
                "reviewed-opening",
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap()
            .unwrap();
        f.observe(vec![acknowledged("reviewed-opening")]);
        assert_eq!(f.phase(&id), HandoverPhase::Accepted);
        assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());
    }
}

#[test]
fn two_start_actions_from_an_old_wait_cannot_approve_an_unseen_link_change() {
    use ticketd_core::{ChatLink, ChatLinkKind};

    let mut f = fixture();
    running(&mut f);
    let id = send(&mut f, "sent");
    f.workspace
        .hold_chat_handover(&id, HandoverWait::Stopped, None)
        .unwrap();
    released(&mut f, &id);
    let mut other = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
    let first_view = f.workspace.chat_handover(&id).unwrap();
    let second_view = other.chat_handover(&id).unwrap();
    assert_eq!(first_view.waits, Some(HandoverWait::Stopped));
    assert_eq!(second_view.waits, Some(HandoverWait::Stopped));

    let plan = other.create_plan("NEW-PLAN").unwrap();
    other
        .set_chat_link(
            &f.chat,
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: plan.id,
            },
            true,
        )
        .unwrap();

    let disclosed = f
        .workspace
        .start_chat_handover_with_access(
            &id,
            first_view.wait_revision.as_deref(),
            Default::default(),
        )
        .unwrap();
    assert_eq!(disclosed.waits, Some(HandoverWait::Changed));
    assert!(disclosed.wait_revision.is_some());
    let still_waiting = other
        .start_chat_handover_with_access(
            &id,
            second_view.wait_revision.as_deref(),
            Default::default(),
        )
        .unwrap();
    assert_eq!(still_waiting.wait_revision, disclosed.wait_revision);
    assert_eq!(still_waiting.waits, Some(HandoverWait::Changed));
    assert!(other.chat_handover_to_claim(&id).unwrap().is_none());
    assert_eq!(
        other.start_chat_handover(&id).unwrap().wait_revision,
        disclosed.wait_revision
    );

    let another = other.create_plan("ANOTHER-PLAN").unwrap();
    other
        .set_chat_link(
            &f.chat,
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: another.id,
            },
            true,
        )
        .unwrap();
    // A change before the click rotates the revision even if the wording is identical.
    let next_notice = start_reviewed(&mut other, &id);
    assert_eq!(next_notice.refusal, disclosed.refusal);
    assert_ne!(next_notice.wait_revision, disclosed.wait_revision);
    let stale = f
        .workspace
        .start_chat_handover_with_access(
            &id,
            disclosed.wait_revision.as_deref(),
            Default::default(),
        )
        .unwrap();
    assert_eq!(stale.wait_revision, next_notice.wait_revision);
    assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());

    assert_eq!(start_reviewed(&mut f.workspace, &id).waits, None);
    claim(&mut f, &id, "reviewed");
    assert_eq!(f.phase(&id), HandoverPhase::Starting);
    assert!(other.chat_handover_to_claim(&id).unwrap().is_none());
}

#[test]
fn start_after_stop_or_reopen_surfaces_each_new_link_change_first() {
    use ticketd_core::{Addressing, ChatLink, ChatLinkKind};

    for wait in [HandoverWait::Stopped, HandoverWait::Reopened] {
        let mut f = fixture();
        let first = f.workspace.create_plan("ORIGINAL-PLAN").unwrap();
        let second = f.workspace.create_plan("NEW-PLAN").unwrap();
        let original = ChatLink {
            kind: ChatLinkKind::Plan,
            id: first.id,
        };
        let new = ChatLink {
            kind: ChatLinkKind::Plan,
            id: second.id,
        };
        f.workspace
            .set_chat_link(&f.chat, original.clone(), true)
            .unwrap();
        running(&mut f);
        let id = send(&mut f, "sent");
        if wait == HandoverWait::Stopped {
            f.workspace
                .hold_chat_handover(&id, HandoverWait::Stopped, None)
                .unwrap();
        } else {
            f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
            f.workspace.reopen_chat_handovers().unwrap();
        }
        released(&mut f, &id);
        assert_eq!(waits(&f, &id), Some(wait));

        for (link, present) in [(original, false), (new, true)] {
            f.workspace.set_chat_link(&f.chat, link, present).unwrap();
            let waiting = start_reviewed(&mut f.workspace, &id);
            assert_eq!(waiting.waits, Some(HandoverWait::Changed));
            assert_eq!(
                waiting.refusal.as_deref(),
                Some("The Chat's linked records changed since you sent this.")
            );
            assert_eq!(waiting.draft, WORDS);
            assert_eq!(names(&f, &id), ["notes.txt"]);
            assert!(waiting.message_id.is_none());
            assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());
        }

        assert_eq!(start_reviewed(&mut f.workspace, &id).waits, None);
        let opening = claim(&mut f, &id, "reviewed");
        let Addressing::Addressed(input) =
            f.workspace.address_chat_input(&f.chat, &opening).unwrap()
        else {
            panic!("the reviewed opening is addressed");
        };
        assert!(input.sections.iter().any(|s| s.body.contains("NEW-PLAN")));
        assert!(
            input
                .sections
                .iter()
                .all(|s| !s.body.contains("ORIGINAL-PLAN"))
        );
    }
}

#[test]
fn selected_memory_and_destination_defaults_cannot_change_between_send_and_claim() {
    use ticketd_core::{AgentChanges, MemoryScope, NewAgentMemory};

    for (change, subject) in [
        ("add", Some("Saved memory")),
        ("edit", Some("Saved memory")),
        (
            "profile",
            Some("The destination Agent’s role and instructions"),
        ),
        ("unrelated", None),
        ("left out", None),
    ] {
        let mut f = fixture();
        let memory = f
            .workspace
            .save_agent_memory(
                &f.reviewer,
                NewAgentMemory {
                    text: "Investigate duplicate charges using the old checklist.".into(),
                    scope: MemoryScope::AllProjects,
                    source: None,
                },
            )
            .unwrap();
        running(&mut f);
        let mut request = message(&f, "sent");
        if change == "left out" {
            request.left_out.push(format!("memory:{}", memory.id));
        }
        let id = f.workspace.send_chat_handover(&request).unwrap().id;

        let mut other = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
        match change {
            "add" | "unrelated" => {
                other
                    .save_agent_memory(
                        &f.reviewer,
                        NewAgentMemory {
                            text: if change == "add" {
                                "Investigate duplicate charges using this new incident report."
                            } else {
                                "Prefer inline citations in Spanish poetry."
                            }
                            .into(),
                            scope: MemoryScope::AllProjects,
                            source: None,
                        },
                    )
                    .unwrap();
            }
            "edit" | "left out" => {
                other
                    .edit_agent_memory(
                        &memory.id,
                        "Investigate duplicate charges using the revised checklist.",
                        MemoryScope::AllProjects,
                    )
                    .unwrap();
            }
            "profile" => {
                other
                    .update_agent(
                        &f.reviewer,
                        AgentChanges {
                            instructions: Some("Use the newest checklist.".into()),
                            ..AgentChanges::default()
                        },
                    )
                    .unwrap();
            }
            _ => unreachable!(),
        }
        released(&mut f, &id);
        let mut opening = f.workspace.chat_handover_to_claim(&id).unwrap().unwrap();
        opening.request_id = "claim".into();
        let result = f.workspace.claim_chat_handover(&opening);
        if let Some(subject) = subject {
            let Err(Error::HandoverWaits {
                why: HandoverWait::Changed,
                message,
            }) = result
            else {
                panic!("{change} must hold the opening");
            };
            assert!(message.contains(subject), "{message}");
            assert_eq!(f.workspace.chat_handover(&id).unwrap().draft, WORDS);
        } else {
            let claimed = result.unwrap();
            let sections = f.workspace.chat_handover_sent(&id).unwrap();
            assert!(claimed.message_id.is_some());
            assert!(sections.iter().all(|section| {
                !section.text.contains("revised checklist")
                    && !section.text.contains("Spanish poetry")
            }));
        }
    }
}

#[test]
fn a_start_notice_names_all_changed_access_categories() {
    use serde_json::json;
    use ticketd_core::{
        ChatLink, ChatLinkKind,
        connector_calls::{ReviewedConnectorTool, ToolChoice},
        connector_setup::ToolKind,
    };

    let mut f = fixture();
    let plan = f.workspace.create_plan("PLAN").unwrap();
    let link = ChatLink {
        kind: ChatLinkKind::Plan,
        id: plan.id,
    };
    f.workspace
        .set_chat_link(&f.chat, link.clone(), true)
        .unwrap();
    let tools = f
        .workspace
        .review_connector_tools(
            "development",
            &[ReviewedConnectorTool::new(
                "development",
                "read_note",
                "Read a test note.",
                ToolKind::Read,
                &json!({}),
            )],
        )
        .unwrap();
    let id = send(&mut f, "sent");
    f.workspace
        .hold_chat_handover(&id, HandoverWait::Stopped, None)
        .unwrap();
    f.workspace.record_chat_release(&id).unwrap();
    f.workspace.set_chat_link(&f.chat, link, false).unwrap();
    f.workspace
        .choose_connector_tools(&[tools[0].key.clone()], true, ToolChoice::Block)
        .unwrap();

    let waiting = f.workspace.start_chat_handover(&id).unwrap();
    assert_eq!(waiting.waits, Some(HandoverWait::Changed));
    let notice = waiting.refusal.unwrap().to_lowercase();
    assert_eq!(notice.matches("linked records").count(), 1, "{notice}");
    assert_eq!(notice.matches("connected service").count(), 1, "{notice}");
    assert!(f.workspace.chat_handover_to_claim(&id).unwrap().is_none());

    let revision = waiting.wait_revision.unwrap();
    let started = f
        .workspace
        .start_chat_handover_with_access(&id, Some(&revision), Default::default())
        .unwrap();
    assert_eq!(started.waits, None);
    claim(&mut f, &id, "reviewed");
    assert_eq!(f.phase(&id), HandoverPhase::Starting);
}

#[test]
fn a_same_agent_switch_keeps_memory_left_out_of_its_previous_opening_private() {
    use ticketd_core::{Addressing, MemoryScope, NewAgentMemory};

    const PRIVATE: &str = "OMITTED-RETRY-DETAIL";
    const SHARED: &str = "SHARED-RETRY-DETAIL";

    for matches_immediately in [true, false] {
        let mut f = fixture();
        let mut save = |marker| {
            f.workspace
                .save_agent_memory(
                    &f.reviewer,
                    NewAgentMemory {
                        text: format!("{marker} about duplicate charges"),
                        scope: MemoryScope::AllProjects,
                        source: None,
                    },
                )
                .unwrap()
        };
        let omitted = save(PRIVATE);
        save(SHARED);
        let mut first = message(&f, "first");
        first.left_out = vec![format!("memory:{}", omitted.id)];
        let id = f.workspace.send_chat_handover(&first).unwrap().id;
        f.workspace.record_chat_release(&id).unwrap();
        let opening = claim(&mut f, &id, "first-claim");
        f.workspace
            .record_chat_dispatch(
                &f.chat,
                &opening,
                "first-opening",
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        f.observe(vec![acknowledged("first-opening")]);

        let mut switch = message(&f, "switch");
        switch.begin.to.harness = Some("codex".into());
        if !matches_immediately {
            switch.text = "Review the new layout.".into();
        }
        let preview = f
            .workspace
            .preview_chat_handover(&f.chat, &switch.begin.to, &[], &switch.text, &[])
            .unwrap();
        let id = f.workspace.send_chat_handover(&switch).unwrap().id;
        f.workspace.record_chat_release(&id).unwrap();
        let opening = claim(&mut f, &id, "switch-claim");
        let Addressing::Addressed(input) =
            f.workspace.address_chat_input(&f.chat, &opening).unwrap()
        else {
            panic!("the switch is addressed to Reviewer");
        };
        f.workspace
            .record_chat_dispatch(
                &f.chat,
                &opening,
                "switch-opening",
                ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
                None,
            )
            .unwrap();
        f.observe(vec![acknowledged("switch-opening")]);

        let follow_up = queued(&mut f, "follow-up", WORDS);
        let Addressing::Addressed(follow_up) =
            f.workspace.address_chat_input(&f.chat, &follow_up).unwrap()
        else {
            panic!("the ordinary follow-up is addressed to Reviewer");
        };
        let has = |sections: &[ticketd_core::ContextSection], marker| {
            sections.iter().any(|section| section.body.contains(marker))
        };
        assert!(
            preview
                .review
                .sections
                .iter()
                .all(|section| !section.body.contains(PRIVATE)),
            "the switch preview must omit the previously excluded memory"
        );
        assert_eq!(
            preview
                .review
                .sections
                .iter()
                .any(|section| section.body.contains(SHARED)),
            matches_immediately
        );
        assert!(!has(&input.sections, PRIVATE));
        assert_eq!(has(&input.sections, SHARED), matches_immediately);
        assert!(!has(&follow_up.sections, PRIVATE));
        assert!(has(&follow_up.sections, SHARED));
    }
}
