#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! Switching the Harness of a Chat nobody is responsible for: what the destination is
//! sent, what the Chat keeps, and what is given back when it does not happen.

use ticketd_core::{
    Addressing, BackgroundTaskKind, BackgroundTaskState, BeginHandover, BriefEdit, ChatDispatch,
    ChatHandover, ChatItem, ChatObservation, ChatOwner, ChatSessionOrigin, ChatSubAgentState,
    ChatSubmissionIntent, ChatTurnState, ContextSectionKind, Error, HandoverBlockerCode,
    HandoverPhase, HandoverTiming, HandoverTo, HandoverWait, NewChat, Workspace,
};

use crate::chat_handover_continue::{Fixture, ended, fixture};

/// A plain Chat on Codex.
fn codex() -> Fixture {
    let mut f = fixture();
    f.chat = new_chat(&mut f.workspace, "codex");
    f
}

fn new_chat(workspace: &mut Workspace, harness: &str) -> String {
    workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: harness.into(),
                execution_folder: std::env::temp_dir().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id
}

fn to(harness: &str) -> HandoverTo {
    HandoverTo {
        harness: Some(harness.into()),
        ..HandoverTo::default()
    }
}

fn begin(f: &mut Fixture, request: &str, harness: &str) -> Result<ChatHandover, Error> {
    f.workspace.begin_chat_handover(&BeginHandover {
        cancel_restart: None,
        request_id: request.into(),
        chat_id: f.chat.clone(),
        to: to(harness),
        timing: HandoverTiming::Now,
    })
}

/// A Turn that takes the attempt, in the program's session. Every Harness here calls
/// its session, Turn, Sub-agent and Background task the same.
fn answer(f: &mut Fixture, attempt: &str, turn: &str, harness: &str, text: &str) {
    // One session never names two runs alike; the other Harness names its own the same.
    let run = match turn {
        "third" | "fifth" => "later",
        _ => "run",
    };
    f.observe(vec![
        ChatObservation::SessionIdentified {
            native_session_id: "shared".into(),
            origin: ChatSessionOrigin::New,
            harness: Some(harness.into()),
            turns: Vec::new(),
        },
        ChatObservation::SubmissionAcknowledged {
            attempt_id: attempt.into(),
        },
        ChatObservation::TurnStarted {
            turn_id: turn.into(),
            native_turn_id: Some("native-turn".into()),
            origin: None,
            harness: Some(harness.into()),
            native_session_id: Some("shared".into()),
        },
        ChatObservation::SubmissionProcessing {
            attempt_id: attempt.into(),
            turn_id: turn.into(),
        },
        ChatObservation::SubAgentStarted {
            native_id: "helper".into(),
            parent: None,
            tool_id: None,
            turn_id: Some(turn.into()),
            native_run_id: Some(run.into()),
            background: false,
            payload: "{}".into(),
        },
        ChatObservation::SubAgentEnded {
            native_id: "helper".into(),
            native_run_id: Some(run.into()),
            state: ChatSubAgentState::Completed,
            stopped_by: None,
            stop_reason: None,
            detail: None,
        },
        ChatObservation::BackgroundTaskStarted {
            native_id: "task".into(),
            run_id: Some(run.into()),
            kind: BackgroundTaskKind::Command,
            owner: None,
            tool_id: None,
            turn_id: Some(turn.into()),
            title: Some(format!("{harness} task")),
            command: None,
            output_file: None,
        },
        ChatObservation::BackgroundTaskOutput {
            native_id: "task".into(),
            run_id: Some(run.into()),
            text: format!("{turn} output"),
            dropped_bytes: 0,
        },
        ChatObservation::BackgroundTaskEnded {
            native_id: "task".into(),
            run_id: Some(run.into()),
            state: BackgroundTaskState::Completed,
            stopped_by: None,
            stop_reason: None,
            summary: None,
            detail: None,
            exit_code: None,
            output_file: None,
        },
        ChatObservation::AssistantText {
            message_id: format!("answer-{turn}"),
            turn_id: Some(turn.into()),
            owner: ChatOwner::Main,
            text: text.into(),
            complete: true,
        },
        ended(turn),
    ]);
}

