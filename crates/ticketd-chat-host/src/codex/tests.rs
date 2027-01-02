//! Drives the adapter through its contract interface against scripted app-server
//! traffic. Each fixture is a JSON-lines transcript: `client` frames the adapter must
//! write, `server` frames app-server sends, and `mark` lines where the test acts.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::time::{sleep, timeout};

use super::CodexAdapter;
use super::mapping::Session;
use super::runtime::{Options, login_state, open_over, probe_login, probe_options, probe_skills};
use crate::conformance::{NewTurn, Provider, Steering, SubAgentApprovals, SubAgentFrames};
use crate::outcome::read_end;
use crate::scripted::{Peer, brief, pipes};
use crate::{
    ApprovalDecision, CloseOutcome, DispatchOutcome, EventKind, EventStream, HarnessAdapter,
    HarnessRuntime, HarnessSkill, InteractionAnswer, InteractionResponse, InterruptOutcome,
    InterruptRequest, LoginState, NativeRequestId, NativeSessionId, NativeTurnId, NoticeKind,
    OpenRequest, OpenedRuntime, Problem, ProblemKind, QuestionAnswer, Refusal, RespondOutcome,
    RuntimeGeneration, SessionStart, StartSettings, Submission, SubmissionId, SubmissionKind,
    TurnOutcome,
};

const GENERATION: RuntimeGeneration = RuntimeGeneration(7);
/// The settings the handshake fixture's `thread/start` reply reports.
const SETTINGS: &str = "settings model=gpt-test[] permission=own[\"own\", \"full-access\"]";

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../tests/fixtures/codex/", $name, ".jsonl"))
    };
}

#[test]
fn a_recorded_command_keeps_its_input_while_output_streams() {
    let mut session = Session::default();
    let mut inputs = std::collections::HashMap::new();
    let mut streamed = 0;
    for line in fixture!("recorded-steps").lines() {
        let frame: Value = serde_json::from_str(line).expect("recorded frame");
        let Some(method) = frame["server"]["method"].as_str() else {
            continue;
        };
        let params = &frame["server"]["params"];
        if !matches!(method, "item/started" | "item/commandExecution/outputDelta") {
            continue;
        }
        for event in session.notification(method, params) {
            let EventKind::ToolUpdated { item, detail, .. } = event else {
                continue;
            };
            let input = detail.expect("running tool keeps its native input");
            if method == "item/started" {
                inputs.insert(item.0, input);
            } else {
                assert_eq!(&input, &inputs[&item.0]);
                streamed += 1;
            }
        }
    }
    assert_eq!(streamed, 2);
}

#[test]
fn recorded_steps_keep_actions_and_counts_after_mapping() {
    use crate::{
        FileTargets, LineCounts, StepAction, StepOutcomeOverride, ToolEvidence, read_tool_steps,
    };
    use ticketd_core::ChatToolState;

    let mut session = Session::default();
    let mut steps = Vec::new();
    for line in fixture!("recorded-steps").lines() {
        let frame: Value = serde_json::from_str(line).expect("recorded frame");
        let Some(method @ ("item/started" | "item/completed")) = frame["server"]["method"].as_str()
        else {
            continue;
        };
        for event in session.notification(method, &frame["server"]["params"]) {
            let EventKind::ToolUpdated {
                detail: Some(detail),
                title,
                output,
                status,
                ..
            } = event
            else {
                continue;
            };
            let state = match status {
                crate::ToolStatus::Running => continue,
                crate::ToolStatus::Succeeded => ChatToolState::Completed,
                crate::ToolStatus::Failed | crate::ToolStatus::Declined => ChatToolState::Failed,
                other => panic!("unexpected recorded status {other:?}"),
            };
            let _: Value = serde_json::from_str(detail.payload()).expect("valid stored JSON");
            steps.extend(read_tool_steps(
                "codex",
                ToolEvidence {
                    name: &title,
                    input: detail.payload(),
                    output: output.as_deref(),
                    state,
                    working_directory: "/fixture/work",
                },
            ));
        }
    }
    assert_eq!(steps.len(), 6);
    assert!(matches!(steps[0].action, StepAction::Read(_)));
    assert!(matches!(
        steps[1].action,
        StepAction::Search {
            no_matches: true,
            ..
        }
    ));
    assert!(matches!(
        steps[2].action,
        StepAction::Edit {
            counts: LineCounts {
                added: Some(1),
                removed: Some(1)
            },
            ..
        }
    ));
    assert!(matches!(
        &steps[3].action,
        StepAction::Create {
            targets: FileTargets::Paths(paths),
            counts: LineCounts { added: Some(220), removed: Some(0) },
        } if paths == &["/fixture/work/large.txt"]
    ));
    assert!(steps[4].command.is_some());
    assert_eq!(steps[5].outcome, Some(StepOutcomeOverride::Declined));
}

#[test]
fn a_bounded_patch_keeps_the_actions_for_files_it_could_not_keep() {
    use crate::{
        FileTargets, MAX_PROVIDER_DETAIL_BYTES, OmittedFiles, StepAction, ToolEvidence,
        read_tool_steps,
    };
    use ticketd_core::ChatToolState;

    let mut changes: Vec<Value> = (0..150)
        .map(|index| {
            json!({"path": format!("/work/{index}-{}.txt", "x".repeat(120)),
                "kind": {"type": "add"}, "diff": "new line"})
        })
        .collect();
    changes.push(json!({"path": "/work/old.txt", "kind": {"type": "delete"}, "diff": "old"}));
    let events = Session::default().notification(
        "item/started",
        &json!({"turnId": "turn_1", "item": {
            "type": "fileChange", "id": "patch", "status": "inProgress", "changes": changes,
        }}),
    );
    let (title, detail) = events
        .iter()
        .find_map(|event| match event {
            EventKind::ToolUpdated {
                title,
                detail: Some(detail),
                ..
            } => Some((title, detail)),
            _ => None,
        })
        .expect("patch tool evidence");
    assert!(detail.payload().len() <= MAX_PROVIDER_DETAIL_BYTES);

    let steps = read_tool_steps(
        "codex",
        ToolEvidence {
            name: title,
            input: detail.payload(),
            output: None,
            state: ChatToolState::Running,
            working_directory: "/work",
        },
    );
    let [created, deleted] = steps.as_slice() else {
        panic!("expected a create and a delete action");
    };
    let StepAction::Create {
        targets: FileTargets::Paths(paths),
        counts,
    } = &created.action
    else {
        panic!("expected a create action");
    };
    let Some(OmittedFiles::Count(omitted)) = created.omitted_files else {
        panic!("expected a count of unlisted creations");
    };
    assert_eq!(paths.len() + omitted.get() as usize, 150);
    assert_eq!(counts.added, Some(paths.len() as u32));
    assert!(matches!(&deleted.action, StepAction::Delete { paths, .. } if paths.is_empty()));
    assert!(matches!(
        deleted.omitted_files,
        Some(OmittedFiles::Count(count)) if count.get() == 1
    ));
}

#[test]
fn a_move_without_recorded_text_is_distinct_from_an_explicitly_empty_diff() {
    let mut item = json!({
        "type": "fileChange",
        "changes": [{
            "path": "old.ts",
            "kind": {"type": "update", "move_path": "new.ts"},
            "ticketd_lines": {"added": 1, "removed": 1}
        }]
    });
    for expected_missing in [true, false] {
        if !expected_missing {
            item["changes"][0]["diff"] = json!("");
        }
        let patches = super::steps::read_patches(&item.to_string());
        let [patch] = patches.as_slice() else {
            panic!("expected the move to be preserved");
        };
        assert!(
            matches!(&patch.change, ticketd_core::ChatPatch::Renamed { to, .. } if to == "new.ts")
        );
        let (views, incomplete) =
            ticketd_core::recorded_diffs("new.ts", std::slice::from_ref(&patch.change));
        assert_eq!(incomplete, expected_missing);
        assert_eq!(views.is_empty(), expected_missing);
    }
}

#[test]
fn a_completed_codex_edit_retains_its_patch_beyond_the_step_detail_budget() {
    let patch = format!(
        "@@ -1 +1 @@\n-before\n+{}\n\\ No newline at end of file\n",
        "x".repeat(20_000)
    );
    let item = |status| {
        json!({"turnId": "turn_1", "item": {
            "type": "fileChange", "id": "patch", "status": status,
            "changes": [{"path": "/work/edit.txt", "kind": {"type": "update"}, "diff": patch}],
        }})
    };
    let mut session = Session::default();
    session.notification("item/started", &item("inProgress"));
    let events = session.notification("item/completed", &item("completed"));
    let detail = events
        .iter()
        .find_map(|event| match event {
            EventKind::ToolUpdated {
                status: crate::ToolStatus::Succeeded,
                detail,
                ..
            } => detail.as_ref(),
            _ => None,
        })
        .expect("completed Step");
    let evidence = super::steps::read_patches(detail.payload());
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].change, ticketd_core::ChatPatch::Unified(patch));
}

#[test]
fn a_legacy_patch_reports_omissions_only_when_the_saved_inventory_is_partial() {
    use crate::{FileTargets, LineCounts, OmittedFiles, StepAction, ToolEvidence, read_tool_steps};
    use ticketd_core::ChatToolState;

    let input = r#"{"type":"fileChange","changes":[
        {"path":"/work/a, b.txt","kind":{"type":"update"},"ticketd_lines":{"added":2,"removed":1}}
    ]}"#;
    for (name, expected) in [
        ("Edit /work/a, b.txt", None),
        (
            "Edit /work/a, b.txt, /work/c.txt",
            Some(OmittedFiles::Unknown),
        ),
    ] {
        let steps = read_tool_steps(
            "codex",
            ToolEvidence {
                name,
                input,
                output: None,
                state: ChatToolState::Completed,
                working_directory: "/work",
            },
        );
        let [step] = steps.as_slice() else {
            panic!("expected a single edit step");
        };
        assert_eq!(step.omitted_files, expected);
        assert_eq!(
            step.action,
            StepAction::Edit {
                targets: FileTargets::Paths(vec!["/work/a, b.txt".to_owned()]),
                counts: LineCounts {
                    added: Some(2),
                    removed: Some(1)
                },
            }
        );
    }
}

fn options() -> Options {
    Options {
        client_version: "0.0.0-test".to_owned(),
        // Only the settings fixture plays the list requests.
        list_settings: false,
        reconcile_terminals: false,
        ..Options::default()
    }
}

fn open_request(session: SessionStart) -> OpenRequest {
    OpenRequest {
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
    }
}

async fn open_with(fixture: &str, session: SessionStart) -> (Peer, Result<OpenedRuntime, Problem>) {
    let (mut peer, io) = pipes();
    peer.load(fixture);
    let request = open_request(session);
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    (peer, opened)
}

/// A new thread, with the handshake events already consumed.
async fn open() -> (Peer, Arc<dyn HarnessRuntime>, EventStream) {
    let (peer, opened) = open_with(fixture!("handshake"), SessionStart::New).await;
    let mut opened = opened.expect("the handshake succeeds");
    assert_eq!(
        seen(&mut opened.events).await,
        ["session thr_1", SETTINGS, "notice EffectiveSettings"]
    );
    (peer, opened.runtime, opened.events)
}

