#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::process::Command;
use std::thread;
use std::time::Duration;

use ticketd_core::app_channel::{AppReply, AppRequest, SESSION_VARIABLE, SessionSecret};
use ticketd_core::terminal_ipc::{
    PROTOCOL_VERSION, TerminalEndpointMetadata, endpoint_path_for_workspace, generate_token,
    write_endpoint_metadata,
};
use ticketd_core::{
    ADVICE_TIMEOUT_MS, Addressing, AgentChanges, AgentHarness, BeginHandover, ChatObservation,
    ChatOwner, ChatSessionOrigin, ChatSubmissionIntent, ChatTurnState, HandoverTiming, HandoverTo,
    NewAdvice, NewChat, RunsWith, Workspace,
};

#[test]
fn advice_mutations_require_an_open_desktop_without_opening_the_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    for words in [
        vec!["ask", "@reviewer", "--chat", "copied", "--question", "Why?"],
        vec!["retry", "copied"],
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .arg("advice")
            .args(&words)
            .env("TICKETD_TEST_WORKSPACE", &workspace)
            .env(ticketd_core::CHAT_ID_VARIABLE, "copied")
            .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
            .env_remove(SESSION_VARIABLE);
        let denied = command.output().unwrap();
        let error = String::from_utf8_lossy(&denied.stderr);
        assert_eq!(denied.status.code(), Some(1), "{words:?}: {error}");
        assert!(error.contains("session proof"), "{words:?}: {error}");

        let output = command
            .env(SESSION_VARIABLE, SessionSecret::generate().expose())
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{words:?}: {error}");
        assert!(error.contains("Open ticketd"), "{words:?}: {error}");
        assert!(!workspace.exists());
    }
}

#[test]
fn advice_ask_does_not_forward_the_legacy_chat_argument() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("workspace.sqlite3");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    write_endpoint_metadata(
        &endpoint_path_for_workspace(&workspace),
        &TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port: listener.local_addr().unwrap().port(),
            token: generate_token(),
            pid: std::process::id(),
        },
    )
    .unwrap();
    let responder = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line).unwrap();
        let request: AppRequest = serde_json::from_str(&line).unwrap();
        let reply = AppReply::error("fixture", "The Advice part received the request.");
        writeln!(&mut stream, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
        request
    });
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args([
            "advice",
            "ask",
            "@reviewer",
            "--chat",
            "copied",
            "--question",
            "Why?",
            "--request-id",
            "a1",
        ])
        .env("TICKETD_TEST_WORKSPACE", &workspace)
        .env(ticketd_core::CHAT_ID_VARIABLE, "calling-chat")
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
        .env(SESSION_VARIABLE, SessionSecret::generate().expose())
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(
        error.contains("The Advice part received the request."),
        "{error}"
    );
    let request = responder.join().unwrap();
    assert_eq!(request.claims.chat_id.as_deref(), Some("calling-chat"));
    assert_eq!(request.command.part, "advice");
    assert_eq!(request.command.words, ["ask", "@reviewer", "Why?", "a1"]);
}

#[test]
fn an_answer_the_asking_chat_waited_for_is_not_owed_after_a_handoff() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let mut core = Workspace::open(&path).unwrap();
    let agent = |core: &mut Workspace, name: &str, advisers: Vec<String>| {
        core.create_agent(AgentChanges {
            name: Some(name.into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::ClaudeCode,
                model: None,
            }),
            advisers: Some(advisers),
            ..AgentChanges::default()
        })
        .unwrap()
        .agent
        .id
    };
    let security = agent(&mut core, "Security", Vec::new());
    let builder = agent(&mut core, "Builder", vec![security.clone()]);
    let reviewer = agent(&mut core, "Reviewer", Vec::new());
    let chat = core
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: directory.path().to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
        .id;
    core.set_agent_home(&builder, &chat, None).unwrap();

    // Builder's Turn runs and asks twice.
    let message = core.save_chat_input(None, &chat, "Fix it.").unwrap().id;
    let Addressing::Addressed(input) = core.address_chat_input(&chat, &message).unwrap() else {
        panic!("the Home Chat is Builder's");
    };
    core.set_chat_participant(&chat, input.participant.as_deref())
        .unwrap();
    delivered(&mut core, &chat, &message, "lead");
    for id in ["waited", "ignored"] {
        core.request_advice(NewAdvice {
            request_id: id.into(),
            lead_chat_id: chat.clone(),
            adviser: security.clone(),
            question: "Is it safe?".into(),
        })
        .unwrap();
    }
    for asked in core
        .dispatch_advice(0, ADVICE_TIMEOUT_MS, |_| false)
        .unwrap()
    {
        let message = core
            .save_chat_input(Some(&asked.command_id), &asked.chat_id, &asked.question)
            .unwrap()
            .id;
        delivered(&mut core, &asked.chat_id, &message, &asked.advice_id);
        core.record_chat_observations(
            &asked.chat_id,
            vec![
                ChatObservation::AssistantText {
                    message_id: format!("reply-{}", asked.advice_id),
                    turn_id: Some(asked.advice_id.clone()),
                    owner: ChatOwner::Main,
                    text: "Yes.".into(),
                    complete: true,
                },
                completed(&asked.advice_id),
            ],
        )
        .unwrap();
    }
    core.settle_advice(1).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["advice", "wait", "waited", "--seconds", "0"])
        .env("TICKETD_TEST_WORKSPACE", &path)
        .env(ticketd_core::CHAT_ID_VARIABLE, &chat)
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && said.contains("Yes."), "{said}");

    core.record_chat_observations(&chat, vec![completed("lead")])
        .unwrap();
    core.begin_chat_handover(&BeginHandover {
        cancel_restart: None,
        request_id: "review".into(),
        chat_id: chat.clone(),
        to: HandoverTo {
            agent_id: Some(reviewer),
            ..HandoverTo::default()
        },
        timing: HandoverTiming::Now,
    })
    .unwrap();
    let waiting: Vec<String> = core
        .chat_waiting_replies(&chat)
        .unwrap()
        .into_iter()
        .map(|reply| reply.advice_id)
        .collect();
    assert_eq!(waiting, ["ignored"]);
}

/// The message reached its Harness and started the Turn `turn`.
fn delivered(core: &mut Workspace, chat: &str, message: &str, turn: &str) {
    core.record_chat_submission(chat, message, turn, ChatSubmissionIntent::NewTurn)
        .unwrap();
    core.record_chat_observations(
        chat,
        vec![
            ChatObservation::SessionIdentified {
                native_session_id: turn.into(),
                origin: ChatSessionOrigin::New,
                harness: None,
                turns: Vec::new(),
            },
            ChatObservation::TurnStarted {
                turn_id: turn.into(),
                native_turn_id: None,
                origin: None,
                harness: None,
                native_session_id: None,
            },
            ChatObservation::SubmissionProcessing {
                attempt_id: turn.into(),
                turn_id: turn.into(),
            },
        ],
    )
    .unwrap();
}

fn completed(turn: &str) -> ChatObservation {
    ChatObservation::TurnEnded {
        turn_id: turn.into(),
        state: ChatTurnState::Completed,
        detail: None,
        problem: None,
        problem_resets_at: None,
        ending: None,
    }
}