/// An ordinary message and the Turn that answered it.
fn exchange(f: &mut Fixture, turn: &str, harness: &str, question: &str, reply: &str) {
    let chat = f.chat.clone();
    let message = f
        .workspace
        .save_chat_input(Some(&format!("send-{turn}")), &chat, question)
        .unwrap();
    assert_eq!(
        f.workspace.address_chat_input(&chat, &message.id).unwrap(),
        Addressing::Ordinary
    );
    let attempt = format!("attempt-{turn}");
    f.workspace
        .record_chat_submission(&chat, &message.id, &attempt, ChatSubmissionIntent::NewTurn)
        .unwrap();
    answer(f, &attempt, turn, harness, reply);
}

/// Claims the reviewed handover and records it as possibly sent.
fn send(f: &mut Fixture, handover: &str, instruction: &str) -> String {
    let request = f.request(handover, &format!("continue-{handover}"), instruction);
    let message = f
        .workspace
        .claim_chat_handover(&request)
        .unwrap()
        .message_id
        .unwrap();
    let attempt = format!("opening-{handover}");
    f.workspace
        .record_chat_dispatch(
            &f.chat,
            &message,
            &attempt,
            ChatDispatch::Direct(ChatSubmissionIntent::NewTurn),
            None,
        )
        .unwrap();
    message
}

/// What the Chat opens now.
fn opens(f: &Fixture) -> (String, Option<String>, Option<String>) {
    let chat = f.workspace.chat(&f.chat).unwrap();
    (
        chat.harness,
        chat.native_session_id,
        chat.effective_settings,
    )
}

fn on(harness: &str, session: Option<&str>) -> (String, Option<String>, Option<String>) {
    (harness.into(), session.map(Into::into), None)
}

fn harnesses_of_turns(f: &Fixture, turns: &[&str]) -> Vec<String> {
    let known = f.workspace.chat_turn_harnesses(&f.chat).unwrap();
    turns
        .iter()
        .map(|turn| known.of(Some(turn), 0, "unrecorded").to_owned())
        .collect()
}

/// What each Background task says of itself, oldest first.
fn tasks(f: &Fixture) -> Vec<(Option<String>, Option<String>, BackgroundTaskState, String)> {
    f.workspace
        .chat_background_tasks(&f.chat)
        .unwrap()
        .into_iter()
        .map(|task| (task.turn_id, task.title, task.state, task.output_preview))
        .collect()
}

/// The sessions, Sub-agent runs and dividers of the history, by the Harness of each.
fn history_names(f: &Fixture) -> (Vec<String>, Vec<String>, Vec<(String, String)>) {
    let snapshot = f.workspace.chat_snapshot(&f.chat, 100).unwrap();
    let sessions = snapshot
        .items
        .iter()
        .filter_map(|item| match item {
            ChatItem::Session(session) => Some(session.harness.clone()),
            _ => None,
        })
        .collect();
    let runs = snapshot.sub_agents[0]
        .runs
        .iter()
        .map(|run| {
            snapshot
                .turn_harnesses
                .of(run.turn_id.as_deref(), run.position, "unrecorded")
                .to_owned()
        })
        .collect();
    let dividers = snapshot
        .items
        .into_iter()
        .filter_map(|item| match item {
            ChatItem::Message(message) => message.handover,
            _ => None,
        })
        .map(|divider| {
            assert_eq!(divider.from.agent_id, None);
            assert_eq!(divider.to.agent_id, None);
            (divider.from.harness, divider.to.harness)
        })
        .collect();
    (sessions, runs, dividers)
}

fn reopen(f: &mut Fixture) {
    f.workspace = Workspace::open(f.dir.path().join("workspace.sqlite3")).unwrap();
}

