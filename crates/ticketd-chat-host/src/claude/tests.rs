//! Drives the adapter through its contract interface against scripted bridge traffic.
//! Each fixture is a JSON-lines transcript: `client` commands the adapter must write,
//! `server` events the bridge sends, and `mark` lines where the test acts.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::time::{sleep, timeout};

use super::runtime::{Options, open_over, probe, probe_options, probe_usage};
use super::{BRIDGE_SIDECAR_NAME, ClaudeAdapter, candidates, locate, verdict};
use crate::conformance::{NewTurn, Provider, Steering, SubAgentApprovals, SubAgentFrames, steer};
use crate::install::{LaunchEnvironment, Os};
use crate::outcome::read_end;
use crate::scripted::{Peer, brief, pipes};
use crate::stdio::{Line, read_line, spawn};
use crate::{
    ApprovalDecision, Capability, CloseOutcome, DeliveryEvidence, DispatchOutcome, EventKind,
    EventStream, HarnessAdapter, HarnessRuntime, Inspection, InteractionAnswer,
    InteractionResponse, InterruptOutcome, InterruptRequest, LoginState, NativeRequestId,
    NativeSessionId, NativeTurnId, OpenRequest, OpenedRuntime, Problem, ProblemKind,
    QuestionAnswer, Refusal, RespondOutcome, RuntimeGeneration, SessionStart, StartSettings,
    Submission, SubmissionId, SubmissionKind, UsageState,
};

#[cfg(unix)]
use ticketd_test_support::workspace::worktree_git;

const GENERATION: RuntimeGeneration = RuntimeGeneration(7);
const CLAUDE: &str = "/opt/claude/bin/claude";

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/claude/", $name, ".jsonl"))
    };
}

async fn open_with(fixture: &str, session: SessionStart) -> (Peer, Result<OpenedRuntime, Problem>) {
    let (mut peer, io) = pipes();
    peer.load(fixture);
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session,
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());
    (peer, opened)
}

/// A new session. Opening reports nothing: the session has no identity yet.
async fn open() -> (Peer, Arc<dyn HarnessRuntime>, EventStream) {
    let (peer, opened) = open_with(fixture!("handshake"), SessionStart::New).await;
    let mut opened = opened.expect("the handshake succeeds");
    assert_eq!(seen(&mut opened.events).await, [] as [&str; 0]);
    (peer, opened.runtime, opened.events)
}

/// Runs everything until idle, then returns the events so far in short form.
async fn seen(events: &mut EventStream) -> Vec<String> {
    drain(events).await.iter().map(brief).collect()
}

#[tokio::test]
async fn a_claude_picture_is_readable_only_in_its_live_chat_and_never_present_in_step_detail() {
    use base64::Engine;

    let (mut peer, io) = pipes();
    peer.load(fixture!("handshake"));
    let options = Options::default();
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "picture-chat".into(),
        scratchpad: None,
        design_tool: false,
        draft_only: false,
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        recorded_settings: None,
        settings: StartSettings::default(),
    };
    let (opened, ()) = tokio::join!(
        open_over(io, &request, Path::new(CLAUDE), options.clone()),
        peer.play()
    );
    let mut opened = opened.unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(1, 1)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = base64::engine::general_purpose::STANDARD.encode(png.into_inner());
    peer.send(&format!(
        "{}\n{}\n{}\n{}\n",
        json!({"v":1,"event":"session_info","generation":7,"session_id":"live-session"}),
        json!({"v":1,"event":"assistant_content","generation":7,"blocks":[{"type":"tool_use","id":"pic","name":"mcp__demo__take_screenshot","input":{}}]}),
        json!({"v":1,"event":"tool_result","generation":7,"tool_use_id":"pic","picture_session":"another-session","pictures":[{"media_type":"image/png","data":png}],"text":"wrong session"}),
        json!({"v":1,"event":"tool_result","generation":7,"tool_use_id":"pic","picture_session":"live-session","pictures":[{"media_type":"image/png","data":png}, {"media_type":"image/png","data":"aGVsbG8="}],"text":"[image]\n[image]"}),
    ))
    .await;
    let mut finished = 0;
    let mut pictures = Vec::new();
    while finished < 2 {
        let event = timeout(Duration::from_secs(3), opened.events.recv())
            .await
            .unwrap()
            .unwrap();
        if let EventKind::ToolUpdated {
            status: crate::ToolStatus::Succeeded,
            detail: Some(detail),
            output,
            ..
        } = event.kind
        {
            finished += 1;
            assert!(!detail.payload().contains(&png));
            assert!(!output.unwrap_or_default().contains(&png));
            pictures = crate::read_step_pictures(detail.payload());
            if finished == 1 {
                assert!(pictures.is_empty());
            }
        }
    }
    assert_eq!(pictures.len(), 2);
    assert_eq!((pictures[0].width, pictures[0].height), (Some(1), Some(1)));
    assert_eq!((pictures[1].width, pictures[1].height), (None, None));
    let id = &pictures[0].id;
    assert!(
        options
            .pictures
            .read(&request.chat_id, id, false)
            .unwrap()
            .starts_with(b"\x89PNG")
    );
    assert!(options.pictures.read("another-chat", id, false).is_none());
    assert!(
        options
            .pictures
            .read(&request.chat_id, &pictures[1].id, false)
            .is_none()
    );
    let (_, ()) = tokio::join!(opened.runtime.close(), async {
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });
    assert!(options.pictures.read(&request.chat_id, id, false).is_none());
}

async fn drain(events: &mut EventStream) -> Vec<EventKind> {
    sleep(Duration::from_millis(1)).await;
    let mut kinds = Vec::new();
    while let Ok(event) = events.try_recv() {
        assert_eq!(event.generation, GENERATION);
        kinds.push(event.kind);
    }
    kinds
}

fn start_turn(id: &str, text: &str) -> Submission {
    Submission {
        submission: SubmissionId::new(id),
        generation: GENERATION,
        kind: SubmissionKind::StartTurn,
        text: text.to_owned(),
        context: Vec::new(),
        attachments: Vec::new(),
    }
}

fn turn(id: &str) -> NativeTurnId {
    NativeTurnId::new(id)
}

fn answer(request: &str, answer: InteractionAnswer) -> InteractionResponse {
    InteractionResponse {
        generation: GENERATION,
        request: NativeRequestId::new(request),
        answer,
    }
}

fn approve(request: &str, decision: ApprovalDecision) -> InteractionResponse {
    answer(request, InteractionAnswer::Approval(decision))
}

fn interrupt(expected_turn: &str) -> InterruptRequest {
    InterruptRequest {
        generation: GENERATION,
        expected_turn: turn(expected_turn),
    }
}

fn processing(submission: &str, turn: &str) -> String {
    format!("evidence {submission} Processing {{ turn: NativeTurnId({turn:?}) }}")
}

/// Submits while the peer plays to its next mark, as the supervisor would while it
/// keeps receiving events.
async fn submit(
    peer: &mut Peer,
    runtime: &Arc<dyn HarnessRuntime>,
    submission: Submission,
) -> DispatchOutcome {
    let (outcome, ()) = tokio::join!(runtime.submit(submission), peer.play());
    outcome
}

#[tokio::test(start_paused = true)]
async fn handoff_opening_requires_the_actual_claude_account_before_dispatch() {
    use crate::handover::account::{CLAUDE_ACCOUNT_CHANGED, OPENING_ACCOUNT, OpeningAccount};

    let approved = "a@example.test";
    for (known, actual, signed_out, expected_problem) in [
        (
            Some(approved),
            Some("b@example.test"),
            false,
            Some(ProblemKind::Other),
        ),
        (Some(approved), None, false, Some(ProblemKind::Other)),
        (Some(approved), None, true, Some(ProblemKind::LoginRequired)),
        (Some(approved), Some(approved), false, None),
        (None, None, false, None),
    ] {
        let observed = json!({"email": actual, "signed_out": signed_out});
        let handshake = fixture!("handshake")
            .replace(
                r#""cmd":"open""#,
                r#""cmd":"open","read_opening_account":true"#,
            )
            .replace(
                r#""event":"session_initialized""#,
                &format!(r#""event":"session_initialized","opening_account":{observed}"#),
            );
        let expected = OpeningAccount::ClaudeCode {
            identity: known.map(crate::device_usage_identity),
        };
        let (mut peer, opened) = OPENING_ACCOUNT
            .scope(Some(expected), open_with(&handshake, SessionStart::New))
            .await;

        if let Some(kind) = expected_problem {
            let Err(problem) = opened else {
                panic!("opened a runtime that could send to an unapproved account")
            };
            assert_eq!(problem.kind, kind);
            assert!(problem.detail.is_none());
            if kind == ProblemKind::Other {
                assert_eq!(problem.message, CLAUDE_ACCOUNT_CHANGED);
            }
            assert!(peer.stdin_closed().await);
            continue;
        }

        let OpenedRuntime {
            runtime,
            events: _events,
            ..
        } = opened.expect("the authorized session opens");
        let submission = Submission {
            context: vec!["private background".to_owned()],
            ..start_turn("opening", "begin the handoff")
        };
        let (outcome, ()) = tokio::join!(runtime.submit(submission), async {
            let written = peer.written().await;
            assert_eq!(written["cmd"], "submit");
            assert_eq!(written["text"], "begin the handoff");
            assert_eq!(written["context"], json!(["private background"]));
            peer.send(
                "{\"v\":1,\"event\":\"input_handed_to_sdk\",\"generation\":7,\"submission_id\":\"opening\"}\n",
            )
            .await;
        });
        assert_eq!(outcome, DispatchOutcome::Written);
        peer.assert_nothing_written().await;
    }
}

#[tokio::test]
async fn a_file_only_message_keeps_the_snapshot_readable_until_claude_closes() {
    let (mut peer, runtime, _events) = open().await;
    let file = ticketd_core::ChatAttachmentContent::from_data_url(
        "notes.txt",
        "data:text/plain;base64,b3JpZ2luYWwgYnl0ZXMNCg==",
        100,
    )
    .unwrap();
    let submission = Submission {
        context: Vec::new(),
        attachments: vec![file],
        ..start_turn("sub-1", "")
    };
    let (outcome, written) = tokio::join!(runtime.submit(submission), async {
        let written = peer.written().await;
        peer.send(
            "{\"v\":1,\"event\":\"input_handed_to_sdk\",\"generation\":7,\"submission_id\":\"sub-1\"}\n",
        )
        .await;
        written
    });
    assert_eq!(outcome, DispatchOutcome::Written);
    assert_eq!(written["cmd"], "submit");
    assert_eq!(written["text"], "");
    let attachments = written["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1);
    let attachment = &attachments[0];
    assert_eq!(attachment["type"], "file");
    assert_eq!(attachment["name"], "notes.txt");
    let path = Path::new(attachment["path"].as_str().unwrap());
    assert!(path.is_absolute());
    assert_eq!(std::fs::read(path).unwrap(), b"original bytes\r\n");

    let (closed, ()) = tokio::join!(runtime.close(), async {
        assert!(peer.stdin_closed().await);
        assert!(path.is_file());
        peer.exit(0);
    });
    assert!(matches!(closed, CloseOutcome::Confirmed { .. }));
    assert!(!path.exists());
}

#[tokio::test(start_paused = true)]
async fn a_rejected_submission_releases_only_its_handoff_copy() {
    let (mut peer, runtime, mut events) = open().await;
    let file = ticketd_core::ChatAttachmentContent::from_data_url(
        "notes.txt",
        "data:text/plain;base64,bm90ZXM=",
        100,
    )
    .unwrap();
    let submission = || Submission {
        context: Vec::new(),
        attachments: vec![file.clone()],
        ..start_turn("sub-1", "")
    };
    let handoff =
        |command: &Value| PathBuf::from(command["attachments"][0]["path"].as_str().unwrap());
    let (accepted, accepted_copy) = tokio::join!(runtime.submit(submission()), async {
        let path = handoff(&peer.written().await);
        let event = json!({"v": 1, "event": "input_handed_to_sdk", "generation": 7,
            "submission_id": "sub-1"});
        peer.send(&format!("{event}\n")).await;
        path
    });
    assert_eq!(accepted, DispatchOutcome::Written);

    let refusal = |command: &Value| {
        json!({"v": 1, "event": "command_rejected", "id": command["id"],
            "code": "duplicate_submission", "message": "submission is unresolved"})
    };
    let (rejected, rejected_copy) = tokio::join!(runtime.submit(submission()), async {
        let command = peer.written().await;
        let path = handoff(&command);
        assert_eq!(std::fs::read(&path).unwrap(), b"notes");
        peer.send(&format!("{}\n", refusal(&command))).await;
        path
    });
    assert!(matches!(rejected, DispatchOutcome::Rejected { .. }));
    assert!(!rejected_copy.exists());
    assert_eq!(std::fs::read(&accepted_copy).unwrap(), b"notes");

    let (unconfirmed, command) = tokio::join!(runtime.submit(submission()), peer.written());
    assert_eq!(unconfirmed, DispatchOutcome::Written);
    let unconfirmed_copy = handoff(&command);
    assert_eq!(std::fs::read(&unconfirmed_copy).unwrap(), b"notes");
    peer.send(&format!("{}\n", refusal(&command))).await;
    assert!(matches!(
        events.recv().await.unwrap().kind,
        EventKind::SubmissionEvidence {
            evidence: DeliveryEvidence::Rejected { .. },
            ..
        }
    ));
    assert!(!unconfirmed_copy.exists());
    assert_eq!(std::fs::read(&accepted_copy).unwrap(), b"notes");
}

#[tokio::test(start_paused = true)]
async fn claude_checks_image_size_before_queuing_or_sending_a_chat_attachment() {
    let adapter = ClaudeAdapter::new("ticketd-chat-bridge-claude");
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
    let image = ticketd_core::ChatAttachmentContent::from_image_data_url(
        "screenshot.png",
        &format!("data:image/png;base64,{png}"),
    )
    .unwrap();
    assert_eq!(adapter.attachment_refusal(&[image]), None);

    let png_header = &png[..24];
    let oversized = format!(
        "data:image/png;base64,{png_header}{}",
        "A".repeat(10_000_004 - png_header.len())
    );
    let image =
        ticketd_core::ChatAttachmentContent::from_image_data_url("large.png", &oversized).unwrap();
    assert_eq!(
        adapter.attachment_refusal(std::slice::from_ref(&image)),
        Some(Refusal::ImageInputTooLarge)
    );
    let (mut peer, runtime, _events) = open().await;
    let outcome = runtime
        .submit(Submission {
            context: Vec::new(),
            attachments: vec![image],
            ..start_turn("sub-1", "Look at this")
        })
        .await;
    assert_eq!(
        outcome,
        DispatchOutcome::NotSent(Refusal::ImageInputTooLarge)
    );
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn handing_input_to_the_sdk_is_a_write_and_later_evidence_arrives_as_events() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("input_lifecycle"));

    let outcome = submit(&mut peer, &runtime, start_turn("sub-1", "List the files")).await;

    // The SDK took the input. That is not an acknowledgment and names no turn.
    assert_eq!(outcome, DispatchOutcome::Written);
    assert_eq!(seen(&mut events).await, [] as [&str; 0]);

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        [
            "session sess-1",
            "notice EffectiveSettings",
            "settings model=claude-test[] permission=default[\"default\", \"acceptEdits\", \"plan\", \"bypassPermissions\"]",
            "turn-started local-turn-1",
            "delta text-1 \"Here\"",
            &processing("sub-1", "local-turn-1"),
            "delta text-1 \" you go\"",
            "turn-branch-point local-turn-1 uuid-1",
            "message text-1 \"Here you go\"",
            // Thinking whose start the bridge did not report has no times.
            "reasoning thinking-1 done None None Some(\"pondering\") None",
            "tool toolu_1 \"Bash\" Running None",
            "tool toolu_1 \"Bash\" Succeeded Some(\"a.txt\")",
            "message text-2 \"Done.\"",
        ]
    );

    // One turn at a time, and a steer must name the active turn: neither writes anything.
    let second = runtime.submit(start_turn("sub-2", "And then?")).await;
    let steered = runtime
        .submit(Submission {
            kind: SubmissionKind::Steer {
                expected_turn: turn("an-older-turn"),
            },
            ..start_turn("sub-3", "Also this")
        })
        .await;
    assert_eq!(
        second,
        DispatchOutcome::NotSent(Refusal::TurnMismatch {
            active: Some(turn("local-turn-1"))
        })
    );
    assert_eq!(
        steered,
        DispatchOutcome::NotSent(Refusal::TurnMismatch {
            active: Some(turn("local-turn-1"))
        })
    );
    peer.assert_nothing_written().await;

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        ["turn-ended local-turn-1 Completed [\"sub-1\"]"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_permission_names_the_command_apart_from_why_it_is_asked() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("permission_command"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Run the tests")).await;

    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started local-turn-1",
            &processing("sub-1", "local-turn-1"),
            "tool toolu_1 \"Bash\" Running None",
            "approval 7-1 \"npm test\" Some(\"Runs the project's tests\") [Allow, Deny]",
            // With only a reason given, it is the request's one description.
            "tool toolu_2 \"WebFetch\" Running None",
            "approval 7-2 \"Fetching is not allowed by your settings\" None [Allow, Deny]",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn output_keeps_flowing_while_a_permission_or_question_waits_for_its_answer() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("permission_wait"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Change it")).await;

    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started local-turn-1",
            &processing("sub-1", "local-turn-1"),
            "turn-branch-point local-turn-1 uuid-1",
            "tool toolu_1 \"Write\" Running None",
            // Listed as soon as the edit starts; confirmed only by its result.
            "files [\"Modified /work/chat-1/a.txt unconfirmed\"]",
            "approval 7-1 \"Write to a.txt\" None [Allow, Deny]",
            "delta text-1 \"Waiting\"",
        ]
    );

    // Remembering a rule is not offered, and a request takes one answer.
    let remembered = runtime
        .respond(approve("7-1", ApprovalDecision::AllowForSession))
        .await;
    assert_eq!(remembered, RespondOutcome::NotSent(Refusal::Unsupported));
    peer.assert_nothing_written().await;
    let allowed = runtime
        .respond(approve("7-1", ApprovalDecision::Allow))
        .await;
    let again = runtime
        .respond(approve("7-1", ApprovalDecision::Deny))
        .await;
    assert_eq!(allowed, RespondOutcome::Sent);
    assert_eq!(again, RespondOutcome::NotSent(Refusal::UnknownRequest));

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        [
            "resolved 7-1 Answered",
            "question 7-2 Which scope? \"Which scope?\" [\"Small: Only this file\", \"Large: The whole folder\"]",
        ]
    );

    let answers = |scope: &[&str]| {
        let values = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect();
        answer(
            "7-2",
            InteractionAnswer::Answers(vec![
                QuestionAnswer {
                    question_id: "Which scope?".to_owned(),
                    values: values(scope),
                },
                QuestionAnswer {
                    question_id: "Which files?".to_owned(),
                    values: values(&["a.txt", "b.txt"]),
                },
            ]),
        )
    };
    // A question is not a permission, and one choice means one value.
    let allowed = runtime
        .respond(approve("7-2", ApprovalDecision::Allow))
        .await;
    let two_scopes = runtime.respond(answers(&["Small", "Large"])).await;
    assert_eq!(allowed, RespondOutcome::NotSent(Refusal::Unsupported));
    assert_eq!(two_scopes, RespondOutcome::NotSent(Refusal::Unsupported));
    assert_eq!(
        runtime.respond(answers(&["Small"])).await,
        RespondOutcome::Sent
    );

    peer.play().await;
    assert_eq!(seen(&mut events).await, ["resolved 7-2 Answered"]);
}