#[tokio::test(start_paused = true)]
async fn a_codex_child_requires_a_current_explicit_direct_input_grant() {
    let (mut peer, runtime, mut events) = open().await;
    peer.send(concat!(
        r#"{"method":"turn/started","params":{"threadId":"child","turn":{"id":"child-turn"}}}"#,
        "\n"
    ))
    .await;
    assert!(
        drain(&mut events)
            .await
            .iter()
            .any(|event| matches!(event, EventKind::SubAgentStarted(_)))
    );

    let request = crate::SendSubAgentRequest {
        generation: GENERATION,
        sub_agent: crate::NativeSubAgentId::new("child"),
        submission: SubmissionId::new("test-input"),
        kind: SubmissionKind::Steer {
            expected_turn: NativeTurnId::new("child-turn"),
        },
        text: "Please check the result.".to_owned(),
    };
    for change in [
        r#"{"method":"thread/started","params":{"thread":{"id":"child","canAcceptDirectInput":false}}}"#,
        r#"{"method":"thread/started","params":{"thread":{"id":"child","canAcceptDirectInput":null}}}"#,
        r#"{"method":"thread/started","params":{"thread":{"id":"child"}}}"#,
        r#"{"method":"thread/status/changed","params":{"threadId":"child","status":{"type":"notLoaded"}}}"#,
        r#"{"method":"thread/closed","params":{"threadId":"child"}}"#,
    ] {
        peer.send(concat!(
            r#"{"method":"thread/started","params":{"thread":{"id":"child","canAcceptDirectInput":true}}}"#,
            "\n"
        )).await;
        assert!(drain(&mut events).await.iter().any(|event| matches!(
            event,
            EventKind::SubAgentDirectInput {
                available: true,
                ..
            }
        )));
        peer.send(&format!("{change}\n")).await;
        assert!(drain(&mut events).await.iter().any(|event| matches!(
            event,
            EventKind::SubAgentDirectInput {
                available: false,
                ..
            }
        )));
        assert_eq!(
            runtime.send_sub_agent(request.clone()).await,
            DispatchOutcome::NotSent(Refusal::Unsupported)
        );
    }
    assert!(
        peer.try_written()
            .await
            .expect("check the client pipe")
            .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn a_concurrent_parent_run_keeps_its_origin_and_does_not_release_a_direct_start() {
    let (mut peer, runtime, mut events) = open().await;
    peer.send(concat!(
        r#"{"method":"turn/started","params":{"threadId":"child","turn":{"id":"first","rootTurnId":"main"}}}"#, "\n",
        r#"{"method":"turn/completed","params":{"threadId":"child","turn":{"id":"first","status":"completed"}}}"#, "\n",
        r#"{"method":"thread/started","params":{"thread":{"id":"child","canAcceptDirectInput":true}}}"#, "\n",
    )).await;
    let _ = drain(&mut events).await;
    let request = crate::SendSubAgentRequest {
        generation: GENERATION,
        sub_agent: crate::NativeSubAgentId::new("child"),
        submission: SubmissionId::new("direct-start"),
        kind: SubmissionKind::StartTurn,
        text: "Please check the result.".to_owned(),
    };
    let written = {
        let runtime = runtime.clone();
        let request = request.clone();
        tokio::spawn(async move { runtime.send_sub_agent(request).await })
    };
    let frame = peer.try_written().await.unwrap().expect("the start frame");
    assert_eq!(frame["method"], "turn/start");
    assert_eq!(frame["params"]["threadId"], "child");
    peer.send(concat!(
        r#"{"method":"turn/started","params":{"threadId":"child","turn":{"id":"from-parent","rootTurnId":"parent-root"}}}"#,
        "\n",
    )).await;
    assert!(drain(&mut events).await.iter().any(|event| matches!(event,
        EventKind::SubAgentStarted(start) if !start.started_by_person
            && start.run.as_deref() == Some("from-parent"))));
    assert_eq!(
        runtime
            .send_sub_agent(crate::SendSubAgentRequest {
                submission: SubmissionId::new("second-input"),
                kind: SubmissionKind::Steer {
                    expected_turn: NativeTurnId::new("from-parent")
                },
                ..request.clone()
            })
            .await,
        DispatchOutcome::NotSent(Refusal::StartUnconfirmed)
    );
    let reply = |id: &Value, turn: &str| {
        format!(
            "{}\n",
            json!({
                "id": id,
                "result": {"turn": {"id": turn, "rootTurnId": "parent-root", "status": "inProgress"}}
            })
        )
    };
    peer.send(&reply(&frame["id"], "from-parent")).await;
    assert_eq!(
        written.await.unwrap(),
        DispatchOutcome::Acknowledged {
            turn: NativeTurnId::new("from-parent")
        }
    );
    assert!(
        !drain(&mut events)
            .await
            .iter()
            .any(|event| matches!(event, EventKind::SubAgentStarted(_)))
    );

    // The reply can be the first frame describing a run started by the parent.
    peer.send(concat!(
        r#"{"method":"turn/completed","params":{"threadId":"child","turn":{"id":"from-parent","status":"completed"}}}"#,
        "\n",
    )).await;
    let _ = drain(&mut events).await;
    let following = tokio::spawn(async move {
        runtime
            .send_sub_agent(crate::SendSubAgentRequest {
                submission: SubmissionId::new("following"),
                ..request
            })
            .await
    });
    let frame = peer
        .try_written()
        .await
        .unwrap()
        .expect("the following start frame");
    peer.send(&reply(&frame["id"], "from-parent-again")).await;
    assert_eq!(
        following.await.unwrap(),
        DispatchOutcome::Acknowledged {
            turn: NativeTurnId::new("from-parent-again")
        }
    );
    assert!(drain(&mut events).await.iter().any(|event| matches!(event,
        EventKind::SubAgentStarted(start) if !start.started_by_person
            && start.run.as_deref() == Some("from-parent-again")
            && start.native["root_turn"] == "parent-root")));
}

#[tokio::test(start_paused = true)]
async fn a_direct_run_that_ended_during_another_run_is_recorded_once_in_any_arrival_order() {
    const END: &str = r#"{"method":"turn/completed","params":{"threadId":"child","turn":{"id":"person-run","status":"completed","rootTurnId":"person-run"}}}"#;
    const ECHO: &str = r#"{"method":"item/completed","params":{"threadId":"child","turnId":"person-run","item":{"id":"echo","type":"userMessage","clientId":"direct-start"}}}"#;
    const STARTED: &str = r#"{"method":"turn/started","params":{"threadId":"child","turn":{"id":"person-run","rootTurnId":"person-run"}}}"#;
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [2, 0, 1],
        [1, 0, 2],
        [2, 1, 0],
        [1, 2, 0],
    ] {
        let (mut peer, runtime, mut events) = open().await;
        peer.send(concat!(
            r#"{"method":"turn/started","params":{"threadId":"child","turn":{"id":"first","rootTurnId":"main"}}}"#, "
",
            r#"{"method":"turn/completed","params":{"threadId":"child","turn":{"id":"first","status":"completed"}}}"#, "
",
            r#"{"method":"thread/started","params":{"thread":{"id":"child","canAcceptDirectInput":true}}}"#, "
",
        )).await;
        let _ = drain(&mut events).await;
        let request = crate::SendSubAgentRequest {
            generation: GENERATION,
            sub_agent: crate::NativeSubAgentId::new("child"),
            submission: SubmissionId::new("direct-start"),
            kind: SubmissionKind::StartTurn,
            text: "Check again".to_owned(),
        };
        let sending = runtime.clone();
        let sent = tokio::spawn(async move { sending.send_sub_agent(request).await });
        let start = peer.try_written().await.unwrap().expect("the start frame");
        assert_eq!(start["method"], "turn/start");
        peer.send(concat!(
            r#"{"method":"turn/started","params":{"threadId":"child","turn":{"id":"parent-run","rootTurnId":"main"}}}"#, "
",
            r#"{"id":90,"method":"item/commandExecution/requestApproval","params":{"threadId":"child","turnId":"parent-run","itemId":"exec","command":"ls"}}"#, "
",
            r#"{"method":"turn/completed","params":{"threadId":"child","turn":{"id":"stale","status":"completed"}}}"#, "
",
        )).await;
        let during = drain(&mut events).await;
        assert!(during.iter().any(|event| matches!(
            event, EventKind::InteractionRequested(request) if request.request.0 == "90"
                && request.owner.as_ref().is_some_and(|owner| owner.0 == "child")
        )));
        assert!(!during.iter().any(|event| matches!(
            event,
            EventKind::InteractionResolved { .. }
                | EventKind::SubAgentEnded { .. }
                | EventKind::SubAgentInputEnded { .. }
        )));
        let reply = json!({
            "id": start["id"],
            "result": {"turn": {"id": "person-run", "rootTurnId": "person-run", "status": "inProgress"}}
        }).to_string();
        peer.send(&format!("{STARTED}\n")).await;
        let frames = [END, &reply, ECHO];
        for frame in order {
            peer.send(&format!("{}\n", frames[frame])).await;
        }
        assert_eq!(
            sent.await.unwrap(),
            DispatchOutcome::Acknowledged {
                turn: NativeTurnId::new("person-run"),
            }
        );
        peer.send(&format!("{STARTED}\n{END}\n{ECHO}\n")).await;
        let after = drain(&mut events).await;
        let ended: Vec<_> = after
            .iter()
            .filter_map(|event| match event {
                EventKind::SubAgentInputEnded {
                    submission,
                    run,
                    outcome,
                    ..
                } => Some((submission.0.as_str(), run.0.as_str(), *outcome)),
                _ => None,
            })
            .collect();
        assert_eq!(
            ended,
            [(
                "direct-start",
                "person-run",
                crate::SubAgentOutcome::Completed
            )],
            "{order:?}"
        );
        assert!(
            !after.iter().any(|event| matches!(
                event,
                EventKind::SubAgentStarted(_) | EventKind::InteractionResolved { .. }
            )),
            "{order:?}"
        );
        assert_eq!(
            runtime
                .respond(approve("90", ApprovalDecision::Allow))
                .await,
            RespondOutcome::Sent
        );
        let answered = peer
            .try_written()
            .await
            .unwrap()
            .expect("the approval answer");
        assert_eq!(
            answered,
            json!({"id": 90, "result": {"decision": "accept"}})
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_conflicting_child_start_and_end_leave_the_live_turns_approval_answerable() {
    let (mut peer, runtime, mut events) = open().await;
    let started = |turn: &str| json!({"method":"turn/started","params":{"threadId":"child","turn":{"id":turn}}});
    let ended = |turn: &str| json!({"method":"turn/completed","params":{"threadId":"child","turn":{"id":turn,"status":"completed"}}});
    let approval = json!({
        "id": 90,
        "method": "item/commandExecution/requestApproval",
        "params": {"threadId": "child", "turnId": "live", "itemId": "exec", "command": "ls"}
    });
    peer.send(&format!("{}\n{approval}\n", started("live")))
        .await;
    assert!(drain(&mut events).await.iter().any(|event| matches!(
        event, EventKind::InteractionRequested(request) if request.request.0 == "90"
    )));

    let other_approval = json!({
        "id": 91,
        "method": "item/commandExecution/requestApproval",
        "params": {"threadId": "child", "turnId": "overlap", "itemId": "other", "command": "pwd"}
    });
    peer.send(&format!(
        "{}\n{other_approval}\n{}\n",
        started("overlap"),
        ended("overlap")
    ))
    .await;
    let overlap = drain(&mut events).await;
    let rejected = peer
        .try_written()
        .await
        .unwrap()
        .expect("the overlapping request was rejected");
    assert_eq!(rejected["id"], 91);
    assert!(rejected["error"].is_object());
    assert_eq!(
        runtime
            .respond(approve("90", ApprovalDecision::Allow))
            .await,
        RespondOutcome::Sent
    );
    assert_eq!(
        peer.try_written().await.unwrap(),
        Some(json!({"id": 90, "result": {"decision": "accept"}}))
    );
    assert!(overlap.is_empty(), "{overlap:?}");

    // A subsequent run announced early becomes current when the earlier turn ends.
    peer.send(&format!("{}\n", started("next"))).await;
    assert!(drain(&mut events).await.is_empty());
    peer.send(&format!("{}\n{}\n", ended("live"), started("overlap")))
        .await;
    let later = drain(&mut events).await;
    assert!(
        matches!(later.as_slice(), [
        EventKind::SubAgentEnded { run: Some(ended), .. },
        EventKind::SubAgentStarted(next),
    ] if ended == "live" && next.run.as_deref() == Some("next")),
        "{later:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_stale_terminal_direct_reply_cannot_claim_a_new_start_reservation() {
    let (mut peer, runtime, mut events) = open().await;
    peer.send(concat!(
        r#"{"method":"turn/started","params":{"threadId":"child","turn":{"id":"first"}}}"#, "
",
        r#"{"method":"turn/completed","params":{"threadId":"child","turn":{"id":"first","status":"completed"}}}"#, "
",
        r#"{"method":"thread/started","params":{"thread":{"id":"child","canAcceptDirectInput":true}}}"#, "
",
    )).await;
    let _ = drain(&mut events).await;
    let request = crate::SendSubAgentRequest {
        generation: GENERATION,
        sub_agent: crate::NativeSubAgentId::new("child"),
        submission: SubmissionId::new("old"),
        kind: SubmissionKind::StartTurn,
        text: "Check again".to_owned(),
    };
    let sender = runtime.clone();
    let old = request.clone();
    let sent_old = tokio::spawn(async move { sender.send_sub_agent(old).await });
    let old = peer.try_written().await.unwrap().expect("the old request");
    peer.send(concat!(
        r#"{"method":"thread/closed","params":{"threadId":"child"}}"#, "
",
        r#"{"method":"thread/started","params":{"thread":{"id":"child","canAcceptDirectInput":true}}}"#, "
",
    )).await;
    let _ = drain(&mut events).await;

    let sent_new = tokio::spawn(async move {
        runtime
            .send_sub_agent(crate::SendSubAgentRequest {
                submission: SubmissionId::new("new"),
                ..request
            })
            .await
    });
    let new = peer.try_written().await.unwrap().expect("the new request");
    let old_reply = json!({
        "id": old["id"],
        "result": {"turn": {"id": "old-run", "rootTurnId": "old-run", "status": "completed"}}
    });
    peer.send(&format!("{old_reply}\n")).await;
    assert!(matches!(
        sent_old.await.unwrap(),
        DispatchOutcome::Acknowledged { .. }
    ));
    let kinds = drain(&mut events).await;
    assert!(kinds.iter().any(|event| matches!(event,
        EventKind::SubAgentInputEnded { submission, run, .. }
            if submission.0 == "old" && run.0 == "old-run"
    )));
    assert!(!kinds.iter().any(|event| matches!(
        event,
        EventKind::SubAgentStarted(_) | EventKind::SubAgentEnded { .. }
    )));

    let new_reply = json!({
        "id": new["id"],
        "result": {"turn": {"id": "new-run", "rootTurnId": "new-run", "status": "inProgress"}}
    });
    peer.send(&format!("{new_reply}\n")).await;
    assert!(matches!(
        sent_new.await.unwrap(),
        DispatchOutcome::Acknowledged { .. }
    ));
    assert!(drain(&mut events).await.iter().any(|event| matches!(event,
        EventKind::SubAgentStarted(start)
            if start.started_by_person && start.run.as_deref() == Some("new-run")
    )));
}

/// Runs everything until idle, then returns the events so far in short form.
async fn seen(events: &mut EventStream) -> Vec<String> {
    drain(events).await.iter().map(brief).collect()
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

#[tokio::test(start_paused = true)]
async fn a_screenshot_is_native_visual_input_with_or_without_text() {
    let url = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
    let image =
        ticketd_core::ChatAttachmentContent::from_image_data_url("Screenshot.png", url).unwrap();
    for (text, expected) in [
        ("", json!([{"type": "image", "url": url}])),
        (
            "Which color?",
            json!([
                {"type": "text", "text": "Which color?", "text_elements": []},
                {"type": "image", "url": url},
            ]),
        ),
    ] {
        let (mut peer, runtime, _events) = open().await;
        let submission = Submission {
            context: Vec::new(),
            attachments: vec![image.clone()],
            ..start_turn("sub-1", text)
        };
        let (outcome, ()) = tokio::join!(runtime.submit(submission), async {
            let written = peer.written().await;
            assert_eq!(written["method"], "turn/start");
            assert_eq!(written["params"]["input"], expected);
        });
        assert_eq!(outcome, DispatchOutcome::Written);
    }
}

#[tokio::test(start_paused = true)]
async fn a_local_file_reaches_codex_as_a_readable_copy_of_the_snapshot() {
    let source = tempfile::tempdir().unwrap();
    let path = source.path().join("details.txt");
    std::fs::write(&path, b"original bytes\r\n").unwrap();
    let file = ticketd_core::ChatAttachmentContent::from_data_url(
        "details.txt",
        "data:text/plain;base64,b3JpZ2luYWwgYnl0ZXMNCg==",
        100,
    )
    .unwrap();
    std::fs::write(&path, b"changed after capture").unwrap();

    for text in ["", "What does details.txt say?"] {
        let (mut peer, runtime, _events) = open().await;
        let submission = Submission {
            context: Vec::new(),
            attachments: vec![file.clone()],
            ..start_turn("sub-1", text)
        };
        let (outcome, written) = tokio::join!(runtime.submit(submission), peer.written());
        assert_eq!(outcome, DispatchOutcome::Written);
        assert_eq!(written["method"], "turn/start");
        assert!(written["params"]["sandboxPolicy"].is_null());
        let input = written["params"]["input"].as_array().unwrap();
        if !text.is_empty() {
            assert_eq!(input[0]["text"], text);
        }
        assert_eq!(input.len(), 1 + usize::from(!text.is_empty()));
        let reference = input.last().unwrap();
        assert_eq!(reference["type"], "text");
        let reference: Value = serde_json::from_str(
            reference["text"]
                .as_str()
                .unwrap()
                .strip_prefix("Read this Chat attachment snapshot: ")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(reference["name"], "details.txt");
        let staged = Path::new(reference["path"].as_str().unwrap());
        assert_ne!(staged, path);
        assert!(staged.is_absolute());
        // The runtime returned from submission; the harness can still open it.
        assert_eq!(std::fs::read(staged).unwrap(), b"original bytes\r\n");
        let (closed, ()) = tokio::join!(runtime.close(), async {
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        });
        assert!(matches!(closed, CloseOutcome::Confirmed { .. }));
        assert!(!staged.exists());
    }
}

fn steer(id: &str, expected_turn: &str, text: &str) -> Submission {
    Submission {
        kind: SubmissionKind::Steer {
            expected_turn: turn(expected_turn),
        },
        ..start_turn(id, text)
    }
}

fn turn(id: &str) -> NativeTurnId {
    NativeTurnId::new(id)
}

#[tokio::test(start_paused = true)]
async fn a_steer_carries_text_native_images_and_readable_file_snapshots_in_order() {
    let (mut peer, runtime, _events) = open().await;
    peer.load(fixture!("steer"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Start")).await;
    let url = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
    let image =
        ticketd_core::ChatAttachmentContent::from_image_data_url("Screenshot.png", url).unwrap();
    let file = ticketd_core::ChatAttachmentContent::from_data_url(
        "details.txt",
        "data:text/plain;base64,c2F2ZWQgYnl0ZXM=",
        100,
    )
    .unwrap();
    let submission = Submission {
        context: Vec::new(),
        attachments: vec![file, image],
        ..steer("sub-2", "turn_1", "Read both")
    };
    let sending = runtime.submit(submission);
    tokio::pin!(sending);
    let written = tokio::select! {
        outcome = &mut sending => panic!("steer finished before writing: {outcome:?}"),
        written = peer.written() => written,
    };
    let reply = json!({"id": written["id"], "result": {"turnId": "turn_1"}});
    peer.send(&format!("{reply}\n")).await;
    let outcome = sending.await;
    assert_eq!(
        outcome,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );
    assert_eq!(written["method"], "turn/steer");
    assert_eq!(written["params"]["expectedTurnId"], "turn_1");
    let input = written["params"]["input"].as_array().unwrap();
    assert_eq!(input.len(), 3);
    assert_eq!(input[0]["text"], "Read both");
    assert_eq!(input[2], json!({"type": "image", "url": url}));
    let reference: Value = serde_json::from_str(
        input[1]["text"]
            .as_str()
            .unwrap()
            .strip_prefix("Read this Chat attachment snapshot: ")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(reference["name"], "details.txt");
    assert_eq!(
        std::fs::read(reference["path"].as_str().unwrap()).unwrap(),
        b"saved bytes"
    );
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

fn turn_mismatch<T: From<Refusal>>(active: &str) -> T {
    T::from(Refusal::TurnMismatch {
        active: Some(turn(active)),
    })
}

impl From<Refusal> for DispatchOutcome {
    fn from(refusal: Refusal) -> Self {
        Self::NotSent(refusal)
    }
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
async fn a_turn_keeps_provider_order_while_its_start_reply_is_outstanding() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("turn_ordering"));

    let outcome = submit(&mut peer, &runtime, start_turn("sub-1", "List the files")).await;

    // The reply arrived last; everything before it was already reported in order.
    assert_eq!(
        outcome,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );
    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started turn_1",
            "evidence sub-1 Processing { turn: NativeTurnId(\"turn_1\") }",
            "delta item_1 \"Looking\"",
            "tool item_2 \"ls\" Running None",
            "approval 0 \"ls\" Some(\"Needs approval\") [Allow, AllowForSession, Deny]",
        ]
    );

    let (sent, ()) = tokio::join!(
        runtime.respond(approve("0", ApprovalDecision::Allow)),
        peer.play()
    );

    // Answering is not completion: the tool result and the turn end arrive separately.
    assert_eq!(sent, RespondOutcome::Sent);
    assert_eq!(
        seen(&mut events).await,
        [
            "resolved 0 Answered",
            "tool item_2 \"ls\" Running Some(\"README.md\\n\")",
            "tool item_2 \"ls\" Succeeded Some(\"README.md\\n\")",
            "message item_1 \"Looking. One file: README.md\"",
            "turn-ended turn_1 Completed [\"sub-1\"]",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_codex_burst_preserves_turn_completion_when_event_delivery_lags() {
    assert_burst_completes(crate::EVENT_BUFFER).await;
    assert_burst_completes(crate::EVENT_BUFFER + 1).await;
}

async fn assert_burst_completes(delta_count: usize) {
    let (peer, runtime, events) = open().await;
    let mut server = AppServer {
        peer,
        runtime,
        events,
        next_request: 3,
        steer_request: 0,
    };
    assert!(matches!(
        server.start_turn("sub-1").await,
        DispatchOutcome::Acknowledged { .. }
    ));
    drain(&mut server.events).await;

    let delta = json!({
        "method": "item/agentMessage/delta",
        "params": {"threadId": "thr_1", "turnId": "turn_1", "itemId": "msg", "delta": "x"}
    });
    let burst = format!("{delta}\n").repeat(delta_count);
    server.peer.send(&burst).await;
    server.end_parent_turn("sub-1").await;
    server.peer.exit(0);
    // Let the reader handle the burst while the event consumer is paused.
    sleep(Duration::from_millis(1)).await;

    let mut deltas = 0;
    while let Some(event) = server.events.recv().await {
        match event.kind {
            EventKind::TextDelta { .. } => deltas += 1,
            EventKind::TurnEnded { outcome, .. } => {
                assert_eq!(outcome, TurnOutcome::Completed);
                assert_eq!(deltas, delta_count);
                return;
            }
            EventKind::RuntimeLost {
                exit_code,
                diagnostics,
            } => panic!(
                "runtime lost before turn completion after {delta_count} deltas (exit code {exit_code:?}): {diagnostics}"
            ),
            _ => {}
        }
    }
    panic!("the harness event stream closed before turn completion");
}

#[tokio::test(start_paused = true)]
async fn a_late_reply_reconciles_as_evidence_and_nothing_is_resent() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("late_reply"));

    let outcome = submit(&mut peer, &runtime, start_turn("sub-1", "Hello")).await;

    assert_eq!(outcome, DispatchOutcome::Written);
    assert_eq!(
        runtime.submit(start_turn("sub-1b", "Hello again")).await,
        DispatchOutcome::NotSent(Refusal::StartUnconfirmed)
    );
    peer.assert_nothing_written().await;
    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        [
            "evidence sub-1 Acknowledged { turn: NativeTurnId(\"turn_1\") }",
            "unknown reply to an unknown request",
        ]
    );

    // The late reply made the turn known: a new turn is refused, interruption works.
    let second = runtime.submit(start_turn("sub-1b", "Hello again")).await;
    assert_eq!(second, turn_mismatch("turn_1"));
    let (interrupted, ()) = tokio::join!(runtime.interrupt(interrupt("turn_1")), peer.play());
    assert_eq!(interrupted, InterruptOutcome::Acknowledged);
    assert_eq!(
        seen(&mut events).await,
        ["turn-ended turn_1 Interrupted [\"sub-1\"]"]
    );
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn a_late_start_rejection_allows_another_turn() {
    let mut peer = provider().await;
    assert_eq!(
        peer.submit_unanswered("sub-1").await,
        DispatchOutcome::Written
    );

    peer.refuse_late("sub-1").await;
    assert_eq!(
        seen(peer.events()).await,
        ["evidence sub-1 Rejected { reason: \"server is shutting down (code -32600)\" }"]
    );
    peer.assert_nothing_else_written().await;
    assert_eq!(
        peer.start_turn("sub-2").await,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );
}

#[tokio::test(start_paused = true)]
async fn a_correlated_turn_can_finish_before_its_start_reply() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("late_start_after_completion"));
    assert_eq!(
        submit(&mut peer, &runtime, start_turn("sub-1", "First")).await,
        DispatchOutcome::Written,
    );

    peer.play().await;
    assert_eq!(seen(&mut events).await, ["turn-ended older Completed []"]);
    assert_eq!(
        runtime.submit(start_turn("sub-2", "Second")).await,
        DispatchOutcome::NotSent(Refusal::StartUnconfirmed),
    );
    peer.assert_nothing_written().await;

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        ["evidence sub-1 Processing { turn: NativeTurnId(\"turn_1\") }"],
    );
    assert_eq!(
        runtime.submit(start_turn("sub-2", "Second")).await,
        turn_mismatch("turn_1"),
    );

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        ["turn-ended turn_1 Completed [\"sub-1\"]"],
    );
    assert_eq!(
        submit(&mut peer, &runtime, start_turn("sub-2", "Second")).await,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_2")
        },
    );

    peer.play().await;
    assert_eq!(
        seen(&mut events).await,
        ["evidence sub-1 Acknowledged { turn: NativeTurnId(\"turn_1\") }"],
    );
    assert_eq!(
        runtime.submit(start_turn("sub-3", "Third")).await,
        turn_mismatch("turn_2"),
    );
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn unknown_traffic_is_reported_and_unknown_requests_are_never_approved() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("unknown_traffic"));

    peer.play().await;
    peer.send("this is not json\n").await;

    assert_eq!(
        seen(&mut events).await,
        [
            "unknown thread/futureThing/updated",
            "unknown item/tool/call",
            "unknown mcpServer/elicitation/request",
            "unknown future/approval/request",
            "unknown item/holoDeck",
            "unknown turn/completed",
            // Another thread's turn is a sub-agent's, not unknown traffic and not the Chat's turn.
            "sub-agent-started thr_other run Some(\"turn_x\") parent None tool None background true {\"root_turn\":null}",
            "unknown a line that is not JSON-RPC",
        ]
    );
    // The refused requests were answered by the adapter and are not live.
    let late = runtime
        .respond(approve("srv-7", ApprovalDecision::Allow))
        .await;
    assert_eq!(late, RespondOutcome::NotSent(Refusal::UnknownRequest));
    // Neither the unknown turn status nor another thread's turn became the active turn.
    let (outcome, ()) = tokio::join!(runtime.submit(start_turn("sub-1", "Hi")), async {
        let written = peer.written().await;
        assert_eq!(written["method"], "turn/start");
    });
    assert_eq!(outcome, DispatchOutcome::Written);
}

#[tokio::test(start_paused = true)]
async fn steering_checks_the_expected_turn_and_separates_refusal_from_acknowledgment() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("steer"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Start")).await;

    let stale = runtime.submit(steer("sub-2", "turn_0", "Too late")).await;
    let second_turn = runtime.submit(start_turn("sub-2", "Another")).await;
    let wrong_interrupt = runtime.interrupt(interrupt("turn_0")).await;

    assert_eq!(stale, turn_mismatch("turn_1"));
    assert_eq!(second_turn, turn_mismatch("turn_1"));
    assert_eq!(
        wrong_interrupt,
        InterruptOutcome::NotSent(Refusal::TurnMismatch {
            active: Some(turn("turn_1"))
        })
    );

    // The harness refuses the first steer and acknowledges the second.
    let ((refused, accepted), ()) = tokio::join!(
        async {
            let refused = runtime.submit(steer("sub-3", "turn_1", "Also check tests"));
            let refused = refused.await;
            let accepted = runtime.submit(steer("sub-4", "turn_1", "Also check docs"));
            (refused, accepted.await)
        },
        peer.play()
    );

    assert_eq!(
        refused,
        DispatchOutcome::Rejected {
            reason: "expected turn turn_0 but the active turn is turn_1 (code -32600)".to_owned()
        }
    );
    assert_eq!(
        accepted,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );
    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started turn_1",
            "turn-ended turn_1 Completed [\"sub-1\", \"sub-4\"]"
        ]
    );
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn a_withdrawn_or_answered_request_refuses_later_answers() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("approval_cancellation"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Change it")).await;
    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started turn_1",
            "approval 20 \"Write outside the workspace\" None [Allow, AllowForSession, Deny]",
            "resolved 20 Withdrawn",
            "question 21 q1 \"Which scope?\" [\"Small: Only this file\", \"Large: The whole folder\"]",
            "approval 22 \"Fetch the changelog\" None [Allow, AllowForSession, Deny]",
        ]
    );
    let small = InteractionAnswer::Answers(vec![QuestionAnswer {
        question_id: "q1".to_owned(),
        values: vec!["Small".to_owned()],
    }]);

    let withdrawn = runtime
        .respond(approve("20", ApprovalDecision::Allow))
        .await;
    let misfit = runtime
        .respond(approve("21", ApprovalDecision::Allow))
        .await;
    let (answered, ()) = tokio::join!(runtime.respond(answer("21", small.clone())), peer.play());
    let repeated = runtime.respond(answer("21", small)).await;

    assert_eq!(withdrawn, RespondOutcome::NotSent(Refusal::UnknownRequest));
    assert_eq!(misfit, RespondOutcome::NotSent(Refusal::Unsupported));
    assert_eq!(answered, RespondOutcome::Sent);
    assert_eq!(repeated, RespondOutcome::NotSent(Refusal::UnknownRequest));
    assert_eq!(seen(&mut events).await, ["resolved 21 Answered"]);

    // Interrupting ends the turn, which withdraws the approval still on screen.
    let (interrupted, ()) = tokio::join!(runtime.interrupt(interrupt("turn_1")), peer.play());
    let stale = runtime
        .respond(approve("22", ApprovalDecision::Allow))
        .await;

    assert_eq!(interrupted, InterruptOutcome::Acknowledged);
    assert_eq!(
        seen(&mut events).await,
        [
            "resolved 22 Withdrawn",
            "turn-ended turn_1 Interrupted [\"sub-1\"]"
        ]
    );
    assert_eq!(stale, RespondOutcome::NotSent(Refusal::UnknownRequest));
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn a_retrying_harness_keeps_the_turn_active_until_the_terminal_error() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("retry_then_failure"));
    submit(&mut peer, &runtime, start_turn("sub-1", "Go")).await;

    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started turn_1",
            "notice Retrying turn_1 \"Reconnecting... 1/5\""
        ]
    );
    let retry = runtime.submit(start_turn("sub-2", "Go")).await;
    assert_eq!(retry, turn_mismatch("turn_1"));

    peer.play().await;

    let ended = drain(&mut events).await;
    assert_eq!(
        brief(&ended[0]),
        "turn-ended turn_1 Failed(QuotaExhausted) [\"sub-1\"]"
    );
    let [
        EventKind::TurnEnded {
            outcome: TurnOutcome::Failed(problem),
            ..
        },
    ] = ended.as_slice()
    else {
        panic!("one terminal event, got {ended:?}");
    };
    assert_eq!(problem.message, "You've hit your usage limit.");
    // The reset time from the rate-limit snapshot travels with the problem.
    assert_eq!(problem.resets_at, Some(1_730_948_100));
    let detail = problem.detail.as_ref().map(|detail| detail.payload());
    assert!(detail.is_some_and(|payload| payload.contains("\"resetsAt\":1730948100")));
    peer.assert_nothing_written().await;
}

#[test]
fn a_usage_limit_carries_a_reset_time_only_when_the_provider_gave_one() {
    let resets_at = |limits: Option<Value>| {
        let mut session = Session::default();
        if let Some(limits) = limits {
            session.notification("account/rateLimits/updated", &json!({"rateLimits": limits}));
        }
        let failed = json!({"threadId": "thr_1", "turn": {
            "id": "turn_1",
            "status": "failed",
            "error": {"message": "limit", "codexErrorInfo": "usageLimitExceeded"},
        }});
        match session.notification("turn/completed", &failed).as_slice() {
            [
                EventKind::TurnEnded {
                    outcome: TurnOutcome::Failed(problem),
                    ..
                },
            ] => problem.resets_at,
            other => panic!("one failed turn, got {other:?}"),
        }
    };
    let window = |used: u64, resets: Value| json!({"usedPercent": used, "resetsAt": resets});

    assert_eq!(resets_at(None), None);
    // The limit lifts when the last exhausted window resets; others say nothing of it.
    let both =
        json!({"primary": window(100, json!(1_000)), "secondary": window(100, json!(2_000))});
    assert_eq!(resets_at(Some(both)), Some(2_000));
    let one = json!({"primary": window(100, json!(1_000)), "secondary": window(40, json!(2_000))});
    assert_eq!(resets_at(Some(one)), Some(1_000));
    let none = json!({"primary": window(40, json!(1_000))});
    assert_eq!(resets_at(Some(none)), None);
    // Not a time: text, a negative number, a year past 9999.
    for bad in [json!("soon"), json!(-5), json!(9_999_999_999_999_999_i64)] {
        assert_eq!(resets_at(Some(json!({"primary": window(100, bad)}))), None);
    }
    // Milliseconds are read as the same moment in seconds.
    let millis = json!({"primary": window(100, json!(1_730_948_100_000_i64))});
    assert_eq!(resets_at(Some(millis)), Some(1_730_948_100));
}

#[test]
fn an_unavailable_model_or_mcp_server_is_reported_as_a_capability_not_a_warning() {
    let mut session = Session::default();
    let rerouted = session.notification("model/rerouted", &json!({"turnId": "turn_1"}));
    let failed = json!({"name": "github", "status": "failed", "error": "exited with 1"});
    let failed = session.notification("mcpServer/startupStatus/updated", &failed);
    let ready = json!({"name": "github", "status": "ready"});
    let ready = session.notification("mcpServer/startupStatus/updated", &ready);

    let kinds = |events: &[EventKind]| -> Vec<String> { events.iter().map(brief).collect() };
    assert_eq!(
        kinds(&rerouted),
        [
            "settings",
            "notice CapabilityUnavailable turn_1 \"Codex rerouted this turn to a different model\""
        ]
    );
    let [
        EventKind::Notice {
            kind: NoticeKind::CapabilityUnavailable,
            message,
            ..
        },
    ] = failed.as_slice()
    else {
        panic!("one capability notice, got {failed:?}");
    };
    assert_eq!(
        message,
        "Codex could not start the MCP server github: exited with 1. Work that does not need it continues; MCP servers are set up in Codex's own MCP settings."
    );
    assert!(ready.is_empty(), "{ready:?}");
}