#[test]
fn a_plain_chat_goes_to_another_harness_and_back_and_keeps_who_did_what() {
    let mut f = codex();
    let other = new_chat(&mut f.workspace, "antigravity");
    let untouched = f.workspace.chat(&other).unwrap();
    exchange(&mut f, "first", "codex", "Fix the retry", "Fixed it.");
    let binding = f.workspace.chat_binding(&f.chat).unwrap();

    let id = begin(&mut f, "away", "claude-code").unwrap().id;
    f.released(&id);
    let review = f.workspace.chat_handover_review(&id).unwrap();
    assert!(!review.returning);
    assert_eq!(review.destination.participant, None);
    assert_eq!(review.destination.agent_id, None);
    let titles: Vec<&str> = review.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["Your request", "Codex's answer"]);
    assert!(
        review
            .sections
            .iter()
            .all(|section| section.kind == ContextSectionKind::TaskContext)
    );

    let message = send(&mut f, &id, "Carry on.");
    assert_eq!(opens(&f), on("claude-code", None), "a session of its own");
    let Addressing::Addressed(opening) = f.workspace.address_chat_input(&f.chat, &message).unwrap()
    else {
        panic!("the opening carries the reviewed sections");
    };
    assert_eq!(opening.participant, None);
    let sent: Vec<&str> = opening.sections.iter().map(|s| s.body.as_str()).collect();
    let read: Vec<&str> = review.sections.iter().map(|s| s.body.as_str()).collect();
    assert_eq!(sent, read);
    // The host records what it supplies; with no participant there is nobody to
    // record it for.
    f.workspace
        .record_chat_context_receipt(&f.chat, &format!("opening-{id}"), None, &opening)
        .unwrap();
    assert_eq!(f.workspace.chat_context_receipts(&f.chat).unwrap(), []);
    answer(
        &mut f,
        &format!("opening-{id}"),
        "second",
        "claude-code",
        "Checked it.",
    );

    assert_eq!(f.phase(&id), HandoverPhase::Accepted);
    assert_eq!(f.owner(), None);
    assert_eq!(f.workspace.chat_participant(&f.chat).unwrap(), None);
    assert_eq!(f.workspace.chat_binding(&f.chat).unwrap(), binding + 1);
    assert_eq!(opens(&f), on("claude-code", Some("shared")));
    exchange(
        &mut f,
        "third",
        "claude-code",
        "And refunds?",
        "Refunds too.",
    );

    let back = begin(&mut f, "back", "codex").unwrap().id;
    f.released(&back);
    let review = f.workspace.chat_handover_review(&back).unwrap();
    assert!(review.returning);
    send(&mut f, &back, "Carry on.");
    assert_eq!(opens(&f), on("codex", None), "the old session stays closed");
    answer(
        &mut f,
        &format!("opening-{back}"),
        "fourth",
        "codex",
        "Done.",
    );
    exchange(&mut f, "fifth", "codex", "And credits?", "Credits too.");

    for reopened in [false, true] {
        if reopened {
            reopen(&mut f);
        }
        assert_eq!(f.owner(), None);
        assert_eq!(f.workspace.chat_participant(&f.chat).unwrap(), None);
        assert_eq!(f.workspace.chat_binding(&f.chat).unwrap(), binding + 2);
        assert_eq!(opens(&f), on("codex", Some("shared")));
        assert_eq!(
            harnesses_of_turns(&f, &["first", "second", "third", "fourth", "fifth"]),
            ["codex", "claude-code", "claude-code", "codex", "codex"]
        );
        assert_eq!(
            tasks(&f),
            // The same session naming the task again replaces its own run.
            [
                ("first", "codex"),
                ("third", "claude-code"),
                ("fifth", "codex"),
            ]
            .into_iter()
            .map(|(turn, harness)| (
                Some(turn.to_owned()),
                Some(format!("{harness} task")),
                BackgroundTaskState::Completed,
                format!("{turn} output"),
            ))
            .collect::<Vec<_>>()
        );
        let (sessions, runs, dividers) = history_names(&f);
        assert_eq!(sessions, ["codex", "claude-code", "codex"]);
        // The earlier program's "later" is no reason to take this one's for a late report.
        assert_eq!(
            runs,
            ["codex", "claude-code", "claude-code", "codex", "codex"]
        );
        assert_eq!(
            dividers,
            [
                ("codex".into(), "claude-code".into()),
                ("claude-code".into(), "codex".into())
            ]
        );
    }
    assert_eq!(f.workspace.chat(&other).unwrap(), untouched);
    let next = new_chat(&mut f.workspace, "codex");
    let next = f.workspace.chat(&next).unwrap();
    assert_eq!(next.effective_settings, None);
    assert_eq!(next.codex_account, None);
    assert_eq!(next.native_session_id, None);
}