#[tokio::test(start_paused = true)]
async fn cancellation_invalidates_answers_even_when_one_is_already_on_its_way() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("cancellation_race"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Change it")).await;
    drain(&mut events).await;

    // Claude Code withdrew the first request itself.
    let withdrawn = runtime
        .respond(approve("7-1", ApprovalDecision::Allow))
        .await;
    assert_eq!(withdrawn, RespondOutcome::NotSent(Refusal::UnknownRequest));

    let (interrupted, ()) = tokio::join!(runtime.interrupt(interrupt("local-turn-1")), async {
        peer.play().await;
        sleep(Duration::from_millis(1)).await;
        // The interrupt's cancellation of 7-2 was read; that of 7-3 was not yet.
        let cancelled = runtime
            .respond(approve("7-2", ApprovalDecision::Allow))
            .await;
        let racing = runtime
            .respond(approve("7-3", ApprovalDecision::Allow))
            .await;
        assert_eq!(cancelled, RespondOutcome::NotSent(Refusal::UnknownRequest));
        assert_eq!(racing, RespondOutcome::Sent);
        peer.play().await;
    });

    // Acknowledged is not interrupted, and the racing approval resolved nothing.
    assert_eq!(interrupted, InterruptOutcome::Acknowledged);
    assert_eq!(
        seen(&mut events).await,
        ["resolved 7-2 Withdrawn", "resolved 7-3 Withdrawn"]
    );

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        [
            "session sess-1",
            // Claude Code ends an interrupted turn with an unsuccessful result; that an
            // interrupt was written is evidence, and the supervisor reads the turn.
            "turn-evidence local-turn-1 interrupt-written",
            "turn-ended local-turn-1 Failed(Other) [\"sub-1\"]"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_refused_input_does_not_hide_the_origin_of_the_turn_the_harness_starts_by_itself() {
    let (mut peer, runtime, mut events) = open().await;
    let refusal = |command: &Value| {
        json!({"v": 1, "event": "command_rejected", "id": command["id"],
            "code": "turn_active", "message": "a turn is active"})
    };
    let (outcome, ()) = tokio::join!(runtime.submit(start_turn("sub-1", "hello")), async {
        let command = peer.written().await;
        peer.send(&format!("{}\n", refusal(&command))).await;
    });
    assert!(matches!(outcome, DispatchOutcome::Rejected { .. }));
    drain(&mut events).await;
    // The bridge does not hold the input, so output with none behind it is the harness's.
    let output = json!({"v": 1, "event": "assistant_content", "generation": 7,
        "parent_tool_use_id": null, "model": "claude-haiku-5-5",
        "blocks": [{"type": "text", "text": "Back."}]});
    peer.send(&format!("{output}\n")).await;
    let started = drain(&mut events)
        .await
        .into_iter()
        .find_map(|event| match event {
            EventKind::TurnStarted { origin, .. } => Some(origin),
            _ => None,
        });
    assert!(matches!(started, Some(Some(_))), "{started:?}");
}

#[tokio::test(start_paused = true)]
async fn a_result_resolves_the_inputs_it_names_and_no_others() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("merged_inputs"));

    submit(&mut peer, &runtime, start_turn("sub-1", "First")).await;
    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started local-turn-1",
            &processing("sub-1", "local-turn-1"),
            &processing("sub-2", "local-turn-1"),
            "session sess-1",
            "turn-ended local-turn-1 Completed [\"sub-1\", \"sub-2\"]",
        ]
    );

    // A result that names no input ends a turn without resolving the pending one.
    submit(&mut peer, &runtime, start_turn("sub-3", "Third")).await;
    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started local-turn-2",
            "turn-ended local-turn-2 Failed(Other) []"
        ]
    );

    // The bridge still holds that input, and its refusal is reported as such.
    let refused = submit(&mut peer, &runtime, start_turn("sub-4", "Fourth")).await;
    assert_eq!(
        refused,
        DispatchOutcome::Rejected {
            reason: "turn_active: a turn is active".to_owned()
        }
    );
}

#[tokio::test(start_paused = true)]
async fn a_session_that_ends_on_its_own_is_a_loss_and_unread_input_was_not_sent() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("session_loss"));

    let outcome = submit(&mut peer, &runtime, start_turn("sub-1", "Deploy it")).await;

    // The bridge said the SDK never took the input.
    assert_eq!(outcome, DispatchOutcome::NotSent(Refusal::RuntimeClosed));
    let lost = drain(&mut events).await;
    let [
        EventKind::RuntimeLost {
            exit_code: None,
            diagnostics,
        },
    ] = lost.as_slice()
    else {
        panic!("only the loss, got {lost:?}");
    };
    assert!(diagnostics.contains("Claude Code process exited with code 1"));
    // The bridge is released, and nothing follows the loss.
    assert!(peer.stdin_closed().await);
    peer.exit(0);
    assert_eq!(events.recv().await, None);
    assert_eq!(
        runtime.close().await,
        CloseOutcome::Confirmed { exit_code: Some(0) }
    );
}

#[tokio::test(start_paused = true)]
/// Unmapped SDK frames (L5: status, hook lifecycle) are routine and not reported;
/// unknown bridge events and requests still are.
async fn unknown_traffic_is_reported_declined_and_never_ends_a_turn() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("unknown_frames"));

    submit(&mut peer, &runtime, start_turn("sub-1", "Go")).await;

    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started local-turn-1",
            &processing("sub-1", "local-turn-1"),
            "unknown malformed",
            "unknown malformed",
            "unknown from_the_future",
            "unknown delta",
            "unknown command_rejected",
            "turn-branch-point local-turn-1 uuid-1",
            "unknown server_tool_use",
            "unknown tool_result",
            // A question that cannot be shown is declined, as the transcript checks.
            "unknown question_request",
        ]
    );

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        [
            "session sess-1",
            "turn-ended local-turn-1 Completed [\"sub-1\"]"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn structured_failures_end_the_turn_and_thrown_ones_do_not() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("failures"));

    submit(&mut peer, &runtime, start_turn("sub-1", "Go")).await;
    let failed = drain(&mut events).await;
    let Some(EventKind::TurnEnded {
        outcome: crate::TurnOutcome::Failed(problem),
        ..
    }) = failed.last()
    else {
        panic!("a failed turn, got {failed:?}");
    };
    assert_eq!(problem.kind, ProblemKind::QuotaExhausted);
    assert_eq!(problem.message, "Rate limited");
    // The reset time Claude Code reported before failing travels with the problem,
    // and the report itself is not shown as traffic ticketd does not understand.
    assert_eq!(problem.resets_at, Some(1_730_948_100));
    let unknown = |event: &EventKind| matches!(event, EventKind::Unknown { .. });
    assert!(!failed.iter().any(unknown), "{failed:?}");

    submit(&mut peer, &runtime, start_turn("sub-2", "Again")).await;
    drain(&mut events).await;
    let interrupting = runtime.interrupt(interrupt("local-turn-2"));
    let (interrupted, ()) = tokio::join!(interrupting, peer.play());

    // The interrupt call threw: unconfirmed, and the turn is still running.
    assert_eq!(interrupted, InterruptOutcome::Unconfirmed);
    assert_eq!(seen(&mut events).await, [] as [&str; 0]);

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        [
            "notice Warning local-turn-2 \"Claude Code reported a failure: late failure\"",
            "turn-evidence local-turn-2 interrupt-written",
            "turn-ended local-turn-2 Completed [\"sub-2\"]",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn closing_ends_the_bridge_and_is_not_a_loss() {
    let (mut peer, runtime, mut events) = open().await;

    let (closed, ()) = tokio::join!(runtime.close(), async {
        assert!(peer.stdin_closed().await);
        let ended = json!({"v": 1, "event": "session_ended", "generation": 7,
            "reason": "closed", "error": null, "unresolved_inputs": []});
        peer.send(&format!("{ended}\n")).await;
        sleep(Duration::from_millis(1)).await;
        peer.exit(0);
    });

    assert_eq!(closed, CloseOutcome::Confirmed { exit_code: Some(0) });
    assert_eq!(events.recv().await, None);
    let after = runtime.submit(start_turn("sub-1", "Hello")).await;
    assert_eq!(after, DispatchOutcome::NotSent(Refusal::RuntimeClosed));
}

#[tokio::test(start_paused = true)]
async fn an_older_claude_code_or_another_protocol_opens_no_session() {
    let (mut peer, opened) = open_with(fixture!("open_incompatible"), SessionStart::New).await;
    let problem = opened.expect_err("an older Claude Code is refused");
    assert_eq!(problem.kind, ProblemKind::IncompatibleVersion);
    assert!(problem.message.contains("Claude Code 2.1.322 or newer"));
    // No `open` was written, and the bridge was released.
    assert!(peer.stdin_closed().await);

    let (_peer, opened) = open_with(fixture!("open_wrong_protocol"), SessionStart::New).await;
    let problem = opened.expect_err("another protocol is refused");
    assert_eq!(problem.kind, ProblemKind::Other);
    assert!(problem.message.contains("unsupported_protocol"));
}

#[tokio::test(start_paused = true)]
async fn resuming_a_missing_session_reports_unavailable_history() {
    let resume = SessionStart::Resume(NativeSessionId::new("sess-9"));

    let (_peer, opened) = open_with(fixture!("resume_missing"), resume).await;

    let problem = opened.expect_err("the session is gone");
    assert_eq!(problem.kind, ProblemKind::NativeHistoryUnavailable);
    assert!(problem.message.contains("No conversation found"));
}

#[tokio::test(start_paused = true)]
async fn the_options_probe_lists_models_with_their_efforts_and_closes_the_bridge() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("options"));

    let probing = probe_options(io, Path::new(CLAUDE), Options::default());
    let (options, ()) = tokio::join!(probing, async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    let options = options.expect("Claude Code listed its models");
    let models: Vec<_> = options
        .models
        .iter()
        .map(|choice| {
            let efforts: Vec<_> = choice.efforts.iter().map(|e| e.id.as_str()).collect();
            (choice.model.id.as_str(), choice.model.is_default, efforts)
        })
        .collect();
    assert_eq!(
        models,
        [
            ("default", true, vec!["low", "medium", "high", "max"]),
            ("sonnet", false, vec![]),
        ]
    );
    // The default row names what it runs; a row of its own name names nothing.
    assert_eq!(options.models[0].runs_as.as_deref(), Some("Opus 5.5"));
    assert_eq!(options.models[1].runs_as, None);
    // Before a session Claude Code's own mode is unknown; Full access is a choice.
    let permission = options.permission.expect("Claude Code's modes");
    assert_eq!(permission.current, None);
    let full = permission
        .options
        .iter()
        .find(|o| o.permission == Some(crate::PermissionKind::FullAccess))
        .expect("Full access is offered");
    assert_eq!(
        (full.id.as_str(), full.allowed),
        ("bypassPermissions", true)
    );
    assert_eq!(permission.refusal("bypassPermissions"), None);
}

#[tokio::test(start_paused = true)]
async fn the_usage_probe_reads_the_account_without_opening_a_chat() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("usage"));

    let reading = probe_usage(io, Path::new(CLAUDE), Options::default());
    let (report, ()) = tokio::join!(reading, async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(report.state, UsageState::Reported);
    assert_eq!(report.account.as_deref(), Some("sample@example.com"));
    assert_eq!(report.plan.as_deref(), Some("Max"));
    assert!(report.read_at.is_some());
    let [session, model] = report.windows.as_slice() else {
        panic!("expected the two valid usage windows");
    };
    assert_eq!(session.label, "Session");
    assert_eq!(session.used_percent, 64.0);
    assert_eq!(session.resets_at, Some(1795942800));
    assert_eq!(model.label, "Fable weekly");
    assert_eq!(model.used_percent, 12.0);
    assert_eq!(model.resets_at, None);
}

#[tokio::test(start_paused = true)]
async fn the_usage_probe_stops_before_the_experimental_read_on_an_older_cli() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("open_incompatible"));

    let reading = probe_usage(io, Path::new(CLAUDE), Options::default());
    let (report, ()) = tokio::join!(reading, async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(report.state, UsageState::NotReported);
    assert!(report.windows.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn a_native_claude_process_blocks_removal_after_the_bridge_is_lost() {
    use std::fs;
    use std::process::{Command, Stdio};
    use ticketd_core::{NewManagedWorktree, Workspace};
    use uuid::Uuid;

    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("repo");
    fs::create_dir(&source).unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "first",
        ],
    ] {
        worktree_git::git(&source, args);
    }
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    workspace
        .create_project("Fixture", source.to_str().unwrap())
        .unwrap();
    let checkout = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/native".into(),
            },
        )
        .unwrap();
    let use_claim = workspace
        .acquire_managed_worktree_use(&checkout.path)
        .unwrap();
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: checkout.path.clone(),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };

    async fn open_marker(peer: &mut Peer) -> std::path::PathBuf {
        let hello = peer.written().await;
        assert_eq!(hello["cmd"], "hello");
        peer.send("{\"v\":1,\"event\":\"hello\",\"id\":\"c1\",\"protocol\":1,\"managed_process_markers\":2}\n").await;
        let inspect = peer.written().await;
        assert_eq!(inspect["cmd"], "inspect");
        peer.send("{\"v\":1,\"event\":\"inspection\",\"id\":\"c2\",\"claude_version\":\"2.1.322\",\"sdk_claude_code_version\":\"2.1.322\"}\n").await;
        let open = peer.written().await;
        assert_eq!(open["cmd"], "open");
        let [marker] = open["managed_process_markers"]
            .as_array()
            .unwrap()
            .as_slice()
        else {
            panic!("the bridge must receive one planned marker");
        };
        let marker = std::path::PathBuf::from(marker.as_str().unwrap());
        assert!(!marker.exists());
        marker
    }

    let (mut peer, io) = pipes();
    let opening = crate::stdio::OPENING_WORKTREE.scope(
        use_claim.clone(),
        open_over(io, &request, Path::new(CLAUDE), Options::default()),
    );
    let (opened, marker) = tokio::join!(opening, async {
        let marker = open_marker(&mut peer).await;
        peer.exit(1);
        marker
    });
    assert!(opened.is_err());
    assert!(!marker.exists());

    let (mut peer, io) = pipes();
    let opening = crate::stdio::OPENING_WORKTREE.scope(
        use_claim,
        open_over(io, &request, Path::new(CLAUDE), Options::default()),
    );
    let (opened, native) = tokio::join!(opening, async {
        let marker = open_marker(&mut peer).await;
        fs::File::create_new(&marker).unwrap();
        let native = Command::new("/bin/cat")
            .current_dir(&checkout.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        fs::write(marker, native.id().to_le_bytes()).unwrap();
        // Lose the bridge before session initialization while native Claude stays alive.
        peer.exit(1);
        native
    });
    assert!(opened.is_err());
    drop(workspace);
    let workspace = Workspace::open(&db).unwrap();
    let blocked = workspace
        .claim_managed_worktree_removal(checkout.id)
        .is_err();
    let mut native = native;
    assert!(native.try_wait().unwrap().is_none());
    drop(native.stdin.take());
    assert!(native.wait().unwrap().success());
    assert!(blocked);

    let _removal = workspace
        .claim_managed_worktree_removal(checkout.id)
        .unwrap();
    worktree_git::git(
        &source,
        &["worktree", "remove", "--", checkout.path.to_str().unwrap()],
    );
    assert!(!checkout.path.exists());
    worktree_git::git(
        &source,
        &["show-ref", "--verify", "refs/heads/ticketd/native"],
    );
}