#[test]
fn terminal_errors_keep_their_provider_meaning() {
    let kind_of = |info: Value| {
        let failed = json!({"threadId": "thr_1", "turn": {
            "id": "turn_1",
            "status": "failed",
            "error": {"message": "failed", "codexErrorInfo": info},
        }});
        match Session::default()
            .notification("turn/completed", &failed)
            .pop()
        {
            Some(EventKind::TurnEnded {
                outcome: TurnOutcome::Failed(problem),
                ..
            }) => problem.kind,
            other => panic!("expected a failed turn, got {other:?}"),
        }
    };

    assert_eq!(kind_of(json!("unauthorized")), ProblemKind::LoginRequired);
    assert_eq!(
        kind_of(json!("sandboxError")),
        ProblemKind::PermissionUnavailable
    );
    assert_eq!(
        kind_of(json!("usageLimitExceeded")),
        ProblemKind::QuotaExhausted
    );
    assert_eq!(kind_of(json!("contextWindowExceeded")), ProblemKind::Other);
    assert_eq!(
        kind_of(json!({"httpConnectionFailed": {"httpStatusCode": 503}})),
        ProblemKind::Other
    );
}

#[tokio::test(start_paused = true)]
async fn closing_ends_the_stream_without_reporting_a_loss() {
    let (mut peer, runtime, mut events) = open().await;

    let (closed, ()) = tokio::join!(runtime.close(), async {
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(closed, CloseOutcome::Confirmed { exit_code: Some(0) });
    assert_eq!(events.recv().await, None);
    let after = runtime.submit(start_turn("sub-1", "Hello")).await;
    assert_eq!(after, DispatchOutcome::NotSent(Refusal::RuntimeClosed));
}

#[tokio::test(start_paused = true)]
async fn a_process_that_ignores_close_is_killed_and_reported_unconfirmed() {
    let (peer, runtime, _events) = open().await;

    let closed = runtime.close().await;

    assert!(matches!(closed, CloseOutcome::Unconfirmed { .. }));
    assert_eq!(*peer.exit.borrow(), Some(None));
}

#[tokio::test(start_paused = true)]
async fn resuming_reports_the_native_session_and_a_missing_one_as_unavailable_history() {
    let resume = |thread: &str| SessionStart::Resume(NativeSessionId::new(thread));

    let (_peer, opened) = open_with(fixture!("resume"), resume("thr_1")).await;
    let mut opened = opened.expect("the thread resumes");

    assert_eq!(
        seen(&mut opened.events).await,
        ["session thr_1", SETTINGS, "notice EffectiveSettings"]
    );

    let (mut peer, missing) = open_with(fixture!("resume_missing"), resume("thr_gone")).await;

    let problem = missing.expect_err("the thread is gone");
    assert_eq!(problem.kind, ProblemKind::NativeHistoryUnavailable);
    assert!(problem.message.contains("thread not found: thr_gone"));
    // The failed open let go of the process and never started a fresh thread.
    assert!(peer.stdin_closed().await);
}

#[tokio::test(start_paused = true)]
async fn the_effective_settings_notice_carries_what_codex_reported() {
    let (_peer, opened) = open_with(fixture!("handshake"), SessionStart::New).await;
    let mut events = opened.expect("the handshake succeeds").events;

    let handshake = drain(&mut events).await;

    let Some(EventKind::Notice {
        kind: NoticeKind::EffectiveSettings,
        message,
        detail: Some(detail),
        ..
    }) = handshake.last()
    else {
        panic!("a settings notice, got {handshake:?}");
    };
    assert_eq!(
        message,
        "Model gpt-test, approval policy on-request, sandbox workspaceWrite"
    );
    assert!(
        detail
            .payload()
            .contains("\"instructionSources\":[\"/work/chat-1/AGENTS.md\"]")
    );
}

#[tokio::test(start_paused = true)]
async fn the_login_probe_reads_the_account_kind_and_closes_the_process() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("login"));

    let (login, ()) = tokio::join!(probe_login(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(login, LoginState::SignedIn);
    let api_key = json!({"account": {"type": "apiKey"}, "requiresOpenaiAuth": true});
    let signed_out = json!({"account": null, "requiresOpenaiAuth": true});
    let other_provider = json!({"account": null, "requiresOpenaiAuth": false});
    assert_eq!(login_state(&api_key), LoginState::NonSubscription);
    assert_eq!(login_state(&signed_out), LoginState::SignedOut);
    assert_eq!(login_state(&other_provider), LoginState::Unknown);
}

#[tokio::test(start_paused = true)]
async fn a_codex_slow_to_start_is_not_checked_rather_than_checking_forever() {
    let (mut peer, io) = pipes();
    // Codex takes the request and never answers.
    peer.load(
        &fixture!("login")
            .lines()
            .take(2)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let slow = Options {
        rpc_timeout: Duration::from_secs(600),
        ..options()
    };

    let (login, ()) = tokio::join!(probe_login(io, slow), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(login, LoginState::Unknown);
}

#[tokio::test(start_paused = true)]
async fn the_usage_probe_returns_reported_windows_without_private_identity() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("usage"));
    let (usage, ()) = tokio::join!(super::runtime::probe_usage(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(usage.account.as_deref(), Some("user@example.com"));
    assert_eq!(usage.plan.as_deref(), Some("Plus"));
    let windows: Vec<_> = usage
        .windows
        .iter()
        .map(|window| (window.label.as_str(), window.used_percent, window.resets_at))
        .collect();
    assert_eq!(
        windows,
        [
            ("Session", 12.0, None),
            ("Weekly", 80.0, Some(1893456000)),
            ("Test Model weekly", 100.0, None),
        ]
    );
    assert!(
        !serde_json::to_string(&usage)
            .expect("usage JSON")
            .contains("private-account-id")
    );
}

#[tokio::test(start_paused = true)]
async fn a_usage_read_discards_windows_when_the_account_switches_or_signs_out() {
    for (second_account, user_id) in [
        (
            r#"{"type":"chatgpt","email":"other@example.com","planType":"plus"}"#,
            r#""other""#,
        ),
        ("null", "null"),
    ] {
        let (mut peer, io) = pipes();
        let mut script: Vec<_> = fixture!("usage").lines().collect();
        script.pop();
        let next = format!(
            r#"{{"server":{{"id":4,"result":{{"account":{second_account},"userId":{user_id},"requiresOpenaiAuth":true}}}}}}"#
        );
        script.push(&next);
        peer.load(&script.join("\n"));
        let (usage, ()) = tokio::join!(super::runtime::probe_usage(io, options()), async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        });
        assert!(usage.windows.is_empty());
        assert!(usage.read_at.is_none());
        if second_account == "null" {
            assert_eq!(usage.state, crate::UsageState::SignedOut);
            assert!(usage.account.is_none());
        } else {
            assert_eq!(usage.account.as_deref(), Some("other@example.com"));
        }
    }
}

fn named_protocol(script: &str) -> String {
    script.replacen(
        r#""params":{"clientInfo""#,
        r#""params":{"capabilities":{"experimentalApi":true},"clientInfo""#,
        1,
    )
}

#[test]
fn a_workspace_only_codex_subscription_has_no_handoff_identity() {
    let reply = serde_json::json!({
        "account": {"type": "chatgpt", "planType": "team"},
        "workspaceRouting": {"chatgptAccountId": "shared-workspace"},
        "requiresOpenaiAuth": true
    });
    assert_eq!(
        super::runtime::login_state(&reply),
        crate::LoginState::SignedIn
    );
    assert_eq!(super::usage::handover_identity(&reply), None);
}

async fn open_handoff_during_account_update(
    first_id: Option<&str>,
    reread: Option<(Option<&str>, bool)>,
) -> Result<OpenedRuntime, Problem> {
    use crate::handover::account::{OPENING_ACCOUNT, OpeningAccount};

    let account = |user_id: Option<&str>| {
        json!({
            "account": {"type": "chatgpt", "planType": "plus"},
            "userId": user_id,
            "requiresOpenaiAuth": true,
        })
    };
    let approved = super::usage::handover_identity(&account(Some("approved-user"))).unwrap();
    let handshake: Vec<_> = fixture!("handshake").lines().collect();
    let (mut peer, io) = pipes();
    peer.load(&handshake[..4].join("\n"));
    let update =
        r#"{"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus"}}"#;
    let request = open_request(SessionStart::New);
    let (opened, ()) = tokio::join!(
        OPENING_ACCOUNT.scope(
            Some(OpeningAccount::SystemCodex(approved)),
            open_over(io, &request, options())
        ),
        async {
            peer.play().await;
            let read = peer.written().await;
            assert_eq!(read["method"], "account/read");
            assert_eq!(read["params"]["refreshToken"], false);
            let reply = json!({"id": read["id"], "result": account(first_id)});
            peer.send(&format!("{update}\n{reply}\n")).await;

            let Some(read) = peer.try_written().await.unwrap() else {
                peer.exit(0);
                return;
            };
            let (second_id, second_update) =
                reread.expect("the adapter must stop without writing again");
            assert_eq!(read["method"], "account/read");
            assert_eq!(read["params"]["refreshToken"], false);
            if second_update {
                peer.send(&format!("{update}\n")).await;
            }
            let reply = json!({"id": read["id"], "result": account(second_id)});
            peer.send(&format!("{reply}\n")).await;

            let Some(open) = peer.try_written().await.unwrap() else {
                peer.exit(0);
                return;
            };
            assert_eq!(open["method"], "thread/start");
            let reply = handshake[5..]
                .join("\n")
                .replace(r#""id":2"#, &format!(r#""id":{}"#, open["id"]));
            peer.load(&reply);
            peer.play().await;
        }
    );
    opened
}

#[tokio::test(start_paused = true)]
async fn a_codex_handoff_can_open_when_a_startup_update_keeps_the_approved_account() {
    let opened = open_handoff_during_account_update(
        Some("approved-user"),
        Some((Some("approved-user"), false)),
    )
    .await;
    assert!(
        opened.is_ok(),
        "the approved Codex account can open a thread"
    );
}

#[tokio::test(start_paused = true)]
async fn a_codex_handoff_stays_held_if_a_startup_update_cannot_be_verified() {
    let approved = Some("approved-user");
    for (name, first_id, reread) in [
        ("first identity changed", Some("other-user"), None),
        ("first identity missing", None, None),
        (
            "second identity changed",
            approved,
            Some((Some("other-user"), false)),
        ),
        ("second identity missing", approved, Some((None, false))),
        ("second update arrived", approved, Some((approved, true))),
    ] {
        let Err(problem) = open_handoff_during_account_update(first_id, reread).await else {
            panic!("{name}: the destination must not open");
        };
        assert_eq!(
            problem.message,
            crate::handover::account::ACCOUNT_CHANGED,
            "{name}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_handoff_runtime_checks_the_approved_account_again_before_the_prompt() {
    let mut usage = fixture!("usage").lines().skip(4);
    let account_read = usage.next().unwrap();
    let account_a = usage.next().unwrap();
    let approved = serde_json::from_str::<serde_json::Value>(account_a).unwrap();
    let key = super::usage::handover_identity(&approved["server"]["result"]).unwrap();

    let lines: Vec<_> = fixture!("handshake").lines().collect();
    let handshake = format!(
        "{}\n{account_read}\n{account_a}\n{}",
        lines[..4].join("\n"),
        lines[4..].join("\n").replace(r#""id":2"#, r#""id":3"#),
    );
    use crate::handover::account::{OPENING_ACCOUNT, OpeningAccount};

    let (mut peer, opened) = OPENING_ACCOUNT
        .scope(
            Some(OpeningAccount::SystemCodex(key)),
            open_with(&handshake, SessionStart::New),
        )
        .await;
    let mut opened = opened.unwrap();
    let _ = seen(&mut opened.events).await;

    let account_b = account_a.replace("private-account-id", "another-account");
    let signed_out = r#"{"server":{"id":4,"result":{"account":null,"requiresOpenaiAuth":true}}}"#;
    let second_read = |reply: &str| {
        format!(
            "{}\n{}",
            account_read.replace(r#""id":2"#, r#""id":4"#),
            reply
        )
    };
    peer.load(&second_read(&account_b.replace(r#""id":2"#, r#""id":4"#)));
    let submission = Submission {
        submission: SubmissionId::new("handoff"),
        generation: GENERATION,
        kind: SubmissionKind::StartTurn,
        text: "Approved handoff message".into(),
        context: Vec::new(),
        attachments: Vec::new(),
    };
    let (outcome, ()) = tokio::join!(opened.runtime.submit(submission.clone()), peer.play());
    assert_eq!(
        outcome,
        DispatchOutcome::NotSent(Refusal::SystemCodexAccountChanged)
    );
    assert!(peer.try_written().await.unwrap().is_none());

    // A failed recheck never removes the approval for a later attempt.
    peer.load(&format!(
        "{}\n{}",
        account_read.replace(r#""id":2"#, r#""id":5"#),
        signed_out.replace(r#""id":4"#, r#""id":5"#)
    ));
    let (outcome, ()) = tokio::join!(opened.runtime.submit(submission.clone()), peer.play());
    assert_eq!(
        outcome,
        DispatchOutcome::NotSent(Refusal::SystemCodexAccountChanged)
    );
    assert!(peer.try_written().await.unwrap().is_none());

    // A startup reread does not relax the last check before writing the prompt.
    let update = r#"{"server":{"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus"}}}"#;
    peer.load(&format!(
        "{}\n{update}\n{}",
        account_read.replace(r#""id":2"#, r#""id":6"#),
        account_a.replace(r#""id":2"#, r#""id":6"#)
    ));
    let (outcome, ()) = tokio::join!(opened.runtime.submit(submission), peer.play());
    assert_eq!(
        outcome,
        DispatchOutcome::NotSent(Refusal::SystemCodexAccountChanged)
    );
    assert!(peer.try_written().await.unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn canceling_named_verification_closes_stdin_even_during_account_read() {
    for lines in [2, 5] {
        let (mut peer, io) = pipes();
        let script = fixture!("login")
            .lines()
            .take(lines)
            .collect::<Vec<_>>()
            .join("\n");
        peer.load(&named_protocol(&script));
        let (stop, mut cancel) = tokio::sync::oneshot::channel();
        let (result, ()) = tokio::join!(
            super::runtime::probe_account(io, options(), true, Some(&mut cancel)),
            async {
                peer.play().await;
                stop.send(()).unwrap();
                assert!(peer.stdin_closed().await);
                peer.exit(0);
            }
        );
        assert_eq!(result, Err(super::CodexSignIn::Canceled));
    }
}

#[tokio::test(start_paused = true)]
async fn cancel_after_identity_reply_still_wins_during_probe_shutdown() {
    let (mut peer, io) = pipes();
    let script = named_protocol(fixture!("usage"));
    peer.load(&script.lines().take(6).collect::<Vec<_>>().join("\n"));
    let (stop, mut cancel) = tokio::sync::oneshot::channel();
    let (result, ()) = tokio::join!(
        super::runtime::probe_account(io, options(), true, Some(&mut cancel)),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            stop.send(()).unwrap();
            peer.exit(0);
        }
    );
    assert_eq!(result, Err(super::CodexSignIn::Canceled));
}

#[tokio::test(start_paused = true)]
async fn named_verification_and_usage_request_the_same_workspace_as_chat() {
    let script = named_protocol(fixture!("usage")).replace(
        r#""userId":"private-account-id""#,
        r#""userId":"private-account-id","workspaceRouting":{"chatgptAccountId":"team"}"#,
    );
    let (mut peer, io) = pipes();
    peer.load(&script.lines().take(6).collect::<Vec<_>>().join("\n"));
    let (account, ()) = tokio::join!(
        super::runtime::probe_account(io, options(), true, None),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    let reply = account.unwrap().unwrap();
    let expected = super::runtime::account_identity(&reply).unwrap();
    let mut other = reply;
    other["workspaceRouting"]["chatgptAccountId"] = json!("other");
    assert_eq!(
        super::runtime::profile_login(&other, &expected),
        LoginState::SignedOut
    );
    let (mut peer, io) = pipes();
    peer.load(&script);
    let (usage, ()) = tokio::join!(
        super::runtime::probe_profile_usage(io, options(), &expected),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_ne!(usage.state, crate::UsageState::SignedOut);
    assert_eq!(usage.identity, Some(crate::device_usage_identity(expected)));
    assert!(!usage.windows.is_empty());
}

#[tokio::test(start_paused = true)]
async fn rejected_login_cleanup_never_signs_out_a_changed_account() {
    let (mut peer, io) = pipes();
    let script = named_protocol(fixture!("usage"));
    peer.load(&script.lines().take(6).collect::<Vec<_>>().join("\n"));
    let (cleared, ()) = tokio::join!(
        super::runtime::discard_rejected_login(io, options(), "previous-account"),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert!(!cleared);
}

#[tokio::test(start_paused = true)]
async fn named_usage_drops_a_different_identity_without_reading_its_limits() {
    let (mut peer, io) = pipes();
    let script = fixture!("usage")
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");
    peer.load(&named_protocol(&script));
    let (usage, ()) = tokio::join!(
        super::runtime::probe_profile_usage(io, options(), "different-profile-hash"),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_eq!(usage.state, crate::UsageState::SignedOut);
    assert!(usage.account.is_none());
    assert!(usage.windows.is_empty());
}
#[tokio::test(start_paused = true)]
async fn named_usage_clears_windows_when_the_second_account_read_loses_its_id() {
    let (mut peer, io) = pipes();
    let mut script: Vec<_> = fixture!("usage").lines().collect();
    *script.last_mut().unwrap() = r#"{"server":{"id":4,"result":{"account":{"type":"chatgpt","email":"user@example.com","planType":"plus","userId":"private-account-id"},"userId":null,"requiresOpenaiAuth":true}}}"#;
    peer.load(&named_protocol(&script.join("\n")));
    let expected = super::runtime::account_identity(&json!({
        "account": { "type": "chatgpt", "email": "same-user-after-a-rename@example.test" },
        "userId": "private-account-id"
    }))
    .unwrap();
    let (usage, ()) = tokio::join!(
        super::runtime::probe_profile_usage(io, options(), &expected),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_eq!(usage.state, crate::UsageState::IdentityUnknown);
    assert!(usage.windows.is_empty());
    assert!(usage.identity.is_none());
}

#[tokio::test(start_paused = true)]
async fn the_usage_probe_closes_if_codex_never_answers() {
    let (mut peer, io) = pipes();
    peer.load(
        &fixture!("usage")
            .lines()
            .take(7)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let (usage, ()) = tokio::join!(super::runtime::probe_usage(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });
    assert_eq!(usage.state, crate::UsageState::Unavailable);
    assert!(usage.windows.is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_options_probe_lists_every_page_of_models_with_their_efforts_and_closes() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("options"));

    let (options, ()) = tokio::join!(probe_options(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    let options = options.expect("Codex listed its options");
    let models: Vec<_> = options
        .models
        .iter()
        .map(|choice| {
            let efforts: Vec<_> = choice.efforts.iter().map(|e| e.id.as_str()).collect();
            (
                choice.model.label.as_str(),
                choice.model.is_default,
                efforts,
            )
        })
        .collect();
    // Hidden models are not choices.
    assert_eq!(
        models,
        [
            ("GPT A", true, vec!["low", "medium", "high"]),
            ("GPT B", false, vec!["high"]),
        ]
    );
    let default_effort = options.models[0].efforts.iter().find(|e| e.is_default);
    assert_eq!(default_effort.map(|e| e.id.as_str()), Some("medium"));
    // The person's own Codex settings, or Full access.
    let permission = options.permission.expect("the permission choices");
    assert_eq!(permission.current, None);
    assert_eq!(permission.unchangeable, None);
    let choices: Vec<_> = permission
        .options
        .iter()
        .map(|o| (o.id.as_str(), o.is_default, o.allowed))
        .collect();
    assert_eq!(choices, [("own", true, true), ("full-access", false, true)]);
}

#[tokio::test(start_paused = true)]
async fn the_skills_probe_lists_enabled_skills_for_the_chat_folder_and_closes() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("skills"));

    let (skills, ()) = tokio::join!(
        probe_skills(io, options(), Path::new("/work/chat-1")),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_eq!(
        skills.expect("Codex listed its skills"),
        [HarnessSkill {
            name: "check-logs".to_owned(),
            description: "Inspect logs".to_owned(),
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn a_new_session_sends_the_chosen_model_and_effort_with_its_first_turn() {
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
            model: Some("gpt-b".to_owned()),
            effort: Some("high".to_owned()),
            ..StartSettings::default()
        },
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    let runtime = opened.expect("the thread opens").runtime;

    let outcome = submit(&mut peer, &runtime, start_turn("sub-1", "Go")).await;

    assert_eq!(
        outcome,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );
}

fn permission_shown(events: &[EventKind]) -> Option<String> {
    events.iter().rev().find_map(|event| match event {
        EventKind::SettingsState(settings) => settings.permission.as_ref()?.current.clone(),
        _ => None,
    })
}

/// Full access goes out with every turn while it is chosen, and the turn after leaving
/// it gives the thread back the approval policy and sandbox it opened with, which are
/// recorded with the Chat for a later session.
#[tokio::test(start_paused = true)]
async fn full_access_goes_out_with_each_turn_and_leaving_it_restores_the_threads_own() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("full_access"));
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
            permission: Some("full-access".to_owned()),
            ..StartSettings::default()
        },
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    let mut opened = opened.expect("the thread opens");
    let events = drain(&mut opened.events).await;
    // The pick shows before the turn that carries it.
    assert_eq!(permission_shown(&events).as_deref(), Some("full-access"));
    let recorded = events.iter().find_map(|event| match event {
        EventKind::Notice {
            kind: NoticeKind::EffectiveSettings,
            detail: Some(detail),
            ..
        } => serde_json::from_str::<Value>(detail.payload()).ok(),
        _ => None,
    });
    let recorded = recorded.expect("the settings are recorded");
    assert_eq!(recorded["own"]["approvalPolicy"], json!("on-request"));
    // The Chat's choice, which a session opened for it again applies.
    assert_eq!(recorded["reopen_with"]["permission"], json!("full-access"));

    let runtime = opened.runtime;
    for (submission, text) in [("sub-1", "Go"), ("sub-2", "Go on")] {
        let outcome = submit(&mut peer, &runtime, start_turn(submission, text)).await;
        assert!(matches!(outcome, DispatchOutcome::Acknowledged { .. }));
        drain(&mut opened.events).await;
    }
    let change = crate::SettingChange {
        generation: GENERATION,
        setting: crate::SettingKey::Permission,
        value: "own".to_owned(),
    };
    assert_eq!(
        runtime.change_setting(change).await,
        crate::SettingOutcome::Applied
    );
    let file = ticketd_core::ChatAttachmentContent::from_data_url(
        "details.txt",
        "data:text/plain;base64,c2F2ZWQ=",
        100,
    )
    .unwrap();
    let (outcome, ()) = tokio::join!(
        runtime.submit(Submission {
            context: Vec::new(),
            attachments: vec![file],
            ..start_turn("sub-3", "Careful now")
        }),
        async {
            let written = peer.written().await;
            assert_eq!(written["method"], "turn/start");
            let params = &written["params"];
            assert_eq!(params["clientUserMessageId"], "sub-3");
            assert_eq!(params["approvalPolicy"], "on-request");
            assert_eq!(
                params["sandboxPolicy"],
                json!({"type":"workspaceWrite","writableRoots":[],"networkAccess":false,"excludeTmpdirEnvVar":false,"excludeSlashTmp":false})
            );
            assert_eq!(params["input"][0]["text"], "Careful now");
            assert!(
                params["input"][1]["text"]
                    .as_str()
                    .unwrap()
                    .contains("details.txt")
            );
            peer.play().await;
        }
    );
    assert!(matches!(outcome, DispatchOutcome::Acknowledged { .. }));
    // The turn that carried the change records it with the Chat.
    let rerecorded = drain(&mut opened.events)
        .await
        .into_iter()
        .find_map(|event| match event {
            EventKind::Notice {
                kind: NoticeKind::EffectiveSettings,
                detail: Some(detail),
                ..
            } => serde_json::from_str::<Value>(detail.payload()).ok(),
            _ => None,
        });
    assert_eq!(
        rerecorded.map(|settings| settings["reopen_with"]["permission"].clone()),
        Some(json!("own"))
    );
}

/// T-QZ66: a Chat shows, before any session, the choice its record kept, and the
/// session opened for it applies that choice, whatever the thread itself kept.
#[tokio::test(start_paused = true)]
async fn a_reopened_chat_shows_and_applies_the_choice_its_record_kept() {
    let shown = |recorded: Option<Value>, picked: Option<&str>| {
        let recorded = recorded.map(|recorded| recorded.to_string());
        CodexAdapter::new()
            .permission_before_session(recorded.as_deref(), picked)
            .and_then(|setting| setting.current)
    };
    let kept = json!({"approvalPolicy": "on-request", "sandbox": {"type": "workspaceWrite"},
                      "reopen_with": {"permission": "full-access"}});
    assert_eq!(
        shown(Some(kept.clone()), None).as_deref(),
        Some("full-access")
    );
    assert_eq!(
        shown(Some(kept.clone()), Some("own")).as_deref(),
        Some("own")
    );
    // A record from before the choice was kept: how the thread last opened.
    let never = json!({"approvalPolicy": "never", "sandbox": {"type": "dangerFullAccess"}});
    assert_eq!(shown(Some(never), None).as_deref(), Some("full-access"));
    let asks = json!({"approvalPolicy": "on-request", "sandbox": {"type": "readOnly"}});
    assert_eq!(shown(Some(asks), None).as_deref(), Some("own"));
    assert_eq!(shown(None, None), None, "no record: nothing to say yet");
    // A change the person makes is saved over the choice; their own policies stay.
    let own = json!({"approvalPolicy": "on-request", "sandboxPolicy": {"type": "workspaceWrite"}});
    let mut with_own = kept.clone();
    with_own["own"] = own.clone();
    let saved: Value = serde_json::from_str(
        &CodexAdapter::new()
            .record_permission(Some(&with_own.to_string()), "own")
            .expect("the record changes"),
    )
    .unwrap();
    assert_eq!(saved["reopen_with"]["permission"], json!("own"));
    assert_eq!(saved["own"], own);
    assert_eq!(CodexAdapter::new().record_permission(None, "own"), None);

    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_recorded_choice"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("thr_1")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: Some(kept.to_string()),
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    let mut opened = opened.expect("the thread resumes");
    let events = drain(&mut opened.events).await;
    assert_eq!(permission_shown(&events).as_deref(), Some("full-access"));
    // The thread itself reports asking: the first turn says Full access again.
    let outcome = submit(&mut peer, &opened.runtime, start_turn("sub-1", "Go")).await;
    assert!(matches!(outcome, DispatchOutcome::Acknowledged { .. }));
}

/// After a restart the thread still runs in Full access, which is what the Chat
/// shows, and leaving it restores the person's settings as the Chat recorded them.
#[tokio::test(start_paused = true)]
async fn a_resumed_chat_in_full_access_leaves_it_for_the_recorded_own_settings() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_full_access"));
    let own = json!({
        "approvalPolicy": "on-request",
        "sandboxPolicy": {"type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
                          "excludeTmpdirEnvVar": false, "excludeSlashTmp": false},
    });
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("thr_1")),
        unattended: None,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: Some(json!({"model": "gpt-test", "own": own}).to_string()),
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    let mut opened = opened.expect("the thread resumes");
    let events = drain(&mut opened.events).await;
    assert_eq!(permission_shown(&events).as_deref(), Some("full-access"));

    let runtime = opened.runtime;
    let change = crate::SettingChange {
        generation: GENERATION,
        setting: crate::SettingKey::Permission,
        value: "own".to_owned(),
    };
    assert_eq!(
        runtime.change_setting(change).await,
        crate::SettingOutcome::Applied
    );
    let outcome = submit(&mut peer, &runtime, start_turn("sub-1", "Careful now")).await;
    assert!(matches!(outcome, DispatchOutcome::Acknowledged { .. }));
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

/// L5: one line per failed MCP server per session, saying where it is fixed; a reroute
/// names both models; routine goal notifications are not shown.
#[test]
fn a_failed_mcp_server_is_said_once_with_its_recovery_and_a_reroute_names_the_models() {
    let mut session = Session::default();
    let failed =
        json!({"threadId": null, "name": "grafana", "status": "failed", "error": "timed out"});
    let first = session.notification("mcpServer/startupStatus/updated", &failed);
    let again = json!({"threadId": "t1", "name": "grafana", "status": "failed", "error": "exited"});
    let again = session.notification("mcpServer/startupStatus/updated", &again);
    let other =
        json!({"name": "postman", "status": "failed", "error": "Run `codex mcp login postman`."});
    let other = session.notification("mcpServer/startupStatus/updated", &other);

    let messages = |events: &[EventKind]| -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                EventKind::Notice { message, .. } => Some(message.clone()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        messages(&first),
        [
            "Codex could not start the MCP server grafana: timed out. Work that does not need it continues; MCP servers are set up in Codex's own MCP settings."
        ]
    );
    assert!(again.is_empty(), "{again:?}");
    // N3, U18: the provider's own full stop is not doubled, and the shared sentence is
    // said once per session, not after every server.
    assert_eq!(
        messages(&other),
        ["Codex could not start the MCP server postman: Run `codex mcp login postman`."]
    );

    let rerouted = json!({"turnId": "turn_1", "fromModel": "gpt-5", "toModel": "gpt-5-mini", "reason": "highRiskCyberActivity"});
    let rerouted = session.notification("model/rerouted", &rerouted);
    assert_eq!(
        messages(&rerouted),
        ["Codex rerouted this turn from gpt-5 to gpt-5-mini."]
    );
    for routine in ["thread/goal/cleared", "thread/goal/updated"] {
        assert!(
            session.notification(routine, &json!({})).is_empty(),
            "{routine}"
        );
    }
}

/// #387 3B3: a command a Stop cuts off completes as failed before the turn ends
/// interrupted; it stays unfinished, which the turn then shows as "not finished".
#[test]
fn a_command_that_failed_after_a_stop_is_reported_as_such() {
    let mut session = Session::default();
    session.notification("turn/started", &json!({"turn": {"id": "turn_1"}}));
    let command = |status: &str| json!({"turnId": "turn_1", "item": {"id": "cmd_1", "type": "commandExecution", "command": "ticketd list", "status": status, "processId": "42", "exitCode": null}});
    session.notification("item/started", &command("inProgress"));
    session.interrupt_asked(&NativeTurnId::new("turn_1"));

    let events = session.notification("item/completed", &command("failed"));

    assert!(
        events.iter().any(|event| matches!(
            event,
            EventKind::ToolUpdated {
                status: crate::ToolStatus::FailedAfterInterrupt,
                ..
            }
        )),
        "{events:?}"
    );
    assert!(
        !events.iter().any(|event| matches!(
            event,
            EventKind::ToolUpdated {
                status: crate::ToolStatus::Failed,
                ..
            }
        )),
        "{events:?}"
    );
}

#[test]
fn a_child_token_report_updates_its_own_sub_agent_after_the_turn_ends() {
    let mut session = Session::default();
    open_thread(&mut session);
    let start = |turn: &str| json!({"threadId": "thr_child", "turn": {"id": turn}});
    let usage = |turn: &str| {
        json!({
            "threadId": "thr_child", "turnId": turn,
            "tokenUsage": {"total": {"totalTokens": 731}, "last": {"totalTokens": 18}},
        })
    };
    session.notification("turn/started", &start("first"));
    session.notification(
        "turn/completed",
        &json!({
            "threadId": "thr_child", "turn": {"id": "first", "status": "completed"},
        }),
    );
    let events = session.notification("thread/tokenUsage/updated", &usage("first"));
    assert!(
        matches!(&events[..], [EventKind::SubAgentUpdated {
        sub_agent, run: Some(run), native: Some(native), ..
    }] if sub_agent.0 == "thr_child" && run == "first"
        && native["usage"] == json!({"total_tokens": 731})),
        "{events:?}"
    );
    session.notification("turn/started", &start("second"));
    assert!(
        session
            .notification("thread/tokenUsage/updated", &usage("first"))
            .is_empty()
    );
}

/// F-X5 (live Codex run): Stop on a sub-agent cuts its command off, and Codex reports the
/// command failed (exit code -1). That is the Stop, not a failure, whichever frame comes
/// first: the command's completion or its turn's end as interrupted.
#[test]
fn a_sub_agents_command_cut_off_by_its_stop_is_not_a_failure_in_either_order() {
    let command = |status: &str| json!({"threadId": "thr_c", "turnId": "turn_c", "item": {"id": "cmd_c", "type": "commandExecution", "command": "sleep 161", "status": status, "processId": "42", "exitCode": -1}});
    let ended = json!({"threadId": "thr_c", "turn": {"id": "turn_c", "status": "interrupted", "items": [], "error": null}});
    for command_first in [true, false] {
        let mut session = Session::default();
        session.reply(
            &super::mapping::Call::OpenThread,
            &Ok(json!({"thread": {"id": "thr_1"}})),
            false,
        );
        session.notification(
            "turn/started",
            &json!({"threadId": "thr_c", "turn": {"id": "turn_c", "rootTurnId": "turn_1"}}),
        );
        session.notification("item/started", &command("inProgress"));
        session.child_interrupt_asked("thr_c", "turn_c").unwrap();
        let mut events = Vec::new();
        if command_first {
            events.extend(session.notification("item/completed", &command("failed")));
            events.extend(session.notification("turn/completed", &ended));
        } else {
            events.extend(session.notification("turn/completed", &ended));
            events.extend(session.notification("item/completed", &command("failed")));
        }
        let statuses: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                EventKind::SubAgentToolUpdated { status, .. } => Some(*status),
                _ => None,
            })
            .collect();
        assert_eq!(
            statuses,
            [crate::ToolStatus::FailedAfterInterrupt],
            "command first: {command_first}"
        );
    }
}

fn open_thread(session: &mut Session) {
    session.reply(
        &super::mapping::Call::OpenThread,
        &Ok(json!({"thread": {"id": "thr_1"}})),
        false,
    );
}

/// A grandchild's own frames can arrive before the child that started it announces it.
/// The announcement then says whose it is: Stop on that child reaches it, and the stored
/// record gets the parent and the launching Step without a second run.
#[test]
fn a_sub_agent_announced_after_its_own_frames_gets_its_parent_and_launch_step() {
    let mut session = Session::default();
    open_thread(&mut session);
    let started = |thread: &str, turn: &str| json!({"threadId": thread, "turn": {"id": turn, "rootTurnId": "turn_1"}});
    session.notification("turn/started", &started("thr_c", "turn_c"));
    let first = session.notification("turn/started", &started("thr_g", "turn_g"));
    let [EventKind::SubAgentStarted(guessed)] = first.as_slice() else {
        panic!("{first:?}");
    };
    assert_eq!(guessed.parent, None);
    assert_eq!(
        session.live_child_turns_under("thr_c"),
        [("thr_c".to_owned(), "turn_c".to_owned())]
    );

    let spawn = json!({"threadId": "thr_c", "turnId": "turn_c", "item": {
        "type": "collabAgentToolCall", "id": "call_g", "tool": "spawnAgent",
        "receiverThreadIds": ["thr_g"], "prompt": "Check the docs"}});
    let events = session.notification("item/started", &spawn);
    let started: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == "thr_g" => Some(start),
            _ => None,
        })
        .collect();
    let [start] = started.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(
        start.parent.as_ref().map(|parent| parent.0.as_str()),
        Some("thr_c")
    );
    assert_eq!(
        start.tool.as_ref().map(|tool| tool.0.as_str()),
        Some("call_g")
    );
    // The run it already has, not another.
    assert_eq!(start.run.as_deref(), Some("turn_g"));
    assert_eq!(
        session.live_child_turns_under("thr_c"),
        [
            ("thr_c".to_owned(), "turn_c".to_owned()),
            ("thr_g".to_owned(), "turn_g".to_owned())
        ]
    );

    // Said again, it changes nothing more than its words.
    let again = session.notification("item/completed", &spawn);
    assert!(
        again
            .iter()
            .all(|event| !matches!(event, EventKind::SubAgentStarted(_))),
        "{again:?}"
    );
}

/// A late end of an older turn of a sub-agent is history: it leaves the live commands
/// and the approvals of the turn the sub-agent runs now alone.
#[test]
fn a_late_end_of_an_older_turn_leaves_the_current_turns_approvals_and_commands_alone() {
    let mut session = Session::default();
    open_thread(&mut session);
    let started =
        |turn: &str| json!({"threadId": "thr_c", "turn": {"id": turn, "rootTurnId": "turn_1"}});
    let ended = |turn: &str| json!({"threadId": "thr_c", "turn": {"id": turn, "status": "completed", "items": [], "error": null}});
    session.notification("turn/started", &started("turn_a"));
    session.notification("turn/completed", &ended("turn_a"));
    session.notification("turn/started", &started("turn_b"));
    session.notification(
        "item/started",
        &json!({"threadId": "thr_c", "turnId": "turn_b", "item": {"id": "cmd_b", "type": "commandExecution", "command": "sleep 9", "status": "inProgress"}}),
    );
    let (asked, _) = session.server_request(
        &json!(7),
        "item/commandExecution/requestApproval",
        &json!({"threadId": "thr_c", "turnId": "turn_b", "itemId": "cmd_b", "command": "rm -r build"}),
    );
    assert!(
        asked
            .iter()
            .any(|event| matches!(event, EventKind::InteractionRequested { .. })),
        "{asked:?}"
    );

    let late = session.notification("turn/completed", &ended("turn_a"));
    assert!(
        late.iter().all(|event| !matches!(
            event,
            EventKind::InteractionResolved { .. } | EventKind::SubAgentEnded { .. }
        )),
        "{late:?}"
    );
    assert_eq!(
        session.live_child_turns_under("thr_c"),
        [("thr_c".to_owned(), "turn_b".to_owned())]
    );

    // Its running command keeps its input as it streams output.
    let output = session.notification(
        "item/commandExecution/outputDelta",
        &json!({"threadId": "thr_c", "turnId": "turn_b", "itemId": "cmd_b", "delta": "ok"}),
    );
    assert!(
        output.iter().any(|event| matches!(
            event,
            EventKind::SubAgentToolUpdated {
                detail: Some(_),
                ..
            }
        )),
        "{output:?}"
    );

    // The turn it runs now ends: its approval goes with it.
    let events = session.notification("turn/completed", &ended("turn_b"));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, EventKind::InteractionResolved { .. })),
        "{events:?}"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        EventKind::SubAgentEnded { run: Some(run), .. } if run == "turn_b"
    )));
}

/// Terminal cleanup reaches the whole thread: it is refused for a turn the child has
/// left behind, even when the child's later turn is over too.
#[test]
fn terminal_cleanup_is_refused_for_a_turn_a_later_turn_has_replaced_even_when_it_ended() {
    let mut session = Session::default();
    open_thread(&mut session);
    let started =
        |turn: &str| json!({"threadId": "thr_c", "turn": {"id": turn, "rootTurnId": "turn_1"}});
    let ended = |turn: &str| json!({"threadId": "thr_c", "turn": {"id": turn, "status": "completed", "items": [], "error": null}});
    session.notification("turn/started", &started("turn_a"));
    assert!(session.child_cleanup_asked("thr_c", "turn_a").is_ok());
    session.notification("turn/started", &started("overlap"));
    session.notification("turn/completed", &ended("overlap"));
    assert!(session.child_cleanup_asked("thr_c", "turn_a").is_err());
    session.notification("turn/completed", &ended("turn_a"));
    session.notification("turn/started", &started("turn_b"));
    session.notification("turn/completed", &ended("turn_b"));
    assert!(session.child_cleanup_asked("thr_c", "turn_a").is_err());
    assert!(session.child_cleanup_asked("thr_c", "turn_b").is_ok());
}

fn unattended(edit_files: bool, use_web: bool) -> crate::Unattended {
    crate::Unattended {
        agent: Some("fixture-agent".into()),
        run_id: "run-1".into(),
        model: Some("gpt-test".into()),
        tools: ticketd_core::AutomationAgentTools {
            read_files: true,
            edit_files,
            run_commands: true,
            any_command: true,
            allowed_commands: Vec::new(),
            use_web,
        },
        turn_limit: 40,
        for_step: false,
    }
}

fn agent(
    read_files: bool,
    edit_files: bool,
    run_commands: bool,
    use_web: bool,
) -> crate::Unattended {
    let mut agent = unattended(edit_files, use_web);
    agent.tools.read_files = read_files;
    agent.tools.run_commands = run_commands;
    agent
}

/// An agent that may edit files may write in its scratchpad too; one that may not has
/// a read-only sandbox, scratchpad or none.
#[test]
fn an_unattended_agent_that_edits_may_write_in_its_scratchpad() {
    let params = |edit_files| {
        super::unattended_params(
            &agent(true, edit_files, false, false),
            Path::new("/work/chat-1"),
            Some(Path::new("/temp/scratch/chat-1")),
            Some(Path::new("/temp/tkt-chat-1")),
        )
    };
    assert_eq!(
        params(true).1["sandboxPolicy"]["writableRoots"],
        json!(["/work/chat-1", "/temp/scratch/chat-1", "/temp/tkt-chat-1"])
    );
    assert_eq!(
        params(false).1["sandboxPolicy"],
        json!({"type": "readOnly", "networkAccess": false})
    );
}

/// Edit off is a read-only sandbox, Edit on writes only in the step's folder (the
/// ticketd tool needs no other), Run off removes Codex's shell, and with neither Edit
/// nor Run the agent has no environment at all: only ticketd's tool. "Read files"
/// changes nothing here: Codex reads through its shell, which only Run switches.
#[test]
fn the_switches_become_codex_sandbox_shell_and_environment_settings() {
    for (edit_files, run_commands, use_web) in [
        (false, false, false),
        (false, true, true),
        (true, false, false),
        (true, true, true),
    ] {
        let reading = |read_files| agent(read_files, edit_files, run_commands, use_web);
        assert_eq!(
            super::unattended_params(&reading(true), Path::new("/work/chat-1"), None, None),
            super::unattended_params(&reading(false), Path::new("/work/chat-1"), None, None),
            "reading is not a Codex setting"
        );
        let (thread, turn) =
            super::unattended_params(&reading(true), Path::new("/work/chat-1"), None, None);
        let policy = if edit_files {
            json!({
                "type": "workspaceWrite",
                "networkAccess": use_web,
                "writableRoots": ["/work/chat-1"],
                "excludeTmpdirEnvVar": true,
                "excludeSlashTmp": true,
            })
        } else {
            json!({"type": "readOnly", "networkAccess": use_web})
        };
        assert_eq!(
            thread,
            json!({
                "approvalPolicy": "on-request",
                "sandbox": if edit_files { "workspace-write" } else { "read-only" },
                "model": "gpt-test",
            })
        );
        assert_eq!(
            turn,
            json!({"approvalPolicy": "on-request", "sandboxPolicy": policy})
        );
        let overrides = super::switch_overrides(&reading(true).tools);
        assert_eq!(overrides["features.shell_tool"], json!(run_commands));
        assert_eq!(
            overrides.get("features.view_image"),
            (!run_commands).then_some(&json!(false))
        );
        assert_eq!(
            super::has_no_environment(&reading(true).tools),
            !edit_files && !run_commands
        );
    }
}

#[test]
fn a_command_policy_without_an_explicit_grant_leaves_the_codex_shell_disabled() {
    let mut agent = unattended(false, false);
    agent.tools.any_command = false;
    agent.tools.allowed_commands = vec!["fixture-command".into()];

    let overrides = super::switch_overrides(&agent.tools);
    assert_eq!(overrides["features.shell_tool"], json!(false));
    assert_eq!(overrides["features.view_image"], json!(false));
    assert!(super::has_no_environment(&agent.tools));
}

/// The fixture checks that the thread and every turn are started with approvals off
/// and the sandbox, here for an agent with "Edit files" off; a command Codex declines then fails the turn as a denied tool.
#[tokio::test(start_paused = true)]
async fn an_unattended_thread_never_asks_and_a_declined_tool_fails_its_turn() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("unattended"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: Some(unattended(false, false)),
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
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    let mut opened = opened.expect("the thread opens");
    drain(&mut opened.events).await;

    submit(&mut peer, &opened.runtime, start_turn("sub-1", "Go")).await;

    match read_end(&drain(&mut opened.events).await) {
        Some(TurnOutcome::Failed(problem)) => {
            assert_eq!(problem.kind, ProblemKind::ToolDenied);
            assert!(problem.message.contains("curl example.com"), "{problem:?}");
        }
        other => panic!("a failed turn, got {other:?}"),
    }
}

async fn open_unattended(fixture: &str) -> Result<OpenedRuntime, Problem> {
    let (mut peer, io) = pipes();
    peer.load(fixture);
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::New,
        unattended: Some(unattended(false, false)),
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
    tokio::join!(open_over(io, &request, options()), peer.play()).0
}

/// An unattended thread with the ticketd CLI opts into the experimental API, declares
/// ticketd's own tool and tells the agent to use it. The tool refuses what could leave
/// the run's Workspace or the step. Calls require the opened thread's ID and the
/// ticketd tool name. The early call uses invalid arguments so it can never spawn a CLI.
#[tokio::test(start_paused = true)]
async fn an_unattended_thread_declares_ticketds_own_tool_and_answers_only_it() {
    let (mut peer, _opened) =
        open_with_ticketd_tool(fixture!("unattended_ticket_tool"), unattended(true, false)).await;

    // Every call in the rest of the script is answered as it is written.
    peer.play().await;
    peer.assert_nothing_written().await;
}

/// With neither Run commands nor Edit files on, the agent has no shell, a read-only
/// sandbox and no Codex environment at all: only ticketd's tool is left.
#[tokio::test(start_paused = true)]
async fn an_agent_with_run_and_edit_off_gets_no_shell_and_no_environment() {
    let (_peer, _opened) = open_with_ticketd_tool(
        fixture!("unattended_no_environment"),
        agent(true, false, false, false),
    )
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn excess_ticketd_calls_get_a_busy_result_while_rpc_stays_live() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let directory = tempfile::tempdir().unwrap();
    let working_directory = directory.path();
    let cli = working_directory.join("fixture-cli");
    fs::write(
        &cli,
        concat!(
            "#!/bin/sh\n",
            ": > \"started-$1\"\n",
            "while [ ! -f release ]; do sleep 0.01; done\n",
            "printf 'fixture output %s' \"$1\"\n",
        ),
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    let (mut peer, opened) = open_with_ticketd_tool_at(
        fixture!("unattended_ticket_tool"),
        unattended(true, false),
        working_directory,
        cli,
    )
    .await;

    let call = |id: u32| {
        format!(
            "{}\n",
            json!({"id": format!("cli-{id}"), "method": "item/tool/call", "params": {
                "threadId": "thr_1", "turnId": "turn_1", "callId": format!("call-{id}"),
                "namespace": null, "tool": "ticketd", "arguments": {"arguments": [id.to_string()]},
            }})
        )
    };
    let (outcome, ()) = tokio::join!(opened.runtime.submit(start_turn("sub-1", "Go")), async {
        let start = peer.written().await;
        assert_eq!(start["method"], "turn/start");
        for id in 1..=5 {
            peer.send(&call(id)).await;
        }
        let busy = peer.written().await;
        assert_eq!(busy["id"], "cli-5");
        assert_eq!(busy["result"]["success"], false);
        assert!(
            busy["result"]["contentItems"][0]["text"]
                .as_str()
                .unwrap()
                .contains("busy")
        );
        peer.send(&format!(
            "{}\n",
            json!({"id": start["id"], "result": {"turn": {"id": "turn_1", "status": "inProgress"}}})
        ))
        .await;
    });
    assert_eq!(
        outcome,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );

    fs::write(working_directory.join("release"), "").unwrap();
    let mut completed = Vec::new();
    for _ in 1..=4 {
        let reply = peer.written().await;
        assert_eq!(reply["result"]["success"], true, "{reply}");
        let id = reply["id"].as_str().unwrap();
        let number = id.strip_prefix("cli-").unwrap();
        assert_eq!(
            reply["result"]["contentItems"][0]["text"],
            format!("fixture output {number}")
        );
        completed.push(number.to_owned());
    }
    completed.sort();
    assert_eq!(completed, ["1", "2", "3", "4"]);
    assert!(!working_directory.join("started-5").exists());

    peer.send(&call(6)).await;
    let retry = peer.written().await;
    assert_eq!(retry["id"], "cli-6");
    assert_eq!(retry["result"]["success"], true, "{retry}");
}

/// A person's own Chat that may have the Design tool, over a fixture that holds `$SPEC`
/// and `$VERBS` where ticketd fills in what it sends.
async fn open_with_design_tool(
    fixture: &str,
    session: SessionStart,
    working_directory: &Path,
    cli: PathBuf,
    scratchpad: Option<PathBuf>,
) -> (Peer, OpenedRuntime) {
    let script = fixture
        .replace("\"/work/chat-1\"", &json!(working_directory).to_string())
        .replace(
            "$SPEC",
            &super::ticket_tool::spec(super::ticket_tool::Scope::Design).to_string(),
        )
        .replace("$VERBS", &ticketd_core::DesignCommand::verbs().join(", "));
    let (mut peer, io) = pipes();
    peer.load(&script);
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: working_directory.to_owned(),
        session,
        unattended: None,
        ticketd_cli: Some(cli),
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad,
        design_tool: true,
        draft_only: false,
        recorded_settings: None,
        settings: StartSettings::default(),
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    (peer, opened.expect("the thread opens"))
}

/// A person's new Chat declares the Design tool and no instructions of ticketd's own.
/// Another command, another tool and another thread are refused.
#[tokio::test(start_paused = true)]
async fn a_persons_new_thread_declares_the_design_tool_and_answers_only_it() {
    let (mut peer, _opened) = open_with_design_tool(
        fixture!("person_design_tool"),
        SessionStart::New,
        Path::new("/work/chat-1"),
        PathBuf::from("/bin/ticketd"),
        None,
    )
    .await;

    peer.play().await;
    peer.assert_nothing_written().await;
}

/// Codex takes a tool only when a thread starts, so a resumed thread declares nothing.
/// It may have been started with the tool, so a call is answered.
#[tokio::test(start_paused = true)]
async fn a_persons_resumed_thread_declares_nothing_and_still_answers_the_design_tool() {
    let (mut peer, _opened) = open_with_design_tool(
        fixture!("person_design_tool_resume"),
        SessionStart::Resume(NativeSessionId::new("thr_1")),
        Path::new("/work/chat-1"),
        PathBuf::from("/bin/ticketd"),
        None,
    )
    .await;

    peer.play().await;
    peer.assert_nothing_written().await;
}

/// The call runs `ticketd design …` as the Chat, with its scratchpad, and the Agent reads
/// what the command printed. No shell reads the arguments.
#[cfg(unix)]
#[tokio::test]
async fn a_design_tool_call_runs_the_design_command_as_the_chat() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let directory = tempfile::tempdir().unwrap();
    let working_directory = directory.path();
    let cli = working_directory.join("fixture-cli");
    fs::write(
        &cli,
        concat!(
            "#!/bin/sh\n",
            "for word in \"$@\"; do printf '[%s]' \"$word\"; done\n",
            "printf ' %s %s %s' \"$TICKETD_CHAT_ID\" \"${TICKETD_SCRATCHPAD##*/}\" \"$(cat)\"\n",
        ),
    )
    .unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    let (mut peer, opened) = open_with_design_tool(
        fixture!("person_design_tool"),
        SessionStart::New,
        working_directory,
        cli,
        Some(working_directory.join("pad")),
    )
    .await;
    peer.play().await;

    peer.send(&format!(
        "{}\n",
        json!({"id": "save", "method": "item/tool/call", "params": {
            "threadId": "thr_1", "turnId": "turn_1", "callId": "c", "namespace": null,
            "tool": "ticketd_design",
            "arguments": {"arguments": ["save", "a b; rm -rf /"], "stdin": "from stdin"},
        }})
    ))
    .await;
    let reply = peer.written().await;

    assert_eq!(reply["result"]["success"], true, "{reply}");
    assert_eq!(
        reply["result"]["contentItems"][0]["text"],
        "[design][save][a b; rm -rf /] chat-1 pad from stdin"
    );
    drop(opened);
}

/// A Design tool call reads in the Chat like the command it stands for.
#[test]
fn a_design_tool_call_shows_as_the_design_command() {
    let mut session = Session::default();
    let item = json!({"type": "dynamicToolCall", "id": "item_4", "tool": "ticketd_design",
        "namespace": null, "arguments": {"arguments": ["save", "artifact-1"]},
        "status": "completed", "success": true,
        "contentItems": [{"type": "inputText", "text": "{}"}]});
    let params = json!({"turnId": "turn_1", "item": item});
    match session.notification("item/completed", &params).as_slice() {
        [EventKind::ToolUpdated { title, .. }] => {
            assert_eq!(title, "ticketd design save artifact-1");
        }
        other => panic!("one tool update, got {other:?}"),
    }
}

/// Opens an unattended thread for `agent` with the ticketd CLI over a fixture that
/// holds `$CONFIG`, `$SPEC` and `$INSTRUCTIONS` where ticketd fills in what it sends.
async fn open_with_ticketd_tool(fixture: &str, agent: crate::Unattended) -> (Peer, OpenedRuntime) {
    open_with_ticketd_tool_at(
        fixture,
        agent,
        Path::new("/work/chat-1"),
        PathBuf::from("/bin/ticketd"),
    )
    .await
}

async fn open_with_ticketd_tool_at(
    fixture: &str,
    agent: crate::Unattended,
    working_directory: &Path,
    cli: PathBuf,
) -> (Peer, OpenedRuntime) {
    let mut config = super::personal_tools_off(None);
    let switches = super::switch_overrides(&agent.tools);
    config
        .as_object_mut()
        .unwrap()
        .extend(switches.as_object().unwrap().clone());
    let script = fixture
        .replace("\"/work/chat-1\"", &json!(working_directory).to_string())
        .replace("$CONFIG", &config.to_string())
        .replace(
            "$SPEC",
            &super::ticket_tool::spec(super::ticket_tool::Scope::Everything).to_string(),
        )
        .replace(
            "$INSTRUCTIONS",
            &json!(super::ticket_tool::INSTRUCTIONS).to_string(),
        );
    let (mut peer, io) = pipes();
    peer.load(&script);
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: working_directory.to_owned(),
        session: SessionStart::New,
        unattended: Some(agent),
        ticketd_cli: Some(cli),
        codex_account: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    (peer, opened.expect("the thread opens"))
}

/// The agent's ticketd tool call shows as the command it asked for, with its output.
#[test]
fn a_ticketd_tool_call_shows_as_the_command_with_its_output() {
    let mut session = Session::default();
    let item = json!({"type": "dynamicToolCall", "id": "item_3", "tool": "ticketd", "namespace": null,
        "arguments": {"arguments": ["show", "T-1"]}, "status": "completed", "success": true,
        "contentItems": [{"type": "inputText", "text": "T-1 Fix it"}]});
    let params = json!({"turnId": "turn_1", "item": item});
    match session.notification("item/completed", &params).as_slice() {
        [
            EventKind::ToolUpdated {
                title,
                output,
                status,
                ..
            },
        ] => {
            assert_eq!(title, "ticketd show T-1");
            assert_eq!(output.as_deref(), Some("T-1 Fix it"));
            assert_eq!(*status, crate::ToolStatus::Succeeded);
        }
        other => panic!("one tool update, got {other:?}"),
    }
}

/// A person's Chat that is not given the Design tool, an adviser's say, declares no tool. It opts into the experimental API
/// for one thing only: ending the commands of a sub-agent the person stops.
#[tokio::test(start_paused = true)]
async fn a_persons_chat_declares_no_tool_and_opts_into_the_experimental_api_for_stopping_sub_agents()
 {
    let (_peer, opened) = open_with(fixture!("handshake"), SessionStart::New).await;
    // The handshake fixture asks for exactly the experimental API and no tool, so it fails
    // if anything else was sent.
    assert!(opened.is_ok());
}

/// On Windows an unattended run asks Codex whether its sandbox can start, and a
/// Codex that says it cannot fails the run before any thread starts.
#[tokio::test(start_paused = true)]
async fn an_unattended_run_fails_at_once_when_the_windows_sandbox_is_not_ready() {
    let Err(problem) = open_unattended(fixture!("unattended_sandbox_not_ready")).await else {
        panic!("the run fails");
    };
    assert_eq!(
        problem.message,
        "Codex could not start its sandbox on this computer. Update Codex (`codex update`) and try again."
    );
}

/// A Codex that does not know the readiness method is carried on with as before.
#[tokio::test(start_paused = true)]
async fn a_codex_without_the_readiness_method_is_not_blocked() {
    assert!(
        open_unattended(fixture!("unattended_readiness_unknown"))
            .await
            .is_ok()
    );
}

/// Codex reports a command the person declined as `declined`: it never ran, so it is
/// not a failure.
#[test]
fn a_declined_command_is_declined_not_failed() {
    let mut session = Session::default();
    let mut completed = |status: &str| {
        let item = json!({"type": "commandExecution", "id": "item_9", "command": "rm -rf node_modules", "status": status});
        let params = json!({"turnId": "turn_1", "item": item});
        match session.notification("item/completed", &params).as_slice() {
            [EventKind::ToolUpdated { status, .. }] => *status,
            other => panic!("one tool update, got {other:?}"),
        }
    };
    assert_eq!(completed("declined"), crate::ToolStatus::Declined);
    assert_eq!(completed("failed"), crate::ToolStatus::Failed);
}

/// L4: in an unattended session a command Codex could not start (the item seen live
/// when its Windows sandbox would not set up) fails the turn with Codex's own words,
/// though the agent then ended its turn. A command that ran and failed does not.
#[test]
fn a_command_codex_could_not_start_fails_an_unattended_turn() {
    let not_started = json!({
        "type": "commandExecution", "id": "exec-1", "command": "ticketd show T-1",
        "commandActions": [], "cwd": "/work", "status": "failed", "source": "unifiedExecStartup",
        "aggregatedOutput": "Failed to create unified exec process: helper_unknown_error: setup refresh had errors",
        "exitCode": -1, "durationMs": 0, "processId": null,
    });
    let mut ran = not_started.clone();
    ran["exitCode"] = json!(1);
    ran["durationMs"] = json!(840);
    ran["processId"] = json!("12");
    ran["aggregatedOutput"] = json!("1 test failed");

    let outcome = |item: &Value, unattended: bool| {
        let mut session = Session::default();
        session.turn_overrides = unattended.then(|| json!({}));
        let params = json!({"turnId": "turn_1", "item": item});
        session.notification("item/completed", &params);
        let turn = json!({"turn": {"id": "turn_1", "status": "completed"}});
        match read_end(&session.notification("turn/completed", &turn)) {
            Some(outcome) => outcome,
            None => panic!("the turn ended"),
        }
    };

    match outcome(&not_started, true) {
        TurnOutcome::Failed(problem) => {
            assert_eq!(problem.kind, ProblemKind::PermissionUnavailable);
            assert_eq!(
                problem.message,
                "Failed to create unified exec process: helper_unknown_error: setup refresh had errors"
            );
        }
        other => panic!("a failed turn, got {other:?}"),
    }
    assert_eq!(outcome(&ran, true), TurnOutcome::Completed);
    // A person's Chat is theirs to judge: Codex said the turn completed.
    assert_eq!(outcome(&not_started, false), TurnOutcome::Completed);
}

/// The adapter reports what Codex said and what it saw; it does not decide that the
/// turn failed. That is the supervisor's rule (see `outcome`).
#[test]
fn a_declined_tool_is_reported_as_evidence_and_the_outcome_stays_codexs() {
    let mut session = Session::default();
    session.turn_overrides = Some(json!({}));
    let item = json!({"type": "commandExecution", "id": "c_1", "command": "curl example.com",
        "status": "declined"});
    session.notification("item/completed", &json!({"turnId": "turn_1", "item": item}));

    let events = session.notification(
        "turn/completed",
        &json!({"turn": {"id": "turn_1", "status": "completed"}}),
    );

    assert_eq!(
        events.iter().map(brief).collect::<Vec<_>>(),
        [
            "turn-evidence turn_1 denied \"Codex could not run curl example.com.\"",
            "turn-ended turn_1 Completed []"
        ]
    );
}

/// 4B1: a file change Codex declined (outside the writable folders) or failed to write
/// fails an unattended turn naming the file, though the agent then ended its turn. In
/// a person's Chat the same items fail nothing.
#[test]
fn a_file_change_codex_declined_or_could_not_write_fails_an_unattended_turn_naming_the_file() {
    let item = |status: &str| {
        json!({"type": "fileChange", "id": "fc_1", "status": status,
            "changes": [{"path": "/elsewhere/a.txt", "kind": {"type": "add"}, "diff": "hi\n"}]})
    };
    let outcome = |status: &str, unattended: bool| {
        let mut session = Session::default();
        session.turn_overrides = unattended.then(|| json!({}));
        let params = json!({"turnId": "turn_1", "item": item(status)});
        session.notification("item/completed", &params);
        let turn = json!({"turn": {"id": "turn_1", "status": "completed"}});
        match read_end(&session.notification("turn/completed", &turn)) {
            Some(outcome) => outcome,
            None => panic!("the turn ended"),
        }
    };
    for (status, message) in [
        (
            "declined",
            "Codex could not change /elsewhere/a.txt: it is outside the step's folder.",
        ),
        (
            "failed",
            "Codex could not change /elsewhere/a.txt: the file could not be written.",
        ),
    ] {
        match outcome(status, true) {
            TurnOutcome::Failed(problem) => {
                assert_eq!(problem.kind, ProblemKind::ToolDenied, "{status}");
                assert_eq!(problem.message, message);
            }
            other => panic!("{status}: a failed turn, got {other:?}"),
        }
        assert_eq!(outcome(status, false), TurnOutcome::Completed, "{status}");
    }
    assert_eq!(outcome("completed", true), TurnOutcome::Completed);

    // #387 5A3: the file leads, each denial is its own sentence, and ticketd's own
    // guide command, which the person never asked for, is not named.
    let reason = |commands: &[&str], files: bool| {
        let mut session = Session::default();
        session.turn_overrides = Some(json!({}));
        let mut items: Vec<Value> = commands
            .iter()
            .map(|command| {
                json!({"type": "commandExecution", "id": "c_1", "command": command,
                    "status": "declined"})
            })
            .collect();
        if files {
            items.push(item("declined"));
        }
        for item in items {
            session.notification("item/completed", &json!({"turnId": "turn_1", "item": item}));
        }
        let turn = json!({"turn": {"id": "turn_1", "status": "completed"}});
        match read_end(&session.notification("turn/completed", &turn)) {
            Some(TurnOutcome::Failed(problem)) => problem.message,
            other => panic!("a failed turn, got {other:?}"),
        }
    };
    let guide = "pwsh -Command 'ticketd skills get chat'";
    assert_eq!(
        reason(&["ls"], true),
        "Codex could not change /elsewhere/a.txt: it is outside the step's folder. Codex could not run ls."
    );
    assert_eq!(
        reason(&[guide], true),
        "Codex could not change /elsewhere/a.txt: it is outside the step's folder."
    );
    assert_eq!(reason(&[guide, "ls"], false), "Codex could not run ls.");
    // #387 6A2: Codex quotes a command like a POSIX shell, doubling its backslashes;
    // the reason shows the command as typed.
    assert_eq!(
        reason(
            &[r#""C:\\Program Files\\PowerShell\\7\\pwsh.exe" -Command 'echo "hi"'"#],
            false
        ),
        r#"Codex could not run "C:\Program Files\PowerShell\7\pwsh.exe" -Command 'echo "hi"'."#
    );
    // Only the guide was declined: the agent still could not do its work.
    assert_eq!(
        reason(&[guide], false),
        "Codex could not run commands in this step."
    );
}

/// 4B1: Codex reports nothing at all for a patch its sandbox policy rejects outright
/// (approvals off), so an unattended session lets Codex ask, and ticketd declines at
/// once: the declined item names the file. A person's Chat still waits for the person.
#[test]
fn an_unattended_session_declines_every_approval_request_at_once() {
    let ask = |session: &mut Session, method: &str| {
        let params = json!({"threadId": "thr_1", "turnId": "turn_1", "itemId": "fc_1"});
        session.server_request(&json!(0), method, &params)
    };
    let mut unattended = Session::default();
    unattended.turn_overrides = Some(json!({}));
    for (method, reply) in [
        (
            "item/fileChange/requestApproval",
            json!({"id": 0, "result": {"decision": "decline"}}),
        ),
        (
            "item/commandExecution/requestApproval",
            json!({"id": 0, "result": {"decision": "decline"}}),
        ),
        (
            "item/permissions/requestApproval",
            json!({"id": 0, "result": {"permissions": {}}}),
        ),
    ] {
        let (events, frame) = ask(&mut unattended, method);
        assert_eq!((events.len(), frame), (0, Some(reply)), "{method}");
    }
    let (events, frame) = ask(&mut Session::default(), "item/fileChange/requestApproval");
    assert_eq!((events.len(), frame), (1, None));
}

/// L5: an unattended thread starts none of the person's MCP servers (named from
/// their configuration), plugins or apps, and runs none of their hooks, notify
/// program, project instructions, memories, sub-agents, computer or browser use, or
/// skills that Codex lets a thread switch off.
#[test]
fn an_unattended_thread_turns_off_what_codex_lets_it_of_the_persons_setup() {
    let always = json!({
        "features.plugins": false,
        "features.apps": false,
        "features.hooks": false,
        "features.memories": false,
        "agents.enabled": false,
        "features.multi_agent": false,
        "features.multi_agent_v2": false,
        "features.computer_use": false,
        "features.browser_use": false,
        "notify": [],
        "project_doc_max_bytes": 0,
        "skills.bundled.enabled": false,
        "skills.include_instructions": false,
    });
    let config =
        json!({"mcp_servers": {"docs": {"command": "docs-mcp"}, "web": {"url": "https://x"}}});
    let mut with_servers = always.clone();
    with_servers["mcp_servers.docs.enabled"] = json!(false);
    with_servers["mcp_servers.web.enabled"] = json!(false);
    assert_eq!(super::personal_tools_off(Some(&config)), with_servers);
    assert_eq!(super::personal_tools_off(None), always);
}

/// L2: a Chat taken over from a run resumes with the person's own approval policy
/// and sandbox, and Codex's defaults for what their configuration leaves unset.
#[test]
fn a_taken_over_thread_resumes_with_the_persons_own_approvals() {
    let config = json!({"approval_policy": "untrusted", "sandbox_mode": null});
    assert_eq!(
        super::own_approvals(Some(&config)),
        json!({"approvalPolicy": "untrusted", "sandbox": "read-only"})
    );
    assert_eq!(
        super::own_approvals(None),
        json!({"approvalPolicy": "on-request", "sandbox": "read-only"})
    );
}

/// L2 and L5 through the protocol: the fixtures check that an unattended thread
/// reads the configuration and starts with the servers off, and that a taken-over
/// thread reads it and resumes with the person's approvals.
#[tokio::test(start_paused = true)]
async fn a_taken_over_thread_is_resumed_with_its_configuration_read_first() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_taken_over"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("thr_1")),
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
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    let mut opened = opened.expect("the thread resumes");
    let events = drain(&mut opened.events).await;
    let notice = events.iter().find_map(|event| match event {
        EventKind::Notice { message, .. } => Some(message.clone()),
        _ => None,
    });
    assert_eq!(
        notice.as_deref(),
        Some("Model gpt-test, approval policy on-request, sandbox workspaceWrite")
    );
}

/// Codex has no mode of its own that asks: a handover to it starts with what the
/// person's configuration says, as a New Chat does, and with nothing more.
#[tokio::test(start_paused = true)]
async fn a_taken_over_chat_handed_over_to_codex_gets_what_a_new_chat_gets() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("handover_taken_over"));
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
        settings: StartSettings {
            permission: Some("own".into()),
            forget_recorded_model: true,
            ..StartSettings::default()
        },
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());

    assert!(opened.is_ok(), "the thread starts");
}

/// The thread of a run keeps the ticketd tool Codex was given, so the Chat the person
/// took over still answers it, without declaring anything on resume.
#[tokio::test(start_paused = true)]
async fn a_taken_over_chat_still_answers_the_ticketd_tool() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("resume_taken_over_tool"));
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-1".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Resume(NativeSessionId::new("thr_1")),
        unattended: None,
        ticketd_cli: Some(PathBuf::from("/bin/ticketd")),
        codex_account: None,
        taken_over: true,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());
    let _opened = opened.expect("the thread resumes");
    peer.play().await;
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn reasoning_plan_files_and_context_carry_only_what_codex_reported() {
    let (mut peer, runtime, mut events) = open().await;
    peer.load(fixture!("reports"));

    submit(&mut peer, &runtime, start_turn("sub-1", "Add a limiter")).await;

    assert_eq!(
        seen(&mut events).await,
        [
            "turn-started turn_1",
            "reasoning rs_1 running Some(1730910000000) None None None",
            // A heading only once Codex closed the bold text it marked one with.
            "reasoning rs_1 running Some(1730910000000) None None Some(\"Reading the handler\")",
            "reasoning rs_1 done Some(1730910000000) Some(1730910012000) Some(\"**Reading the handler**\\n\\nThe handler has no limit.\") Some(\"Reading the handler\")",
            "plan [\"Completed Read the handler\", \"InProgress Add the limiter\", \"Pending Run the tests\"] Some(\"Small change\")",
            "tool fc_1 \"Edit /work/chat-1/src/limiter.ts, /work/chat-1/src/handler.ts\" Running None",
            "files [\"Added /work/chat-1/src/limiter.ts +2 -0 unconfirmed\", \"Modified /work/chat-1/src/handler.ts +1 -1 unconfirmed\"]",
            "tool fc_1 \"Edit /work/chat-1/src/limiter.ts, /work/chat-1/src/handler.ts\" Succeeded None",
            "files [\"Added /work/chat-1/src/limiter.ts +2 -0\", \"Modified /work/chat-1/src/handler.ts +1 -1\"]",
            // The turn's net diff replaces the counts of the files it names.
            "files [\"Added /work/chat-1/src/limiter.ts +2 -0\", \"Modified /work/chat-1/src/handler.ts +2 -1\"]",
            // The last request's tokens, of the window Codex gave.
            "context 124000 of 200000 [] None",
            "compacted",
            // A proposed plan is Markdown, shown like a response.
            "message pl_1 \"1. Add the limiter\\n2. Test it\"",
            "turn-ended turn_1 Completed [\"sub-1\"]",
        ]
    );
}

#[test]
fn a_failed_file_change_changed_nothing_and_usage_without_a_window_is_not_reported() {
    let mut session = Session::default();
    let item = |status: &str| {
        json!({"turnId": "turn_1", "item": {"type": "fileChange", "id": "fc_1", "status": status,
            "changes": [{"path": "a.ts", "kind": {"type": "update", "move_path": "b.ts"}, "diff": "+x\n"}]}})
    };
    session.notification("item/started", &item("inProgress"));
    let failed = session.notification("item/completed", &item("failed"));
    assert_eq!(failed.last().map(brief).as_deref(), Some("files []"));

    let started = session.notification("item/started", &item("inProgress"));
    assert_eq!(
        started.last().map(brief).as_deref(),
        Some("files [\"Renamed { from: \\\"a.ts\\\" } b.ts +1 -0 unconfirmed\"]")
    );

    let usage = json!({"turnId": "turn_1", "tokenUsage": {"last": {"totalTokens": 5}, "modelContextWindow": null}});
    assert!(
        session
            .notification("thread/tokenUsage/updated", &usage)
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn settings_come_from_codex_lists_and_a_chosen_model_goes_out_with_the_next_turn() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("settings"));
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
    let listing = Options {
        list_settings: true,
        ..options()
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, listing), peer.play());
    let mut opened = opened.expect("the thread opens");

    let settings = drain(&mut opened.events).await;
    let models = "model=gpt-a[\"gpt-a\", \"gpt-b\"] effort=medium[\"low\", \"medium\", \"high\"]";
    let permission = "permission=own[\"own\", \"full-access\"]";
    assert_eq!(
        settings.iter().map(brief).collect::<Vec<_>>(),
        [
            "session thr_1".to_owned(),
            // Before the lists: the thread's own answer, with no model choices.
            format!("settings model=gpt-a[] {permission}"),
            "notice EffectiveSettings".to_owned(),
            // Hidden models are not choices; efforts are the current model's, in order.
            format!("settings {models} {permission}"),
            format!("settings {models} {permission}"),
            format!("settings {models} {permission}"),
        ]
    );
    let Some(EventKind::SettingsState(last)) = settings.last() else {
        panic!("settings last, got {settings:?}");
    };
    let full = &last.permission.as_ref().expect("permission").options[1];
    assert!(
        !full.allowed,
        "Codex's requirements refuse the no-sandbox profile, so Full access too"
    );

    let runtime = opened.runtime;
    let change = |setting, value: &str| crate::SettingChange {
        generation: GENERATION,
        setting,
        value: value.to_owned(),
    };
    assert_eq!(runtime.supports_image_input(), Some(true));
    assert_eq!(
        runtime
            .change_setting(change(crate::SettingKey::Model, "gpt-b"))
            .await,
        crate::SettingOutcome::Applied
    );
    assert_eq!(
        runtime
            .change_setting(change(crate::SettingKey::Permission, ":read-only"))
            .await,
        crate::SettingOutcome::Unsupported
    );
    let image = ticketd_core::ChatAttachmentContent::from_image_data_url(
        "Screenshot.png",
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    ).unwrap();
    let refused = runtime
        .submit(Submission {
            context: Vec::new(),
            attachments: vec![image.clone()],
            ..start_turn("with-attachment", "Look at this")
        })
        .await;
    assert_eq!(
        refused,
        DispatchOutcome::NotSent(Refusal::ImageInputUnsupported)
    );
    peer.assert_nothing_written().await;
    // Nothing was written for the change: the next turn carries it.
    let outcome = submit(&mut peer, &runtime, start_turn("sub-1", "Go")).await;
    assert_eq!(
        outcome,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );
    assert_eq!(
        runtime
            .change_setting(change(crate::SettingKey::Model, "gpt-a"))
            .await,
        crate::SettingOutcome::Applied
    );
    assert_eq!(runtime.supports_image_input(), Some(true));
    assert_eq!(runtime.supports_steer_image_input(), Some(false));
    assert_eq!(
        runtime
            .submit(Submission {
                context: Vec::new(),
                attachments: vec![image.clone()],
                ..steer("unsupported-steer", "turn_1", "Look at this")
            })
            .await,
        DispatchOutcome::NotSent(Refusal::ImageInputUnsupported)
    );
    peer.assert_nothing_written().await;
    assert_eq!(
        runtime
            .change_setting(change(crate::SettingKey::Model, "gpt-b"))
            .await,
        crate::SettingOutcome::Applied
    );
    let rerouted = json!({"method": "model/rerouted", "params": {
        "threadId": "thr_1", "turnId": "turn_1", "fromModel": "gpt-b", "toModel": "gpt-a"
    }});
    peer.send(&format!("{rerouted}\n")).await;
    drain(&mut opened.events).await;
    assert_eq!(runtime.supports_image_input(), Some(false));
    assert_eq!(runtime.supports_steer_image_input(), Some(true));
    let (outcome, ()) = tokio::join!(
        runtime.submit(Submission {
            context: Vec::new(),
            attachments: vec![image],
            ..steer("with-attachment", "turn_1", "Look at this")
        }),
        async {
            let written = peer.written().await;
            assert_eq!(written["method"], "turn/steer");
            assert_eq!(written["params"]["input"][1]["type"], "image");
            let reply = json!({"id": written["id"], "result": {"turnId": "turn_1"}});
            peer.send(&format!("{reply}\n")).await;
        }
    );
    assert_eq!(
        outcome,
        DispatchOutcome::Acknowledged {
            turn: turn("turn_1")
        }
    );
}

#[test]
fn image_steering_uses_the_active_turn_model_and_observes_model_updates() {
    let mut session = Session::default();
    session
        .reports
        .thread_opened(&json!({"model": "text-only"}));
    session.reports.models_listed(Ok(&json!({"data": [
        {"id": "text-only", "inputModalities": ["text"]},
        {"id": "vision", "inputModalities": ["text", "image"]}
    ]})));
    session
        .reports
        .override_setting(crate::SettingKey::Model, "vision");
    session.reports.turn_start_written();
    session.notification("turn/started", &json!({"turn": {"id": "turn_1"}}));
    session
        .reports
        .override_setting(crate::SettingKey::Model, "text-only");

    assert_eq!(session.reports.supports_image_input(false), Some(false));
    assert_eq!(session.reports.supports_image_input(true), Some(true));

    session.notification(
        "thread/settings/updated",
        &json!({
            "threadSettings": {"model": "text-only"}
        }),
    );
    assert_eq!(session.reports.supports_image_input(true), Some(false));
}

#[test]
fn open_refuses_a_codex_below_the_floor_with_the_picker_reason() {
    let problem = super::too_old("codex-cli 0.162.1\n").unwrap();
    assert_eq!(problem.kind, ProblemKind::IncompatibleVersion);
    assert_eq!(
        problem.message,
        "ticketd needs Codex 0.163.0 or newer (run `codex update`)."
    );
    assert!(super::too_old("codex-cli 0.163.0").is_none());
    assert!(super::too_old("codex-cli unknown").is_none());
}

/// Codex app-server as the conformance suite's provider: it plays app-server's side
/// of each scenario.
pub(crate) struct AppServer {
    peer: Peer,
    runtime: Arc<dyn HarnessRuntime>,
    events: EventStream,
    /// The id of the next request the adapter writes.
    next_request: u32,
    /// The id of the `turn/steer` request the adapter last wrote.
    steer_request: u32,
}

pub(crate) async fn provider() -> Box<dyn Provider> {
    let (peer, runtime, events) = open().await;
    Box::new(AppServer {
        peer,
        runtime,
        events,
        next_request: 3,
        steer_request: 0,
    })
}

impl AppServer {
    fn request(&mut self) -> u32 {
        self.next_request += 1;
        self.next_request - 1
    }

    /// The `turn/start` request the adapter writes for `id`, as a transcript line.
    fn started(&mut self, id: &str) -> (u32, String) {
        let request = self.request();
        let line = format!(
            r#"{{"client":{{"id":{request},"method":"turn/start","params":{{"threadId":"thr_1","clientUserMessageId":"{id}","input":[{{"type":"text","text":"hello","text_elements":[]}}]}}}}}}"#
        );
        (request, line)
    }

    /// The `turn/steer` request the adapter writes for `id`, as a transcript line.
    fn steered(&mut self, id: &str, turn: &NativeTurnId) -> String {
        self.steer_request = self.request();
        let (request, turn) = (self.steer_request, &turn.0);
        format!(
            r#"{{"client":{{"id":{request},"method":"turn/steer","params":{{"threadId":"thr_1","expectedTurnId":"{turn}","clientUserMessageId":"{id}","input":[{{"type":"text","text":"hello","text_elements":[]}}]}}}}}}"#
        )
    }
}

#[async_trait]
impl Provider for AppServer {
    fn new_turn(&self) -> NewTurn {
        NewTurn::Acknowledged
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

    fn steering(&self) -> Steering {
        Steering::Supported
    }

    async fn submit_steer(&mut self, id: &str, turn: &NativeTurnId) -> DispatchOutcome {
        let client = self.steered(id, turn);
        let request = self.steer_request;
        self.peer.load(&format!(
            r#"{client}
{{"server":{{"id":{request},"result":{{"turnId":"{}"}}}}}}"#,
            turn.0
        ));
        submit(&mut self.peer, &self.runtime, steer(id, &turn.0, "hello")).await
    }

    async fn submit_steer_unanswered(&mut self, id: &str, turn: &NativeTurnId) -> DispatchOutcome {
        let client = self.steered(id, turn);
        self.peer.load(&client);
        submit(&mut self.peer, &self.runtime, steer(id, &turn.0, "hello")).await
    }

    async fn refuse_steer_late(&mut self, _id: &str) {
        let request = self.steer_request;
        self.peer.load(&format!(
            r#"{{"server":{{"id":{request},"error":{{"code":-32600,"message":"no active turn to steer"}}}}}}"#
        ));
        self.peer.play().await;
    }

    async fn interrupt_turn(&mut self, turn: &NativeTurnId) -> InterruptOutcome {
        let request = self.request();
        self.peer.load(&format!(
            r#"{{"client":{{"id":{request},"method":"turn/interrupt","params":{{"threadId":"thr_1","turnId":"{0}"}}}}}}
{{"server":{{"id":{request},"result":{{}}}}}}"#,
            turn.0
        ));
        let (outcome, ()) =
            tokio::join!(self.runtime.interrupt(interrupt(&turn.0)), self.peer.play());
        outcome
    }

    fn sub_agent_frames(&self) -> SubAgentFrames {
        SubAgentFrames::Separate
    }

    async fn play_sub_agent_at_rest(&mut self) {
        // A child thread starts a turn of its own, says something, runs a command and ends,
        // while the Chat's thread runs nothing: its frames are the child's, never the Chat's.
        self.peer.load(
            r#"{"server":{"method":"turn/started","params":{"threadId":"thr_a","turn":{"id":"turn_2","rootTurnId":"turn_1","items":[],"itemsView":"notLoaded","status":"inProgress","error":null}}}}
{"server":{"method":"item/completed","params":{"item":{"type":"agentMessage","id":"msg_a","text":"Reading the limiter.","phase":"commentary"},"threadId":"thr_a","turnId":"turn_2"}}}
{"server":{"method":"item/started","params":{"item":{"type":"commandExecution","id":"exec_a","command":"cat src/limit.ts","cwd":"/work/chat-1","status":"inProgress","commandActions":[]},"threadId":"thr_a","turnId":"turn_2"}}}
{"server":{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"exec_a","command":"cat src/limit.ts","cwd":"/work/chat-1","status":"completed","commandActions":[],"aggregatedOutput":"export const LIMIT = 5;","exitCode":0},"threadId":"thr_a","turnId":"turn_2"}}}
{"server":{"method":"turn/completed","params":{"threadId":"thr_a","turn":{"id":"turn_2","status":"completed","items":[],"error":null}}}}"#,
        );
        self.peer.play().await;
    }

    fn sub_agent_approvals(&self) -> SubAgentApprovals {
        SubAgentApprovals::Owned
    }

    async fn play_sub_agent_approval(&mut self, _id: &str) -> NativeRequestId {
        self.peer.load(
            r#"{"server":{"method":"turn/started","params":{"threadId":"thr_a","turn":{"id":"turn_2","rootTurnId":"turn_1","items":[],"itemsView":"notLoaded","status":"inProgress","error":null}}}}
{"server":{"id":0,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_a","turnId":"turn_2","itemId":"exec_1","startedAtMs":1,"command":"touch notes.txt","cwd":"/work/chat-1","reason":"Needs approval"}}}"#,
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
                        Some(crate::NativeSubAgentId::new("thr_a")),
                        "it names the child thread"
                    );
                    Some(request.request)
                }
                _ => None,
            })
            .expect("app-server asked on the child's behalf")
    }

    async fn end_parent_turn(&mut self, _id: &str) {
        self.peer.load(
            r#"{"server":{"method":"turn/completed","params":{"threadId":"thr_1","turn":{"id":"turn_1","status":"completed","items":[],"error":null}}}}"#,
        );
        self.peer.play().await;
    }

    async fn end_sub_agent(&mut self) {
        self.peer.load(
            r#"{"server":{"method":"turn/completed","params":{"threadId":"thr_a","turn":{"id":"turn_2","status":"interrupted","items":[],"error":null}}}}"#,
        );
        self.peer.play().await;
    }

    async fn start_turn(&mut self, id: &str) -> DispatchOutcome {
        let (request, client) = self.started(id);
        let turn = r#"{"id":"turn_1","status":"inProgress","items":[],"error":null}"#;
        self.peer.load(&format!(
            r#"{client}
{{"server":{{"method":"turn/started","params":{{"threadId":"thr_1","turn":{turn}}}}}}}
{{"server":{{"id":{request},"result":{{"turn":{turn}}}}}}}
"#
        ));
        submit(&mut self.peer, &self.runtime, start_turn(id, "hello")).await
    }

    async fn show_processing(&mut self, _id: &str) -> NativeTurnId {
        unreachable!("Codex acknowledges a new turn")
    }

    async fn submit_unanswered(&mut self, id: &str) -> DispatchOutcome {
        let (_, client) = self.started(id);
        self.peer.load(&client);
        submit(&mut self.peer, &self.runtime, start_turn(id, "hello")).await
    }

    async fn refuse_late(&mut self, _id: &str) {
        // The refusal answers the request that carried the input: the last one.
        let request = self.next_request - 1;
        self.peer.load(&format!(
            r#"{{"server":{{"id":{request},"error":{{"code":-32600,"message":"server is shutting down","data":{{"reason":"serverShuttingDown"}}}}}}}}"#
        ));
        self.peer.play().await;
    }

    async fn submit_and_lose_process(&mut self, id: &str) -> DispatchOutcome {
        let (_, client) = self.started(id);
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
            r#"{"server":{"id":0,"method":"item/commandExecution/requestApproval","params":{"threadId":"thr_1","turnId":"turn_1","itemId":"item_2","startedAtMs":2,"command":"ls","cwd":"/work/chat-1","reason":"Needs approval"}}}"#,
        );
        self.peer.play().await;
        drain(&mut self.events)
            .await
            .into_iter()
            .find_map(|event| match event {
                EventKind::InteractionRequested(request) => Some(request.request),
                _ => None,
            })
            .expect("app-server asked for approval")
    }

    async fn respond(&mut self, response: InteractionResponse) -> RespondOutcome {
        let (outcome, frame) = tokio::join!(
            self.runtime.respond(response),
            timeout(Duration::from_millis(100), self.peer.written())
        );
        if outcome == RespondOutcome::Sent {
            let expected = json!({"id": 0, "result": {"decision": "accept"}});
            assert_eq!(frame.expect("the answer was written"), expected);
        } else {
            assert!(frame.is_err(), "a refused answer wrote {frame:?}");
        }
        outcome
    }

    async fn assert_nothing_else_written(&mut self) {
        self.peer.assert_nothing_written().await;
    }
}

#[test]
fn codex_does_not_stamp_usage_from_an_expired_window() {
    let mut usage = crate::HarnessUsage::empty(crate::UsageState::Unavailable);
    super::usage::apply_limits(
        &mut usage,
        &json!({
            "rateLimits": {
                "primary": {"usedPercent": 100, "windowDurationMins": 300, "resetsAt": 1}
            }
        }),
    );
    assert_eq!(usage.state, crate::UsageState::Unavailable);
    assert!(usage.read_at.is_none());
    assert!(usage.windows.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_usage_timeout_cannot_confirm_the_account_read_before_an_update() {
    let (mut peer, io) = pipes();
    let mut script: Vec<_> = fixture!("usage").lines().take(9).collect();
    script.insert(
        7,
        r#"{"server":{"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus"}}}"#,
    );
    peer.load(&script.join("\n"));
    let options = Options {
        rpc_timeout: Duration::from_secs(600),
        ..options()
    };
    let (usage, ()) = tokio::join!(super::runtime::probe_usage(io, options), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(usage.state, crate::UsageState::Unavailable);
    assert!(usage.account.is_none());
    assert!(usage.plan.is_none());
    assert!(usage.identity.is_none());
    assert!(usage.read_at.is_none());
    assert!(usage.windows.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_startup_account_updated_notification_retries_usage_read_once() {
    let (mut peer, io) = pipes();
    let mut script: Vec<_> = fixture!("usage").lines().collect();
    script.insert(
        7,
        r#"{"server":{"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus"}}}"#,
    );
    script.extend([
        r#"{"client":{"id":5,"method":"account/rateLimits/read","params":null}}"#,
        r#"{"server":{"id":5,"result":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":12,"windowDurationMins":300}},"rateLimitsByLimitId":{"codex":{"limitId":"codex","primary":{"usedPercent":12,"windowDurationMins":300},"secondary":{"usedPercent":80,"windowDurationMins":10080,"resetsAt":1893456000}}}}}}"#,
        r#"{"client":{"id":6,"method":"account/read","params":{"refreshToken":false}}}"#,
        r#"{"server":{"id":6,"result":{"account":{"type":"chatgpt","email":"user@example.com","planType":"plus"},"userId":"private-account-id","requiresOpenaiAuth":true}}}"#,
    ]);
    peer.load(&script.join("\n"));
    let (usage, ()) = tokio::join!(super::runtime::probe_usage(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(usage.state, crate::UsageState::Reported);
    assert!(!usage.windows.is_empty());
    assert!(usage.identity.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_repeated_account_updated_notification_still_returns_unavailable() {
    let (mut peer, io) = pipes();
    let mut script: Vec<_> = fixture!("usage").lines().collect();
    script.insert(
        7,
        r#"{"server":{"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus"}}}"#,
    );
    script.extend([
        r#"{"client":{"id":5,"method":"account/rateLimits/read","params":null}}"#,
        r#"{"server":{"method":"account/updated","params":{"authMode":"chatgpt","planType":"plus"}}}"#,
        r#"{"server":{"id":5,"result":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":12,"windowDurationMins":300}}}}}"#,
        r#"{"client":{"id":6,"method":"account/read","params":{"refreshToken":false}}}"#,
        r#"{"server":{"id":6,"result":{"account":{"type":"chatgpt","email":"user@example.com","planType":"plus"},"userId":"private-account-id","requiresOpenaiAuth":true}}}"#,
    ]);
    peer.load(&script.join("\n"));
    let (usage, ()) = tokio::join!(super::runtime::probe_usage(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });

    assert_eq!(usage.state, crate::UsageState::Unavailable);
    assert!(usage.windows.is_empty());
}

// -- background terminals as background tasks ----------------------------------------

mod background_tasks {
    use serde_json::{Value, json};

    use super::*;
    use crate::codex::mapping::Call;
    use crate::{
        BackgroundTaskOutcome, BackgroundTaskStopper, NativeBackgroundTaskId, NativeSubAgentId,
        StopBackgroundTaskOutcome, StopBackgroundTaskRequest, SubAgentOutcome,
    };

    fn opened() -> Session {
        let mut session = Session::default();
        let reply = Ok(json!({"thread": {"id": "thr_1"}}));
        session.reply(&Call::OpenThread, &reply, false);
        session
    }

    fn note(session: &mut Session, method: &str, params: Value) -> Vec<EventKind> {
        session.notification(method, &params)
    }

    fn command(id: &str, process: Option<&str>, status: &str) -> Value {
        let mut item = json!({
            "type": "commandExecution", "id": id, "command": "sleep 60", "cwd": "/work",
            "status": status, "commandActions": [],
        });
        if let Some(process) = process {
            item["processId"] = json!(process);
        }
        item
    }

    fn item(
        session: &mut Session,
        thread: &str,
        turn: &str,
        item: Value,
        done: bool,
    ) -> Vec<EventKind> {
        let method = if done {
            "item/completed"
        } else {
            "item/started"
        };
        note(
            session,
            method,
            json!({"item": item, "threadId": thread, "turnId": turn}),
        )
    }

    fn turn(
        session: &mut Session,
        method: &str,
        thread: &str,
        turn: &str,
        status: &str,
    ) -> Vec<EventKind> {
        note(
            session,
            method,
            json!({"threadId": thread, "turn": {"id": turn, "status": status, "items": [], "error": null}}),
        )
    }

    /// The background-task events as short lines.
    fn tasks(events: &[EventKind]) -> Vec<String> {
        events
            .iter()
            .filter_map(|event| match event {
                EventKind::BackgroundTaskStarted(start) => Some(format!(
                    "started {} tool={} owner={} command={}",
                    start.task.0,
                    start.tool.as_ref().map_or("-", |tool| &tool.0),
                    start.owner.as_ref().map_or("main", |owner| &owner.0),
                    start.command.as_deref().unwrap_or("-"),
                )),
                EventKind::BackgroundTaskOutputDelta(delta) => {
                    Some(format!("output {} {:?}", delta.task.0, delta.text))
                }
                EventKind::BackgroundTaskEnded(end) => Some(format!(
                    "ended {} {:?} exit={:?}",
                    end.task.0, end.outcome, end.exit_code
                )),
                EventKind::BackgroundTasksSnapshot(snapshot) => {
                    let mut running: Vec<String> = snapshot
                        .running
                        .iter()
                        .map(|start| {
                            format!(
                                "{}@{}",
                                start.task.0,
                                start.owner.as_ref().map_or("main", |owner| &owner.0)
                            )
                        })
                        .collect();
                    running.sort();
                    Some(format!("snapshot {}", running.join(",")))
                }
                _ => None,
            })
            .collect()
    }

    fn main_command_running_at_turn_end(session: &mut Session) {
        turn(session, "turn/started", "thr_1", "t1", "inProgress");
        item(
            session,
            "thr_1",
            "t1",
            command("exec1", Some("p1"), "inProgress"),
            false,
        );
    }

    #[test]
    fn a_main_command_still_running_at_turn_end_becomes_a_task_before_the_turn_ends() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        let events = note(
            &mut session,
            "item/commandExecution/outputDelta",
            json!({"threadId": "thr_1", "turnId": "t1", "itemId": "exec1", "delta": "ready\n"}),
        );
        // Before it is a task, output belongs to the Step alone.
        assert!(tasks(&events).is_empty());

        let events = turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        assert_eq!(
            tasks(&events),
            [
                "started thr_1:exec1 tool=exec1 owner=main command=sleep 60",
                "output thr_1:exec1 \"ready\\n\"",
            ]
        );
        let started = events
            .iter()
            .position(|event| matches!(event, EventKind::BackgroundTaskStarted(_)))
            .unwrap();
        let ended = events
            .iter()
            .position(|event| matches!(event, EventKind::TurnEnded { .. }))
            .expect("the turn ends");
        assert!(started < ended);

        // Now its output streams to the task as well as the Step.
        let events = note(
            &mut session,
            "item/commandExecution/outputDelta",
            json!({"threadId": "thr_1", "turnId": "t1", "itemId": "exec1", "delta": "more"}),
        );
        assert!(matches!(events[0], EventKind::ToolUpdated { .. }));
        assert_eq!(tasks(&events), ["output thr_1:exec1 \"more\""]);

        let mut done = command("exec1", Some("p1"), "completed");
        done["exitCode"] = json!(0);
        let events = item(&mut session, "thr_1", "t1", done, true);
        assert!(matches!(events[0], EventKind::ToolUpdated { .. }));
        assert_eq!(tasks(&events), ["ended thr_1:exec1 Completed exit=Some(0)"]);
    }

    #[test]
    fn a_command_that_fails_ends_its_task_as_failed() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let mut done = command("exec1", Some("p1"), "failed");
        done["exitCode"] = json!(2);
        let events = item(&mut session, "thr_1", "t1", done, true);
        assert_eq!(tasks(&events), ["ended thr_1:exec1 Failed exit=Some(2)"]);
    }

    #[test]
    fn a_process_id_reused_by_a_later_command_is_a_different_task() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let mut done = command("exec1", Some("p1"), "failed");
        done["exitCode"] = json!(2);
        item(&mut session, "thr_1", "t1", done, true);
        // Codex hands the same process id to the next command.
        turn(&mut session, "turn/started", "thr_1", "t2", "inProgress");
        item(
            &mut session,
            "thr_1",
            "t2",
            command("exec2", Some("p1"), "inProgress"),
            false,
        );
        let events = turn(&mut session, "turn/completed", "thr_1", "t2", "completed");
        assert_eq!(
            tasks(&events),
            ["started thr_1:exec2 tool=exec2 owner=main command=sleep 60"]
        );
    }

    #[test]
    fn a_command_that_ends_inside_its_turn_is_never_a_task() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        let mut done = command("exec1", Some("p1"), "completed");
        done["exitCode"] = json!(0);
        let mut events = item(&mut session, "thr_1", "t1", done, true);
        events.extend(turn(
            &mut session,
            "turn/completed",
            "thr_1",
            "t1",
            "completed",
        ));
        // One with no process is a plain command.
        events.extend(item(
            &mut session,
            "thr_1",
            "t2",
            command("exec2", None, "inProgress"),
            false,
        ));
        events.extend(turn(
            &mut session,
            "turn/completed",
            "thr_1",
            "t2",
            "completed",
        ));
        assert!(tasks(&events).is_empty());
    }

    #[test]
    fn an_interrupted_turn_still_tracks_the_process_it_left_running() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        let events = turn(&mut session, "turn/completed", "thr_1", "t1", "interrupted");
        assert_eq!(
            tasks(&events),
            ["started thr_1:exec1 tool=exec1 owner=main command=sleep 60"]
        );
    }

    #[test]
    fn a_completion_without_a_process_id_still_ends_the_task() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let mut done = command("exec1", None, "completed");
        done["exitCode"] = json!(0);
        let events = item(&mut session, "thr_1", "t1", done, true);
        assert_eq!(tasks(&events), ["ended thr_1:exec1 Completed exit=Some(0)"]);
    }

    #[test]
    fn a_process_id_an_ended_task_gave_up_is_not_stopped_through_it() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        assert_eq!(session.terminal_process("thr_1:exec1").as_deref(), Ok("p1"));
        let mut done = command("exec1", Some("p1"), "completed");
        done["exitCode"] = json!(0);
        item(&mut session, "thr_1", "t1", done, true);
        // Codex hands p1 to the next command; a stop for the first must not reach it.
        assert_eq!(
            session.terminal_process("thr_1:exec1"),
            Err(Refusal::UnknownBackgroundTask)
        );
    }

    #[test]
    fn a_terminal_interaction_from_an_unseen_child_registers_it_first() {
        let mut session = opened();
        session.background.reconcile = true;
        let events = note(
            &mut session,
            "item/commandExecution/terminalInteraction",
            json!({"threadId": "child", "turnId": "c9", "itemId": "execX", "processId": "pX", "stdin": ""}),
        );
        assert!(matches!(events[0], EventKind::SubAgentStarted { .. }));
        assert_eq!(
            tasks(&events),
            ["started child:execX tool=execX owner=child command=-"]
        );
        assert!(
            session
                .terminal_thread(Some(&NativeSubAgentId::new("child")))
                .is_ok()
        );
        let asked = session.take_follow_ups();
        assert_eq!(asked.len(), 2, "the Chat's thread and the child's");
    }

    #[test]
    fn a_failed_round_registers_nothing_and_an_ended_listing_is_not_published() {
        let mut session = opened();
        session.background.reconcile = true;
        turn(&mut session, "turn/started", "child", "c1", "inProgress");
        item(
            &mut session,
            "child",
            "c1",
            command("exec9", Some("p9"), "inProgress"),
            false,
        );
        main_command_running_at_turn_end(&mut session);
        // A round over two threads; the Chat's list names exec1, the child's list fails.
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let mut asked = session
            .take_follow_ups()
            .into_iter()
            .map(|(_, _, call)| call);
        let (main, child) = (asked.next().unwrap(), asked.next().unwrap());
        let events = session.reply(
            &main,
            &list_reply(&[("exec1", "p1"), ("exec2", "p2")], None),
            true,
        );
        assert!(events.is_empty());
        // exec2 ends while the child's page is outstanding, though it was never announced.
        let mut done = command("exec2", Some("p2"), "completed");
        done["exitCode"] = json!(0);
        item(&mut session, "thr_1", "t1", done, true);
        let events = session.reply(&child, &list_reply(&[], None), true);
        assert_eq!(tasks(&events), ["snapshot thr_1:exec1@main"]);

        // A failed round leaves nothing registered: the child's turn end still announces it.
        turn(&mut session, "turn/started", "child", "c2", "inProgress");
        item(
            &mut session,
            "child",
            "c2",
            command("exec7", Some("p7"), "inProgress"),
            false,
        );
        session.take_follow_ups();
        turn(&mut session, "turn/started", "thr_1", "t2", "inProgress");
        turn(&mut session, "turn/completed", "thr_1", "t2", "completed");
        let mut asked = session
            .take_follow_ups()
            .into_iter()
            .map(|(_, _, call)| call);
        let (main, child) = (asked.next().unwrap(), asked.next().unwrap());
        session.reply(&child, &list_reply(&[("exec7", "p7")], None), true);
        let error = Err(crate::json_rpc::RpcError {
            code: -32603,
            message: "no".to_owned(),
            data: Value::Null,
        });
        assert!(session.reply(&main, &error, true).is_empty());
        let events = turn(&mut session, "turn/completed", "child", "c2", "completed");
        assert!(
            tasks(&events)
                .iter()
                .any(|line| line.starts_with("started child:exec7"))
        );
    }

    #[test]
    fn a_page_that_lists_a_terminal_already_ended_this_round_is_ignored() {
        let mut session = opened();
        session.background.reconcile = true;
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let main = session.take_follow_ups().remove(0).2;
        // exec2 ends before the page that captured it as running arrives.
        let mut done = command("exec2", Some("p2"), "completed");
        done["exitCode"] = json!(0);
        item(&mut session, "thr_1", "t1", done, true);
        let events = session.reply(
            &main,
            &list_reply(&[("exec1", "p1"), ("exec2", "p2")], None),
            true,
        );
        assert_eq!(tasks(&events), ["snapshot thr_1:exec1@main"]);
    }

    #[test]
    fn output_that_arrives_while_a_listed_task_is_provisional_follows_the_snapshot() {
        let mut session = opened();
        session.background.reconcile = true;
        turn(&mut session, "turn/started", "child", "c1", "inProgress");
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let mut asked = session
            .take_follow_ups()
            .into_iter()
            .map(|(_, _, call)| call);
        let (main, child) = (asked.next().unwrap(), asked.next().unwrap());
        session.reply(&child, &list_reply(&[("execZ", "pZ")], None), true);
        let events = note(
            &mut session,
            "item/commandExecution/outputDelta",
            json!({"threadId": "child", "turnId": "c1", "itemId": "execZ", "delta": "early"}),
        );
        assert!(tasks(&events).is_empty());
        let events = session.reply(&main, &list_reply(&[], None), true);
        assert_eq!(
            tasks(&events),
            ["snapshot child:execZ@child", "output child:execZ \"early\""]
        );
    }

    #[test]
    fn a_child_run_ending_out_of_turn_asks_for_a_new_round_whether_stopped_or_not() {
        for status in ["completed", "interrupted"] {
            let mut session = opened();
            session.background.reconcile = true;
            turn(&mut session, "turn/started", "child", "c1", "inProgress");
            turn(&mut session, "turn/started", "child", "c2", "inProgress");
            item(
                &mut session,
                "child",
                "c2",
                command("exec9", Some("p9"), "inProgress"),
                false,
            );
            session.take_follow_ups();
            turn(&mut session, "turn/completed", "child", "c2", status);
            assert!(
                !session.take_follow_ups().is_empty(),
                "{status}: a round lists what the run left"
            );
        }
    }

    #[test]
    fn a_process_left_by_an_overlapping_child_run_that_ends_first_is_tracked() {
        let mut session = opened();
        turn(&mut session, "turn/started", "child", "c1", "inProgress");
        turn(&mut session, "turn/started", "child", "c2", "inProgress");
        item(
            &mut session,
            "child",
            "c2",
            command("exec9", Some("p9"), "inProgress"),
            false,
        );
        let events = turn(&mut session, "turn/completed", "child", "c2", "completed");
        assert_eq!(
            tasks(&events),
            ["started child:exec9 tool=exec9 owner=child command=sleep 60"]
        );
    }

    #[test]
    fn a_child_threads_command_is_owned_by_that_sub_agent() {
        let mut session = opened();
        turn(&mut session, "turn/started", "child", "c1", "inProgress");
        item(
            &mut session,
            "child",
            "c1",
            command("exec9", Some("p9"), "inProgress"),
            false,
        );
        // The Chat's own turn ending takes nothing of the child's.
        main_command_running_at_turn_end(&mut session);
        let events = turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        assert_eq!(
            tasks(&events),
            ["started thr_1:exec1 tool=exec1 owner=main command=sleep 60"]
        );

        let events = note(
            &mut session,
            "item/commandExecution/outputDelta",
            json!({"threadId": "child", "turnId": "c1", "itemId": "exec9", "delta": "x"}),
        );
        assert!(tasks(&events).is_empty());
        let events = turn(&mut session, "turn/completed", "child", "c1", "completed");
        assert_eq!(
            tasks(&events),
            [
                "started child:exec9 tool=exec9 owner=child command=sleep 60",
                "output child:exec9 \"x\"",
            ]
        );
        // The task is announced before its owner's run ends.
        let started = events
            .iter()
            .position(|event| matches!(event, EventKind::BackgroundTaskStarted(_)))
            .unwrap();
        let ended = events
            .iter()
            .position(|event| matches!(event, EventKind::SubAgentEnded { .. }))
            .unwrap();
        assert!(started < ended);

        let events = note(
            &mut session,
            "item/commandExecution/outputDelta",
            json!({"threadId": "child", "turnId": "c1", "itemId": "exec9", "delta": "y"}),
        );
        assert_eq!(tasks(&events), ["output child:exec9 \"y\""]);
        let mut done = command("exec9", Some("p9"), "completed");
        done["exitCode"] = json!(0);
        let events = item(&mut session, "child", "c1", done, true);
        assert_eq!(tasks(&events), ["ended child:exec9 Completed exit=Some(0)"]);
    }

    #[test]
    fn a_stopped_child_run_promotes_nothing() {
        let mut session = opened();
        turn(&mut session, "turn/started", "child", "c1", "inProgress");
        item(
            &mut session,
            "child",
            "c1",
            command("exec9", Some("p9"), "inProgress"),
            false,
        );
        let events = turn(&mut session, "turn/completed", "child", "c1", "interrupted");
        assert!(tasks(&events).is_empty());
        assert!(events.iter().any(|event| matches!(
            event,
            EventKind::SubAgentEnded {
                outcome: SubAgentOutcome::Stopped(_),
                ..
            }
        )));
    }

    #[test]
    fn a_terminal_interaction_makes_a_task_of_a_process_after_its_turn_or_never_seen() {
        let mut session = opened();
        session.background.reconcile = true;
        main_command_running_at_turn_end(&mut session);
        // In the turn that started it, the turn's end decides.
        let events = note(
            &mut session,
            "item/commandExecution/terminalInteraction",
            json!({"threadId": "thr_1", "turnId": "t1", "itemId": "exec1", "processId": "p1", "stdin": "q"}),
        );
        assert!(tasks(&events).is_empty());
        // A later turn writes to it: it outlived its turn.
        let events = note(
            &mut session,
            "item/commandExecution/terminalInteraction",
            json!({"threadId": "thr_1", "turnId": "t2", "itemId": "exec1", "processId": "p1", "stdin": ""}),
        );
        assert_eq!(
            tasks(&events),
            ["started thr_1:exec1 tool=exec1 owner=main command=sleep 60"]
        );
        assert!(session.take_follow_ups().is_empty());
        // The same process again says nothing new.
        let events = note(
            &mut session,
            "item/commandExecution/terminalInteraction",
            json!({"threadId": "thr_1", "turnId": "t3", "itemId": "exec1", "processId": "p1", "stdin": ""}),
        );
        assert!(tasks(&events).is_empty());

        // One never seen start is a task too, and Codex is asked about it.
        turn(&mut session, "turn/started", "child", "c8", "inProgress");
        let events = note(
            &mut session,
            "item/commandExecution/terminalInteraction",
            json!({"threadId": "child", "turnId": "c9", "itemId": "execX", "processId": "pX", "stdin": ""}),
        );
        assert_eq!(
            tasks(&events),
            ["started child:execX tool=execX owner=child command=-"]
        );
        let asked = session.take_follow_ups();
        assert_eq!(asked.len(), 2, "the Chat's thread and the child's");
        assert_eq!(asked[0].0, "thread/backgroundTerminals/list");
    }

    fn list_reply(terminals: &[(&str, &str)], next: Option<&str>) -> crate::json_rpc::Reply {
        let data: Vec<Value> = terminals
            .iter()
            .map(|(item, process)| {
                json!({"itemId": item, "processId": process, "command": "sleep 60", "cwd": "/work",
                       "osPid": null, "cpuPercent": null, "rssKb": null})
            })
            .collect();
        Ok(json!({"data": data, "nextCursor": next}))
    }

    #[test]
    fn a_turn_end_with_a_running_process_lists_every_thread_and_reports_one_snapshot() {
        let mut session = opened();
        session.background.reconcile = true;
        turn(&mut session, "turn/started", "child", "c1", "inProgress");
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");

        let asked = session.take_follow_ups();
        let threads: Vec<&str> = asked
            .iter()
            .map(|(method, params, _)| {
                assert_eq!(method, "thread/backgroundTerminals/list");
                params["threadId"].as_str().unwrap()
            })
            .collect();
        assert_eq!(threads, ["thr_1", "child"]);
        let mut calls = asked.into_iter().map(|(_, _, call)| call);
        let (main, child) = (calls.next().unwrap(), calls.next().unwrap());

        // The Chat's thread has a second page.
        let events = session.reply(&main, &list_reply(&[("exec1", "p1")], Some("c2")), true);
        assert!(events.is_empty());
        let more = session.take_follow_ups();
        assert_eq!(more.len(), 1);
        assert_eq!(more[0].1, json!({"threadId": "thr_1", "cursor": "c2"}));
        let events = session.reply(&child, &list_reply(&[("exec9", "p9")], None), true);
        assert!(events.is_empty(), "not until every page is in");
        let events = session.reply(&more[0].2, &list_reply(&[("exec3", "p3")], None), true);
        assert_eq!(
            tasks(&events),
            ["snapshot child:exec9@child,thr_1:exec1@main,thr_1:exec3@main"]
        );

        // What it listed streams and ends like any task.
        let events = note(
            &mut session,
            "item/commandExecution/outputDelta",
            json!({"threadId": "child", "turnId": "c1", "itemId": "exec9", "delta": "z"}),
        );
        assert_eq!(tasks(&events), ["output child:exec9 \"z\""]);
    }

    #[test]
    fn a_failed_or_superseded_round_reports_nothing() {
        let mut session = opened();
        session.background.reconcile = true;
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let first = session.take_follow_ups().remove(0).2;
        let error = Err(crate::json_rpc::RpcError {
            code: -32603,
            message: "no".to_owned(),
            data: Value::Null,
        });
        assert!(session.reply(&first, &error, true).is_empty());

        // A newer round replaces an older one, whose late reply is ignored.
        turn(&mut session, "turn/started", "thr_1", "t2", "inProgress");
        turn(&mut session, "turn/completed", "thr_1", "t2", "completed");
        let second = session.take_follow_ups().remove(0).2;
        turn(&mut session, "turn/started", "thr_1", "t3", "inProgress");
        turn(&mut session, "turn/completed", "thr_1", "t3", "completed");
        let third = session.take_follow_ups().remove(0).2;
        assert!(
            session
                .reply(&second, &list_reply(&[], None), true)
                .is_empty()
        );
        let events = session.reply(&third, &list_reply(&[("exec1", "p1")], None), true);
        assert_eq!(tasks(&events), ["snapshot thr_1:exec1@main"]);
    }

    #[test]
    fn nothing_is_listed_when_no_process_is_tracked() {
        let mut session = opened();
        session.background.reconcile = true;
        turn(&mut session, "turn/started", "thr_1", "t1", "inProgress");
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        assert!(session.take_follow_ups().is_empty());
    }

    #[test]
    fn a_terminate_that_took_ends_the_task_as_the_persons() {
        let mut session = opened();
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let call = Call::Terminate {
            task: "thr_1:exec1".to_owned(),
        };
        assert!(
            session
                .reply(&call, &Ok(json!({"terminated": false})), false)
                .is_empty()
        );
        let events = session.reply(&call, &Ok(json!({"terminated": true})), false);
        assert_eq!(
            tasks(&events),
            ["ended thr_1:exec1 Stopped(Person) exit=None"]
        );
        // Codex's own completion afterwards is not a second end.
        let mut done = command("exec1", Some("p1"), "failed");
        done["exitCode"] = json!(137);
        assert!(tasks(&item(&mut session, "thr_1", "t1", done, true)).is_empty());
    }

    #[test]
    fn cleaning_a_child_ends_its_tasks_and_no_other() {
        let mut session = opened();
        turn(&mut session, "turn/started", "child", "c1", "inProgress");
        item(
            &mut session,
            "child",
            "c1",
            command("exec9", Some("p9"), "inProgress"),
            false,
        );
        turn(&mut session, "turn/completed", "child", "c1", "completed");
        main_command_running_at_turn_end(&mut session);
        turn(&mut session, "turn/completed", "thr_1", "t1", "completed");
        let call = Call::Clean {
            thread: "child".to_owned(),
        };
        let events = session.reply(&call, &Ok(json!({})), false);
        assert_eq!(
            tasks(&events),
            ["ended child:exec9 Stopped(Person) exit=None"]
        );
        let _ = (
            BackgroundTaskOutcome::Completed,
            BackgroundTaskStopper::Person,
        );
    }

    // -- through the runtime ------------------------------------------------------------

    fn stop(task: &str, owner: Option<&str>) -> StopBackgroundTaskRequest {
        StopBackgroundTaskRequest {
            generation: GENERATION,
            task: NativeBackgroundTaskId::new(task),
            owner: owner.map(NativeSubAgentId::new),
        }
    }

    async fn stop_answered(
        peer: &mut Peer,
        runtime: &Arc<dyn HarnessRuntime>,
        request: StopBackgroundTaskRequest,
        thread: &str,
        process: &str,
        reply: &str,
    ) -> StopBackgroundTaskOutcome {
        let answering = async {
            let written = peer.written().await;
            assert_eq!(written["method"], "thread/backgroundTerminals/terminate");
            assert_eq!(
                written["params"],
                json!({"threadId": thread, "processId": process})
            );
            let id = written["id"].clone();
            peer.send(&format!("{{\"id\":{id},{reply}}}\n")).await;
        };
        let (outcome, ()) = tokio::join!(runtime.stop_background_task(request), answering);
        outcome
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_one_task_terminates_its_process_on_the_thread_that_runs_it() {
        let (mut peer, runtime, mut events) = open().await;
        // A task is named by its item, whatever process it runs; an unknown one is not running.
        let outcome = runtime
            .stop_background_task(stop("thr_1:exec1", None))
            .await;
        assert_eq!(outcome, StopBackgroundTaskOutcome::NotRunning);
        for frame in [
            json!({"method":"turn/started","params":{"threadId":"thr_1","turn":{"id":"t1"}}}),
            json!({"method":"item/started","params":{"item":command("exec1", Some("p1"), "inProgress"),"threadId":"thr_1","turnId":"t1"}}),
            json!({"method":"turn/completed","params":{"threadId":"thr_1","turn":{"id":"t1","status":"completed","items":[],"error":null}}}),
            json!({"method":"turn/started","params":{"threadId":"child","turn":{"id":"c1"}}}),
            json!({"method":"item/started","params":{"item":command("exec9", Some("p9"), "inProgress"),"threadId":"child","turnId":"c1"}}),
            json!({"method":"turn/completed","params":{"threadId":"child","turn":{"id":"c1","status":"completed","items":[],"error":null}}}),
        ] {
            peer.send(&format!("{frame}\n")).await;
        }
        drain(&mut events).await;
        // The Chat's own thread.
        let outcome = stop_answered(
            &mut peer,
            &runtime,
            stop("thr_1:exec1", None),
            "thr_1",
            "p1",
            r#""result":{"terminated":true}"#,
        )
        .await;
        assert_eq!(outcome, StopBackgroundTaskOutcome::Asked);
        // Its process id is no longer its own: a second stop writes nothing.
        assert_eq!(
            runtime
                .stop_background_task(stop("thr_1:exec1", None))
                .await,
            StopBackgroundTaskOutcome::NotRunning
        );
        peer.assert_nothing_written().await;
        for frame in [
            json!({"method":"turn/started","params":{"threadId":"thr_1","turn":{"id":"t2"}}}),
            json!({"method":"item/started","params":{"item":command("exec2", Some("p2"), "inProgress"),"threadId":"thr_1","turnId":"t2"}}),
            json!({"method":"item/started","params":{"item":command("exec3", Some("p3"), "inProgress"),"threadId":"thr_1","turnId":"t2"}}),
            json!({"method":"turn/completed","params":{"threadId":"thr_1","turn":{"id":"t2","status":"completed","items":[],"error":null}}}),
        ] {
            peer.send(&format!("{frame}\n")).await;
        }
        drain(&mut events).await;
        // A sub-agent's: the child must be one the Chat knows.
        let outcome = stop_answered(
            &mut peer,
            &runtime,
            stop("child:exec9", Some("child")),
            "child",
            "p9",
            r#""result":{"terminated":false}"#,
        )
        .await;
        assert_eq!(outcome, StopBackgroundTaskOutcome::NotRunning);
        let outcome = stop_answered(
            &mut peer,
            &runtime,
            stop("thr_1:exec2", None),
            "thr_1",
            "p2",
            r#""error":{"code":-32603,"message":"no such terminal"}"#,
        )
        .await;
        assert!(matches!(outcome, StopBackgroundTaskOutcome::Refused { .. }));
        let outcome = stop_answered(
            &mut peer,
            &runtime,
            stop("thr_1:exec3", None),
            "thr_1",
            "p3",
            r#""result":{}"#,
        )
        .await;
        assert_eq!(outcome, StopBackgroundTaskOutcome::Unconfirmed);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stop_for_an_unknown_owner_or_an_old_generation_writes_nothing() {
        let (mut peer, runtime, _events) = open().await;
        assert_eq!(
            runtime
                .stop_background_task(stop("nobody:exec9", Some("nobody")))
                .await,
            StopBackgroundTaskOutcome::NotSent(Refusal::UnknownSubAgent)
        );
        let mut stale = stop("thr_1:exec1", None);
        stale.generation = RuntimeGeneration(1);
        assert_eq!(
            runtime.stop_background_task(stale).await,
            StopBackgroundTaskOutcome::NotSent(Refusal::StaleGeneration {
                current: GENERATION
            })
        );
        peer.assert_nothing_written().await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_connection_writes_the_round_a_turn_end_asks_for_and_reports_its_snapshot() {
        let (mut peer, io) = pipes();
        peer.load(fixture!("handshake"));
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
        let options = Options {
            reconcile_terminals: true,
            ..options()
        };
        let (opened, ()) = tokio::join!(open_over(io, &request, options), peer.play());
        let mut opened = opened.expect("the handshake succeeds");
        drain(&mut opened.events).await;
        for frame in [
            json!({"method":"turn/started","params":{"threadId":"thr_1","turn":{"id":"t1"}}}),
            json!({"method":"item/started","params":{"item":command("exec1", Some("p1"), "inProgress"),"threadId":"thr_1","turnId":"t1"}}),
            json!({"method":"turn/completed","params":{"threadId":"thr_1","turn":{"id":"t1","status":"completed","items":[],"error":null}}}),
        ] {
            peer.send(&format!("{frame}\n")).await;
        }
        let written = peer.written().await;
        assert_eq!(written["method"], "thread/backgroundTerminals/list");
        assert_eq!(written["params"], json!({"threadId": "thr_1"}));
        let id = written["id"].clone();
        let reply = json!({"id": id, "result": {
            "data": [{"itemId":"exec1","processId":"p1","command":"sleep 60","cwd":"/work",
                      "osPid":1,"cpuPercent":0.0,"rssKb":10}],
            "nextCursor": null}});
        peer.send(&format!("{reply}\n")).await;
        let seen = drain(&mut opened.events).await;
        assert_eq!(
            tasks(&seen),
            [
                "started thr_1:exec1 tool=exec1 owner=main command=sleep 60",
                "snapshot thr_1:exec1@main",
            ]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn browser_login_waits_for_its_own_attempt_and_verifies_the_system_account() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("browser_login"));
    let (_cancel, mut cancellation) = tokio::sync::oneshot::channel();
    let (outcome, ()) = tokio::join!(
        super::login::sign_in_over(io, options(), &mut cancellation, |url| {
            assert_eq!(
                url,
                "https://auth.openai.com/oauth/authorize?state=synthetic"
            );
            true
        }),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_eq!(outcome, super::CodexSignIn::SignedIn);
}

#[tokio::test(start_paused = true)]
async fn browser_login_returns_canceled_even_if_codex_sends_a_late_success() {
    let (mut peer, io) = pipes();
    peer.load(fixture!("browser_login_cancel"));
    let (cancel, mut cancellation) = tokio::sync::oneshot::channel();
    let (outcome, ()) = tokio::join!(
        super::login::sign_in_over(io, options(), &mut cancellation, |_| {
            assert!(cancel.send(()).is_ok());
            true
        }),
        async {
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_eq!(outcome, super::CodexSignIn::Canceled);
}

#[tokio::test(start_paused = true)]
async fn browser_login_canceled_before_start_replies_never_opens_a_browser() {
    let (mut peer, io) = pipes();
    peer.load(
        &fixture!("browser_login")
            .lines()
            .take(5)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let (cancel, mut cancellation) = tokio::sync::oneshot::channel();
    let (outcome, ()) = tokio::join!(
        super::login::sign_in_over(io, options(), &mut cancellation, |_| {
            panic!("canceling must prevent the browser opening")
        }),
        async {
            peer.play().await;
            assert!(cancel.send(()).is_ok());
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_eq!(outcome, super::CodexSignIn::Canceled);
}

#[tokio::test(start_paused = true)]
async fn browser_login_canceled_during_verification_ignores_the_late_account() {
    let (mut peer, io) = pipes();
    peer.load(
        &fixture!("browser_login")
            .lines()
            .take(9)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let (cancel, mut cancellation) = tokio::sync::oneshot::channel();
    let (outcome, ()) = tokio::join!(
        super::login::sign_in_over(io, options(), &mut cancellation, |_| true),
        async {
            peer.play().await;
            assert!(cancel.send(()).is_ok());
            peer.load(concat!(
                r#"{"client":{"id":4,"method":"account/login/cancel","params":{"loginId":"this-attempt"}}}"#, "\n",
                r#"{"server":{"id":3,"result":{"account":{"type":"chatgpt"},"requiresOpenaiAuth":true}}}"#, "\n",
                r#"{"server":{"id":4,"result":{"status":"notFound"}}}"#, "\n",
            ));
            peer.play().await;
            assert!(peer.stdin_closed().await);
            peer.exit(0);
        }
    );
    assert_eq!(outcome, super::CodexSignIn::Canceled);
}

#[tokio::test(start_paused = true)]
async fn branching_calls_thread_fork_inclusively_and_rejects_same_thread_or_error() {
    let (mut peer, io) = pipes();
    let request = OpenRequest {
        secret: None,
        generation: GENERATION,
        chat_id: "chat-branch".into(),
        working_directory: PathBuf::from("/work/chat-1"),
        session: SessionStart::Branch {
            session: NativeSessionId::new("thr_source"),
            up_to: "turn_prev".into(),
        },
        unattended: None,
        isolate_memory: false,
        scratchpad: None,
        design_tool: false,
        draft_only: false,
        ticketd_cli: None,
        codex_account: None,
        taken_over: false,
        recorded_settings: None,
        settings: StartSettings {
            model: Some("gpt-5".into()),
            ..StartSettings::default()
        },
    };
    let (opened, ()) = tokio::join!(open_over(io, &request, options()), async {
        let init = peer.written().await;
        assert_eq!(init["method"], "initialize");
        peer.send(&format!(
            "{}\n",
            json!({"id": init["id"], "result": {"userAgent": "codex-cli/0.177.4", "platformOs": "macos"}})
        ))
        .await;
        let _initialized = peer.written().await;
        let fork = peer.written().await;
        assert_eq!(fork["method"], "thread/fork");
        assert_eq!(
            fork["params"],
            json!({
                "threadId": "thr_source",
                "lastTurnId": "turn_prev",
                "cwd": "/work/chat-1",
                "excludeTurns": true,
                "model": "gpt-5",
            })
        );
        peer.send(&format!(
            "{}\n",
            json!({
                "id": fork["id"],
                "result": {
                    "thread": {"id": "thr_forked", "cliVersion": "0.177.4"},
                    "model": "gpt-5",
                    "approvalPolicy": "on-request",
                    "sandbox": {"type": "workspaceWrite"},
                }
            })
        ))
        .await;
    });
    let mut opened = opened.expect("fork succeeds");
    let seen = drain(&mut opened.events).await;
    assert!(seen.iter().any(|event| matches!(
        event,
        EventKind::SessionIdentified { native_session } if native_session.0 == "thr_forked"
    )));

    // Same thread ID returned by server must be refused so the source Chat is never mutated.
    let (mut peer, io) = pipes();
    let (same_err, ()) = tokio::join!(open_over(io, &request, options()), async {
        let init = peer.written().await;
        peer.send(&format!(
            "{}\n",
            json!({"id": init["id"], "result": {"userAgent": "codex-cli/0.177.4", "platformOs": "macos"}})
        ))
        .await;
        let _initialized = peer.written().await;
        let fork = peer.written().await;
        peer.send(&format!(
            "{}\n",
            json!({
                "id": fork["id"],
                "result": {"thread": {"id": "thr_source", "cliVersion": "0.177.4"}}
            })
        ))
        .await;
    });
    assert!(same_err.is_err());

    // Error response maps to Problem.
    let (mut peer, io) = pipes();
    let (rpc_err, ()) = tokio::join!(open_over(io, &request, options()), async {
        let init = peer.written().await;
        peer.send(&format!(
            "{}\n",
            json!({"id": init["id"], "result": {"userAgent": "codex-cli/0.177.4", "platformOs": "macos"}})
        ))
        .await;
        let _initialized = peer.written().await;
        let fork = peer.written().await;
        peer.send(&format!(
            "{}\n",
            json!({
                "id": fork["id"],
                "error": {"code": -32600, "message": "no rollout found for thread id thr_source"}
            })
        ))
        .await;
    });
    let err = rpc_err.expect_err("fork error");
    assert_eq!(err.kind, ProblemKind::NativeHistoryUnavailable);
}

#[test]
fn version_from_user_agent_parses_only_first_token() {
    assert_eq!(
        super::runtime::version_from_user_agent(
            "ticketd/0.177.4 (Windows 10.0.26200; x86_64) dumb (ticketd; 0.2.0)"
        )
        .as_deref(),
        Some("0.177.4")
    );
    assert_eq!(super::runtime::version_from_user_agent("fixture"), None);
    assert_eq!(
        super::runtime::version_from_user_agent("fixture (Windows 10.0.26200; x86_64)"),
        None
    );
    assert_eq!(super::runtime::version_from_user_agent("/0.177.4"), None);
}

#[tokio::test]
async fn open_target_rejects_system_and_profile_account_mismatches() {
    let adapter = CodexAdapter::with_executable("/nonexistent-codex");
    let account = ticketd_core::CodexAccount {
        id: uuid::Uuid::new_v4(),
        name: "Work".to_owned(),
        recovery: None,
    };
    let req = |codex_account: Option<ticketd_core::CodexAccount>| crate::OpenRequest {
        secret: None,
        generation: RuntimeGeneration(1),
        chat_id: "mismatch-chat".to_owned(),
        codex_account,
        working_directory: PathBuf::from("."),
        session: SessionStart::New,
        unattended: None,
        settings: StartSettings::default(),
        recorded_settings: None,
        ticketd_cli: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        design_tool: false,
        draft_only: false,
    };
    let sys_err = adapter
        .open_target(
            crate::HarnessTarget::system("codex"),
            req(Some(account.clone())),
        )
        .await
        .expect_err("system target must reject named codex_account");
    assert!(sys_err.message.contains("system Codex"));

    let profile_err = adapter
        .open_target(
            crate::HarnessTarget::profile("codex", uuid::Uuid::new_v4()),
            req(Some(account)),
        )
        .await
        .expect_err("mismatched profile target must be rejected");
    assert!(profile_err.message.contains("does not match"));
}

#[tokio::test]
async fn warm_pool_closes_stdin_on_parked_drop_and_inflight_cancel() {
    let (mut peer, io) = pipes();
    let pool = super::warm::WarmPool::new(Duration::from_secs(30));
    let key = super::warm::WarmKey {
        executable: PathBuf::from("/fake/codex"),
        home: None,
        experimental: false,
    };
    peer.load(concat!(
        r#"{"client":{"id":1,"method":"initialize","params":{"clientInfo":{"name":"ticketd","title":"ticketd","version":"0.0.0-test"}}}}"#, "\n",
        r#"{"server":{"id":1,"result":{"userAgent":"ticketd/0.177.4"}}}"#, "\n",
        r#"{"client":{"method":"initialized"}}"#, "\n",
    ));
    let io_slot = std::sync::Mutex::new(Some(io));
    let (res, ()) = tokio::join!(
        pool.run(
            key.clone(),
            options(),
            || io_slot.lock().unwrap().take().ok_or_else(|| "used".into()),
            |_, _| async { super::warm::OpOutcome::Ok(()) },
        ),
        async {
            peer.play().await;
        }
    );
    res.unwrap();
    drop(pool);
    assert!(
        peer.stdin_closed().await,
        "dropping WarmPool with a parked entry must close stdin"
    );
    peer.exit(0);

    // Dropping an in-flight WarmPool::run during initialize must close stdin too.
    let (mut peer2, io2) = pipes();
    let pool2 = super::warm::WarmPool::new(Duration::from_secs(30));
    let io_slot2 = std::sync::Mutex::new(Some(io2));
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let started_tx = std::sync::Mutex::new(Some(started_tx));
    {
        let run = Box::pin(pool2.run(
            key,
            options(),
            || {
                if let Some(tx) = started_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                io_slot2.lock().unwrap().take().ok_or_else(|| "used".into())
            },
            |_, _| async { super::warm::OpOutcome::Ok(()) },
        ));
        tokio::select! {
            _ = run => panic!("run should stay waiting on initialize"),
            _ = started_rx => {
                let _ = tokio::time::timeout(Duration::from_millis(50), peer2.written()).await;
            }
        }
    }
    assert!(
        peer2.stdin_closed().await,
        "cancelling in-flight WarmPool::run must close stdin"
    );
    peer2.exit(0);
}

#[test]
fn apply_limits_pins_account_wide_codex_bucket_first() {
    let mut usage = crate::HarnessUsage::empty(crate::UsageState::Unavailable);
    super::usage::apply_limits(
        &mut usage,
        &json!({
            "rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 10, "windowDurationMins": 300}
            },
            "rateLimitsByLimitId": {
                "aaa_model": {
                    "limitId": "aaa_model",
                    "limitName": "Alpha",
                    "primary": {"usedPercent": 55, "windowDurationMins": 300}
                },
                "codex": {
                    "limitId": "codex",
                    "primary": {"usedPercent": 10, "windowDurationMins": 300}
                }
            }
        }),
    );
    assert_eq!(usage.state, crate::UsageState::Reported);
    assert_eq!(usage.windows[0].label, "Session");
    assert_eq!(usage.windows[0].used_percent, 10.0);
    assert_eq!(usage.windows[1].label, "Alpha session");
}

#[test]
fn rate_limits_updated_notification_emits_live_event() {
    let mut session = Session::default();
    let events = session.notification(
        "account/rateLimits/updated",
        &json!({
            "rateLimits": {
                "limitId": "codex",
                "primary": {"usedPercent": 42.5, "windowDurationMins": 300, "resetsAt": 253402300799_i64}
            }
        }),
    );
    match events.as_slice() {
        [EventKind::RateLimitsUpdated(update)] => {
            assert!(update.replaces_all);
            assert_eq!(update.windows.len(), 1);
            assert_eq!(update.windows[0].label, "Session");
            assert_eq!(update.windows[0].used_percent_x100, Some(4250));
            assert_eq!(update.windows[0].scope, Some(crate::UsageScope::Account));
        }
        other => panic!("expected RateLimitsUpdated, got {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn list_all_stops_on_ab_cycle_and_caps_runaway_pages() {
    let (mut peer, io) = pipes();
    peer.load(concat!(
        r#"{"client":{"id":1,"method":"initialize","params":{"clientInfo":{"name":"ticketd","title":"ticketd","version":"0.0.0-test"}}}}"#, "\n",
        r#"{"server":{"id":1,"result":{"userAgent":"fixture"}}}"#, "\n",
        r#"{"client":{"method":"initialized"}}"#, "\n",
        r#"{"client":{"id":2,"method":"model/list","params":{}}}"#, "\n",
        r#"{"server":{"id":2,"result":{"data":[{"id":"m1"}],"nextCursor":"A"}}}"#, "\n",
        r#"{"client":{"id":3,"method":"model/list","params":{"cursor":"A"}}}"#, "\n",
        r#"{"server":{"id":3,"result":{"data":[{"id":"m2"}],"nextCursor":"B"}}}"#, "\n",
        r#"{"client":{"id":4,"method":"model/list","params":{"cursor":"B"}}}"#, "\n",
        r#"{"server":{"id":4,"result":{"data":[{"id":"m3"}],"nextCursor":"A"}}}"#, "\n",
        r#"{"client":{"id":5,"method":"permissionProfile/list","params":{}}}"#, "\n",
        r#"{"server":{"id":5,"error":{"code":-32601,"message":"unsupported"}}}"#, "\n",
    ));
    let (listed, ()) = tokio::join!(probe_options(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });
    let listed = listed.expect("A->B->A cycle should terminate cleanly");
    assert_eq!(listed.models.len(), 3);

    // Runaway unique cursors exceed MAX_LIST_PAGES and return an error.
    let (mut peer2, io2) = pipes();
    let mut script = vec![
        r#"{"client":{"id":1,"method":"initialize","params":{"clientInfo":{"name":"ticketd","title":"ticketd","version":"0.0.0-test"}}}}"#.to_owned(),
        r#"{"server":{"id":1,"result":{"userAgent":"fixture"}}}"#.to_owned(),
        r#"{"client":{"method":"initialized"}}"#.to_owned(),
    ];
    for page in 0..super::runtime::MAX_LIST_PAGES {
        let id = page + 2;
        let cursor = if page == 0 {
            "{}".to_owned()
        } else {
            format!(r#"{{"cursor":"c{}"}}"#, page - 1)
        };
        script.push(format!(
            r#"{{"client":{{"id":{id},"method":"model/list","params":{cursor}}}}}"#
        ));
        script.push(format!(
            r#"{{"server":{{"id":{id},"result":{{"data":[],"nextCursor":"c{page}"}}}}}}"#
        ));
    }
    peer2.load(&script.join("\n"));
    let (capped, ()) = tokio::join!(probe_options(io2, options()), async {
        peer2.play().await;
        assert!(peer2.stdin_closed().await);
        peer2.exit(0);
    });
    assert!(capped.unwrap_err().contains("too many pages"));
}

#[tokio::test(start_paused = true)]
async fn probe_options_and_skills_enforce_overall_check_timeout() {
    let (mut peer, io) = pipes();
    peer.load(concat!(
        r#"{"client":{"id":1,"method":"initialize","params":{"clientInfo":{"name":"ticketd","title":"ticketd","version":"0.0.0-test"}}}}"#, "\n",
    ));
    let (listed, ()) = tokio::join!(probe_options(io, options()), async {
        peer.play().await;
        assert!(peer.stdin_closed().await);
        peer.exit(0);
    });
    assert!(listed.unwrap_err().contains("too long"));

    let (mut peer2, io2) = pipes();
    peer2.load(concat!(
        r#"{"client":{"id":1,"method":"initialize","params":{"clientInfo":{"name":"ticketd","title":"ticketd","version":"0.0.0-test"}}}}"#, "\n",
    ));
    let (skills, ()) = tokio::join!(probe_skills(io2, options(), Path::new("/work")), async {
        peer2.play().await;
        assert!(peer2.stdin_closed().await);
        peer2.exit(0);
    });
    assert!(skills.unwrap_err().contains("too long"));
}

/// A template builder's Chat is a person's own, and still opens as tightly as an agent
/// with every switch off: no shell, no environment, read-only, only ticketd's tool.
#[tokio::test(start_paused = true)]
async fn a_template_builders_thread_is_left_with_ticketds_tool_alone() {
    let mut config = super::personal_tools_off(None);
    let switches = super::switch_overrides(&crate::contract::draft_only_tools().tools);
    config
        .as_object_mut()
        .unwrap()
        .extend(switches.as_object().unwrap().clone());
    let script = fixture!("unattended_no_environment")
        .replace("\"model\":\"gpt-test\",\"config\"", "\"config\"")
        .replace("$CONFIG", &config.to_string())
        .replace(
            "$SPEC",
            &super::ticket_tool::spec(super::ticket_tool::Scope::Everything).to_string(),
        )
        .replace(
            "$INSTRUCTIONS",
            &json!(super::ticket_tool::INSTRUCTIONS).to_string(),
        );
    let (mut peer, io) = pipes();
    peer.load(&script);
    let request = OpenRequest {
        ticketd_cli: Some(PathBuf::from("/bin/ticketd")),
        draft_only: true,
        ..open_request(SessionStart::New)
    };

    let (opened, ()) = tokio::join!(open_over(io, &request, options()), peer.play());

    opened.expect("the thread opens");
}

#[test]
fn approval_preview_uses_only_the_matching_codex_file_item() {
    use super::mapping::Call;
    use crate::InteractionKind;
    let mut session = Session::default();
    session.reply(
        &Call::OpenThread,
        &Ok(json!({"thread": {"id": "main"}})),
        false,
    );
    for (thread, proposed) in [("main", "main proposal"), ("child", "child proposal")] {
        session.notification(
            "item/started",
            &json!({"threadId": thread, "turnId": "one", "item": {
                "type": "fileChange", "id": "edit", "status": "inProgress",
                "changes": [{"path": "notes.txt", "kind": {"type": "add"}, "diff": proposed}]
            }}),
        );
    }
    for (id, thread, turn, expected) in [
        (1, "child", "one", Some("child proposal")),
        (2, "main", "other", None),
        (3, "main", "one", Some("main proposal")),
    ] {
        let (events, answer) = session.server_request(
            &json!(id),
            "item/fileChange/requestApproval",
            &json!({"threadId": thread, "turnId": turn, "itemId": "edit"}),
        );
        assert!(answer.is_none());
        let Some(EventKind::InteractionRequested(request)) = events.last() else {
            panic!("expected an approval");
        };
        let InteractionKind::Approval {
            proposed_edits: Some(edits),
            ..
        } = &request.kind
        else {
            panic!("expected a file edit approval");
        };
        assert_eq!(
            edits
                .first()
                .map(|edit| edit.hunks[0].lines[0].text.as_str()),
            expected,
        );
        assert_eq!(
            request.owner.as_ref().map(|agent| agent.0.as_str()),
            (thread == "child").then_some(thread)
        );
    }
}