#[test]
fn a_refusal_and_a_cancel_give_the_old_harness_back_with_its_session_and_settings() {
    let mut f = codex();
    exchange(&mut f, "first", "codex", "Fix the retry", "Fixed it.");
    f.observe(vec![ChatObservation::EffectiveSettings {
        settings: "codex settings".into(),
    }]);
    let before = opens(&f);
    let id = begin(&mut f, "away", "claude-code").unwrap().id;
    f.released(&id);
    let command = f.request(&id, "command", "/compact");
    let Err(Error::Chat(refusal)) = f.workspace.claim_chat_handover(&command) else {
        panic!("a command cannot open the other Harness");
    };
    assert_eq!(
        refusal,
        "A switch cannot start with a command. Write what should happen next."
    );
    send(&mut f, &id, "Carry on.");
    assert_eq!(opens(&f), on("claude-code", None));
    let Err(Error::Chat(refusal)) = f.workspace.cancel_chat_handover(&id) else {
        panic!("it may have arrived");
    };
    assert_eq!(
        refusal,
        "The switch may already have been sent and cannot be cancelled."
    );

    f.observe(vec![
        ChatObservation::SessionIdentified {
            native_session_id: "shared".into(),
            origin: ChatSessionOrigin::New,
            harness: Some("claude-code".into()),
            turns: Vec::new(),
        },
        ChatObservation::SubmissionRejected {
            attempt_id: format!("opening-{id}"),
            detail: Some("Too long".into()),
        },
    ]);
    f.released(&id);
    f.workspace
        .return_chat_handover(&id, HandoverWait::Refused, Some("Too long"))
        .unwrap();
    assert_eq!(opens(&f), before);

    f.workspace.cancel_chat_handover(&id).unwrap();
    assert_eq!(opens(&f), before);
    assert_eq!(f.owner(), None);
    let (_, _, dividers) = history_names(&f);
    assert_eq!(dividers, []);
}

#[test]
fn what_the_person_left_out_is_in_no_later_section() {
    let mut f = codex();
    exchange(
        &mut f,
        "first",
        "codex",
        "MARKER fix the retry",
        "MARKER fixed.",
    );
    let id = begin(&mut f, "away", "claude-code").unwrap().id;
    f.released(&id);
    let marked: Vec<String> = f
        .workspace
        .chat_handover_brief(&id)
        .unwrap()
        .sections
        .into_iter()
        .filter(|section| section.body.contains("MARKER"))
        .map(|section| section.id)
        .collect();
    assert_eq!(marked.len(), 2);
    let removals: Vec<BriefEdit> = marked
        .into_iter()
        .map(|id| BriefEdit::Remove { id })
        .collect();
    f.workspace
        .edit_chat_handover_brief(&id, &removals)
        .unwrap();
    send(&mut f, &id, "Carry on.");
    answer(
        &mut f,
        &format!("opening-{id}"),
        "second",
        "claude-code",
        "Ok.",
    );
    for (turn, harness) in [("third", "codex"), ("fourth", "claude-code")] {
        let next = begin(&mut f, turn, harness).unwrap().id;
        f.released(&next);
        let review = f.workspace.chat_handover_review(&next).unwrap();
        assert!(!format!("{:?}", review.sections).contains("MARKER"));
        send(&mut f, &next, "Carry on.");
        answer(&mut f, &format!("opening-{next}"), turn, harness, "Ok.");
    }
}