#[tokio::test(start_paused = true)]
async fn a_new_session_opens_with_new_chats_picks() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("start_settings"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        design_tool: false,
        draft_only: false,
        recorded_settings: None,
        settings: StartSettings {
            model: Some("sonnet".to_owned()),
            effort: Some("high".to_owned()),
            permission: Some("acceptEdits".to_owned()),
            ..StartSettings::default()
        },
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// A person's own Chat is given the Design tool: the CLI by its path, the commands and
/// what the Agent is told (ADR 0081). The other open fixtures name no tool.
#[tokio::test(start_paused = true)]
async fn a_persons_chat_opens_with_the_design_tool() {
    let (mut peer, io) = pipes();
    let script = fixture!("design_tool_open")
        .replace(
            "$VERBS",
            &json!(ticketd_core::DesignCommand::verbs()).to_string(),
        )
        .replace(
            "$REFUSED",
            &json!(ticketd_core::DesignCommand::REFUSED_OPTIONS).to_string(),
        )
        .replace(
            "$DESCRIPTION",
            &json!(crate::codex::design_description()).to_string(),
        );
    peer.load(&script);
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: Some(PathBuf::from("/opt/ticketd/ticketd")),
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: true,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// A Design tool call reads in the Chat like the command it stands for.
#[test]
fn a_design_tool_call_shows_as_the_design_command() {
    use crate::{StepAction, ToolEvidence, read_claude_steps};
    use ticketd_core::ChatToolState;

    let steps = read_claude_steps(ToolEvidence {
        name: "mcp__ticketd_design__ticketd_design",
        input: r#"{"arguments":["save","artifact-1"]}"#,
        output: None,
        state: ChatToolState::Completed,
        working_directory: "/demo",
    });
    assert_eq!(
        steps[0].action,
        StepAction::Other {
            name: "ticketd design save artifact-1".into()
        }
    );
    let steps = read_claude_steps(ToolEvidence {
        name: "mcp__ticketd_draft__ticketd_draft",
        input: r#"{"arguments":["save","--file","-"],"stdin":"{}"}"#,
        output: None,
        state: ChatToolState::Completed,
        working_directory: "/demo",
    });
    assert_eq!(
        steps[0].action,
        StepAction::Other {
            name: "ticketd template draft save --file -".into()
        }
    );
}

/// #387 M1, D11: a Chat taken over from a run resumes the agent's session with what
/// an untouched New Chat sends ("Ask before edits" on Claude Code's default model),
/// never the agent's "don't ask" nor whatever Claude Code's own `defaultMode` says.
#[tokio::test(start_paused = true)]
async fn a_chat_taken_over_from_a_run_resumes_with_new_chats_defaults() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("takeover_resume"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("sess-9")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: true,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// #387 5A1: the same when the run never got a session, so the Chat opens a fresh one.
#[tokio::test(start_paused = true)]
async fn a_chat_taken_over_before_its_session_exists_opens_with_new_chats_defaults() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("takeover_fresh"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: true,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// A Chat taken over from a run and then handed over opens with the mode that asks
/// first, whatever Claude Code's own `defaultMode` says.
#[tokio::test(start_paused = true)]
async fn a_taken_over_chat_handed_over_to_claude_code_asks_first() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("takeover_fresh"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: true,
        isolate_memory: false,
        scratchpad: None,
        design_tool: false,
        draft_only: false,
        recorded_settings: None,
        // What a handover writes for its destination.
        settings: StartSettings {
            permission: Some("default".into()),
            forget_recorded_model: true,
            ..StartSettings::default()
        },
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// #408: Claude Code resumes a session's history but not its model or permission
/// mode. A person's Chat resumed after a restart opens with what it last reported in
/// effect, not with Claude Code's own `defaultMode`.
#[tokio::test(start_paused = true)]
async fn a_resumed_chat_opens_with_the_settings_it_last_ran_with() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_recorded"));
    let recorded = json!({
        "claude_code_version": "2.1.322",
        "cwd": "/work/chat-1",
        "model": "claude-opus-test",
        "permission_mode": "plan",
        "reopen_with": {"permission_mode": "plan"},
    });
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("sess-9")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: Some(recorded.to_string()),
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

#[tokio::test(start_paused = true)]
async fn an_agent_without_a_model_does_not_resume_on_anothers() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_own_default_model"));
    let recorded = json!({
        "claude_code_version": "2.1.322",
        "cwd": "/work/chat-1",
        "model": "claude-opus-test",
        "permission_mode": "plan",
        "reopen_with": {"permission_mode": "plan"},
    });
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("sess-9")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        design_tool: false,
        draft_only: false,
        recorded_settings: Some(recorded.to_string()),
        settings: StartSettings {
            forget_recorded_model: true,
            ..StartSettings::default()
        },
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// A Chat the person put in Full access is still in it after a restart.
#[tokio::test(start_paused = true)]
async fn a_resumed_chat_in_full_access_stays_in_it() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_full_access"));
    let recorded = json!({
        "model": "claude-opus-test",
        "permission_mode": "bypassPermissions",
        "reopen_with": {"permission_mode": "bypassPermissions"},
    });
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("sess-9")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: Some(recorded.to_string()),
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// The effort a Chat last ran with is kept with its record, so a session opened for it
/// again runs with it: Claude Code resumes no effort of its own.
#[tokio::test(start_paused = true)]
async fn a_resumed_chat_opens_with_the_effort_it_last_ran_with() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_effort"));
    let recorded = json!({
        "model": "claude-opus-test",
        "permission_mode": "plan",
        "reopen_with": {"permission_mode": "plan", "effort": "low"},
    });
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("sess-9")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: Some(recorded.to_string()),
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// T-QZ66: before any session a Chat shows the mode opening gives it.
#[test]
fn a_chat_shows_the_mode_it_reopens_with_before_a_session() {
    use crate::HarnessAdapter;
    let shown = |recorded: Option<Value>, picked: Option<&str>| {
        let recorded = recorded.map(|recorded| recorded.to_string());
        super::ClaudeAdapter::new("bridge")
            .permission_before_session(recorded.as_deref(), picked)
            .and_then(|setting| setting.current)
    };
    let full = json!({"permission_mode": "bypassPermissions",
                      "reopen_with": {"permission_mode": "bypassPermissions"}});
    assert_eq!(
        shown(Some(full.clone()), None).as_deref(),
        Some("bypassPermissions")
    );
    assert_eq!(
        shown(Some(full), Some("default")).as_deref(),
        Some("default")
    );
    // An Automation agent's record is not the person's: a Chat that ran asks before edits.
    let agent =
        json!({"permission_mode": "dontAsk", "reopen_with": {"permission_mode": "dontAsk"}});
    assert_eq!(shown(Some(agent), None).as_deref(), Some("default"));
    // Without a record, Claude Code's own `defaultMode` decides, which only a session shows.
    assert_eq!(shown(None, None), None);

    // A change the person makes is saved as the mode to reopen with; the rest stays.
    let ran = json!({"model": "claude-opus-test", "permission_mode": "bypassPermissions",
                     "reopen_with": {"permission_mode": "bypassPermissions", "effort": "low"}});
    let saved: Value = serde_json::from_str(
        &super::ClaudeAdapter::new("bridge")
            .record_permission(Some(&ran.to_string()), "default")
            .expect("the record changes"),
    )
    .unwrap();
    assert_eq!(
        saved["reopen_with"],
        json!({"permission_mode": "default", "effort": "low"})
    );
    assert_eq!(saved["model"], json!("claude-opus-test"));
    assert_eq!(shown(Some(saved), None).as_deref(), Some("default"));
}

/// #408: an earlier ticketd recorded only a session's first report, so its record can
/// name a mode the person has left since, such as Accept edits after they chose Ask
/// before edits. Its mode is not reopened with: the Chat asks before edits.
#[tokio::test(start_paused = true)]
async fn a_record_from_an_earlier_ticketd_reopens_asking_before_edits() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_unrecorded"));
    let earlier = json!({
        "claude_code_version": "2.1.322",
        "cwd": "/work/chat-1",
        "model": "claude-opus-test",
        "permission_mode": "acceptEdits",
    });
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("sess-9")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: Some(earlier.to_string()),
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());

    assert!(opened.is_ok(), "the session opens");
}

/// #408: what the Chat runs with is recorded each time it changes, so the record a
/// resumed session opens with is the latest, including a change the person made.
#[test]
fn the_settings_in_effect_are_recorded_each_time_they_change() {
    use super::session::Session;
    fn recorded(events: Vec<EventKind>) -> Vec<String> {
        events
            .into_iter()
            .filter_map(|event| match event {
                EventKind::Notice {
                    kind: crate::NoticeKind::EffectiveSettings,
                    detail,
                    ..
                } => detail.map(|detail| detail.payload().to_owned()),
                _ => None,
            })
            .collect()
    }
    let mut session = Session::default();
    let info = |mode: &str| {
        json!({"v": 1, "event": "session_info", "generation": 7, "session_id": "sess-1",
               "model": "claude-opus-test", "permission_mode": mode})
    };
    let mut said = |event: Value| recorded(session.event("session_info", &event).expect("known").0);

    assert_eq!(said(info("auto")).len(), 1, "the first report is recorded");
    assert!(said(info("auto")).is_empty(), "an unchanged report is not");
    let changed = said(info("acceptEdits"));
    assert!(
        changed[0].contains(r#""permission_mode":"acceptEdits""#),
        "{changed:?}"
    );

    let applied = recorded(
        session
            .setting_applied(crate::SettingKey::Permission, "default")
            .into_iter()
            .collect(),
    );
    assert!(
        applied[0].contains(r#""permission_mode":"default""#),
        "{applied:?}"
    );
    assert!(
        applied[0].contains(r#""model":"claude-opus-test""#),
        "{applied:?}"
    );
    assert!(
        applied[0].contains(r#""reopen_with":{"permission_mode":"default"}"#),
        "the mode a reopened session asks with is the one applied: {applied:?}"
    );

    // An effort Claude Code applied is kept to reopen with, beside the mode.
    let effort: Value = serde_json::from_str(
        &recorded(
            session
                .setting_applied(crate::SettingKey::Effort, "high")
                .into_iter()
                .collect(),
        )[0],
    )
    .unwrap();
    assert_eq!(
        effort["reopen_with"],
        json!({"permission_mode": "default", "effort": "high"})
    );
}

#[tokio::test(start_paused = true)]
async fn inspection_judges_the_pairing_without_opening_a_session() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("inspect"));

    let probing = probe(io, Path::new(CLAUDE), Options::default());
    let ((inspection, offered), ()) = tokio::join!(probing, async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    let Inspection::Installed {
        executable,
        version,
        login,
        capabilities,
    } = inspection
    else {
        panic!("installed, got {inspection:?}");
    };
    assert_eq!(executable, PathBuf::from(CLAUDE));
    assert_eq!(version.as_deref(), Some("2.1.322"));
    // Sign-in is what Claude Code says of its account; steering interrupts the running tools.
    assert_eq!(login, LoginState::SignedIn);
    assert!(
        offered.is_some_and(|listed| listed.is_ok()),
        "the check lists its options too"
    );
    assert!(matches!(
        capabilities.steering,
        Capability::Supported {
            behavior: crate::SteeringBehavior {
                interrupts_tools: true
            },
            ..
        }
    ));
}

#[test]
fn sign_in_is_read_from_how_claude_code_describes_its_account() {
    use super::runtime::account_login;
    let login = |account: Value| account_login(&account);
    assert_eq!(
        login(json!({"subscription_type": "pro"})),
        LoginState::SignedIn
    );
    assert_eq!(
        login(json!({
            "subscription_type": "Claude Max",
            "token_source": null,
            "api_key_source": null,
            "api_provider": "firstParty"
        })),
        LoginState::SignedIn
    );
    assert_eq!(
        login(json!({
            "subscription_type": null,
            "token_source": "CLAUDE_CODE_OAUTH_TOKEN",
            "api_key_source": null,
            "api_provider": "firstParty"
        })),
        LoginState::SignedIn
    );
    assert_eq!(
        login(json!({
            "subscription_type": null,
            "token_source": "none",
            "api_key_source": null,
            "api_provider": "firstParty"
        })),
        LoginState::SignedOut
    );
    assert_eq!(
        login(json!({
            "subscription_type": null,
            "token_source": "none",
            "api_key_source": "none",
            "api_provider": "firstParty"
        })),
        LoginState::SignedOut
    );
    assert_eq!(
        login(json!({
            "subscription_type": null,
            "token_source": "none",
            "api_key_source": "ANTHROPIC_API_KEY",
            "api_provider": "firstParty"
        })),
        LoginState::NonSubscription
    );
    assert_eq!(
        login(json!({"api_provider": "bedrock"})),
        LoginState::NonSubscription
    );
    assert_eq!(login(Value::Null), LoginState::Unknown);
    assert_eq!(login(json!({})), LoginState::Unknown);
}

#[test]
fn a_failed_probe_is_not_a_verdict_and_an_older_version_is() {
    let inspection = |version: Value, error: Value| {
        json!({"claude_version": version, "sdk_version": "0.3.322",
            "sdk_claude_code_version": "2.1.322", "error": error})
    };
    let judge = |version, error| verdict(Path::new(CLAUDE), &inspection(version, error));

    assert!(matches!(
        judge(json!("2.1.321"), Value::Null),
        Inspection::Incompatible { .. }
    ));
    assert!(matches!(
        judge(json!("2.2.0"), Value::Null),
        Inspection::Installed { .. }
    ));
    assert_eq!(
        judge(Value::Null, json!("spawn ENOENT")),
        Inspection::ProbeFailed {
            reason: "spawn ENOENT".to_owned()
        }
    );
}

/// An installation passes the version check only at or above the Claude Code the bridge's
/// SDK was built for, which has the steering input. When no version could be read, nothing
/// shows steering works, so it is not claimed.
#[test]
fn steering_is_claimed_only_for_an_installation_whose_version_was_checked() {
    let judge = |version: Value| {
        verdict(
            Path::new(CLAUDE),
            &json!({"claude_version": version, "sdk_version": "0.3.322",
                "sdk_claude_code_version": "2.1.322", "error": null}),
        )
    };
    let steering = |inspection| match inspection {
        Inspection::Installed { capabilities, .. } => capabilities.steering,
        other => panic!("installed, got {other:?}"),
    };
    assert!(matches!(
        steering(judge(json!("2.1.322"))),
        Capability::Supported { .. }
    ));
    assert!(matches!(
        steering(judge(Value::Null)),
        Capability::Unknown { .. }
    ));
}

#[test]
fn path_wins_over_the_installer_folders_and_shims_are_not_selected() {
    let environment = LaunchEnvironment {
        path: Some(OsString::from("/launcher/bin")),
        home: Some(PathBuf::from("/home/sam")),
        ..LaunchEnvironment::default()
    };
    let native = PathBuf::from("/home/sam/.local/bin/claude");
    let on_path = PathBuf::from("/launcher/bin/claude");

    let from_known = locate(Os::Linux, &environment, |path| path == native);
    let from_path = locate(Os::Linux, &environment, |path| {
        path == native || path == on_path
    });
    let windows = candidates(
        Os::Windows,
        &LaunchEnvironment {
            home: Some(PathBuf::from("H")),
            ..LaunchEnvironment::default()
        },
    );

    assert_eq!(from_known, Some(native.clone()));
    assert_eq!(from_path, Some(on_path.clone()));
    assert_eq!(
        windows,
        vec![
            PathBuf::from("H/.local/bin/claude.exe"),
            PathBuf::from("H/.claude/local/claude.exe"),
        ]
    );
}

/// Runs the compiled bridge when `npm run build:bridge` has produced it. Only
/// `hello` is sent: no session is opened and Claude Code is never started.
#[tokio::test]
async fn the_built_bridge_answers_hello() {
    let triple = if cfg!(all(windows, target_arch = "x86_64")) {
        "x86_64-pc-windows-msvc.exe"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else {
        return;
    };
    let bridge = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/chat-bridge-claude/dist")
        .join(format!("{BRIDGE_SIDECAR_NAME}-{triple}"));
    if !bridge.is_file() {
        eprintln!("skipped: {} has not been built", bridge.display());
        return;
    }
    let mut io = spawn(
        &bridge,
        &[],
        crate::stdio::Serving::Nothing,
        &ticketd_core::harnesses::CLAUDE_CODE,
        None,
    )
    .expect("the bridge starts");
    let hello = b"{\"id\":\"t1\",\"cmd\":\"hello\",\"protocol\":1}\n";
    io.stdin.write_all(hello).await.expect("stdin");
    io.stdin.flush().await.expect("stdin");

    let mut stdout = BufReader::new(io.stdout);
    let line = timeout(Duration::from_secs(30), read_line(&mut stdout, 64 * 1024))
        .await
        .expect("the bridge answers")
        .expect("stdout");

    let Some(Line::Complete(line)) = line else {
        panic!("one event, got {line:?}");
    };
    let event: Value = serde_json::from_slice(&line).expect("an event");
    assert_eq!(event["event"], "hello");
    assert_eq!(event["id"], "t1");
    assert_eq!(event["protocol"], 1);
    assert!(event["sdk_claude_code_version"].is_string());
    // Closing its input makes the bridge exit.
    drop(io.stdin);
    assert_eq!(io.child.wait().await.unwrap(), Some(0));
}

#[test]
fn a_shortened_tool_result_says_its_start_is_missing() {
    use super::session::tool_output;
    assert_eq!(tool_output("all of it", false), "all of it");
    assert_eq!(
        tool_output("the end", true),
        "[earlier output truncated]\nthe end"
    );
}

#[tokio::test(start_paused = true)]
async fn closing_kills_a_process_that_stopped_reading_its_input_within_the_bound() {
    let (peer, runtime, _events) = open().await;
    // More than the pipe holds, and nothing reads it: the write cannot finish.
    let stuck = start_turn("sub-1", &"x".repeat(256 * 1024));
    let writing = tokio::spawn({
        let runtime = Arc::clone(&runtime);
        async move { runtime.submit(stuck).await }
    });
    sleep(Duration::from_millis(1)).await;

    let started = tokio::time::Instant::now();
    let closed = runtime.close().await;

    assert!(matches!(closed, CloseOutcome::Unconfirmed { .. }));
    assert_eq!(started.elapsed(), crate::ADAPTER_CLOSE_TIMEOUT);
    assert!(crate::ADAPTER_CLOSE_TIMEOUT < crate::CLOSE_TIMEOUT);
    assert_eq!(*peer.exit.borrow(), Some(None), "the process was killed");
    // The write is bounded too, so the submission is settled instead of hanging.
    let outcome = timeout(crate::WRITE_TIMEOUT, writing).await;
    let outcome = outcome.expect("the write gives up").expect("the task ends");
    assert_eq!(outcome, DispatchOutcome::UnknownAfterLoss);
}

/// An agent that may read files and run `npm test`, on a named model.
fn reader_that_tests() -> crate::Unattended {
    crate::Unattended {
        agent: Some("fixture-agent".into()),
        run_id: "run-1".into(),
        model: Some("claude-test".into()),
        tools: ticketd_core::AutomationAgentTools {
            read_files: true,
            edit_files: false,
            run_commands: true,
            any_command: false,
            allowed_commands: vec!["npm test".into()],
            use_web: false,
        },
        turn_limit: 40,
        for_step: false,
    }
}

/// The ticketd CLI by its name, in both shells: the rules every agent has.
const CLI_RULES: [&str; 4] = [
    "Bash(ticketd *)",
    "PowerShell(ticketd *)",
    "Bash(ticketd.exe *)",
    "PowerShell(ticketd.exe *)",
];

#[test]
fn an_agent_with_every_switch_off_may_still_run_the_ticketd_cli_and_nothing_else() {
    let mut unattended = reader_that_tests();
    unattended.model = None;
    unattended.tools = ticketd_core::AutomationAgentTools {
        read_files: false,
        edit_files: false,
        run_commands: false,
        any_command: true,
        allowed_commands: vec!["npm test".into()],
        use_web: false,
    };

    assert_eq!(
        super::unattended_options(&unattended),
        json!({
            "allowed_tools": CLI_RULES,
            "disallowed_tools": [
                "Read", "Glob", "Grep", "LSP", "Edit", "Write", "NotebookEdit", "WebFetch",
                "WebSearch", "Agent"
            ],
            "max_turns": 40,
        })
    );

    // Running commands allows any command only when the agent says so outright.
    unattended.tools.run_commands = true;
    let options = super::unattended_options(&unattended);
    let mut any = CLI_RULES.to_vec();
    any.extend(["Bash", "PowerShell"]);
    assert_eq!(options["allowed_tools"], json!(any));

    // An empty list is not "any command": it allows none but the ticketd CLI.
    unattended.tools.any_command = false;
    unattended.tools.allowed_commands.clear();
    let options = super::unattended_options(&unattended);
    assert_eq!(options["allowed_tools"], json!(CLI_RULES));
}

/// #387 M12, D15: Claude Code's `Edit` refuses a file it has not read, so "Edit
/// files" also leaves `Read` on (not `Glob` or `Grep`), even with "Read files" off.
/// 3B1: edits are allowed only below the step's folder, Claude Code's working
/// directory, by the one rule that covers Edit, Write and NotebookEdit there.
#[test]
fn an_agent_that_edits_files_may_read_the_files_it_changes() {
    let mut unattended = reader_that_tests();
    unattended.tools.read_files = false;
    unattended.tools.edit_files = true;
    let options = super::unattended_options(&unattended);

    let mut expected = vec!["Edit(./**)"];
    expected.extend(CLI_RULES);
    expected.extend(["Bash(npm test *)", "PowerShell(npm test *)"]);
    assert_eq!(options["allowed_tools"], json!(expected));
    assert_eq!(
        options["disallowed_tools"],
        json!(["Glob", "Grep", "LSP", "WebFetch", "WebSearch", "Agent"])
    );
}

/// The access of a step names its tools: a step's Agent gets none that starts other
/// work, waits in the background, writes to another session or publishes.
#[test]
fn an_agent_at_a_step_is_sent_no_tool_beyond_its_access() {
    let mut unattended = reader_that_tests();
    unattended.for_step = true;

    let options = super::unattended_options(&unattended);

    assert_eq!(
        options["disallowed_tools"],
        json!([
            "Edit",
            "Write",
            "NotebookEdit",
            "WebFetch",
            "WebSearch",
            "Agent",
            "Workflow",
            "Monitor",
            "CronCreate",
            "CronDelete",
            "CronList",
            "SendMessage",
            "PublishPlugin",
            "ScheduleWakeup",
            "RemoteTrigger"
        ])
    );
}

/// #613: an Automation's agent cannot start sub-agents, whatever its switches say:
/// Claude Code's `Agent` tool needs no approval, so "don't ask" alone never stops it.
/// A deny rule removes it, and also applies inside a sub-agent.
#[test]
fn no_switch_lets_an_agent_start_sub_agents() {
    for on in [false, true] {
        let mut unattended = reader_that_tests();
        unattended.tools = ticketd_core::AutomationAgentTools {
            read_files: on,
            edit_files: on,
            run_commands: on,
            any_command: on,
            allowed_commands: vec!["npm test".into()],
            use_web: on,
        };
        let options = super::unattended_options(&unattended);
        assert!(
            options["disallowed_tools"]
                .as_array()
                .unwrap()
                .contains(&json!("Agent")),
            "switches {on}"
        );
        assert!(
            !options["allowed_tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|rule| rule.as_str().is_some_and(|rule| rule.starts_with("Agent"))),
            "switches {on}"
        );
    }
}

/// #387 3B1: no switch allows a file tool by its bare name, which Claude Code reads
/// as "on any path". Reading needs no rule in the step's folder (and is refused
/// outside it); editing is allowed below the folder only.
#[test]
fn no_switch_allows_a_file_tool_outside_the_steps_folder() {
    for (read_files, edit_files) in [(true, false), (false, true), (true, true)] {
        let mut unattended = reader_that_tests();
        unattended.tools.read_files = read_files;
        unattended.tools.edit_files = edit_files;
        let options = super::unattended_options(&unattended);
        let file_rules: Vec<_> = options["allowed_tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|rule| rule.as_str())
            .filter(|rule| !rule.starts_with("Bash(") && !rule.starts_with("PowerShell("))
            .collect();
        let expected: &[&str] = if edit_files { &["Edit(./**)"] } else { &[] };
        assert_eq!(file_rules, expected, "read {read_files}, edit {edit_files}");
    }
}

/// #387 M19: a denied command's control characters (here a backspace, as `\b` in a
/// Windows path written into JSON becomes) never reach the run's reason.
#[test]
fn a_denied_commands_control_characters_are_not_printed() {
    let denied = super::session::denials(&json!({"denials": [
        {"tool_name": "PowerShell", "command": "& \"C:\\x\u{8}in\\ticketd.exe\" add-tag\u{7}"}
    ]}));
    assert_eq!(denied, ["PowerShell `& \"C:\\x in\\ticketd.exe\" add-tag`"]);
}

/// #387 3B1: a file tool refused outside the step's folder is named with its path,
/// so the run's reason says what the agent tried to reach.
#[test]
fn a_denied_file_tool_is_named_with_its_path() {
    let denied = super::session::denials(&json!({"denials": [
        {"tool_name": "Write", "command": null, "path": "C:\\outside\\w.txt"},
        {"tool_name": "Read", "command": null, "path": "C:\\Users\\me\\notes.txt"},
        {"tool_name": "WebSearch", "command": null, "path": null},
    ]}));
    assert_eq!(
        denied,
        [
            "Write `C:\\outside\\w.txt`",
            "Read `C:\\Users\\me\\notes.txt`",
            "WebSearch"
        ]
    );
}

/// L1: a list of commands allows exactly those, in both shells, besides the CLI.
/// No rule names the CLI's path: the agent runs it by name from its `PATH`.
#[test]
fn an_agent_with_a_command_list_may_run_those_and_the_ticketd_cli_by_name() {
    let mut unattended = reader_that_tests();
    unattended.tools.read_files = false;
    let mut expected = CLI_RULES.to_vec();
    expected.extend(["Bash(npm test *)", "PowerShell(npm test *)"]);
    assert_eq!(
        super::unattended_options(&unattended)["allowed_tools"],
        json!(expected)
    );
}

/// The open command carries the agent's model, tools and turn limit (the fixture
/// checks the frame), and the two endings only an unattended session has are told
/// apart: the turn limit, and a tool Claude Code denied.
#[tokio::test(start_paused = true)]
async fn an_unattended_session_opens_with_the_agents_settings_and_reports_limit_and_denial() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("unattended"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: Some(reader_that_tests()),
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, ()) = tokio::join!(opening, peer.play());
    let mut opened = opened.expect("the session opens");
    drain(&mut opened.events).await;

    let mut ended = async |peer: &mut Peer, id: &str| {
        submit(
            peer,
            &opened.runtime,
            start_turn(id, if id == "sub-1" { "Go" } else { "Again" }),
        )
        .await;
        match read_end(&drain(&mut opened.events).await) {
            Some(crate::TurnOutcome::Failed(problem)) => (problem.kind, problem.message),
            other => panic!("a failed turn, got {other:?}"),
        }
    };

    assert_eq!(
        ended(&mut peer, "sub-1").await.0,
        ProblemKind::TurnLimitReached
    );
    // The agent ended its turn itself, but without the tool it was denied. L6: each
    // distinct denial is named once, a shell's with its command on one line.
    assert_eq!(
        ended(&mut peer, "sub-2").await,
        (
            ProblemKind::ToolDenied,
            "Claude Code was denied: PowerShell `node test.js`; Write.".to_owned()
        )
    );
}
/// A tool the person declined comes back as an error result; it is told as declined,
/// and a later failure of another tool is still a failure.
#[test]
fn a_tool_the_person_declined_is_declined_not_failed() {
    use super::session::Session;
    use crate::ToolStatus;
    let mut session = Session::default();
    let tool_use = |id: &str| json!({"blocks": [{"type": "tool_use", "id": id, "name": "Bash", "input": {"command": "rm -rf node_modules"}}], "parent_tool_use_id": null});
    let result = |id: &str| json!({"tool_use_id": id, "is_error": true, "text": "denied"});
    let status = |events: Vec<EventKind>| match events.as_slice() {
        [EventKind::ToolUpdated { status, .. }] => *status,
        other => panic!("one tool update, got {other:?}"),
    };
    session.event("assistant_content", &tool_use("toolu_1"));
    let (asked, _) = session
        .event(
            "permission_request",
            &json!({"request_id": "req-1", "tool_name": "Bash", "tool_use_id": "toolu_1", "input": {"command": "rm -rf node_modules"}}),
        )
        .expect("modeled");
    // The request names the tool use it is about, so its decision folds into that step.
    assert!(asked.iter().any(|event| matches!(
        event,
        EventKind::InteractionRequested(request) if request.item == Some(crate::NativeItemId::new("toolu_1"))
    )));
    let deny = InteractionAnswer::Approval(ApprovalDecision::Deny);
    session
        .answer(&NativeRequestId::new("req-1"), &deny)
        .expect("the request is live");
    let (events, _) = session
        .event("tool_result", &result("toolu_1"))
        .expect("modeled");
    assert_eq!(status(events), ToolStatus::Declined);

    session.event("assistant_content", &tool_use("toolu_2"));
    let (events, _) = session
        .event("tool_result", &result("toolu_2"))
        .expect("modeled");
    assert_eq!(status(events), ToolStatus::Failed);
}

/// #387 3B3: Claude Code answers the tool a Stop cuts off with an error result ("The
/// user doesn't want to proceed with this tool use", seen in live transcripts). It
/// is left unfinished, which the turn then shows as "not finished", not failed.
#[test]
fn a_tool_that_failed_after_a_stop_is_reported_as_such() {
    use super::session::Session;
    use crate::ToolStatus;
    let mut session = Session::default();
    session.event("assistant_content", &json!({"blocks": [{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "ticketd list"}}], "parent_tool_use_id": null}));
    session.interrupt_written();
    let (events, _) = session
        .event(
            "tool_result",
            &json!({"tool_use_id": "toolu_1", "is_error": true, "text": "The user doesn't want to proceed with this tool use."}),
        )
        .expect("modeled");

    assert!(
        events.iter().any(|event| matches!(
            event,
            EventKind::ToolUpdated {
                status: ToolStatus::FailedAfterInterrupt,
                ..
            }
        )),
        "{events:?}"
    );
}

/// What a sub-agent's frames and task events become, one at a time.
mod sub_agents {
    use super::*;
    use crate::{NativeSubAgentId, SubAgentOutcome, SubAgentStopper};
    use serde_json::Value;

    use crate::claude::session::Session;

    fn turn_origin(events: &[EventKind]) -> Option<Option<crate::TurnOrigin>> {
        events.iter().find_map(|event| match event {
            EventKind::TurnStarted { origin, .. } => Some(origin.clone()),
            _ => None,
        })
    }

    #[test]
    fn output_with_no_input_behind_it_is_a_turn_the_harness_started_and_names_the_last_sub_agent_to_finish()
     {
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", true));
        let (events, _) = session
            .event(
                "sub_agent_ended",
                &json!({"task_id": "t1", "run_id": "r1", "tool_use_id": "toolu_a", "status": "completed"}),
            )
            .expect("modeled");
        assert!(turn_origin(&events).is_none(), "ending opens no turn");
        let (events, _) = session
            .event(
                "assistant_content",
                &json!({"parent_tool_use_id": null, "model": "claude-haiku-5-5",
                        "blocks": [{"type": "text", "text": "Done."}]}),
            )
            .expect("modeled");
        let origin = turn_origin(&events)
            .expect("a turn opened")
            .expect("and it says who started it");
        assert_eq!(origin.by, crate::TurnStarter::Harness);
        assert_eq!(origin.sub_agent, Some(NativeSubAgentId::new("t1")));
    }

    #[test]
    fn output_at_rest_with_no_sub_agent_finished_names_none() {
        // Claude Code also resumes by itself after a background shell or monitor, which are
        // Steps, not sub-agents: the turn is the harness's and no sub-agent finished.
        let mut session = Session::default();
        let (events, _) = session
            .event(
                "assistant_content",
                &json!({"parent_tool_use_id": null, "model": "claude-haiku-5-5",
                        "blocks": [{"type": "text", "text": "The build finished."}]}),
            )
            .expect("modeled");
        let origin = turn_origin(&events)
            .expect("a turn opened")
            .expect("and it says the harness started it");
        assert_eq!(origin.by, crate::TurnStarter::Harness);
        assert_eq!(origin.sub_agent, None);

        // A sub-agent that was stopped, or that finished before the turn that ended,
        // is not the one this turn follows.
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", true));
        session.event(
            "sub_agent_ended",
            &json!({"task_id": "t1", "run_id": "r1", "tool_use_id": "toolu_a", "status": "stopped"}),
        );
        let (events, _) = session
            .event(
                "assistant_content",
                &json!({"parent_tool_use_id": null, "model": "claude-haiku-5-5",
                        "blocks": [{"type": "text", "text": "Stopped."}]}),
            )
            .expect("modeled");
        let origin = turn_origin(&events).flatten().expect("labelled");
        assert_eq!(origin.sub_agent, None);
    }

    #[test]
    fn a_turn_the_persons_input_started_is_not_labelled_even_when_its_output_comes_first() {
        let mut session = Session::default();
        session.input_written("sub-1");
        let (events, _) = session
            .event(
                "assistant_content",
                &json!({"parent_tool_use_id": null, "model": "claude-haiku-5-5",
                        "blocks": [{"type": "text", "text": "Here"}]}),
            )
            .expect("modeled");
        assert_eq!(turn_origin(&events), Some(None));
        // Nor one whose input the harness shows processing first.
        let mut session = Session::default();
        session.input_written("sub-2");
        let (events, _) = session
            .event("input_processing", &json!({"submission_ids": ["sub-2"]}))
            .expect("modeled");
        assert_eq!(turn_origin(&events), Some(None));
    }

    fn started(task: &str, tool_use: &str, background: bool) -> Value {
        json!({"task_id": task, "run_id": "r1", "tool_use_id": tool_use, "parent_task_id": null,
               "description": "Look", "subagent_type": "Explore", "background": background,
               "prompt": "Look around.", "spawn_depth": 1})
    }

    fn ends(events: &[EventKind]) -> Vec<(String, SubAgentOutcome)> {
        events
            .iter()
            .filter_map(|event| match event {
                EventKind::SubAgentEnded {
                    sub_agent, outcome, ..
                } => Some((sub_agent.0.clone(), *outcome)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn usage_progress_and_completion_belong_to_the_sub_agent_run() {
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", true));
        for (frame, total) in [("sub_agent_updated", 250), ("sub_agent_ended", 420)] {
            let (events, _) = session
                .event(
                    frame,
                    &json!({
                        "task_id": "t1", "run_id": "r1",
                        "status": (frame == "sub_agent_ended").then_some("completed"),
                        "usage": {"total_tokens": total},
                    }),
                )
                .expect("modeled");
            assert!(events.iter().any(|event| matches!(event,
                EventKind::SubAgentUpdated { sub_agent, run: Some(run), native: Some(native), .. }
                if sub_agent.0 == "t1" && run == "r1" && native["usage"] == json!({"total_tokens": total})
            )), "{events:?}");
        }
    }

    #[test]
    fn a_sub_agents_frames_open_no_turn_and_are_its_own() {
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", false));
        let (events, _) = session
            .event(
                "assistant_content",
                &json!({"parent_tool_use_id": "toolu_a", "model": "claude-haiku-5-5",
                        "blocks": [{"type": "tool_use", "id": "toolu_r", "name": "Read", "input": {"file_path": "a"}}]}),
            )
            .expect("modeled");
        assert!(session.active_turn().is_none(), "no turn was opened");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, EventKind::TurnStarted { .. }))
        );
        // The model it reports is passed on once, then the Step is its own.
        assert!(
            matches!(&events[0], EventKind::SubAgentUpdated { native: Some(model), .. }
            if model == &json!({"model": "claude-haiku-5-5"}))
        );
        assert!(
            matches!(&events[1], EventKind::SubAgentToolUpdated { sub_agent, title, .. }
            if sub_agent == &NativeSubAgentId::new("t1") && title == "Read")
        );
        // Thinking of a sub-agent is its own reasoning, and opens no turn.
        let (more, _) = session
            .event("thinking", &json!({"phase": "started", "index": 0, "redacted": false, "at": 1, "parent_tool_use_id": "toolu_a"}))
            .expect("modeled");
        assert!(
            matches!(more.as_slice(), [EventKind::SubAgentReasoningUpdated { sub_agent, running: true, .. }]
            if sub_agent == &NativeSubAgentId::new("t1")),
            "{more:?}"
        );
        assert!(session.active_turn().is_none());
    }

    fn said(tool_use: &str, block: Value) -> Value {
        json!({"parent_tool_use_id": tool_use, "model": "claude-haiku-5-5", "blocks": [block]})
    }

    fn messages(events: &[EventKind]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                EventKind::SubAgentMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_sub_agents_text_is_its_message_and_never_the_main_agents_reply() {
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", false));
        let (events, _) = session
            .event(
                "assistant_content",
                &said(
                    "toolu_a",
                    json!({"type": "text", "text": "Looking at the limiter."}),
                ),
            )
            .expect("modeled");
        assert_eq!(messages(&events), ["Looking at the limiter."]);
        assert!(
            !events.iter().any(|event| matches!(
                event,
                EventKind::MessageCompleted { .. } | EventKind::TurnStarted { .. }
            )),
            "{events:?}"
        );
        // Its stream deltas are not shown: the message comes whole.
        let (deltas, _) = session
            .event("delta", &json!({"kind": "text", "text": "Look", "index": 0, "parent_tool_use_id": "toolu_a"}))
            .expect("modeled");
        assert!(deltas.is_empty(), "{deltas:?}");
    }

    #[test]
    fn a_sub_agents_final_report_is_stored_once_whether_a_message_said_it_or_only_the_notification()
    {
        let ended = |summary: &str| json!({"task_id": "t1", "run_id": "r1", "tool_use_id": "toolu_a", "status": "completed", "reason": null, "summary": summary});
        // A message already said it: the notification repeats it.
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", false));
        session.event(
            "assistant_content",
            &said(
                "toolu_a",
                json!({"type": "text", "text": "The limit is 5."}),
            ),
        );
        let (events, _) = session
            .event("sub_agent_ended", &ended("The limit is 5.\n"))
            .expect("modeled");
        assert!(messages(&events).is_empty(), "{events:?}");
        // No message said it: the notification is the report.
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", false));
        let (events, _) = session
            .event("sub_agent_ended", &ended("The limit is 5."))
            .expect("modeled");
        assert_eq!(messages(&events), ["The limit is 5."]);
        // A failed or stopped run has no report to keep.
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", false));
        let (events, _) = session
            .event(
                "sub_agent_ended",
                &json!({"task_id": "t1", "run_id": "r1", "status": "stopped", "reason": null, "summary": "Stopped."}),
            )
            .expect("modeled");
        assert!(messages(&events).is_empty(), "{events:?}");
    }

    #[test]
    fn what_a_sub_agent_said_and_thought_before_its_task_is_announced_is_kept_for_it() {
        let mut session = Session::default();
        session.event(
            "thinking",
            &json!({"phase": "started", "index": 0, "redacted": false, "at": 1, "parent_tool_use_id": "toolu_a"}),
        );
        let (held, _) = session
            .event(
                "assistant_content",
                &said("toolu_a", json!({"type": "text", "text": "Early words."})),
            )
            .expect("modeled");
        assert!(held.is_empty() && session.active_turn().is_none());
        let (events, _) = session
            .event("sub_agent_started", &started("t1", "toolu_a", false))
            .expect("modeled");
        assert_eq!(messages(&events), ["Early words."]);
        assert!(events.iter().any(|event| matches!(
            event,
            EventKind::SubAgentReasoningUpdated { running: true, .. }
        )));
    }

    #[test]
    fn a_sub_agents_edits_are_its_runs_files_and_leave_the_turns_alone() {
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", false));
        let (events, _) = session
            .event(
                "assistant_content",
                &said("toolu_a", json!({"type": "tool_use", "id": "toolu_w", "name": "Write", "input": {"file_path": "/work/a.txt", "content": "x"}})),
            )
            .expect("modeled");
        assert!(
            events.iter().any(|event| matches!(event, EventKind::SubAgentFilesChanged { files, .. } if files.len() == 1)),
            "{events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, EventKind::FilesChanged { .. })),
            "{events:?}"
        );
        let (done, _) = session
            .event(
                "tool_result",
                &json!({"tool_use_id": "toolu_w", "parent_tool_use_id": "toolu_a", "is_error": false, "text": "ok", "outcome": {"kind": "file", "change": "create", "added_lines": 1, "removed_lines": 0}}),
            )
            .expect("modeled");
        assert!(
            done.iter().any(|event| matches!(event, EventKind::SubAgentFilesChanged { files, .. } if files[0].confirmed)),
            "{done:?}"
        );
        assert!(
            !done
                .iter()
                .any(|event| matches!(event, EventKind::FilesChanged { .. })),
            "{done:?}"
        );
    }

    #[test]
    fn a_foreground_sub_agent_ends_when_its_call_returns_and_a_background_one_does_not() {
        let mut session = Session::default();
        session.event(
            "assistant_content",
            &json!({"parent_tool_use_id": null, "blocks": [
            {"type": "tool_use", "id": "toolu_a", "name": "Agent", "input": {}},
            {"type": "tool_use", "id": "toolu_b", "name": "Agent", "input": {}}]}),
        );
        session.event("sub_agent_started", &started("fore", "toolu_a", false));
        session.event("sub_agent_started", &started("back", "toolu_b", true));
        let result = |id: &str, failed: bool| json!({"tool_use_id": id, "parent_tool_use_id": null, "is_error": failed, "text": "x"});
        let (events, _) = session
            .event("tool_result", &result("toolu_a", false))
            .expect("modeled");
        assert_eq!(
            ends(&events),
            [("fore".to_owned(), SubAgentOutcome::Completed)]
        );
        // The background launch returns at once and goes on.
        let (events, _) = session
            .event("tool_result", &result("toolu_b", false))
            .expect("modeled");
        assert!(ends(&events).is_empty());
    }

    #[test]
    fn a_failed_foreground_sub_agent_carries_its_error_output_unless_stopped() {
        let ended = |after_interrupt: bool, text: &str, truncated: bool| {
            let mut session = Session::default();
            session.event(
                "assistant_content",
                &json!({"parent_tool_use_id": null, "blocks": [
                    {"type": "tool_use", "id": "toolu_a", "name": "Agent", "input": {}}]}),
            );
            session.event("sub_agent_started", &started("fore", "toolu_a", false));
            if after_interrupt {
                session.interrupt_written();
            }
            let (events, _) = session
                .event(
                    "tool_result",
                    &json!({
                        "tool_use_id": "toolu_a",
                        "parent_tool_use_id": null,
                        "is_error": true,
                        "text": text,
                        "truncated": truncated
                    }),
                )
                .expect("modeled");
            events
                .into_iter()
                .find_map(|event| match event {
                    EventKind::SubAgentEnded {
                        outcome, detail, ..
                    } => Some((outcome, detail)),
                    _ => None,
                })
                .expect("SubAgentEnded emitted")
        };

        assert_eq!(
            ended(false, "  Sub-agent crashed before finishing.  ", false),
            (
                SubAgentOutcome::Failed,
                Some("Sub-agent crashed before finishing.".to_owned())
            )
        );
        assert_eq!(
            ended(false, "tail of error", true),
            (
                SubAgentOutcome::Failed,
                Some("[earlier output truncated]\ntail of error".to_owned())
            )
        );
        assert_eq!(ended(false, "   ", false), (SubAgentOutcome::Failed, None));
        assert_eq!(
            ended(true, "Request interrupted by user", false),
            (SubAgentOutcome::Stopped(SubAgentStopper::Person), None)
        );
    }

    #[test]
    fn a_stopped_sub_agent_was_stopped_by_the_person_after_stop_and_by_the_main_agent_otherwise() {
        let stopped = |session: &mut Session| {
            session.event("sub_agent_started", &started("t1", "toolu_a", true));
            let (events, _) = session
                .event(
                    "sub_agent_ended",
                    &json!({"task_id": "t1", "run_id": "r1", "tool_use_id": "toolu_a", "status": "stopped", "reason": null, "summary": ""}),
                )
                .expect("modeled");
            ends(&events)
        };
        assert_eq!(
            stopped(&mut Session::default()),
            [(
                "t1".to_owned(),
                SubAgentOutcome::Stopped(SubAgentStopper::MainAgent)
            )]
        );
        let mut session = Session::default();
        // Stop asks the open turn to end.
        session.event("input_processing", &json!({"submission_ids": []}));
        session.interrupt_written();
        assert_eq!(
            stopped(&mut session),
            [(
                "t1".to_owned(),
                SubAgentOutcome::Stopped(SubAgentStopper::Person)
            )]
        );
    }

    #[test]
    fn a_failed_task_update_carries_what_went_wrong() {
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", false));
        let (events, _) = session
            .event(
                "sub_agent_updated",
                &json!({"task_id": "t1", "run_id": "r1", "status": "failed", "description": null, "background": null, "error": "output limit"}),
            )
            .expect("modeled");
        assert!(matches!(events.as_slice(),
            [EventKind::SubAgentEnded { outcome: SubAgentOutcome::Failed, detail: Some(detail), .. }]
            if detail == "output limit"));

        let mut session = Session::default();
        session.event("sub_agent_started", &started("t2", "toolu_b", false));
        let (events, _) = session
            .event(
                "sub_agent_updated",
                &json!({"task_id": "t2", "run_id": "r1", "status": "failed", "description": null, "background": null, "error": "   "}),
            )
            .expect("modeled");
        assert!(matches!(
            events.as_slice(),
            [EventKind::SubAgentEnded {
                outcome: SubAgentOutcome::Failed,
                detail: None,
                ..
            }]
        ));
    }

    #[test]
    fn a_failed_sub_agent_ending_carries_its_summary_or_reason_and_other_outcomes_do_not() {
        let ended_detail = |status: &str, reason: Option<&str>, summary: &str| {
            let mut session = Session::default();
            session.event("sub_agent_started", &started("t1", "toolu_a", true));
            let (events, _) = session
                .event(
                    "sub_agent_ended",
                    &json!({
                        "task_id": "t1",
                        "run_id": "r1",
                        "tool_use_id": "toolu_a",
                        "status": status,
                        "reason": reason,
                        "summary": summary
                    }),
                )
                .expect("modeled");
            events
                .into_iter()
                .find_map(|event| match event {
                    EventKind::SubAgentEnded {
                        outcome, detail, ..
                    } => Some((outcome, detail)),
                    _ => None,
                })
                .expect("SubAgentEnded emitted")
        };

        assert_eq!(
            ended_detail(
                "failed",
                Some("worker_restart"),
                "  Hit the output limit.  "
            ),
            (
                SubAgentOutcome::Failed,
                Some("Hit the output limit.".to_owned())
            )
        );
        assert_eq!(
            ended_detail("failed", Some("rate_limited"), "   "),
            (SubAgentOutcome::Failed, Some("rate_limited".to_owned()))
        );
        assert_eq!(
            ended_detail("failed", None, ""),
            (SubAgentOutcome::Failed, None)
        );
        assert_eq!(
            ended_detail("completed", None, "Done."),
            (SubAgentOutcome::Completed, None)
        );
        assert_eq!(
            ended_detail("stopped", Some("worker_restart"), "Stopped."),
            (SubAgentOutcome::Stopped(SubAgentStopper::MainAgent), None)
        );
        let long = "x".repeat(ticketd_core::CHAT_NOTICE_LIMIT + 25);
        assert_eq!(
            ended_detail("failed", None, &long)
                .1
                .map(|d| d.chars().count()),
            Some(ticketd_core::CHAT_NOTICE_LIMIT)
        );
    }

    #[test]
    fn frames_waiting_for_their_task_are_bounded_by_bytes_and_the_budget_is_given_back() {
        use crate::claude::session::HELD_BYTES;
        let big = |tool_use: &str| {
            said(
                tool_use,
                json!({"type": "text", "text": "x".repeat(128 * 1024)}),
            )
        };
        let mut session = Session::default();
        // Twice the budget from one tool use: far under the count limits.
        for _ in 0..(2 * HELD_BYTES / (128 * 1024)) {
            session.event("assistant_content", &big("toolu_x"));
        }
        let (events, _) = session
            .event("sub_agent_started", &started("t1", "toolu_x", true))
            .expect("modeled");
        let replayed: usize = messages(&events).iter().map(String::len).sum();
        assert!(replayed > 0, "ordinary early frames are still replayed");
        assert!(replayed <= HELD_BYTES, "{replayed} bytes were held");
        // What was replayed was given back: a later frame is held again.
        session.event("assistant_content", &big("toolu_late"));
        let (events, _) = session
            .event("sub_agent_started", &started("t_late", "toolu_late", true))
            .expect("modeled");
        assert_eq!(messages(&events).len(), 1, "{events:?}");
    }

    #[test]
    fn a_late_frame_of_a_superseded_launch_is_dropped_and_the_resumed_one_routes_normally() {
        let launch = |tool_use: &str, run: &str| {
            json!({"task_id": "t1", "run_id": run, "tool_use_id": tool_use, "parent_task_id": null,
                   "description": "Look", "subagent_type": "Explore", "background": true,
                   "prompt": "Look around.", "spawn_depth": 1})
        };
        let mut session = Session::default();
        session.event("sub_agent_started", &launch("toolu_a", "r1"));
        session.event("sub_agent_started", &launch("toolu_b", "r2"));
        let (events, _) = session
            .event(
                "assistant_content",
                &said("toolu_a", json!({"type": "text", "text": "Stale."})),
            )
            .expect("modeled");
        assert!(messages(&events).is_empty(), "{events:?}");
        let (events, _) = session
            .event("thinking", &json!({"phase": "started", "index": 0, "redacted": false, "at": 1, "parent_tool_use_id": "toolu_a"}))
            .expect("modeled");
        assert!(events.is_empty(), "{events:?}");
        let (events, _) = session
            .event(
                "assistant_content",
                &said("toolu_b", json!({"type": "text", "text": "Fresh."})),
            )
            .expect("modeled");
        assert_eq!(messages(&events), ["Fresh."]);
        let (events, _) = session
            .event("thinking", &json!({"phase": "started", "index": 0, "redacted": false, "at": 1, "parent_tool_use_id": "toolu_b"}))
            .expect("modeled");
        assert!(
            matches!(events.as_slice(), [EventKind::SubAgentReasoningUpdated { run, .. }] if run.as_deref() == Some("r2")),
            "{events:?}"
        );
    }

    #[test]
    fn a_late_frame_of_a_launch_that_named_no_run_is_dropped_after_a_resume() {
        let launch = |tool_use: &str, run: Value| {
            json!({"task_id": "t1", "run_id": run, "tool_use_id": tool_use, "parent_task_id": null,
                   "description": "Look", "subagent_type": "Explore", "background": true,
                   "prompt": "Look around.", "spawn_depth": 1})
        };
        let mut session = Session::default();
        session.event("sub_agent_started", &launch("toolu_a", Value::Null));
        session.event("sub_agent_started", &launch("toolu_b", json!("r2")));
        let (events, _) = session
            .event(
                "assistant_content",
                &said("toolu_a", json!({"type": "text", "text": "Stale."})),
            )
            .expect("modeled");
        assert!(messages(&events).is_empty(), "{events:?}");
        let (events, _) = session
            .event("thinking", &json!({"phase": "started", "index": 0, "redacted": false, "at": 1, "parent_tool_use_id": "toolu_a"}))
            .expect("modeled");
        assert!(events.is_empty(), "{events:?}");
        let (events, _) = session
            .event(
                "assistant_content",
                &said("toolu_b", json!({"type": "text", "text": "Fresh."})),
            )
            .expect("modeled");
        assert_eq!(messages(&events), ["Fresh."]);
    }

    #[test]
    fn a_question_a_sub_agent_asks_is_its_own_and_goes_with_it() {
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", true));
        let asked = json!({
            "request_id": "q1", "tool_use_id": "toolu_ask", "agent_id": "t1",
            "questions": [{"question": "Which color?", "options": [{"label": "Blue"}]}],
        });
        let (events, _) = session.event("question_request", &asked).expect("modeled");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, EventKind::TurnStarted { .. })),
            "{events:?}"
        );
        let Some(EventKind::InteractionRequested(request)) = events.last() else {
            panic!("{events:?}");
        };
        assert_eq!(request.owner, Some(NativeSubAgentId::new("t1")));
        assert_eq!(request.turn, None);
        // It stays answerable until the sub-agent ends, then it is withdrawn.
        let (events, _) = session
            .event(
                "sub_agent_ended",
                &json!({"task_id": "t1", "run_id": "r1", "tool_use_id": "toolu_a", "status": "completed"}),
            )
            .expect("modeled");
        assert!(
            events.iter().any(|event| matches!(event,
                EventKind::InteractionResolved { request, .. } if request.0 == "q1")),
            "{events:?}"
        );
    }

    #[test]
    fn a_new_runs_report_is_not_dropped_for_repeating_the_last_runs() {
        let launch = |run: &str| {
            json!({"task_id": "t1", "run_id": run, "tool_use_id": "toolu_a", "parent_task_id": null,
                   "description": "Look", "subagent_type": "Explore", "background": true,
                   "prompt": "Look around.", "spawn_depth": 1})
        };
        let ended = |run: &str| {
            json!({"task_id": "t1", "run_id": run, "tool_use_id": "toolu_a", "status": "completed",
                   "reason": null, "summary": "No changes."})
        };
        let mut session = Session::default();
        session.event("sub_agent_started", &launch("r1"));
        let (events, _) = session
            .event("sub_agent_ended", &ended("r1"))
            .expect("modeled");
        assert_eq!(messages(&events), ["No changes."]);
        session.event("sub_agent_started", &launch("r2"));
        let (events, _) = session
            .event("sub_agent_ended", &ended("r2"))
            .expect("modeled");
        assert_eq!(messages(&events), ["No changes."]);
        // The same run's repeat is still said once.
        let (events, _) = session
            .event("sub_agent_ended", &ended("r2"))
            .expect("modeled");
        assert!(messages(&events).is_empty(), "{events:?}");
    }

    #[test]
    fn a_denial_for_a_background_sub_agents_tool_outlives_the_turn() {
        use crate::{ApprovalDecision, InteractionAnswer, NativeRequestId, ToolStatus};
        let mut session = Session::default();
        session.event("sub_agent_started", &started("t1", "toolu_a", true));
        session.event(
            "assistant_content",
            &said(
                "toolu_a",
                json!({"type": "tool_use", "id": "toolu_r", "name": "Bash", "input": {"command": "rm -rf x"}}),
            ),
        );
        session.event(
            "permission_request",
            &json!({"request_id": "req-1", "tool_name": "Bash", "tool_use_id": "toolu_r",
                    "agent_id": "t1", "input": {"command": "rm -rf x"}}),
        );
        session
            .answer(
                &NativeRequestId::new("req-1"),
                &InteractionAnswer::Approval(ApprovalDecision::Deny),
            )
            .expect("live");
        session.event(
            "assistant_content",
            &json!({"parent_tool_use_id": null, "blocks": [{"type": "text", "text": "Waiting."}]}),
        );
        session.event(
            "turn_result",
            &json!({"subtype": "success", "submission_ids": []}),
        );
        let (events, _) = session
            .event(
                "tool_result",
                &json!({"tool_use_id": "toolu_r", "parent_tool_use_id": "toolu_a", "is_error": true, "text": "denied"}),
            )
            .expect("modeled");
        assert!(
            events.iter().any(|event| matches!(
                event,
                EventKind::SubAgentToolUpdated {
                    status: ToolStatus::Declined,
                    ..
                }
            )),
            "{events:?}"
        );
    }

    #[test]
    fn removing_a_file_in_the_scratchpad_is_allowed_without_asking_the_person() {
        let temp = tempfile::tempdir().unwrap();
        let folder = std::fs::canonicalize(temp.path()).unwrap();
        let mut session = Session::default();
        session.scratchpad = Some(folder.clone());
        let ask = |session: &mut Session, id: &str, command: String| {
            session
                .event(
                    "permission_request",
                    &json!({"request_id": id, "tool_name": "Bash", "tool_use_id": id,
                            "input": {"command": command}}),
                )
                .expect("modeled")
        };
        let asks = |events: &[EventKind]| {
            events
                .iter()
                .any(|event| matches!(event, EventKind::InteractionRequested(_)))
        };

        let inside = folder.join("draft.html");
        let (events, answer) = ask(&mut session, "1", format!("rm '{}'", inside.display()));
        assert_eq!(
            answer,
            Some(json!({"request_id": "1", "decision": {"kind": "allow"}}))
        );
        assert!(!asks(&events), "{events:?}");

        let (events, answer) = ask(&mut session, "2", "rm -rf /work/chat-1/src".to_owned());
        assert_eq!(answer, None);
        assert!(asks(&events), "{events:?}");
    }

    #[test]
    fn frames_that_wait_for_their_task_are_dropped_with_the_turn_not_kept_for_ever() {
        let mut session = Session::default();
        session.event(
            "assistant_content",
            &json!({"parent_tool_use_id": "toolu_x", "blocks": [{"type": "tool_use", "id": "toolu_r", "name": "Read", "input": {}}]}),
        );
        session.event(
            "turn_result",
            &json!({"subtype": "success", "submission_ids": []}),
        );
        let (events, _) = session
            .event("sub_agent_started", &started("t1", "toolu_x", false))
            .expect("modeled");
        assert_eq!(events.len(), 1, "{events:?}");
    }
}

fn recorded_step_frames() -> impl Iterator<Item = Value> {
    fixture!("recorded-steps").lines().filter_map(|line| {
        let mut frame: Value = serde_json::from_str(line).expect("recorded frame");
        frame.as_object_mut()?.remove("server")
    })
}

#[test]
fn a_recorded_approval_can_be_read_before_its_assistant_content_arrives() {
    use crate::{RunAction, StepAction, ToolEvidence, read_claude_steps};
    use ticketd_core::ChatToolState;

    let approval = recorded_step_frames()
        .find(|event| event["event"] == "permission_request")
        .expect("recorded permission");
    let mut session = super::session::Session::default();
    let (events, _) = session
        .event("permission_request", &approval)
        .expect("modeled");
    let [
        EventKind::TurnStarted { .. },
        EventKind::ToolUpdated {
            item,
            title,
            detail: Some(detail),
            status: crate::ToolStatus::Running,
            ..
        },
        EventKind::InteractionRequested(request),
    ] = events.as_slice()
    else {
        panic!("tool evidence must arrive before the approval: {events:?}");
    };
    assert_eq!(request.item.as_ref(), Some(item));
    let steps = read_claude_steps(ToolEvidence {
        name: title,
        input: detail.payload(),
        output: None,
        state: ChatToolState::Running,
        working_directory: "/fixture/work",
    });
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].action, StepAction::Run(RunAction::Command));
    assert_eq!(
        steps[0].command.as_ref().expect("command").exact,
        "touch ../approval-probe.txt"
    );
}

#[test]
fn completed_tool_calls_from_a_recorded_chat_have_typed_actions() {
    use crate::{
        FileTargets, LineCounts, ReadAction, ReadTarget, RunAction, SearchScope, SearchTarget,
        StepAction, ToolEvidence, ToolStatus, read_claude_steps,
    };
    use ticketd_core::ChatToolState;

    let mut session = super::session::Session::default();
    let mut completed = Vec::new();
    for event in recorded_step_frames() {
        let event_name = event["event"].as_str().expect("event name");
        let (events, _) = session.event(event_name, &event).expect("modeled");
        completed.extend(events.into_iter().filter_map(|event| match event {
            EventKind::ToolUpdated {
                title,
                status: ToolStatus::Succeeded,
                output,
                detail: Some(detail),
                ..
            } => Some(read_claude_steps(ToolEvidence {
                name: &title,
                input: detail.payload(),
                output: output.as_deref(),
                state: ChatToolState::Completed,
                working_directory: "/fixture/work",
            })),
            _ => None,
        }));
    }
    let [[read], [search], [edit], [write], [bash]] = completed
        .iter()
        .map(Vec::as_slice)
        .collect::<Vec<_>>()
        .as_slice()
    else {
        panic!("five completed tool calls, one action each");
    };
    let example = "/fixture/work/example.txt".to_owned();
    assert_eq!(
        read.action,
        StepAction::Read(ReadAction::Files(vec![ReadTarget {
            path: example.clone(),
            lines: None,
        }]))
    );
    assert_eq!(
        search.action,
        StepAction::Search {
            targets: vec![SearchTarget {
                query: "fixture-marker-absent-935".to_owned(),
                scope: Some(SearchScope::Path(example.clone())),
            }],
            no_matches: true,
        }
    );
    assert_eq!(
        edit.action,
        StepAction::Edit {
            targets: FileTargets::Paths(vec![example]),
            counts: LineCounts {
                added: Some(1),
                removed: Some(1),
            },
        }
    );
    assert_eq!(
        write.action,
        StepAction::Create {
            targets: FileTargets::Paths(vec!["/fixture/work/large.txt".to_owned()]),
            counts: LineCounts {
                added: Some(220),
                removed: Some(0),
            },
        }
    );
    assert_eq!(bash.action, StepAction::Run(RunAction::Command));
    assert_eq!(
        bash.command.as_ref().expect("recorded command").exact,
        r"printf 'capture-first\n'; sleep 2; printf 'capture-second\n'; sleep 2; printf 'capture-third\n'"
    );
    // The harness's own account of the command comes along; the other tools have none.
    assert_eq!(
        bash.description.as_deref(),
        Some("Print three lines with pauses between them")
    );
    assert!(
        [read, search, edit, write]
            .iter()
            .all(|step| step.description.is_none())
    );
}

#[test]
fn a_command_carries_the_description_claude_code_gave_it() {
    use crate::{ToolEvidence, read_claude_steps};
    use ticketd_core::ChatToolState;

    let read = |name: &str, input: &str| {
        let steps = read_claude_steps(ToolEvidence {
            name,
            input,
            output: None,
            state: ChatToolState::Completed,
            working_directory: "/demo",
        });
        assert_eq!(steps.len(), 1);
        steps.into_iter().next().expect("one step")
    };
    for tool in ["Bash", "PowerShell"] {
        let described = read(
            tool,
            r#"{"command":"npm test","description":"  Run the unit tests \n"}"#,
        );
        assert_eq!(described.description.as_deref(), Some("Run the unit tests"));
        // The exact command stays what it was, for when the row opens.
        assert_eq!(described.command.expect("command").exact, "npm test");

        for input in [
            r#"{"command":"npm test"}"#,
            r#"{"command":"npm test","description":"  "}"#,
            r#"{"command":"npm test","description":7}"#,
        ] {
            assert_eq!(read(tool, input).description, None, "{tool} {input}");
        }
    }
    let other = read(
        "Read",
        r#"{"file_path":"/demo/a.txt","description":"Look"}"#,
    );
    assert_eq!(other.description, None);
}

#[test]
fn a_recorded_large_write_keeps_its_path_and_counts_in_stored_evidence() {
    let mut session = super::session::Session::default();
    let mut write = None;
    let mut seen = Vec::new();
    for event in recorded_step_frames() {
        let event_name = match event["event"].as_str() {
            Some("assistant_content") if event["blocks"][0]["name"] == "Write" => {
                let block = &event["blocks"][0];
                assert!(block["input"]["content"].as_str().expect("file body").len() > 16 * 1024);
                write = block["id"].as_str().map(str::to_owned);
                "assistant_content"
            }
            Some("tool_result") if write.as_deref() == event["tool_use_id"].as_str() => {
                "tool_result"
            }
            _ => continue,
        };
        let (events, _) = session.event(event_name, &event).expect("modeled");
        seen.extend(events);
    }
    let evidence: Vec<_> = seen
        .iter()
        .filter_map(|event| match event {
            EventKind::ToolUpdated {
                status,
                detail: Some(detail),
                ..
            } => Some((*status, detail.payload())),
            _ => None,
        })
        .collect();
    assert_eq!(evidence.len(), 2);
    for (status, input) in evidence {
        assert!(input.len() < 16 * 1024);
        // The change feed encodes the saved JSON again as a string.
        assert!(
            serde_json::to_vec(input).expect("feed field").len() < crate::SUBSCRIBER_BACKLOG_BYTES
        );
        let input: Value = serde_json::from_str(input).expect("valid stored input");
        assert_eq!(input["file_path"], "/fixture/work/large.txt");
        assert!(input.get("content").is_none());
        if status == crate::ToolStatus::Succeeded {
            assert_eq!(input["ticketd_lines"], json!({"added": 220, "removed": 0}));
        }
    }
}

/// The lines an edit added and removed, from its result, stay with the tool so its
/// step row can show them.
#[test]
fn an_edit_keeps_the_lines_its_result_counted() {
    use super::session::Session;
    let mut session = Session::default();
    session.event("assistant_content", &json!({"blocks": [{"type": "tool_use", "id": "toolu_1", "name": "Edit", "input": {"file_path": "/w/a.ts"}}], "parent_tool_use_id": null}));
    let (events, _) = session
        .event(
            "tool_result",
            &json!({"tool_use_id": "toolu_1", "text": "ok", "outcome": {"kind": "file", "change": "update", "added_lines": 48, "removed_lines": 6}}),
        )
        .expect("modeled");
    let kept = events.iter().find_map(|event| match event {
        EventKind::ToolUpdated {
            detail: Some(detail),
            ..
        } => serde_json::from_str::<serde_json::Value>(detail.payload()).ok(),
        _ => None,
    });
    assert_eq!(
        kept.map(|input| input["ticketd_lines"].clone()),
        Some(json!({"added": 48, "removed": 6}))
    );
}

#[tokio::test(start_paused = true)]
async fn thinking_the_plan_files_and_context_carry_only_what_claude_code_reported() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("reports"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Add a limiter")).await;
    peer.play().await;

    let seen = seen(&mut events).await;
    let shown: Vec<&str> = seen
        .iter()
        .map(String::as_str)
        .filter(|event| !event.starts_with("notice") && !event.starts_with("session"))
        .collect();
    assert_eq!(
        shown,
        [
            "settings model=claude-opus-test[] permission=default[\"default\", \"acceptEdits\", \"plan\", \"bypassPermissions\"]",
            "turn-started local-turn-1",
            &processing("sub-1", "local-turn-1"),
            "reasoning thinking-1 running Some(1730910000000) None None None",
            "reasoning thinking-1 done Some(1730910000000) Some(1730910012000) None None",
            "turn-branch-point local-turn-1 uuid-1",
            "reasoning thinking-1 done Some(1730910000000) Some(1730910012000) Some(\"The handler has no limit.\") None",
            // Redacted thinking is timed and has no text.
            "reasoning thinking-2 running Some(1730910013000) None None None",
            "reasoning thinking-2 done Some(1730910013000) Some(1730910014000) None None",
            // The to-do list is the plan, never a step row.
            "plan [\"Completed Read the handler (Reading the handler)\", \"InProgress Add the limiter (Adding the limiter)\"] None",
            "tool toolu_edit \"Edit\" Running None",
            "files [\"Modified /work/chat-1/src/handler.ts unconfirmed\"]",
            "tool toolu_edit \"Edit\" Succeeded Some(\"edited\")",
            "files [\"Modified /work/chat-1/src/handler.ts +2 -1\"]",
            "tool toolu_write \"Write\" Running None",
            "files [\"Modified /work/chat-1/src/handler.ts +2 -1\", \"Modified /work/chat-1/src/limiter.ts unconfirmed\"]",
            "tool toolu_write \"Write\" Succeeded Some(\"created\")",
            "files [\"Modified /work/chat-1/src/handler.ts +2 -1\", \"Added /work/chat-1/src/limiter.ts +1 -0\"]",
            "tool toolu_bad \"Edit\" Running None",
            "files [\"Modified /work/chat-1/src/handler.ts +2 -1\", \"Added /work/chat-1/src/limiter.ts +1 -0\", \"Modified /work/chat-1/README.md unconfirmed\"]",
            "tool toolu_bad \"Edit\" Failed Some(\"String not found\")",
            // A failed edit changed nothing.
            "files [\"Modified /work/chat-1/src/handler.ts +2 -1\", \"Added /work/chat-1/src/limiter.ts +1 -0\"]",
            "compacted",
            "turn-ended local-turn-1 Completed [\"sub-1\"]",
            "context 124000 of 200000 [\"Messages 100000\"] Some(167000)",
        ]
    );

    let refused = tokio::join!(
        runtime.change_setting(crate::SettingChange {
            generation: GENERATION,
            setting: crate::SettingKey::Model,
            value: "sonnet".to_owned(),
        }),
        peer.play()
    )
    .0;
    assert_eq!(
        refused,
        crate::SettingOutcome::Refused {
            reason: "model not available".to_owned()
        }
    );
}

#[test]
fn the_slash_commands_claude_code_lists_reach_the_host() {
    use super::session::Session;
    let mut session = Session::default();
    let init = json!({"models": [], "commands": [
        {"name": "review", "description": "Review a pull request"},
        {"name": "compact", "description": null},
        {"name": "", "description": "nameless"},
    ]});
    let listed = session
        .initialized(&init)
        .into_iter()
        .find_map(|event| match event {
            EventKind::CommandsListed(commands) => Some(commands),
            _ => None,
        });
    assert_eq!(
        listed,
        Some(vec![
            crate::HarnessCommand {
                name: "review".to_owned(),
                description: Some("Review a pull request".to_owned()),
            },
            crate::HarnessCommand {
                name: "compact".to_owned(),
                description: None,
            },
        ])
    );
}

/// LIVE2-2: Claude Code's `session_info` may leave its effort out; the effort the
/// session was opened with stays the one shown until Claude Code says another.
#[test]
fn the_picked_effort_stays_until_claude_code_reports_another() {
    use super::session::Session;
    let mut session = Session::default();
    session.effort_in_effect(Some("medium".to_owned()));
    let models = json!({"models": [
        {"value": "default", "resolved_model": "claude-opus-test", "display_name": "Default", "description": "", "effort_levels": ["low", "medium", "high"]},
    ]});
    let _ = session.initialized(&models);
    let effort = |info: Value, session: &mut Session| {
        let (events, _) = session.event("session_info", &info).expect("modeled");
        let Some(EventKind::SettingsState(settings)) = events.last() else {
            panic!("settings, got {events:?}");
        };
        settings.effort.as_ref().and_then(|e| e.current.clone())
    };
    assert_eq!(
        effort(
            json!({"model": "claude-opus-test", "permission_mode": "default"}),
            &mut session
        )
        .as_deref(),
        Some("medium")
    );
    assert_eq!(
        effort(
            json!({"model": "claude-opus-test", "permission_mode": "plan", "effort": "high"}),
            &mut session
        )
        .as_deref(),
        Some("high")
    );
}

#[test]
fn settings_offer_the_sdk_models_and_full_access_either_way() {
    use super::session::Session;
    let mut session = Session::default();
    let models = json!({"models": [
        {"value": "default", "resolved_model": "claude-opus-test", "display_name": "Default", "description": "Recommended", "effort_levels": ["low", "medium", "high"]},
        {"value": "haiku", "resolved_model": null, "display_name": "Haiku", "description": "", "effort_levels": []},
    ]});
    assert!(
        !session
            .initialized(&models)
            .iter()
            .any(|event| matches!(event, EventKind::SettingsState(_))),
        "nothing in effect yet"
    );
    let info = |mode: &str| json!({"model": "claude-opus-test", "permission_mode": mode, "effort": "medium"});
    let (events, _) = session
        .event("session_info", &info("default"))
        .expect("modeled");
    let Some(EventKind::SettingsState(settings)) = events.last() else {
        panic!("settings, got {events:?}");
    };
    // The model in effect is the option that resolves to it.
    assert_eq!(
        settings.model.as_ref().and_then(|m| m.current.as_deref()),
        Some("default")
    );
    let effort = settings.effort.as_ref().expect("the model takes effort");
    assert_eq!(effort.current.as_deref(), Some("medium"));
    let permission = settings.permission.as_ref().expect("permission");
    assert_eq!(permission.refusal("bypassPermissions"), None);

    // A session in Full access, however it got there, can be moved out of it.
    let (events, _) = session
        .event("session_info", &info("bypassPermissions"))
        .expect("modeled");
    let Some(EventKind::SettingsState(settings)) = events.last() else {
        panic!("settings, got {events:?}");
    };
    let permission = settings.permission.as_ref().expect("permission");
    assert_eq!(permission.current.as_deref(), Some("bypassPermissions"));
    assert_eq!(permission.unchangeable, None);
    assert_eq!(permission.refusal("default"), None);
    let full = permission
        .options
        .iter()
        .find(|option| option.id == "bypassPermissions")
        .expect("listed once");
    assert_eq!(full.label, "Full access");
    assert_eq!(full.permission, Some(crate::PermissionKind::FullAccess));
}

/// #387 M15: modes ticketd does not offer are named in words, and a run's agent
/// reports its settings read-only, with why, instead of offering refused choices.
#[test]
fn a_runs_agent_reports_its_settings_read_only_and_named() {
    use super::session::Session;
    let label = |settings: &crate::HarnessSettings| {
        let permission = settings.permission.as_ref().expect("permission");
        let current = permission.current.clone().unwrap();
        let option = permission.options.iter().find(|o| o.id == current).unwrap();
        (option.label.clone(), permission.unchangeable.clone())
    };
    let settings_after = |session: &mut Session, mode: &str| {
        let info = json!({"model": "claude-haiku-test", "permission_mode": mode});
        let (events, _) = session.event("session_info", &info).expect("modeled");
        match events.last() {
            Some(EventKind::SettingsState(settings)) => settings.clone(),
            other => panic!("settings, got {other:?}"),
        }
    };

    let mut agent = Session::default();
    agent.mark_unattended();
    let settings = settings_after(&mut agent, "dontAsk");
    let locked = Some(
        "An Automation is running this Chat. Reply or stop it to take it over first.".to_owned(),
    );
    assert_eq!(label(&settings), ("Never asks".to_owned(), locked.clone()));
    assert_eq!(settings.model.as_ref().unwrap().unchangeable, locked);

    let mut chat = Session::default();
    let settings = settings_after(&mut chat, "auto");
    assert_eq!(label(&settings), ("Auto".to_owned(), None));
    assert_eq!(settings.model.as_ref().unwrap().unchangeable, None);
}

/// LIVE2-11: a question names the AskUserQuestion tool use it was asked from, so
/// that call's running row gives way to the question's card.
#[test]
fn a_question_names_the_tool_use_it_was_asked_from() {
    use super::session::Session;
    let mut session = Session::default();
    let asked = json!({
        "request_id": "q1",
        "tool_use_id": "toolu_ask",
        "questions": [{"question": "Which color?", "options": [{"label": "Blue"}]}],
    });
    let (events, _) = session.event("question_request", &asked).expect("modeled");
    let item = events.iter().find_map(|event| match event {
        EventKind::InteractionRequested(request) => Some(request.item.clone()),
        _ => None,
    });
    assert_eq!(item, Some(Some(crate::NativeItemId::new("toolu_ask"))));
}

/// The turn Claude Code reports over once the aborted tool's input is done, while the
/// steer that aborted it has not started: one `result` per input, so this one is not the
/// turn's end.
fn result_leaving_steer(id: &str, steer: &str) -> String {
    format!(
        r#"{{"server":{{"v":1,"event":"turn_result","generation":7,"correlation":"uuid","submission_ids":["{id}"],"unmatched_uuids":[],"pending_submission_ids":["{steer}"],"pending_steer_submission_ids":["{steer}"],"subtype":"success","is_error":false,"result_text":"","errors":[],"stop_reason":"tool_use","terminal_reason":"aborted_tools","denials":[],"queued_turn_count":0,"num_turns":1,"duration_ms":1,"session_id":"sess-1"}}}}"#
    )
}

#[tokio::test(start_paused = true)]
async fn a_result_before_the_steer_that_aborted_it_started_does_not_end_the_turn() {
    let (peer, runtime, events) = open().await;
    let mut p = Bridge {
        peer,
        runtime,
        events,
        next_command: 4,
    };
    p.start_turn("s1").await;
    let active = p.show_processing("s1").await;
    assert_eq!(
        p.submit_steer_unanswered("s2", &active).await,
        DispatchOutcome::Written
    );
    drain(&mut p.events).await;

    p.peer.load(&result_leaving_steer("s1", "s2"));
    p.peer.play().await;
    let shown = drain(&mut p.events).await;
    assert!(
        !shown
            .iter()
            .any(|event| matches!(event, EventKind::TurnEnded { .. })),
        "the steer is still to come: {shown:?}"
    );

    // The steer starts in the same turn, and its own result ends it.
    p.peer.load(
        r#"{"server":{"v":1,"event":"input_processing","generation":7,"submission_ids":["s2"]}}"#,
    );
    p.peer.play().await;
    let shown = drain(&mut p.events).await;
    assert!(
        matches!(
            shown.as_slice(),
            [EventKind::SubmissionEvidence {
                evidence: DeliveryEvidence::Processing { turn },
                ..
            }] if *turn == active
        ),
        "{shown:?}"
    );
    p.end_parent_turn("s2").await;
    let shown = drain(&mut p.events).await;
    assert!(
        shown.iter().any(|event| matches!(
            event,
            EventKind::TurnEnded { turn, .. } if *turn == active
        )),
        "{shown:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_steer_that_neither_starts_nor_is_dropped_does_not_hold_the_turn_open_for_good() {
    let (peer, runtime, events) = open().await;
    let mut p = Bridge {
        peer,
        runtime,
        events,
        next_command: 4,
    };
    p.start_turn("s1").await;
    let active = p.show_processing("s1").await;
    p.submit_steer_unanswered("s2", &active).await;
    p.peer.load(&result_leaving_steer("s1", "s2"));
    p.peer.play().await;
    drain(&mut p.events).await;

    // Within the bound the turn still waits for the steer.
    sleep(Duration::from_secs(10)).await;
    let shown = drain(&mut p.events).await;
    assert!(
        !shown
            .iter()
            .any(|event| matches!(event, EventKind::TurnEnded { .. })),
        "{shown:?}"
    );

    sleep(Duration::from_secs(60)).await;
    let shown = drain(&mut p.events).await;
    assert!(
        shown.iter().any(|event| matches!(
            event,
            EventKind::TurnEnded { turn, .. } if *turn == active
        )),
        "{shown:?}"
    );
}

/// The bridge still holds the steer the turn gave up on. The next turn names it, so the
/// bridge lets go of it and does not refuse the turn as one in progress.
#[tokio::test(start_paused = true)]
async fn a_new_turn_after_a_released_steer_tells_the_bridge_to_let_it_go() {
    let (peer, runtime, events) = open().await;
    let mut p = Bridge {
        peer,
        runtime,
        events,
        next_command: 4,
    };
    p.start_turn("s1").await;
    let active = p.show_processing("s1").await;
    p.submit_steer_unanswered("s2", &active).await;
    p.peer.load(&result_leaving_steer("s1", "s2"));
    p.peer.play().await;
    drain(&mut p.events).await;
    sleep(Duration::from_secs(70)).await;
    let shown = drain(&mut p.events).await;
    assert!(
        shown
            .iter()
            .any(|event| matches!(event, EventKind::TurnEnded { .. })),
        "{shown:?}"
    );

    let command = p.command();
    let handed =
        r#"{"server":{"v":1,"event":"input_handed_to_sdk","generation":7,"submission_id":"s3"}}"#;
    p.peer.load(&format!(
        r#"{{"client":{{"id":"c{command}","cmd":"submit","generation":7,"submission_id":"s3","text":"hello","abandon_steers":["s2"]}}}}
{handed}
"#
    ));
    assert_eq!(
        submit(&mut p.peer, &p.runtime, start_turn("s3", "hello")).await,
        DispatchOutcome::Written
    );
    // Told once: the next turn has nothing more to let go of.
    p.show_processing("s3").await;
}

#[tokio::test(start_paused = true)]
async fn a_steer_dropped_while_its_turn_waited_for_it_lets_the_turn_end() {
    let (peer, runtime, events) = open().await;
    let mut p = Bridge {
        peer,
        runtime,
        events,
        next_command: 4,
    };
    p.start_turn("s1").await;
    let active = p.show_processing("s1").await;
    p.submit_steer_unanswered("s2", &active).await;
    p.peer.load(&result_leaving_steer("s1", "s2"));
    p.peer.play().await;
    drain(&mut p.events).await;

    // Stop cancelled the steer: nothing is left to wait for.
    p.refuse_steer_late("s2").await;

    let shown = drain(&mut p.events).await;
    assert!(
        matches!(
            shown.as_slice(),
            [
                EventKind::SubmissionEvidence {
                    evidence: DeliveryEvidence::Rejected { .. },
                    ..
                },
                EventKind::TurnEnded { turn, .. },
            ] if *turn == active
        ),
        "{shown:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_steer_rejected_before_its_reply_is_refused_not_written() {
    let (peer, runtime, events) = open().await;
    let mut p = Bridge {
        peer,
        runtime,
        events,
        next_command: 4,
    };
    p.start_turn("s1").await;
    let active = p.show_processing("s1").await;
    let client = p.steered("s2");
    p.peer.load(&format!(
        "{client}\n{}",
        r#"{"server":{"v":1,"event":"input_rejected","generation":7,"submission_ids":["s2"],"reason":"refused"}}"#
    ));
    let outcome = submit(&mut p.peer, &p.runtime, steer("s2", &active)).await;
    assert!(
        matches!(outcome, DispatchOutcome::Rejected { .. }),
        "{outcome:?}"
    );
    // The answer was the outcome: no second report of it as evidence.
    assert!(drain(&mut p.events).await.is_empty());
}

/// The Claude bridge as the conformance suite's provider: it plays the bridge's side
/// of each scenario.
pub(crate) struct Bridge {
    peer: Peer,
    runtime: Arc<dyn HarnessRuntime>,
    events: EventStream,
    /// The id of the next command the adapter writes.
    next_command: u32,
}

pub(crate) async fn provider() -> Box<dyn Provider> {
    let (peer, runtime, events) = open().await;
    Box::new(Bridge {
        peer,
        runtime,
        events,
        next_command: 4,
    })
}

impl Bridge {
    fn command(&mut self) -> u32 {
        self.next_command += 1;
        self.next_command - 1
    }

    /// The `submit` command the adapter writes for the steer `id`.
    fn steered(&mut self, id: &str) -> String {
        let command = self.command();
        format!(
            r#"{{"client":{{"id":"c{command}","cmd":"submit","generation":7,"submission_id":"{id}","text":"hello","steer":true,"allow_active_turn":true}}}}"#
        )
    }

    /// The `submit` command the adapter writes for `id`.
    fn submitted(&mut self, id: &str) -> String {
        let command = self.command();
        format!(
            r#"{{"client":{{"id":"c{command}","cmd":"submit","generation":7,"submission_id":"{id}","text":"hello"}}}}"#
        )
    }
}

#[async_trait]
impl Provider for Bridge {
    fn new_turn(&self) -> NewTurn {
        NewTurn::WrittenThenProcessing
    }

    fn loss(&self) -> (Option<i32>, &'static str) {
        (Some(1), "fatal: connection reset")
    }

    fn runtime(&self) -> Arc<dyn HarnessRuntime> {
        Arc::clone(&self.runtime)
    }

    fn events(&mut self) -> &mut EventStream {
        &mut self.events
    }

    fn sub_agent_frames(&self) -> SubAgentFrames {
        SubAgentFrames::Separate
    }

    fn sub_agent_approvals(&self) -> SubAgentApprovals {
        SubAgentApprovals::Owned
    }

    async fn play_sub_agent_approval(&mut self, _id: &str) -> NativeRequestId {
        self.peer.load(
            r#"{"server":{"v":1,"event":"sub_agent_started","generation":7,"task_id":"task_bg","run_id":"run_bg_1","tool_use_id":"toolu_bg","parent_task_id":null,"description":"Check limiter test coverage","subagent_type":"general-purpose","background":true,"prompt":"Run the tests.","prompt_truncated":false,"spawn_depth":1}}
{"server":{"v":1,"event":"permission_request","generation":7,"request_id":"7-2","tool_name":"Bash","tool_use_id":"toolu_bg_test","input":{"command":"npm test"},"title":null,"display_name":"Bash","description":null,"decision_reason":null,"blocked_path":null,"agent_id":"task_bg","default_to_no":false,"can_remember":true}}"#,
        );
        self.peer.play().await;
        let shown = drain(&mut self.events).await;
        shown
            .into_iter()
            .find_map(|event| match event {
                EventKind::InteractionRequested(request) => {
                    assert_eq!(request.turn, None, "a sub-agent's request has no turn");
                    assert_eq!(
                        request.owner,
                        Some(crate::NativeSubAgentId::new("task_bg")),
                        "it names the sub-agent"
                    );
                    Some(request.request)
                }
                _ => None,
            })
            .expect("the bridge asked on the sub-agent's behalf")
    }

    async fn end_parent_turn(&mut self, id: &str) {
        self.peer.load(&format!(
            r#"{{"server":{{"v":1,"event":"turn_result","generation":7,"correlation":"uuid","submission_ids":["{id}"],"unmatched_uuids":[],"pending_submission_ids":[],"subtype":"success","is_error":false,"result_text":"ok","errors":[],"stop_reason":"end_turn","terminal_reason":"completed","denials":[],"queued_turn_count":0,"num_turns":1,"duration_ms":1,"session_id":"sess-1"}}}}"#
        ));
        self.peer.play().await;
    }

    async fn end_sub_agent(&mut self) {
        self.peer.load(
            r#"{"server":{"v":1,"event":"sub_agent_ended","generation":7,"task_id":"task_bg","run_id":"run_bg_1","tool_use_id":"toolu_bg","status":"stopped","reason":null,"summary":"Stopped."}}"#,
        );
        self.peer.play().await;
    }

    async fn play_sub_agent_at_rest(&mut self) {
        self.peer.load(
            r#"{"server":{"v":1,"event":"sub_agent_started","generation":7,"task_id":"task_bg","run_id":"run_bg_1","tool_use_id":"toolu_bg","parent_task_id":null,"description":"Find limiter bypasses","subagent_type":"Explore","background":true,"prompt":"Look for ways around the rate limiter.","prompt_truncated":false,"spawn_depth":1}}
{"server":{"v":1,"event":"assistant_content","generation":7,"uuid":"uuid-bg1","message_id":"msg-bg1","parent_tool_use_id":"toolu_bg","model":"claude-haiku-5-5","blocks":[{"type":"tool_use","id":"toolu_bg_read","name":"Read","input":{"file_path":"/work/chat-1/src/api/rate-limit.ts"}}],"error":null,"aborted":false}}
{"server":{"v":1,"event":"tool_result","generation":7,"tool_use_id":"toolu_bg_read","parent_tool_use_id":"toolu_bg","is_error":false,"text":"1\texport const LIMIT = 5;","truncated":false,"outcome":null}}
{"server":{"v":1,"event":"sub_agent_ended","generation":7,"task_id":"task_bg","run_id":"run_bg_1","tool_use_id":"toolu_bg","status":"completed","reason":null,"summary":"Done."}}
"#,
        );
        self.peer.play().await;
    }

    async fn start_turn(&mut self, id: &str) -> DispatchOutcome {
        let client = self.submitted(id);
        let handed = format!(
            r#"{{"server":{{"v":1,"event":"input_handed_to_sdk","generation":7,"submission_id":"{id}"}}}}"#
        );
        self.peer.load(&format!("{client}\n{handed}\n"));
        submit(&mut self.peer, &self.runtime, start_turn(id, "hello")).await
    }

    async fn show_processing(&mut self, id: &str) -> NativeTurnId {
        self.peer.load(&format!(
            r#"{{"server":{{"v":1,"event":"input_processing","generation":7,"submission_ids":["{id}"]}}}}"#
        ));
        self.peer.play().await;
        let shown = drain(&mut self.events).await;
        shown
            .into_iter()
            .find_map(|event| match event {
                EventKind::SubmissionEvidence {
                    submission,
                    evidence: DeliveryEvidence::Processing { turn },
                } if submission == SubmissionId::new(id) => Some(turn),
                _ => None,
            })
            .expect("the bridge showed the input processing")
    }

    async fn submit_unanswered(&mut self, id: &str) -> DispatchOutcome {
        let client = self.submitted(id);
        self.peer.load(&client);
        submit(&mut self.peer, &self.runtime, start_turn(id, "hello")).await
    }

    async fn refuse_late(&mut self, _id: &str) {
        // The refusal answers the command that carried the input: the last one.
        let command = self.next_command - 1;
        self.peer.load(&format!(
            r#"{{"server":{{"v":1,"event":"command_rejected","id":"c{command}","code":"duplicate_submission","message":"submission is unresolved"}}}}"#
        ));
        self.peer.play().await;
    }

    async fn submit_and_lose_process(&mut self, id: &str) -> DispatchOutcome {
        let client = self.submitted(id);
        self.peer.load(&client);
        let (outcome, ()) = tokio::join!(self.runtime.submit(start_turn(id, "hello")), async {
            self.peer.play().await;
            let stderr = b"warning: noisy\nfatal: connection reset\n";
            self.peer.stderr.write_all(stderr).await.expect("stderr");
            sleep(Duration::from_millis(1)).await;
            self.peer.exit(1);
        });
        outcome
    }

    async fn request_approval(&mut self) -> NativeRequestId {
        self.peer.load(
            r#"{"server":{"v":1,"event":"permission_request","generation":7,"request_id":"7-1","tool_name":"Bash","tool_use_id":"toolu_1","input":{"command":"npm test"},"title":null,"display_name":"Bash","description":null,"decision_reason":null,"blocked_path":null,"agent_id":null,"default_to_no":false,"can_remember":true}}"#,
        );
        self.peer.play().await;
        drain(&mut self.events)
            .await
            .into_iter()
            .find_map(|event| match event {
                EventKind::InteractionRequested(request) => Some(request.request),
                _ => None,
            })
            .expect("the bridge asked for approval")
    }

    async fn respond(&mut self, response: InteractionResponse) -> RespondOutcome {
        let request = response.request.0.clone();
        let (outcome, frame) = tokio::join!(
            self.runtime.respond(response),
            timeout(Duration::from_millis(100), self.peer.written())
        );
        if outcome == RespondOutcome::Sent {
            let command = self.command();
            let expected = json!({"id": format!("c{command}"), "cmd": "respond", "generation": 7,
                "request_id": request, "decision": {"kind": "allow"}});
            assert_eq!(frame.expect("the answer was written"), expected);
        } else {
            assert!(frame.is_err(), "a refused answer wrote {frame:?}");
        }
        outcome
    }

    async fn assert_nothing_else_written(&mut self) {
        self.peer.assert_nothing_written().await;
    }

    fn steering(&self) -> Steering {
        Steering::Supported
    }

    async fn submit_steer(&mut self, id: &str, turn: &NativeTurnId) -> DispatchOutcome {
        let client = self.steered(id);
        let handed = format!(
            r#"{{"server":{{"v":1,"event":"input_handed_to_sdk","generation":7,"submission_id":"{id}"}}}}"#
        );
        let started = format!(
            r#"{{"server":{{"v":1,"event":"input_processing","generation":7,"submission_ids":["{id}"]}}}}"#
        );
        self.peer.load(&format!("{client}\n{handed}\n{started}\n"));
        submit(&mut self.peer, &self.runtime, steer(id, turn)).await
    }

    async fn submit_steer_unanswered(&mut self, id: &str, turn: &NativeTurnId) -> DispatchOutcome {
        let client = self.steered(id);
        self.peer.load(&client);
        submit(&mut self.peer, &self.runtime, steer(id, turn)).await
    }

    async fn refuse_steer_late(&mut self, id: &str) {
        // Names the input, not the command: an interrupt may have been written since.
        self.peer.load(&format!(
            r#"{{"server":{{"v":1,"event":"input_rejected","generation":7,"submission_ids":["{id}"],"reason":"cancelled"}}}}"#
        ));
        self.peer.play().await;
    }

    async fn interrupt_turn(&mut self, turn: &NativeTurnId) -> InterruptOutcome {
        let command = self.command();
        self.peer.load(&format!(
            r#"{{"client":{{"id":"c{command}","cmd":"interrupt","generation":7}}}}
{{"server":{{"v":1,"event":"interrupt_result","id":"c{command}","generation":7,"receipt":true,"still_queued_submission_ids":[],"cancelled_submission_ids":[]}}}}"#
        ));
        let request = InterruptRequest {
            generation: GENERATION,
            expected_turn: turn.clone(),
        };
        let (outcome, ()) = tokio::join!(self.runtime.interrupt(request), self.peer.play());
        outcome
    }
}

#[tokio::test(start_paused = true)]
async fn claude_code_s_version_is_asked_once_until_the_executable_changes() {
    let dir = tempfile::tempdir().unwrap();
    let claude = dir.path().join("claude");
    std::fs::write(&claude, "v1").unwrap();
    let path = claude.to_string_lossy().into_owned();
    let hello = json!({"client": {"id": "c1", "cmd": "hello", "protocol": 1}});
    let welcome = json!({"server": {"v": 1, "event": "hello", "id": "c1", "protocol": 1,
        "sdk_version": "0.3.322", "sdk_claude_code_version": "2.1.322"}});
    let inspect = |id: &str| {
        [
            json!({"client": {"id": id, "cmd": "inspect", "claude_executable": path}}),
            json!({"server": {"v": 1, "event": "inspection", "id": id, "claude_executable": path,
                "claude_version": "2.1.322", "sdk_version": "0.3.322",
                "sdk_claude_code_version": "2.1.322", "pairing": "matched", "error": null}}),
        ]
    };
    let open = |id: &str| {
        [
            json!({"client": {"id": id, "cmd": "open", "generation": 7, "cwd": "/work/chat-1",
                "claude_executable": path}}),
            json!({"server": {"v": 1, "event": "session_opened", "generation": 7, "id": id}}),
            json!({"server": {"v": 1, "event": "session_initialized", "generation": 7,
                "claude_code_version": "2.1.322"}}),
        ]
    };
    let lines = |frames: Vec<Value>| {
        frames
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let asked = lines(
        [
            vec![hello.clone(), welcome.clone()],
            inspect("c2").into(),
            open("c3").into(),
        ]
        .concat(),
    );
    let cached = lines([vec![hello, welcome], open("c2").into()].concat());
    let options = Options::default();
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let session = |fixture: String| {
        let options = options.clone();
        let (claude, request) = (claude.clone(), request.clone());
        async move {
            let (mut peer, io) = pipes();
            peer.load(&fixture);
            let (opened, ()) = tokio::join!(open_over(io, &request, &claude, options), peer.play());
            assert!(opened.is_ok(), "the session opens: {:?}", opened.err());
        }
    };

    session(asked.clone()).await;
    session(cached).await;
    // A replaced executable is asked again.
    std::fs::write(&claude, "version 2").unwrap();
    session(asked).await;
}

/// Background tasks (shells, monitors, ...): the bridge's `background_task_*` frames as
/// host events, the stop, and the polled output.
mod background_tasks {
    use super::*;
    use crate::claude::session::Session;
    use crate::{
        BackgroundTaskKind, BackgroundTaskOutcome, BackgroundTaskStopper, NativeBackgroundTaskId,
        NativeSubAgentId, StopBackgroundTaskOutcome, StopBackgroundTaskRequest,
    };

    fn play(session: &mut Session, name: &str, frame: &Value) -> Vec<EventKind> {
        session.event(name, frame).expect("modeled").0
    }

    fn start(task: &str, run: Option<&str>, parent: Option<&str>) -> Value {
        json!({"task_id": task, "run_id": run, "task_type": "local_bash", "kind": "command",
               "parent_task_id": parent, "tool_use_id": "toolu_bg", "description": "npm test",
               "command": null})
    }

    fn end(task: &str, run: Option<&str>, status: &str) -> Value {
        json!({"task_id": task, "run_id": run, "tool_use_id": null, "status": status,
               "reason": null, "summary": null, "output_file": "/work/out", "exit_code": null})
    }

    #[test]
    fn a_started_task_carries_its_kind_tool_and_title_and_the_sub_agent_that_owns_it() {
        let mut session = Session::default();
        play(
            &mut session,
            "sub_agent_started",
            &json!({"task_id": "sa", "run_id": "r1", "tool_use_id": "toolu_sa", "parent_task_id": null,
                    "description": "Look", "subagent_type": "Explore", "background": true,
                    "prompt": "Look around.", "spawn_depth": 1}),
        );

        let events = play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r1"), Some("sa")),
        );
        let [EventKind::BackgroundTaskStarted(started)] = events.as_slice() else {
            panic!("one start: {events:?}");
        };
        assert_eq!(started.kind, BackgroundTaskKind::Command);
        assert_eq!(started.owner, Some(NativeSubAgentId::new("sa")));
        assert_eq!(started.tool, Some(crate::NativeItemId::new("toolu_bg")));
        assert_eq!(started.title.as_deref(), Some("npm test"));
        assert_eq!(started.run.as_deref(), Some("r1"));

        // A parent that is no known sub-agent owns nothing: the Main Chat does.
        let events = play(
            &mut session,
            "background_task_started",
            &start("bg2", None, Some("nobody")),
        );
        let [EventKind::BackgroundTaskStarted(started)] = events.as_slice() else {
            panic!("one start: {events:?}");
        };
        assert_eq!(started.owner, None);
    }

    #[test]
    fn frames_of_an_older_run_are_late_and_a_newer_run_replaces_the_task() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r2"), None),
        );

        assert!(
            play(
                &mut session,
                "background_task_started",
                &start("bg", Some("r1"), None)
            )
            .is_empty()
        );
        assert!(
            play(
                &mut session,
                "background_task_ended",
                &end("bg", Some("r1"), "completed")
            )
            .is_empty()
        );
        assert!(
            play(
                &mut session,
                "background_task_updated",
                &json!({"task_id": "bg", "run_id": "r1", "description": "old", "summary": null,
                        "tool_use_id": null, "background": null, "usage": null})
            )
            .is_empty()
        );

        let events = play(
            &mut session,
            "background_task_ended",
            &end("bg", Some("r2"), "completed"),
        );
        assert!(matches!(
            events.as_slice(),
            [EventKind::BackgroundTaskEnded(_)]
        ));
        // The end settles once; a repeat says nothing new.
        assert!(
            play(
                &mut session,
                "background_task_ended",
                &end("bg", Some("r2"), "completed")
            )
            .is_empty()
        );
        // A newer run brings it back.
        let events = play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r3"), None),
        );
        assert!(matches!(
            events.as_slice(),
            [EventKind::BackgroundTaskStarted(_)]
        ));
    }

    #[test]
    fn an_update_carries_what_changed_and_progress_what_it_reports() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", None, None),
        );
        let nothing = json!({"task_id": "bg", "run_id": null, "description": null, "summary": null,
                             "tool_use_id": null, "background": null, "usage": null});
        assert!(play(&mut session, "background_task_updated", &nothing).is_empty());

        let events = play(
            &mut session,
            "background_task_updated",
            &json!({"task_id": "bg", "run_id": null, "description": "Run all tests",
                    "summary": "12 of 40", "tool_use_id": null, "background": null,
                    "usage": {"total_tokens": 9, "tool_uses": null, "duration_ms": 5}}),
        );
        let [
            EventKind::BackgroundTaskUpdated(update),
            EventKind::BackgroundTaskProgress(progress),
        ] = events.as_slice()
        else {
            panic!("an update and progress: {events:?}");
        };
        assert_eq!(update.title.as_deref(), Some("Run all tests"));
        assert_eq!(progress.summary.as_deref(), Some("12 of 40"));
        assert_eq!(progress.usage.map(|usage| usage.total_tokens), Some(9));
    }

    #[test]
    fn how_a_task_ended_comes_from_the_notification_and_a_stop_ticketd_asked_for_is_the_persons() {
        let mut session = Session::default();
        for task in ["done", "bad", "killed", "asked"] {
            play(
                &mut session,
                "background_task_started",
                &start(task, None, None),
            );
        }
        session.task_stop_asked("asked").unwrap();

        let outcome = |session: &mut Session, task: &str, status: &str| match play(
            session,
            "background_task_ended",
            &end(task, None, status),
        )
        .as_slice()
        {
            [EventKind::BackgroundTaskEnded(end)] => {
                assert_eq!(end.output_file.as_deref(), Some("/work/out"));
                end.outcome
            }
            other => panic!("one end: {other:?}"),
        };
        assert_eq!(
            outcome(&mut session, "done", "completed"),
            BackgroundTaskOutcome::Completed
        );
        assert_eq!(
            outcome(&mut session, "bad", "failed"),
            BackgroundTaskOutcome::Failed
        );
        assert_eq!(
            outcome(&mut session, "killed", "stopped"),
            BackgroundTaskOutcome::Stopped(BackgroundTaskStopper::MainAgent)
        );
        assert_eq!(
            outcome(&mut session, "asked", "stopped"),
            BackgroundTaskOutcome::Stopped(BackgroundTaskStopper::Person)
        );
        // Nothing is running to stop now.
        assert_eq!(
            session.task_stop_asked("asked"),
            Err(Refusal::UnknownBackgroundTask)
        );
        assert_eq!(
            session.task_stop_asked("never"),
            Err(Refusal::UnknownBackgroundTask)
        );
    }

    #[test]
    fn a_snapshot_lists_what_runs_and_never_brings_back_or_ends_a_task() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("a", Some("r1"), None),
        );
        play(
            &mut session,
            "background_task_started",
            &start("b", Some("r1"), None),
        );
        play(
            &mut session,
            "background_task_ended",
            &end("b", Some("r1"), "completed"),
        );

        let listed = |task: &str, run: &str| {
            json!({"task_id": task, "run_id": run, "kind": "monitor", "parent_task_id": null,
                   "tool_use_id": null, "description": task, "command": null})
        };
        let events = play(
            &mut session,
            "background_tasks_snapshot",
            // `b` ended in this session: the list is behind its notification. `c` is new.
            &json!({"running": [listed("a", "r1"), listed("b", "r1"), listed("c", "r1")]}),
        );
        let [EventKind::BackgroundTasksSnapshot(snapshot)] = events.as_slice() else {
            panic!("one snapshot: {events:?}");
        };
        let named: Vec<_> = snapshot
            .running
            .iter()
            .map(|start| start.task.0.as_str())
            .collect();
        assert_eq!(named, ["a", "c"]);
        // `a` was listed after ticketd saw it end? No: it still runs, so its end still counts.
        let events = play(
            &mut session,
            "background_task_ended",
            &end("a", Some("r1"), "failed"),
        );
        assert!(matches!(
            events.as_slice(),
            [EventKind::BackgroundTaskEnded(_)]
        ));
    }

    fn output(task: &str, tail: &str, total: u64) -> Value {
        json!({"id": "c9", "task_id": task, "outcome": "ok", "output": tail,
               "total_bytes": total, "truncated": false, "message": null})
    }

    fn polls(session: &mut Session) -> Vec<String> {
        session
            .output_polls(tokio::time::Instant::now(), Duration::from_secs(30))
            .asked
            .into_iter()
            .map(|(task, _)| task)
            .collect()
    }

    fn listed_without_run(task: &str) -> Value {
        json!({"task_id": task, "run_id": null, "kind": "command", "parent_task_id": null,
               "tool_use_id": null, "description": task, "command": null})
    }

    #[test]
    fn a_snapshot_without_a_run_keeps_the_output_cursor_and_does_not_revive_an_ended_task() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r1"), None),
        );
        polls(&mut session);
        assert_eq!(
            deltas(play(
                &mut session,
                "task_output_result",
                &output("bg", "one\n", 4)
            )),
            ["one\n"]
        );
        // A snapshot that names no run is no evidence of a new one.
        play(
            &mut session,
            "background_tasks_snapshot",
            &json!({"running": [listed_without_run("bg")]}),
        );
        // The next poll still happens, and only what grew past the cursor is new.
        let asked = session
            .output_polls(tokio::time::Instant::now(), Duration::from_secs(30))
            .asked;
        assert_eq!(asked.len(), 1);
        let mut grown = output("bg", "one\ntwo\n", 8);
        grown["poll"] = json!(asked[0].1);
        assert_eq!(
            deltas(play(&mut session, "task_output_result", &grown)),
            ["two\n"]
        );

        play(
            &mut session,
            "background_task_ended",
            &end("bg", Some("r1"), "completed"),
        );
        let events = play(
            &mut session,
            "background_tasks_snapshot",
            &json!({"running": [listed_without_run("bg")]}),
        );
        let [EventKind::BackgroundTasksSnapshot(snapshot)] = events.as_slice() else {
            panic!("one snapshot: {events:?}");
        };
        assert!(snapshot.running.is_empty());
        assert!(polls(&mut session).is_empty());
    }

    #[test]
    fn an_unnamed_restart_does_not_label_output_with_the_run_that_ended() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r1"), None),
        );
        play(
            &mut session,
            "background_task_ended",
            &end("bg", Some("r1"), "completed"),
        );
        play(
            &mut session,
            "background_task_started",
            &start("bg", None, None),
        );
        polls(&mut session);
        let events = play(
            &mut session,
            "task_output_result",
            &output("bg", "new\n", 4),
        );
        let [EventKind::BackgroundTaskOutputDelta(delta)] = events.as_slice() else {
            panic!("one delta: {events:?}");
        };
        assert_eq!(delta.run, None);
    }

    #[test]
    fn an_answer_about_the_old_run_is_not_written_into_the_new_one() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r1"), None),
        );
        let asked = session
            .output_polls(tokio::time::Instant::now(), Duration::from_secs(30))
            .asked;
        assert_eq!(asked.len(), 1);
        let old = asked[0].1;
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r2"), None),
        );
        let mut late = output("bg", "old tail\n", 9);
        late["poll"] = json!(old);
        assert!(play(&mut session, "task_output_result", &late).is_empty());
        // The new run is asked afresh and its own answer counts.
        let asked = session
            .output_polls(tokio::time::Instant::now(), Duration::from_secs(30))
            .asked;
        assert_eq!(asked.len(), 1);
        let mut fresh = output("bg", "new\n", 4);
        fresh["poll"] = json!(asked[0].1);
        assert_eq!(
            deltas(play(&mut session, "task_output_result", &fresh)),
            ["new\n"]
        );
    }

    #[test]
    fn a_start_corrects_the_kind_a_snapshot_guessed_and_a_later_snapshot_does_not_undo_it() {
        let mut session = Session::default();
        let kinds = |events: Vec<EventKind>| -> Vec<BackgroundTaskKind> {
            events
                .into_iter()
                .flat_map(|event| match event {
                    EventKind::BackgroundTaskStarted(start) => vec![start.kind],
                    EventKind::BackgroundTasksSnapshot(snapshot) => {
                        snapshot.running.iter().map(|start| start.kind).collect()
                    }
                    _ => Vec::new(),
                })
                .collect()
        };
        let snapshot = json!({"running": [listed_without_run("mon")]});
        assert_eq!(
            kinds(play(&mut session, "background_tasks_snapshot", &snapshot)),
            [BackgroundTaskKind::Command]
        );
        let mut monitor = start("mon", None, None);
        monitor["kind"] = json!("monitor");
        assert_eq!(
            kinds(play(&mut session, "background_task_started", &monitor)),
            [BackgroundTaskKind::Monitor]
        );
        assert_eq!(
            kinds(play(&mut session, "background_tasks_snapshot", &snapshot)),
            [BackgroundTaskKind::Monitor]
        );
    }

    #[test]
    fn the_answer_to_the_question_given_up_for_good_is_dropped() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r1"), None),
        );
        let deadline = Duration::from_secs(30);
        let mut now = tokio::time::Instant::now();
        let mut last = 0;
        for _ in 0..3 {
            let polls = session.output_polls(now, deadline);
            if let Some((_, epoch)) = polls.asked.first() {
                last = *epoch;
            }
            now += Duration::from_secs(31);
        }
        let polls = session.output_polls(now, deadline);
        assert!(polls.asked.is_empty());
        assert_eq!(polls.expired.len(), 1);
        let mut late = output("bg", "x", 1);
        late["poll"] = json!(last);
        assert!(play(&mut session, "task_output_result", &late).is_empty());
    }

    #[test]
    fn an_unanswered_output_question_expires_and_is_asked_again_a_bounded_number_of_times() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r1"), None),
        );
        let deadline = Duration::from_secs(30);
        let t0 = tokio::time::Instant::now();
        let first = session.output_polls(t0, deadline).asked;
        assert_eq!(first.len(), 1);
        // Still within the deadline: not asked again.
        assert!(
            session
                .output_polls(t0 + Duration::from_secs(5), deadline)
                .asked
                .is_empty()
        );
        // Past it: a new question, and the answer to the first is dropped.
        let second = session
            .output_polls(t0 + Duration::from_secs(31), deadline)
            .asked;
        assert_eq!(second.len(), 1);
        assert_ne!(first[0].1, second[0].1);
        let mut stale = output("bg", "x", 1);
        stale["poll"] = json!(first[0].1);
        assert!(play(&mut session, "task_output_result", &stale).is_empty());
        let mut answer = output("bg", "y\n", 2);
        answer["poll"] = json!(second[0].1);
        assert_eq!(
            deltas(play(&mut session, "task_output_result", &answer)),
            ["y\n"]
        );
        // Never answered again: asked a few times, then left alone.
        let mut now = t0 + Duration::from_secs(31);
        let mut asks = 0;
        for _ in 0..10 {
            now += Duration::from_secs(31);
            asks += session.output_polls(now, deadline).asked.len();
        }
        assert!(asks > 0 && asks < 5, "asked {asks} times");
    }

    fn deltas(events: Vec<EventKind>) -> Vec<String> {
        events
            .into_iter()
            .map(|event| match event {
                EventKind::BackgroundTaskOutputDelta(delta) => delta.text,
                other => panic!("an output delta: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn polled_output_becomes_the_text_that_grew_and_only_while_the_task_runs() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", Some("r1"), None),
        );
        play(
            &mut session,
            "background_task_started",
            &json!({"task_id": "mcp", "run_id": null, "task_type": "mcp_task", "kind": "mcp_task",
                    "parent_task_id": null, "tool_use_id": null, "description": null, "command": null}),
        );
        // A task with no output to read is not asked.
        assert_eq!(polls(&mut session), ["bg"]);
        // One question is open at a time.
        assert!(polls(&mut session).is_empty());

        assert_eq!(
            deltas(play(
                &mut session,
                "task_output_result",
                &output("bg", "one\n", 4)
            )),
            ["one\n"]
        );
        assert_eq!(polls(&mut session), ["bg"]);
        // Nothing new: no delta. Then growth: only the new bytes of the tail.
        assert!(
            play(
                &mut session,
                "task_output_result",
                &output("bg", "one\n", 4)
            )
            .is_empty()
        );
        polls(&mut session);
        assert_eq!(
            deltas(play(
                &mut session,
                "task_output_result",
                &output("bg", "one\ntwo\n", 8)
            )),
            ["two\n"]
        );
        // More than the tail holds grew: the tail is all there is.
        polls(&mut session);
        assert_eq!(
            deltas(play(
                &mut session,
                "task_output_result",
                &output("bg", "xyz", 5000)
            )),
            ["[4989 bytes of output were not captured]\nxyz"]
        );

        // An answer that arrives after the end adds nothing, and an ended task is not asked.
        polls(&mut session);
        play(
            &mut session,
            "background_task_ended",
            &end("bg", Some("r1"), "completed"),
        );
        assert!(
            play(
                &mut session,
                "task_output_result",
                &output("bg", "late", 5004)
            )
            .is_empty()
        );
        assert!(polls(&mut session).is_empty());
    }

    #[test]
    fn a_task_whose_output_is_refused_is_not_asked_again() {
        let mut session = Session::default();
        play(
            &mut session,
            "background_task_started",
            &start("bg", None, None),
        );
        polls(&mut session);
        let refused = json!({"id": "c9", "task_id": "bg", "outcome": "refused", "output": "",
                             "total_bytes": 0, "truncated": false, "message": "no"});
        assert!(play(&mut session, "task_output_result", &refused).is_empty());
        assert!(polls(&mut session).is_empty());
    }

    // -- through the runtime ------------------------------------------------------------

    fn stop(task: &str) -> StopBackgroundTaskRequest {
        StopBackgroundTaskRequest {
            generation: GENERATION,
            task: NativeBackgroundTaskId::new(task),
            owner: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_a_task_asks_the_bridge_and_its_end_is_the_persons() {
        let (mut peer, runtime, mut events) = open().await;
        peer.load(
            r#"{"server":{"v":1,"generation":7,"event":"background_task_started","task_id":"bg","run_id":null,"task_type":"local_bash","kind":"command","parent_task_id":null,"tool_use_id":null,"description":"npm test","command":null}}"#,
        );
        peer.play().await;
        drain(&mut events).await;

        let answering = async {
            let written = peer.written().await;
            assert_eq!(written["cmd"], "stop_task");
            assert_eq!(written["task_id"], "bg");
            let id = written["id"].clone();
            peer.send(&format!(
                "{{\"v\":1,\"generation\":7,\"event\":\"stop_task_result\",\"id\":{id},\"task_id\":\"bg\",\"outcome\":\"asked\",\"message\":null}}\n"
            ))
            .await;
        };
        let (outcome, ()) = tokio::join!(runtime.stop_background_task(stop("bg")), answering);
        assert_eq!(outcome, StopBackgroundTaskOutcome::Asked);

        peer.load(
            r#"{"server":{"v":1,"generation":7,"event":"background_task_ended","task_id":"bg","run_id":null,"tool_use_id":null,"status":"stopped","reason":null,"summary":null,"output_file":null,"exit_code":null}}"#,
        );
        peer.play().await;
        let ended = drain(&mut events).await;
        assert!(matches!(
            ended.as_slice(),
            [EventKind::BackgroundTaskEnded(end)]
                if end.outcome == BackgroundTaskOutcome::Stopped(BackgroundTaskStopper::Person)
        ));
        // Nothing runs now, and nothing unknown ever did.
        assert_eq!(
            runtime.stop_background_task(stop("bg")).await,
            StopBackgroundTaskOutcome::NotRunning
        );
        assert_eq!(
            runtime.stop_background_task(stop("nope")).await,
            StopBackgroundTaskOutcome::NotRunning
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_stop_says_why_and_leaves_the_end_to_the_harness() {
        let (mut peer, runtime, mut events) = open().await;
        peer.load(
            r#"{"server":{"v":1,"generation":7,"event":"background_task_started","task_id":"bg","run_id":null,"task_type":"local_bash","kind":"command","parent_task_id":null,"tool_use_id":null,"description":null,"command":null}}"#,
        );
        peer.play().await;
        drain(&mut events).await;
        let answering = async {
            let written = peer.written().await;
            let id = written["id"].clone();
            peer.send(&format!(
                "{{\"v\":1,\"generation\":7,\"event\":\"stop_task_result\",\"id\":{id},\"task_id\":\"bg\",\"outcome\":\"refused\",\"message\":\"no such task\"}}\n"
            ))
            .await;
        };
        let (outcome, ()) = tokio::join!(runtime.stop_background_task(stop("bg")), answering);
        assert_eq!(
            outcome,
            StopBackgroundTaskOutcome::Refused {
                reason: "no such task".to_owned()
            }
        );
        peer.load(
            r#"{"server":{"v":1,"generation":7,"event":"background_task_ended","task_id":"bg","run_id":null,"tool_use_id":null,"status":"stopped","reason":null,"summary":null,"output_file":null,"exit_code":null}}"#,
        );
        peer.play().await;
        // Nobody asked: the main agent's.
        assert!(matches!(
            drain(&mut events).await.as_slice(),
            [EventKind::BackgroundTaskEnded(end)]
                if end.outcome == BackgroundTaskOutcome::Stopped(BackgroundTaskStopper::MainAgent)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn an_output_question_nobody_answers_is_asked_again_then_given_up_and_late_answers_are_dropped()
     {
        let (mut peer, _runtime, mut events) = open().await;
        peer.load(
            r#"{"server":{"v":1,"generation":7,"event":"background_task_started","task_id":"bg","run_id":null,"task_type":"local_bash","kind":"command","parent_task_id":null,"tool_use_id":null,"description":null,"command":null}}"#,
        );
        peer.play().await;
        drain(&mut events).await;
        // A question is asked again only after its reply deadline, which is longer than
        // `written`'s five-second wait.
        async fn asked(peer: &mut crate::scripted::Peer) -> Value {
            peer.try_written_within(Duration::from_secs(120))
                .await
                .unwrap()
                .expect("the adapter asked for the task's output")
        }
        let answer = |id: &Value, tail: &str, total: u64| {
            format!(
                "{{\"v\":1,\"generation\":7,\"event\":\"task_output_result\",\"id\":{id},\"task_id\":\"bg\",\"outcome\":\"ok\",\"output\":\"{tail}\",\"total_bytes\":{total},\"truncated\":false,\"message\":null}}\n"
            )
        };
        // Two questions in a row get no answer in time: each is asked afresh.
        let first = asked(&mut peer).await["id"].clone();
        let second = asked(&mut peer).await["id"].clone();
        assert_ne!(first, second);
        // The first one's answer comes late: it is dropped, not delivered.
        peer.send(&answer(&first, "late", 4)).await;
        assert!(deltas(drain(&mut events).await).is_empty());
        // The second is answered in time.
        peer.send(&answer(&second, "ok", 2)).await;
        assert_eq!(deltas(drain(&mut events).await), ["ok"]);
        // Then nobody answers three questions in a row: after the third the task is not
        // asked again, and the third's late answer is dropped too.
        asked(&mut peer).await;
        asked(&mut peer).await;
        let last = asked(&mut peer).await["id"].clone();
        sleep(Duration::from_secs(120)).await;
        assert!(peer.try_written().await.unwrap().is_none());
        peer.send(&answer(&last, "zzzzzz", 99)).await;
        assert!(deltas(drain(&mut events).await).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_running_task_is_asked_for_its_output_every_second_and_its_growth_is_delivered() {
        let (mut peer, _runtime, mut events) = open().await;
        peer.load(
            r#"{"server":{"v":1,"generation":7,"event":"background_task_started","task_id":"bg","run_id":null,"task_type":"local_bash","kind":"command","parent_task_id":null,"tool_use_id":null,"description":null,"command":null}}"#,
        );
        peer.play().await;
        drain(&mut events).await;

        for (tail, total) in [("one\n", 4), ("one\ntwo\n", 8)] {
            let written = peer.written().await;
            assert_eq!(
                (written["cmd"].as_str(), written["task_id"].as_str()),
                (Some("task_output"), Some("bg"))
            );
            let id = written["id"].clone();
            peer.send(&format!(
                "{{\"v\":1,\"generation\":7,\"event\":\"task_output_result\",\"id\":{id},\"task_id\":\"bg\",\"outcome\":\"ok\",\"output\":\"{}\",\"total_bytes\":{total},\"truncated\":false,\"message\":null}}\n",
                tail.replace('\n', "\\n")
            ))
            .await;
        }
        let texts = deltas(drain(&mut events).await);
        assert_eq!(texts, ["one\n", "two\n"]);

        peer.load(
            r#"{"server":{"v":1,"generation":7,"event":"background_task_ended","task_id":"bg","run_id":null,"tool_use_id":null,"status":"completed","reason":null,"summary":null,"output_file":null,"exit_code":null}}"#,
        );
        peer.play().await;
        drain(&mut events).await;
        // Over: no more questions.
        sleep(Duration::from_secs(10)).await;
        assert!(peer.try_written().await.unwrap().is_none());
    }
}

#[tokio::test(start_paused = true)]
async fn branching_opens_claude_bridge_with_branch_fields_and_tracks_main_chain_uuids() {
    let (mut peer, io) = pipes();
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-branch".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Branch {
            session: NativeSessionId::new("sess-source"),
            up_to: "uuid-prev-end".into(),
        },
        unattended: None,
        isolate_memory: false,
        scratchpad: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let (opened, ()) = tokio::join!(
        open_over(io, &request, Path::new(CLAUDE), Options::default()),
        async {
            let hello = peer.written().await;
            peer.send(&format!(
                "{}\n",
                json!({"v":1,"event":"hello","id":hello["id"],"protocol":1,"managed_process_markers":2,"sdk_version":"0.3.322","sdk_claude_code_version":"2.1.322"})
            ))
            .await;
            let inspect = peer.written().await;
            peer.send(&format!(
                "{}\n",
                json!({"v":1,"event":"inspection","id":inspect["id"],"claude_executable":CLAUDE,"claude_version":"2.1.322","sdk_version":"0.3.322","sdk_claude_code_version":"2.1.322","pairing":"matched","error":null})
            ))
            .await;
            let open = peer.written().await;
            assert_eq!(open["cmd"], "open");
            assert_eq!(open["branch_from_session_id"], "sess-source");
            assert_eq!(open["up_to_message_id"], "uuid-prev-end");
            assert!(open.get("resume_session_id").is_none());
            peer.send(&format!(
                "{}\n",
                json!({"v":1,"event":"session_opened","id":open["id"],"generation":7,"session_id":"sess-forked"})
            ))
            .await;
            peer.send(&format!(
                "{}\n",
                json!({"v":1,"event":"session_initialized","generation":7,"claude_code_version":"2.1.322","models":[],"commands":[]})
            ))
            .await;
        }
    );
    let mut opened = opened.expect("claude branch open succeeds");
    let seen = drain(&mut opened.events).await;
    assert!(seen.iter().any(|event| matches!(
        event,
        EventKind::SessionIdentified { native_session } if native_session.0 == "sess-forked"
    )));

    // Verify Session tracks latest main-agent non-sidechain UUID across input, assistant, and tool_result.
    let mut session = super::session::Session::default();
    session.input_handed_to_sdk("sub-1", Some("uuid-user-1"));
    let (ev, _) = session
        .event("input_processing", &json!({"submission_ids": ["sub-1"]}))
        .unwrap();
    assert!(ev.iter().any(|event| matches!(
        event,
        EventKind::TurnBranchPoint { branch_point, .. } if branch_point == "uuid-user-1"
    )));
    let (ev, _) = session
        .event(
            "assistant_content",
            &json!({"uuid": "uuid-asst-1", "parent_tool_use_id": null, "blocks": [{"type": "tool_use", "id": "toolu_1", "name": "Bash", "input": {"command": "ls"}}]}),
        )
        .unwrap();
    assert!(ev.iter().any(|event| matches!(
        event,
        EventKind::TurnBranchPoint { branch_point, .. } if branch_point == "uuid-asst-1"
    )));
    // Sidechain assistant frame must NOT advance branch point.
    let (ev, _) = session
        .event(
            "assistant_content",
            &json!({"uuid": "uuid-sidechain", "parent_tool_use_id": "toolu_agent", "blocks": []}),
        )
        .unwrap();
    assert!(
        !ev.iter()
            .any(|event| matches!(event, EventKind::TurnBranchPoint { .. }))
    );
    // Main-agent tool_result advances branch point.
    let (ev, _) = session
        .event(
            "tool_result",
            &json!({"uuid": "uuid-tool-res-1", "tool_use_id": "toolu_1", "parent_tool_use_id": null, "is_error": false, "text": "ok", "truncated": false, "outcome": null}),
        )
        .unwrap();
    assert!(ev.iter().any(|event| matches!(
        event,
        EventKind::TurnBranchPoint { branch_point, .. } if branch_point == "uuid-tool-res-1"
    )));
}

#[tokio::test(start_paused = true)]
async fn probe_combined_reads_readiness_usage_and_options_in_one_pass() {
    let (mut peer, io) = pipes();
    peer.load(concat!(
        r#"{"client":{"id":"c1","cmd":"hello","protocol":1}}"#, "\n",
        r#"{"server":{"v":1,"id":"c1","event":"hello","protocol":1,"managed_process_markers":2,"sdk_version":"0.3.322","sdk_claude_code_version":"2.1.322"}}"#, "\n",
        r#"{"client":{"id":"c2","cmd":"inspect","claude_executable":"/fake/claude"}}"#, "\n",
        r#"{"server":{"v":1,"id":"c2","event":"inspection","claude_executable":"/fake/claude","claude_version":"2.1.322","sdk_version":"0.3.322","sdk_claude_code_version":"2.1.322","pairing":"matched","error":null}}"#, "\n",
        r#"{"client":{"id":"c3","cmd":"probe","claude_executable":"/fake/claude","include_usage":true}}"#, "\n",
        r#"{"server":{"v":1,"id":"c3","event":"probe","models":[{"value":"default","resolved_model":null,"display_name":"Default","description":"Opus","effort_levels":["high"]}],"account":{"subscription_type":"max","token_source":"oauth","api_key_source":"none","api_provider":"firstParty"},"usage":{"state":"reported","account":"sample@example.com","plan":"Max","windows":[{"label":"Session","used_percent":35,"resets_at":1795942800,"scope":"account"}]},"error":null}}"#, "\n",
    ));

    let ((inspection, usage, offered), ()) = tokio::join!(
        super::runtime::probe_combined(io, Path::new("/fake/claude"), Options::default()),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert!(matches!(
        inspection,
        Inspection::Installed {
            login: LoginState::SignedIn,
            ..
        }
    ));
    let usage = usage.expect("combined probe should include usage");
    assert_eq!(usage.state, UsageState::Reported);
    assert_eq!(usage.windows[0].used_percent, 35.0);
    assert_eq!(offered.unwrap().unwrap().models.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn probe_combined_maps_signed_out_usage_state() {
    let (mut peer, io) = pipes();
    peer.load(concat!(
        r#"{"client":{"id":"c1","cmd":"hello","protocol":1}}"#, "\n",
        r#"{"server":{"v":1,"id":"c1","event":"hello","protocol":1,"managed_process_markers":2,"sdk_version":"0.3.322","sdk_claude_code_version":"2.1.322"}}"#, "\n",
        r#"{"client":{"id":"c2","cmd":"inspect","claude_executable":"/fake/claude"}}"#, "\n",
        r#"{"server":{"v":1,"id":"c2","event":"inspection","claude_executable":"/fake/claude","claude_version":"2.1.322","sdk_version":"0.3.322","sdk_claude_code_version":"2.1.322","pairing":"matched","error":null}}"#, "\n",
        r#"{"client":{"id":"c3","cmd":"probe","claude_executable":"/fake/claude","include_usage":true}}"#, "\n",
        r#"{"server":{"v":1,"id":"c3","event":"probe","models":[],"account":null,"usage":{"state":"signed_out","account":null,"plan":null,"windows":[]},"error":null}}"#, "\n",
    ));
    let ((inspection, usage, _), ()) = tokio::join!(
        super::runtime::probe_combined(io, Path::new("/fake/claude"), Options::default()),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert!(matches!(
        inspection,
        Inspection::Installed {
            login: LoginState::SignedOut,
            ..
        }
    ));
    assert_eq!(usage.unwrap().state, UsageState::SignedOut);
}

#[test]
fn rate_limit_event_emits_live_update_and_keeps_rejected_reset() {
    let mut session = super::session::Session::default();
    let (events, _) = session
        .event(
            "rate_limit",
            &json!({
                "event": "rate_limit",
                "status": "rejected",
                "rate_limit_type": "five_hour",
                "utilization": 0.91,
                "resets_at": 1795942800,
                "is_using_overage": false
            }),
        )
        .expect("rate_limit should be handled");
    match events.as_slice() {
        [EventKind::RateLimitsUpdated(update)] => {
            assert_eq!(update.status, Some(crate::RateLimitStatus::Rejected));
            assert!(!update.replaces_all);
            assert_eq!(update.windows[0].label, "Session");
            assert_eq!(update.windows[0].used_percent_x100, Some(9100));
            assert_eq!(update.windows[0].resets_at, Some(1795942800));
            assert_eq!(update.windows[0].scope, Some(crate::UsageScope::Account));
        }
        other => panic!("expected RateLimitsUpdated, got {other:?}"),
    }
    let _ = session.event("input_processing", &json!({"submission_ids": ["sub-1"]}));
    let _ = session.event(
        "assistant_content",
        &json!({"error": "rate_limit", "blocks": [], "aborted": false}),
    );
    let (ended, _) = session
        .event(
            "turn_result",
            &json!({
                "correlation": "uuid",
                "submission_ids": ["sub-1"],
                "unmatched_uuids": [],
                "pending_submission_ids": [],
                "pending_steer_submission_ids": [],
                "subtype": "error_during_execution",
                "is_error": true,
                "result_text": "Rate limit reached",
                "errors": ["rate limited"],
                "denials": []
            }),
        )
        .expect("turn_result should be handled");
    let resets_at = ended.iter().find_map(|event| match event {
        EventKind::TurnEnded {
            outcome: crate::TurnOutcome::Failed(problem),
            ..
        } => problem.resets_at,
        _ => None,
    });
    assert_eq!(resets_at, Some(1795942800));

    // Values outside the documented 0.0..=1.0 fraction scale must be rejected (None).
    let (over_scale, _) = session
        .event(
            "rate_limit",
            &json!({
                "event": "rate_limit",
                "status": "allowed_warning",
                "rate_limit_type": "five_hour",
                "utilization": 1.2,
                "resets_at": 1795942800,
                "is_using_overage": true
            }),
        )
        .expect("rate_limit should be handled");
    match over_scale.as_slice() {
        [EventKind::RateLimitsUpdated(update)] => {
            assert_eq!(update.windows[0].used_percent_x100, None);
        }
        other => panic!("expected RateLimitsUpdated, got {other:?}"),
    }
}

/// A template builder's Chat opens with "don't ask" and no tool but the ticketd command.
#[tokio::test(start_paused = true)]
async fn a_template_builders_session_may_only_run_the_ticketd_command() {
    let (mut peer, io) = pipes();
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: Some(PathBuf::from("/opt/ticketd/ticketd")),
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: Some(r#"{"permission":"bypassPermissions"}"#.to_owned()),
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: true,
    };
    let opening = open_over(io, &request, Path::new(CLAUDE), Options::default());
    let (opened, open) = tokio::join!(opening, async {
        assert_eq!(peer.written().await["cmd"], "hello");
        peer.send("{\"v\":1,\"event\":\"hello\",\"id\":\"c1\",\"protocol\":1,\"managed_process_markers\":2}\n").await;
        assert_eq!(peer.written().await["cmd"], "inspect");
        peer.send("{\"v\":1,\"event\":\"inspection\",\"id\":\"c2\",\"claude_version\":\"2.1.322\",\"sdk_claude_code_version\":\"2.1.322\"}\n").await;
        let open = peer.written().await;
        peer.exit(1);
        open
    });

    assert!(opened.is_err());
    let limits = &open["unattended"];
    for rule in limits["allowed_tools"].as_array().unwrap() {
        let rule = rule.as_str().unwrap();
        assert!(
            rule.contains("(ticketd *)") || rule.contains("(ticketd.exe *)"),
            "{rule}"
        );
    }
    let closed = limits["disallowed_tools"].as_array().unwrap();
    for tool in ["Read", "Edit", "Write", "WebFetch", "WebSearch", "Agent"] {
        assert!(closed.contains(&json!(tool)), "{tool}");
    }
    assert!(open.get("permission_mode").is_none());
    assert!(open.get("design_tool").is_none());
    // The file goes in through ticketd's own tool: "don't ask" refuses it in a command.
    assert_eq!(open["draft_tool"]["cli"], "/opt/ticketd/ticketd");
    assert_eq!(open["draft_tool"]["verbs"], json!(["show", "save"]));
}

#[test]
fn approval_preview_in_claude_uses_edit_arguments_and_never_promotes_a_refusal() {
    let mut session = super::session::Session::default();
    let (events, _) = session.event(
        "permission_request",
        &json!({"request_id": "preview", "tool_name": "Edit", "tool_use_id": "toolu_edit",
            "input": {"file_path": "/work/notes.txt", "old_string": "Past\n", "new_string": "New\n"}}),
    ).expect("known permission request");
    let Some(EventKind::InteractionRequested(request)) = events.last() else {
        panic!("expected an approval");
    };
    let crate::InteractionKind::Approval {
        proposed_edits: Some(edits),
        ..
    } = &request.kind
    else {
        panic!("expected a file edit approval");
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].path, "/work/notes.txt");
    assert_eq!(edits[0].hunks[0].lines[0].text, "Past");
    assert_eq!(edits[0].hunks[0].lines[1].text, "New");
    session
        .answer(
            &NativeRequestId::new("preview"),
            &InteractionAnswer::Approval(ApprovalDecision::Deny),
        )
        .expect("decline the live request");
    let (events, _) = session
        .event(
            "tool_result",
            &json!({"tool_use_id": "toolu_edit", "is_error": true, "text": "denied"}),
        )
        .expect("known tool result");
    assert!(matches!(
        events.as_slice(),
        [EventKind::ToolUpdated {
            status: crate::ToolStatus::Declined,
            ..
        }]
    ));
}