#[test]
fn only_a_chat_nobody_is_responsible_for_switches_harness_alone() {
    let mut f = codex();
    assert!(matches!(
        begin(&mut f, "same", "codex"),
        Err(Error::Chat(_))
    ));

    let mut f = fixture();
    f.said(None, "Fix the retry", "ordinary");
    f.sent();
    f.observe(vec![ChatObservation::SubmissionAcknowledged {
        attempt_id: "opening".into(),
    }]);
    f.observe(vec![
        ChatObservation::TurnStarted {
            turn_id: "taken".into(),
            native_turn_id: None,
            origin: None,
            harness: None,
            native_session_id: None,
        },
        ChatObservation::TurnEnded {
            turn_id: "taken".into(),
            state: ChatTurnState::Completed,
            detail: None,
            problem: None,
            problem_resets_at: None,
            ending: None,
        },
    ]);
    let blocker = f
        .workspace
        .chat_handover_blocker(&f.chat, &to("codex"))
        .unwrap()
        .unwrap();
    assert_eq!(blocker.code, HandoverBlockerCode::OtherHarness);
    assert!(blocker.message.contains("Reviewer"), "{}", blocker.message);
    let Err(Error::Chat(refusal)) = begin(&mut f, "alone", "codex") else {
        panic!("Reviewer would be dropped");
    };
    assert_eq!(refusal, blocker.message);
    assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);
    assert!(!f.workspace.chat(&f.chat).unwrap().queue_paused);

    let plain = codex();
    assert_eq!(
        plain
            .workspace
            .chat_handover_blocker(&plain.chat, &to("claude-code"))
            .unwrap(),
        None
    );
}

#[test]
fn a_destination_that_worked_here_before_is_returning() {
    let mut f = fixture();
    let (reviewer, security) = (f.reviewer.clone(), f.security.clone());
    f.said(None, "Fix the retry", "ordinary");
    f.said(Some(&reviewer), "Second opinion?", "reviewer-as-guest");
    let returning = |f: &mut Fixture, request: &str, agent: &str| {
        let id = f
            .workspace
            .begin_chat_handover(&BeginHandover {
                cancel_restart: None,
                request_id: request.into(),
                chat_id: f.chat.clone(),
                to: HandoverTo {
                    agent_id: Some(agent.into()),
                    ..HandoverTo::default()
                },
                timing: HandoverTiming::Now,
            })
            .unwrap()
            .id;
        let returning = f.workspace.chat_handover_review(&id).unwrap().returning;
        f.workspace.cancel_chat_handover(&id).unwrap();
        returning
    };
    assert!(returning(&mut f, "one", &reviewer));
    assert!(!returning(&mut f, "two", &security));
}

#[test]
fn a_backup_from_any_phase_restores_with_a_usable_chat() {
    let phases = [
        HandoverPhase::Waiting,
        HandoverPhase::Review,
        HandoverPhase::Starting,
        HandoverPhase::Sending,
        HandoverPhase::Unknown,
        HandoverPhase::Accepted,
    ];
    for phase in phases {
        let mut f = codex();
        exchange(&mut f, "first", "codex", "Fix the retry", "Fixed it.");
        let id = begin(&mut f, "away", "claude-code").unwrap().id;
        if phase != HandoverPhase::Waiting {
            f.released(&id);
        }
        match phase {
            HandoverPhase::Starting => {
                let request = f.request(&id, "continue", "Carry on.");
                f.workspace.claim_chat_handover(&request).unwrap();
            }
            HandoverPhase::Sending => {
                send(&mut f, &id, "Carry on.");
            }
            HandoverPhase::Unknown => {
                send(&mut f, &id, "Carry on.");
                f.observe(vec![ChatObservation::SubmissionUncertain {
                    attempt_id: format!("opening-{id}"),
                    detail: None,
                }]);
            }
            HandoverPhase::Accepted => {
                send(&mut f, &id, "Carry on.");
                answer(
                    &mut f,
                    &format!("opening-{id}"),
                    "second",
                    "claude-code",
                    "Ok.",
                );
            }
            _ => {}
        }
        assert_eq!(f.phase(&id), phase);
        let backup = f.dir.path().join("backup.sqlite3");
        f.workspace.backup(&backup).unwrap();
        let target = f.dir.path().join("restored.sqlite3");
        Workspace::restore(&target, &backup).unwrap();
        f.workspace = Workspace::open(&target).unwrap();

        assert_eq!(f.workspace.open_chat_handover(&f.chat).unwrap(), None);
        let harness = if phase == HandoverPhase::Accepted {
            "claude-code"
        } else {
            "codex"
        };
        assert_eq!(opens(&f), on(harness, Some("shared")), "{phase:?}");
        assert_eq!(f.workspace.chat_participant(&f.chat).unwrap(), None);
        assert_eq!(f.owner(), None);
    }
}
