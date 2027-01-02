use std::{path::PathBuf, time::Duration};

use serde_json::{Value, json};
use ticketd_core::ChatAttachmentContent;

use crate::conformance::{GENERATION, drain, open_request, start_turn};
use crate::scripted::{Peer, pipes};
use crate::{
    ApprovalOptionKind, DeliveryEvidence, DispatchOutcome, EventKind, HarnessSettings,
    InteractionAnswer, InteractionKind, InteractionResponse, NativeSessionId, OpenRequest,
    OpenedRuntime, ProblemKind, Refusal, RespondOutcome, SessionStart, SettingChange, SettingKey,
    SettingOutcome, TurnOutcome,
};

use super::{ANTIGRAVITY, runtime, settings};

const PROMPT: &str = include_str!("../../tests/fixtures/antigravity/prompt.jsonl");
const SUB_AGENT: &str = include_str!("../../tests/fixtures/antigravity/sub_agent.jsonl");
const QUESTION: &str = include_str!("../../tests/fixtures/antigravity/question.jsonl");
const MODES: &str = include_str!("../../tests/fixtures/antigravity/session-modes.jsonl");
const RESUME: &str = include_str!("../../tests/fixtures/antigravity/resume-own-settings.jsonl");
const MISSING_RESUME: &str =
    include_str!("../../tests/fixtures/antigravity/resume-missing-session.jsonl");
const SIGNED_OUT: &str = include_str!("../../tests/fixtures/antigravity/signed-out.jsonl");
const QUOTA_DIAGNOSTIC: &str = "\n⚠ agent executor error: generating and executing: Error 429, Message: Synthetic fixture quota exhausted for this test., Status: RESOURCE_EXHAUSTED, Details: []\n";
const INDIVIDUAL_QUOTA_WARNING: &str = "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 123h55m49s.\n";
const PNG_BASE64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aensAAAAASUVORK5CYII=";

fn screenshot() -> ChatAttachmentContent {
    ChatAttachmentContent::from_image_data_url(
        "screen.png",
        &format!("data:image/png;base64,{PNG_BASE64}"),
    )
    .unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn inspection_disables_auto_updates_for_its_version_probe() {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use crate::{HarnessAdapter, Inspection};

    const CHILD: &str = "TICKETD_TEST_ANTIGRAVITY_VERSION_PROBE";
    const TEST: &str = "antigravity::tests::inspection_disables_auto_updates_for_its_version_probe";
    if std::env::var_os(CHILD).is_some() {
        let inspection = super::Antigravity::default().inspect().await;
        assert!(
            matches!(
                &inspection,
                Inspection::Installed { version: Some(version), .. } if version == "agy 1.5.15"
            ),
            "{inspection:?}"
        );
        assert_eq!(std::env::var("AGY_CLI_DISABLE_AUTO_UPDATE").unwrap(), "0");
        return;
    }

    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("agy");
    fs::write(
        &executable,
        "#!/bin/sh\n[ \"$1\" = --version ] || exit 2\n\
         [ \"$AGY_CLI_DISABLE_AUTO_UPDATE\" = true ] || exit 3\n\
         [ \"$TICKETD_TEST_ANTIGRAVITY_VERSION_PROBE\" = inherited ] || exit 4\n\
         printf 'agy 1.5.15\\n'\n",
    )
    .unwrap();
    fs::set_permissions(&executable, Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST])
        .env("PATH", directory.path())
        .env("SHELL", "/usr/bin/false")
        .env("HOME", directory.path())
        .env(CHILD, "inherited")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "0")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
}

#[cfg(unix)]
#[tokio::test]
async fn inspection_rejects_oversized_version_output_on_either_stream() {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use crate::{HarnessAdapter, Inspection};

    const CHILD: &str = "TICKETD_TEST_ANTIGRAVITY_VERSION_OUTPUT_DIRECTORY";
    const TEST: &str =
        "antigravity::tests::inspection_rejects_oversized_version_output_on_either_stream";
    const BUDGET: usize = 64 * 1024;
    if let Some(directory) = std::env::var_os(CHILD) {
        let directory = PathBuf::from(directory);
        let stdout = directory.join("stdout");
        let stderr = directory.join("stderr");
        // Probe oversized outputs before the valid case: failed probes are never cached
        // by the shared Locator, whereas a valid probe would cache the unchanged script.
        let mut version = b"agy 1.5.15\n".to_vec();
        version.resize(BUDGET + 1, b' ');
        fs::write(&stdout, &version).unwrap();
        fs::write(&stderr, vec![b' '; BUDGET]).unwrap();
        let oversized_stdout = super::Antigravity::default().inspect().await;
        fs::write(&stdout, b"agy 1.5.15\n").unwrap();
        fs::write(&stderr, vec![b' '; BUDGET + 1]).unwrap();
        let oversized_stderr = super::Antigravity::default().inspect().await;
        assert_eq!(
            [oversized_stdout, oversized_stderr].map(|inspection| matches!(
                inspection,
                Inspection::ProbeFailed { reason } if reason.contains("exceeded 65536 bytes")
            )),
            [true, true],
            "both streams must reject a byte beyond the budget"
        );

        version.truncate(BUDGET);
        fs::write(&stdout, &version).unwrap();
        fs::write(&stderr, vec![b' '; BUDGET]).unwrap();
        assert!(matches!(
            super::Antigravity::default().inspect().await,
            Inspection::Installed { version: Some(version), .. } if version == "agy 1.5.15"
        ));
        return;
    }

    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("agy");
    fs::write(
        &executable,
        "#!/bin/sh\n[ \"$1\" = --version ] || exit 2\n\
         /bin/cat \"${0%/*}/stderr\" >&2 || exit 3\n\
         exec /bin/cat \"${0%/*}/stdout\"\n",
    )
    .unwrap();
    fs::set_permissions(&executable, Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST])
        .env("PATH", directory.path())
        .env("SHELL", "/usr/bin/false")
        .env("HOME", directory.path())
        .env(CHILD, directory.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
}

#[cfg(unix)]
#[tokio::test]
async fn inspection_skips_non_executable_candidates_and_probes_first_executable() {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use crate::{HarnessAdapter, Inspection};

    const CHILD: &str = "TICKETD_TEST_ANTIGRAVITY_DISCOVERY_DIRECTORY";
    const TEST: &str = "antigravity::tests::inspection_skips_non_executable_candidates_and_probes_first_executable";
    let write_version = |path: &std::path::Path, version, mode| {
        fs::write(path, format!("#!/bin/sh\nprintf 'agy {version}\\n'\n")).unwrap();
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    };
    if let Some(directory) = std::env::var_os(CHILD) {
        let directory = PathBuf::from(directory);
        let first = directory.join("first/agy");
        let second = directory.join("second/agy");
        let fallback = directory.join(".local/bin/agy");
        let inspection = super::Antigravity::default().inspect().await;
        assert!(
            matches!(&inspection, Inspection::Installed { executable, .. } if executable == &second),
            "{inspection:?}"
        );
        write_version(&first, "1.5.1", 0o700);
        let inspection = super::Antigravity::default().inspect().await;
        assert!(
            matches!(&inspection, Inspection::Incompatible { executable, .. } if executable == &first),
            "{inspection:?}"
        );
        fs::set_permissions(&first, Permissions::from_mode(0o600)).unwrap();
        fs::remove_file(second).unwrap();
        let inspection = super::Antigravity::default().inspect().await;
        assert!(
            matches!(&inspection, Inspection::Installed { executable, .. } if executable == &fallback),
            "{inspection:?}"
        );
        return;
    }

    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    let fallback = directory.path().join(".local/bin");
    let shell = directory.path().join("login-shell");
    for path in [&first, &second, &fallback] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(
        &shell,
        "#!/bin/sh\nprintf '__ticketd_PATH__%s/first\\n__ticketd_PATH__' \"$TICKETD_TEST_ANTIGRAVITY_DISCOVERY_DIRECTORY\"\n",
    )
    .unwrap();
    fs::set_permissions(&shell, Permissions::from_mode(0o700)).unwrap();
    write_version(&first.join("agy"), "1.5.15", 0o600);
    write_version(&second.join("agy"), "1.5.15", 0o700);
    write_version(&fallback.join("agy"), "1.5.15", 0o700);
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST])
        .env("PATH", second)
        .env("SHELL", shell)
        .env("HOME", directory.path())
        .env(CHILD, directory.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
}

fn recorded(fixture: &str) -> Vec<Value> {
    fixture
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        // A fixture's note and marks say where it came from, not what was said.
        .filter(|frame| frame.get("client").is_some() || frame.get("server").is_some())
        .collect()
}

async fn send(peer: &mut Peer, frame: &Value) {
    peer.send(&format!("{frame}\n")).await;
}

fn text_update(kind: &str, text: &str) -> Value {
    json!({
        "jsonrpc": "2.0", "method": "session/update",
        "params": {"sessionId": "session-1", "update": {
            "sessionUpdate": kind, "content": {"type": "text", "text": text}
        }}
    })
}

fn request(session: SessionStart) -> OpenRequest {
    OpenRequest {
        working_directory: PathBuf::from("/workspace"),
        session,
        ..open_request()
    }
}

/// Play an actual startup, excluding the recorder's synthetic authentication.
async fn open(fixture: &str, start: SessionStart, mode: &str) -> (Peer, OpenedRuntime) {
    let (mut peer, io) = pipes();
    let opening = tokio::spawn(runtime::open(io, request(start), mode.to_owned()));
    startup(&mut peer, fixture).await;
    (peer, opening.await.unwrap().unwrap())
}

#[tokio::test]
async fn files_in_the_scratchpad_are_approved_by_ticketd_and_others_by_the_person() {
    let temp = tempfile::tempdir().unwrap();
    let scratchpad = std::fs::canonicalize(temp.path()).unwrap();
    let (mut peer, io) = pipes();
    let opening = tokio::spawn(runtime::open(
        io,
        OpenRequest {
            scratchpad: Some(scratchpad.clone()),
            ..request(SessionStart::New)
        },
        settings::OWN.to_owned(),
    ));
    startup(&mut peer, PROMPT).await;
    let mut opened = opening.await.unwrap().unwrap();
    assert_eq!(
        opened.runtime.submit(start_turn("tool")).await,
        DispatchOutcome::Written
    );
    assert_eq!(peer.written().await["method"], "session/prompt");
    let ask = |id: &str, kind: &str, input: Value| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/request_permission",
            "params": {
                "sessionId": "session-1",
                "toolCall": {"toolCallId": id, "title": "Act", "kind": kind, "rawInput": input},
                "options": [
                    {"optionId": "always", "name": "Always", "kind": "allow_always"},
                    {"optionId": "once", "name": "Allow", "kind": "allow_once"}
                ]
            }
        })
    };
    let inside = scratchpad.join("draft.html");
    let inside = inside.to_str().unwrap();

    for (id, kind, input) in [
        ("write", "edit", json!({"TargetFile": inside})),
        (
            "remove",
            "execute",
            json!({"CommandLine": format!("rm '{inside}'")}),
        ),
    ] {
        send(&mut peer, &ask(id, kind, input)).await;
        let answer = peer.written().await;
        assert_eq!(answer["id"], id);
        assert_eq!(
            answer["result"]["outcome"],
            json!({"outcome": "selected", "optionId": "once"})
        );
    }
    send(
        &mut peer,
        &ask(
            "project",
            "edit",
            json!({"TargetFile": "/workspace/main.rs"}),
        ),
    )
    .await;
    let asked: Vec<_> = drain(&mut opened.events)
        .await
        .into_iter()
        .filter(|event| matches!(event, EventKind::InteractionRequested(_)))
        .collect();
    assert_eq!(asked.len(), 1, "only the project file is asked about");
    close(opened, peer).await;
}

// A cooperative provider exits when the adapter closes stdin. Leave forced termination to the
// tests that deliberately keep a child running.
async fn exit_on_eof(mut peer: Peer) {
    assert!(
        tokio::time::timeout(Duration::from_secs(5), peer.stdin_closed())
            .await
            .expect("the adapter closes stdin"),
        "unexpected frame before stdin closed"
    );
    peer.exit(0);
}

async fn close(opened: OpenedRuntime, peer: Peer) {
    let (outcome, ()) = tokio::join!(opened.runtime.close(), exit_on_eof(peer));
    assert_eq!(
        outcome,
        crate::CloseOutcome::Confirmed { exit_code: Some(0) }
    );
}

async fn startup(peer: &mut Peer, fixture: &str) {
    let frames = recorded(fixture);
    for pair in frames.as_chunks::<2>().0 {
        let expected = &pair[0]["client"];
        match expected["method"].as_str() {
            Some("initialize" | "session/new" | "session/resume") => {
                let actual = peer.written().await;
                assert_eq!(actual["method"], expected["method"]);
                if actual["method"] == "initialize" {
                    let params = &actual["params"];
                    assert_eq!(params["protocolVersion"], 1);
                    assert_eq!(params["clientInfo"]["name"], "ticketd");
                    assert_eq!(params["clientInfo"]["version"], env!("CARGO_PKG_VERSION"));
                    assert_eq!(params["clientCapabilities"]["terminal"], false);
                    assert_eq!(params["clientCapabilities"]["fs"]["readTextFile"], false);
                    assert_eq!(params["clientCapabilities"]["fs"]["writeTextFile"], false);
                } else {
                    assert_eq!(actual["params"]["cwd"], "/workspace");
                    assert_eq!(
                        actual["params"]["sessionId"],
                        expected["params"]["sessionId"]
                    );
                    if let Some(mcp) = actual["params"].get("mcpServers") {
                        assert_eq!(mcp, &json!([]));
                    }
                }
                let mut reply = pair[1]["server"].clone();
                reply["id"] = actual["id"].clone();
                send(peer, &reply).await;
            }
            Some("authenticate") => {}
            _ => break,
        }
    }
}

#[tokio::test]
async fn recorded_image_capability_allows_a_native_image_prompt() {
    let (mut peer, opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    let mut input = start_turn("image");
    input.text = "Describe this screenshot.".to_owned();
    input.attachments = vec![screenshot()];

    assert_eq!(opened.runtime.submit(input).await, DispatchOutcome::Written);
    let outgoing = peer.written().await;
    assert_eq!(outgoing["method"], "session/prompt");
    assert_eq!(
        outgoing["params"],
        json!({
            "sessionId": "session-1",
            "prompt": [
                {"type": "text", "text": "Describe this screenshot."},
                {"type": "image", "mimeType": "image/png", "data": PNG_BASE64}
            ]
        })
    );
}

#[tokio::test]
async fn an_unadvertised_image_capability_refuses_the_whole_prompt() {
    let fixture = PROMPT.replacen("\"image\":true,", "", 1);
    let (mut peer, opened) = open(&fixture, SessionStart::New, settings::OWN).await;
    assert_eq!(opened.runtime.supports_image_input(), Some(false));
    let mut input = start_turn("image");
    input.text = "Do not send this separately.".to_owned();
    input.attachments = vec![screenshot()];
    assert_eq!(
        opened.runtime.submit(input).await,
        DispatchOutcome::NotSent(Refusal::ImageInputUnsupported)
    );
    assert_eq!(
        opened.runtime.submit(start_turn("next")).await,
        DispatchOutcome::Written
    );
    assert_eq!(
        peer.written().await["params"]["prompt"],
        json!([{"type": "text", "text": "hello"}])
    );
}

#[tokio::test]
async fn acp_invalid_params_reports_recoverable_rejection_for_the_image_prompt() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    let mut input = start_turn("image");
    input.attachments = vec![screenshot()];
    let submission = input.submission.clone();
    assert_eq!(opened.runtime.submit(input).await, DispatchOutcome::Written);
    let outgoing = peer.written().await;
    let reason = "The selected model does not accept this image.";
    send(
        &mut peer,
        &json!({
            "jsonrpc": "2.0", "id": outgoing["id"],
            "error": {"code": -32602, "message": reason}
        }),
    )
    .await;
    let evidence = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let EventKind::SubmissionEvidence {
                submission: id,
                evidence,
            } = opened.events.recv().await.unwrap().kind
            {
                assert_eq!(id, submission);
                break evidence;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        evidence,
        DeliveryEvidence::Rejected {
            reason: reason.to_owned()
        }
    );
}

#[tokio::test]
async fn file_only_prompt_provides_a_readable_copy_under_the_selected_permission() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_current_permission(&mut opened.events, settings::OWN).await;
    let mut input = start_turn("file");
    input.text.clear();
    input.attachments = vec![
        ChatAttachmentContent::from_data_url(
            "captured file.txt",
            "data:text/plain;base64,c2F2ZWQgc25hcHNob3QK",
            1024,
        )
        .unwrap(),
    ];

    assert_eq!(opened.runtime.submit(input).await, DispatchOutcome::Written);
    let outgoing = peer.written().await;
    assert_eq!(outgoing["method"], "session/prompt");
    let blocks = outgoing["params"]["prompt"].as_array().unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0]["type"], "text");
    let reference: Value = serde_json::from_str(
        blocks[0]["text"]
            .as_str()
            .unwrap()
            .strip_prefix("Read this Chat attachment snapshot: ")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(reference["name"], "captured file.txt");
    let path = PathBuf::from(reference["path"].as_str().unwrap());
    assert!(path.is_absolute());
    assert_eq!(std::fs::read(&path).unwrap(), b"saved snapshot\n");

    peer.exit(0);
    opened.runtime.close().await;
    assert!(!path.exists());
}

#[tokio::test]
async fn recorded_acp_turn_uses_a_plain_prompt_and_finishes_on_its_reply() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    let mut input = start_turn("capture");
    input.text = "Return the synthetic fixture word.".to_owned();
    assert_eq!(opened.runtime.submit(input).await, DispatchOutcome::Written);
    let frames = recorded(PROMPT);
    let prompt_index = frames
        .iter()
        .position(|frame| frame["client"]["method"] == "session/prompt")
        .unwrap();
    let outgoing = peer.written().await;
    assert_eq!(outgoing["params"], frames[prompt_index]["client"]["params"]);
    assert!(matches!(
        opened.runtime.submit(start_turn("overlap")).await,
        DispatchOutcome::NotSent(_),
    ));
    for entry in &frames[prompt_index + 1..frames.len() - 1] {
        send(&mut peer, &entry["server"]).await;
    }
    let before_reply = drain(&mut opened.events).await;
    assert!(before_reply.iter().any(|kind| matches!(kind, EventKind::TextDelta { text, .. } if text == "Synthetic ACP model fixture")));
    assert!(
        !before_reply
            .iter()
            .any(|kind| matches!(kind, EventKind::TurnEnded { .. }))
    );
    let mut reply = frames.last().unwrap()["server"].clone();
    reply["id"] = outgoing["id"].clone();
    send(&mut peer, &reply).await;
    assert!(drain(&mut opened.events).await.iter().any(|kind| matches!(
        kind,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            ..
        }
    )));
    close(opened, peer).await;
}

#[tokio::test]
async fn a_failed_prompt_does_not_say_its_sub_agents_completed() {
    let (mut peer, mut opened) = open(SUB_AGENT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("failing")).await,
        DispatchOutcome::Written
    );
    let outgoing = peer.written().await;
    let frames = recorded(SUB_AGENT);
    let prompt_index = frames
        .iter()
        .position(|frame| frame["client"]["method"] == "session/prompt")
        .unwrap();
    // Up to the sub-agent's first call: it is running.
    for entry in &frames[prompt_index + 1..] {
        let Some(update) = entry.get("server") else {
            continue;
        };
        send(&mut peer, update).await;
        let call = &update["params"]["update"];
        if call["sessionUpdate"] == "tool_call"
            && call["toolCallId"]
                .as_str()
                .is_some_and(|id| id.contains(':'))
        {
            break;
        }
    }
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": outgoing["id"],
            "error": {"code": -32603, "message": "Synthetic internal error"}}),
    )
    .await;
    let events = drain(&mut opened.events).await;
    assert!(
        events
            .iter()
            .any(|kind| matches!(kind, EventKind::SubAgentStarted(_))),
        "{events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|kind| matches!(kind, EventKind::SubAgentEnded { .. })),
        "{events:?}"
    );
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Failed(_),
            ..
        }
    )));
    close(opened, peer).await;
}

#[tokio::test]
async fn recorded_acp_quota_diagnostic_ends_the_turn_with_native_wording() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("quota")).await,
        DispatchOutcome::Written
    );
    let outgoing = peer.written().await;
    // Antigravity 1.5.15 sends this complete chunk followed by an ordinary end_turn.
    send(
        &mut peer,
        &text_update("agent_message_chunk", QUOTA_DIAGNOSTIC),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": outgoing["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let events = drain(&mut opened.events).await;
    assert!(
        matches!(
            events.as_slice(),
            [.., EventKind::MessageCompleted { text, .. },
                EventKind::TurnEnded { outcome: TurnOutcome::Failed(problem), .. }]
                if text == QUOTA_DIAGNOSTIC
                    && problem.kind == ProblemKind::QuotaExhausted
                    && problem.message == QUOTA_DIAGNOSTIC
                    && problem.resets_at.is_none()
        ),
        "{events:?}"
    );
    close(opened, peer).await;
}

#[tokio::test]
async fn acp_individual_quota_warning_ends_the_turn_with_native_wording() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    // The live transcript captured this warning as the entire answer. These ACP frames
    // are synthetic because the transcript does not preserve the original chunk boundaries.
    let warning = INDIVIDUAL_QUOTA_WARNING;
    let (first, second) = warning.split_at(warning.find("55m").unwrap());
    for (id, chunks) in [
        ("whole-quota-warning", vec![warning]),
        ("split-quota-warning", vec![first, second]),
    ] {
        assert_eq!(
            opened.runtime.submit(start_turn(id)).await,
            DispatchOutcome::Written
        );
        let outgoing = peer.written().await;
        for chunk in chunks {
            send(&mut peer, &text_update("agent_message_chunk", chunk)).await;
        }
        reply(&mut peer, &outgoing, "end_turn").await;

        let events = drain(&mut opened.events).await;
        assert!(
            matches!(
                events.as_slice(),
                [.., EventKind::MessageCompleted { text, .. },
                    EventKind::TurnEnded { outcome: TurnOutcome::Failed(problem), .. }]
                    if text == warning
                        && problem.kind == ProblemKind::QuotaExhausted
                        && problem.message == warning
                        && problem.resets_at.is_none()
            ),
            "{id}: {events:?}"
        );
    }
    close(opened, peer).await;
}

#[tokio::test]
async fn acp_quota_diagnostic_respects_chunk_boundaries_and_explicit_outcomes() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    let prose = format!("This is an example of an HTTP 429 warning:{QUOTA_DIAGNOSTIC}");
    let diagnostic = text_update("agent_message_chunk", QUOTA_DIAGNOSTIC);
    let end_turn = json!({"result": {"stopReason": "end_turn"}});
    let cases = [
        (
            "discussion",
            vec![text_update("agent_message_chunk", &prose)],
            end_turn.clone(),
            TurnOutcome::Completed,
        ),
        (
            "reasoning",
            vec![text_update("agent_thought_chunk", QUOTA_DIAGNOSTIC)],
            end_turn.clone(),
            TurnOutcome::Completed,
        ),
        (
            "later-answer",
            vec![
                diagnostic.clone(),
                text_update("agent_message_chunk", "Here is the answer."),
            ],
            end_turn,
            TurnOutcome::Completed,
        ),
        (
            "cancelled",
            vec![diagnostic.clone()],
            json!({"result": {"stopReason": "cancelled"}}),
            TurnOutcome::Interrupted,
        ),
        (
            "error",
            vec![diagnostic],
            json!({"error": {"code": -32603, "message": "Synthetic internal error"}}),
            TurnOutcome::Failed(crate::Problem {
                kind: ProblemKind::Other,
                message: "Synthetic internal error".to_owned(),
                detail: None,
                resets_at: None,
            }),
        ),
    ];
    for (id, updates, mut reply, expected) in cases {
        assert_eq!(
            opened.runtime.submit(start_turn(id)).await,
            DispatchOutcome::Written
        );
        reply["jsonrpc"] = json!("2.0");
        reply["id"] = peer.written().await["id"].clone();
        for update in updates {
            send(&mut peer, &update).await;
        }
        send(&mut peer, &reply).await;
        let events = drain(&mut opened.events).await;
        assert_eq!(crate::outcome::read_end(&events), Some(expected), "{id}");
    }
    close(opened, peer).await;
}

#[tokio::test]
async fn acp_individual_quota_warning_requires_a_standalone_main_answer_and_end_turn() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    let warning = text_update("agent_message_chunk", INDIVIDUAL_QUOTA_WARNING);
    let tool_output = session_update(json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "tool-warning",
        "title": "Read a log",
        "kind": "read",
        "status": "completed",
        "content": [{"type": "content", "content": {"type": "text", "text": INDIVIDUAL_QUOTA_WARNING}}]
    }));
    let with_prose = text_update("agent_message_chunk", "Here is what the log says:");
    let later_answer = text_update("agent_message_chunk", "Here is the answer.");
    let partial = text_update(
        "agent_message_chunk",
        INDIVIDUAL_QUOTA_WARNING.trim_end_matches("49s.\n"),
    );
    let invalid_duration = text_update(
        "agent_message_chunk",
        &INDIVIDUAL_QUOTA_WARNING.replace("55m", "60m"),
    );
    let thought = text_update("agent_thought_chunk", INDIVIDUAL_QUOTA_WARNING);
    let cases: &[(&str, &[&Value], &str, TurnOutcome)] = &[
        (
            "earlier-prose",
            &[&with_prose, &warning],
            "end_turn",
            TurnOutcome::Completed,
        ),
        (
            "later-prose",
            &[&warning, &later_answer],
            "end_turn",
            TurnOutcome::Completed,
        ),
        ("partial", &[&partial], "end_turn", TurnOutcome::Completed),
        (
            "invalid-duration",
            &[&invalid_duration],
            "end_turn",
            TurnOutcome::Completed,
        ),
        ("thought", &[&thought], "end_turn", TurnOutcome::Completed),
        (
            "tool-output",
            &[&tool_output],
            "end_turn",
            TurnOutcome::Completed,
        ),
        (
            "earlier-message",
            &[&with_prose, &tool_output, &warning],
            "end_turn",
            TurnOutcome::Completed,
        ),
        (
            "cancelled",
            &[&warning],
            "cancelled",
            TurnOutcome::Interrupted,
        ),
    ];
    for (id, updates, stop, expected) in cases {
        assert_eq!(
            opened.runtime.submit(start_turn(id)).await,
            DispatchOutcome::Written
        );
        let outgoing = peer.written().await;
        for update in *updates {
            send(&mut peer, update).await;
        }
        reply(&mut peer, &outgoing, stop).await;

        let events = drain(&mut opened.events).await;
        assert_eq!(
            crate::outcome::read_end(&events).as_ref(),
            Some(expected),
            "{id}"
        );
    }
    close(opened, peer).await;
}

#[tokio::test]
async fn many_thought_chunks_keep_bounded_checkpoints_and_exact_final_reasoning() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("thinking")).await,
        DispatchOutcome::Written
    );
    let outgoing = peer.written().await;
    send(&mut peer, &text_update("agent_thought_chunk", "α\n")).await;
    for _ in 0..192 {
        send(&mut peer, &text_update("agent_thought_chunk", "β ")).await;
    }
    send(
        &mut peer,
        &text_update("agent_message_chunk", "I have an answer."),
    )
    .await;
    send(
        &mut peer,
        &text_update("agent_thought_chunk", "\nFinal detail 🧩"),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": outgoing["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let events = tokio::time::timeout(Duration::from_secs(5), async {
        let mut events = Vec::new();
        while let Some(event) = opened.events.recv().await {
            let ended = matches!(event.kind, EventKind::TurnEnded { .. });
            events.push(event.kind);
            if ended {
                break;
            }
        }
        events
    })
    .await
    .expect("the prompt reply ends the turn");
    let checkpoints = events
        .iter()
        .filter_map(|event| match event {
            EventKind::ReasoningUpdated {
                running: true,
                text: Some(text),
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let before_answer = format!("α\n{}", "β ".repeat(192));
    assert!(
        (2..=12).contains(&checkpoints.len()),
        "expected periodic checkpoints for 193 chunks, got {}",
        checkpoints.len()
    );
    assert_eq!(checkpoints[0], "α\n");
    assert!(
        checkpoints.iter().any(|checkpoint| {
            checkpoint.len() > "α\n".len()
                && checkpoint.len() < before_answer.len()
                && before_answer.starts_with(checkpoint)
        }),
        "expected an intermediate checkpoint before the answer flush"
    );
    assert!(
        checkpoints
            .windows(2)
            .all(|pair| { pair[0].len() < pair[1].len() && pair[1].starts_with(pair[0]) })
    );
    let answer_at = events
        .iter()
        .position(|event| matches!(event, EventKind::TextDelta { text, .. } if text == "I have an answer."))
        .expect("the answer is streamed");
    assert!(matches!(
        &events[answer_at - 1],
        EventKind::ReasoningUpdated { running: true, text: Some(text), .. } if text == &before_answer
    ));
    assert!(matches!(
        &events[events.len() - 2..],
        [EventKind::ReasoningUpdated { running: false, text: Some(text), .. },
         EventKind::TurnEnded { outcome: TurnOutcome::Completed, .. }]
            if text == &format!("{before_answer}\nFinal detail 🧩")
    ));
    close(opened, peer).await;
}

#[tokio::test]
async fn losing_the_acp_process_preserves_thoughts_observed_before_contact_ended() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("loss")).await,
        DispatchOutcome::Written
    );
    assert_eq!(peer.written().await["method"], "session/prompt");
    send(&mut peer, &text_update("agent_thought_chunk", "First")).await;
    send(
        &mut peer,
        &text_update("agent_thought_chunk", " still thinking…"),
    )
    .await;
    peer.exit(19);

    let events = tokio::time::timeout(Duration::from_secs(5), async {
        let mut events = Vec::new();
        while let Some(event) = opened.events.recv().await {
            events.push(event.kind);
        }
        events
    })
    .await
    .expect("the event stream closes after the process exits");
    assert!(
        matches!(
            &events[events.len() - 2..],
            [EventKind::ReasoningUpdated { running: true, text: Some(text), .. },
             EventKind::RuntimeLost { exit_code: Some(19), .. }]
                if text == "First still thinking…"
        ),
        "missing the full observed reasoning before loss: {events:?}"
    );
}

#[tokio::test]
async fn large_tool_updates_keep_bounded_output_and_file_changes_until_completion() {
    use ticketd_core::{CHAT_TOOL_OUTPUT_LIMIT, ChatToolState, harnesses::ANTIGRAVITY};

    use crate::{
        FileChange, FileChangeKind, FileTargets, LineCounts, StepAction, ToolEvidence, ToolStatus,
        read_tool_steps,
    };

    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("large-edit")).await,
        DispatchOutcome::Written
    );
    let outgoing = peer.written().await;
    let update = |update| {
        json!({
            "jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": "session-1", "update": update}
        })
    };

    for (tool, path) in [("edit-1", "/workspace/one"), ("edit-2", "/workspace/two")] {
        let line = format!("{}:fixture tail\n", "é".repeat(CHAT_TOOL_OUTPUT_LIMIT / 2));
        send(
            &mut peer,
            &update(json!({
                "sessionUpdate": "tool_call",
                "toolCallId": tool,
                "title": "Write file",
                "kind": "edit",
                "status": "in_progress",
                "rawInput": {"TargetFile": path, "ReplacementContent": &line},
                "rawOutput": {"output": &line, "unneeded": &line},
                "content": [{"type": "diff", "path": path, "newText": format!("{line}second line\n")}]
            })),
        )
        .await;
    }
    for tool in ["edit-1", "edit-2"] {
        send(
            &mut peer,
            &update(json!({
                "sessionUpdate": "tool_call_update", "toolCallId": tool, "status": "completed"
            })),
        )
        .await;
    }
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": outgoing["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let mut completed = Vec::new();
    let mut files = Vec::new();
    let mut tool_updates = 0;
    loop {
        match opened.events.recv().await.unwrap().kind {
            EventKind::ToolUpdated {
                item,
                title,
                output,
                detail,
                status,
                ..
            } => {
                tool_updates += 1;
                let output = output.unwrap();
                assert!(output.len() <= CHAT_TOOL_OUTPUT_LIMIT + 4);
                assert!(output.ends_with(":fixture tail\n"));
                if status == ToolStatus::Succeeded {
                    let detail = detail.unwrap();
                    let steps = read_tool_steps(
                        ANTIGRAVITY.key.as_str(),
                        ToolEvidence {
                            name: &title,
                            input: detail.payload(),
                            state: ChatToolState::Completed,
                            output: Some(&output),
                            working_directory: "/workspace",
                        },
                    );
                    let path = if item.0 == "edit-1" {
                        "/workspace/one"
                    } else {
                        "/workspace/two"
                    };
                    assert_eq!(
                        steps[0].action,
                        StepAction::Create {
                            targets: FileTargets::Paths(vec![path.to_owned()]),
                            counts: LineCounts {
                                added: Some(2),
                                removed: None
                            }
                        }
                    );
                    completed.push(item.0);
                }
            }
            EventKind::FilesChanged { files: current, .. } => files = current,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                ..
            } => break,
            _ => {}
        }
    }
    assert_eq!(tool_updates, 4);
    assert_eq!(completed, ["edit-1", "edit-2"]);
    assert_eq!(
        files,
        ["/workspace/one", "/workspace/two"].map(|path| FileChange {
            path: path.to_owned(),
            kind: FileChangeKind::Added,
            added_lines: Some(2),
            removed_lines: Some(0),
            confirmed: true,
        })
    );
    close(opened, peer).await;
}

#[tokio::test]
async fn file_reports_change_only_when_tools_report_new_file_facts() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("file-facts")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;
    let update = |update| {
        json!({"jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": "session-1", "update": update}})
    };
    let diff = |new_text| json!([{"type": "diff", "path": "/workspace/file", "newText": new_text}]);
    for frame in [
        json!({"sessionUpdate": "tool_call", "toolCallId": "edit", "kind": "edit",
            "title": "Edit file", "status": "completed", "content": diff("line one\n")}),
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "edit",
            "content": diff("same line count\n")}),
        json!({"sessionUpdate": "tool_call", "toolCallId": "command", "kind": "execute",
            "title": "Run command", "status": "in_progress"}),
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "command",
            "rawOutput": {"output": "command output"}}),
        json!({"sessionUpdate": "tool_call", "toolCallId": "second-edit", "kind": "edit",
            "title": "Edit file again", "status": "completed", "content": diff("line one\nline two\n")}),
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "edit",
            "rawOutput": {"output": "late output from the first edit"}}),
    ] {
        send(&mut peer, &update(frame)).await;
    }
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let mut updates = Vec::new();
    let mut reports = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match opened.events.recv().await.expect("Prompt event").kind {
                EventKind::ToolUpdated { item, output, .. } => updates.push((item.0, output)),
                EventKind::FilesChanged { files, .. } => {
                    assert_eq!(files.len(), 1);
                    assert_eq!(files[0].path, "/workspace/file");
                    reports.push(files[0].added_lines);
                }
                EventKind::TurnEnded { outcome, .. } => {
                    assert_eq!(outcome, TurnOutcome::Completed);
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("file facts Prompt must end");
    assert_eq!(
        updates
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        ["edit", "edit", "command", "command", "second-edit", "edit"]
    );
    assert_eq!(updates[3].1.as_deref(), Some("command output"));
    assert_eq!(
        updates[5].1.as_deref(),
        Some("late output from the first edit")
    );
    assert_eq!(reports, [Some(1), Some(2)]);
}

#[tokio::test]
async fn bounded_file_previews_preserve_the_whole_edit_through_completion() {
    use ticketd_core::{ChatToolState, harnesses::ANTIGRAVITY};

    use crate::{
        FileTargets, LineCounts, MAX_PROVIDER_DETAIL_BYTES, StepAction, ToolEvidence, ToolStatus,
        read_tool_steps,
    };

    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("mixed-edit")).await,
        DispatchOutcome::Written
    );
    let outgoing = peer.written().await;
    let update = |update| {
        json!({
            "jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": "session-1", "update": update}
        })
    };

    let mut diffs: Vec<_> = (0..32)
        .map(|index| {
            json!({"type": "diff", "path": format!("/workspace/new-{index}"), "newText": "new\n"})
        })
        .collect();
    let modified = "/workspace/existing";
    diffs.push(json!({"type": "diff", "path": modified, "oldText": "old\n", "newText": "new\n"}));
    send(
        &mut peer,
        &update(json!({
            "sessionUpdate": "tool_call", "toolCallId": "mixed", "title": "Edit files",
            "kind": "edit", "status": "in_progress", "rawInput": {"TargetFile": modified},
            "content": diffs
        })),
    )
    .await;
    send(
        &mut peer,
        &update(json!({
            "sessionUpdate": "tool_call_update", "toolCallId": "mixed", "status": "completed"
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": outgoing["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let mut states = Vec::new();
    loop {
        match opened.events.recv().await.unwrap().kind {
            EventKind::ToolUpdated {
                title,
                status,
                detail: Some(detail),
                ..
            } => {
                assert!(detail.payload().len() <= MAX_PROVIDER_DETAIL_BYTES);
                states.push(status);
                let steps = read_tool_steps(
                    ANTIGRAVITY.key.as_str(),
                    ToolEvidence {
                        name: &title,
                        input: detail.payload(),
                        state: if status == ToolStatus::Succeeded {
                            ChatToolState::Completed
                        } else {
                            ChatToolState::Running
                        },
                        output: None,
                        working_directory: "/workspace",
                    },
                );
                assert_eq!(
                    steps[0].action,
                    StepAction::Edit {
                        targets: FileTargets::Paths(vec![modified.to_owned()]),
                        counts: LineCounts::default(),
                    }
                );
            }
            EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                ..
            } => break,
            _ => {}
        }
    }
    assert_eq!(states, [ToolStatus::Running, ToolStatus::Succeeded]);
    close(opened, peer).await;
}

#[tokio::test]
async fn create_keeps_targets_and_line_counts_when_the_diff_preview_cannot_fit() {
    use crate::contract::MAX_APPLIED_EDIT_BYTES;
    use ticketd_core::{ChatToolState, harnesses::ANTIGRAVITY};

    use crate::{
        FileTargets, LineCounts, MAX_PROVIDER_DETAIL_BYTES, StepAction, ToolEvidence,
        read_tool_steps,
    };

    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("create-files")).await,
        DispatchOutcome::Written
    );
    assert_eq!(peer.written().await["method"], "session/prompt");

    let component = format!("/{}", "nested".repeat(30));
    let directory = format!("/workspace{}", component.repeat(3));
    let long_paths: Vec<_> = (0..32)
        .map(|index| format!("{directory}/file-{index}.rs"))
        .collect();
    let input = "/workspace/input.rs";
    let location = "/workspace/location.rs";
    let diff = "/workspace/diff.rs".to_owned();
    for (id, paths, native_location, expected, added) in [
        ("input", long_paths.as_slice(), None, input, 64),
        ("oversized", long_paths.as_slice(), None, input, 64),
        (
            "location",
            long_paths.as_slice(),
            Some(location),
            location,
            64,
        ),
        (
            "intact",
            std::slice::from_ref(&diff),
            Some(location),
            diff.as_str(),
            2,
        ),
    ] {
        let mut content: Vec<_> = paths
            .iter()
            .map(|path| json!({"type": "diff", "path": path, "newText": "first\nsecond\n"}))
            .collect();
        if id == "oversized" {
            content[0]["newText"] =
                json!(format!("{}\nsecond\n", "x".repeat(MAX_APPLIED_EDIT_BYTES)));
        }
        let locations: Vec<_> = native_location
            .into_iter()
            .map(|path| json!({"path": path}))
            .collect();
        send(
            &mut peer,
            &json!({
                "jsonrpc": "2.0", "method": "session/update",
                "params": {
                    "sessionId": "session-1",
                    "update": {
                        "sessionUpdate": "tool_call", "toolCallId": id, "title": "Write files",
                        "kind": "edit", "status": "completed", "rawInput": {"TargetFile": input},
                        "content": content, "locations": locations
                    }
                }
            }),
        )
        .await;

        let (title, detail) = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let EventKind::ToolUpdated {
                    item,
                    title,
                    detail: Some(detail),
                    ..
                } = opened.events.recv().await.unwrap().kind
                    && item.0 == id
                {
                    break (title, detail);
                }
            }
        })
        .await
        .expect("saved tool detail");
        assert!(detail.payload().len() <= MAX_APPLIED_EDIT_BYTES);
        let mut preview: Value = serde_json::from_str(detail.payload()).unwrap();
        let patches = super::read_patches(detail.payload());
        if id == "oversized" {
            assert!(patches.is_empty());
            assert!(detail.payload().len() <= MAX_PROVIDER_DETAIL_BYTES);
        } else {
            assert_eq!(patches.len(), paths.len());
            assert_eq!(patches[0].path, paths[0]);
        }
        preview
            .as_object_mut()
            .unwrap()
            .remove("ticketd_applied_diffs");
        assert!(preview.to_string().len() <= MAX_PROVIDER_DETAIL_BYTES);
        assert_eq!(detail.truncated(), paths.len() > 1);
        let steps = read_tool_steps(
            ANTIGRAVITY.key.as_str(),
            ToolEvidence {
                name: &title,
                input: detail.payload(),
                state: ChatToolState::Completed,
                output: None,
                working_directory: "/workspace",
            },
        );
        assert_eq!(
            steps[0].action,
            StepAction::Create {
                targets: FileTargets::Paths(vec![expected.to_owned()]),
                counts: LineCounts {
                    added: Some(added),
                    removed: None,
                },
            },
            "tool {id}"
        );
    }
    close(opened, peer).await;
}

#[tokio::test]
async fn forwards_a_native_permission_id_once_and_keeps_the_providers_labels() {
    let (mut peer, mut opened) = open(
        RESUME,
        SessionStart::Resume(NativeSessionId::new("session-1")),
        settings::OWN,
    )
    .await;
    assert_eq!(
        opened.runtime.submit(start_turn("tool")).await,
        DispatchOutcome::Written
    );
    let _ = peer.written().await;
    let frames = recorded(RESUME);
    let permission = frames
        .iter()
        .find(|frame| frame["server"]["method"] == "session/request_permission")
        .unwrap();
    send(&mut peer, &permission["server"]).await;
    let events = drain(&mut opened.events).await;
    let shown = events
        .iter()
        .find_map(|kind| match kind {
            EventKind::InteractionRequested(request) => Some(request),
            _ => None,
        })
        .unwrap();
    let InteractionKind::NativeApproval {
        options, reason, ..
    } = &shown.kind
    else {
        panic!("expected provider approval");
    };
    assert_eq!(
        options
            .iter()
            .map(|option| (option.id.as_str(), option.label.as_str()))
            .collect::<Vec<_>>(),
        [("allow", "Allow"), ("deny", "Deny")],
    );
    assert_eq!(reason.as_deref(), Some("Print fixture environment markers"));
    let reply = |value: &str| InteractionResponse {
        generation: GENERATION,
        request: shown.request.clone(),
        answer: InteractionAnswer::NativeApproval(value.to_owned()),
    };
    assert_eq!(
        opened.runtime.respond(reply("allow-always")).await,
        RespondOutcome::NotSent(Refusal::Unsupported)
    );
    assert_eq!(
        opened.runtime.respond(reply("deny")).await,
        RespondOutcome::Sent
    );
    assert_eq!(
        peer.written().await,
        json!({"jsonrpc":"2.0","id":"1","result":{"outcome":{"outcome":"selected","optionId":"deny"}}}),
    );
    assert!(matches!(
        opened.runtime.respond(reply("allow")).await,
        RespondOutcome::NotSent(_)
    ));
    let failure = frames
        .iter()
        .find(|frame| frame["server"]["params"]["update"]["status"] == "failed")
        .unwrap();
    send(&mut peer, &failure["server"]).await;
    assert!(drain(&mut opened.events).await.iter().any(|kind| matches!(
        kind,
        EventKind::ToolUpdated { item, status: crate::ToolStatus::Declined, .. }
            if Some(item) == shown.item.as_ref()
    )));
    close(opened, peer).await;
}

fn recorded_permission() -> Value {
    recorded(RESUME)
        .into_iter()
        .find_map(|line| {
            let frame = &line["server"];
            (frame["method"] == "session/request_permission").then(|| frame.clone())
        })
        .unwrap()
}

#[tokio::test]
async fn edit_approval_keeps_proposals_separate_from_completed_evidence() {
    use ticketd_core::{ChatDiffLineKind, ChatFilePatch, ChatPatch};

    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("edit-approval")).await,
        DispatchOutcome::Written
    );
    let _ = peer.written().await;
    for (call, proposal, choice, completion, applied) in [
        ("allow", true, "allow", true, true),
        ("deny", true, "deny", true, false),
        ("no-completed-diff", true, "allow", false, false),
        ("no-proposal", false, "allow", true, true),
    ] {
        let mut request = recorded_permission();
        request["id"] = json!(call);
        request["params"]["toolCall"] = json!({
            "toolCallId": call, "name": "edit_file", "kind": "edit",
            "title": "Edit sample.txt", "status": "pending", "locations": [
                {"path": r"\\?\C:\workspace\sample.txt"}
            ]
        });
        if proposal {
            request["params"]["toolCall"]["content"] = json!([{
                "type": "diff", "path": r"\\?\C:\workspace\sample.txt",
                "oldText": "before", "newText": "after"
            }]);
        }
        send(&mut peer, &request).await;
        let events = drain(&mut opened.events).await;
        let approval = events
            .iter()
            .find_map(|event| match event {
                EventKind::InteractionRequested(approval) => Some(approval),
                _ => None,
            })
            .expect("native edit approval");
        let InteractionKind::NativeApproval {
            proposed_edits: Some(edits),
            ..
        } = &approval.kind
        else {
            panic!("edit approval should have a preview or an unavailable state");
        };
        assert_eq!(approval.item.as_ref().unwrap().0, call);
        assert_eq!(edits.len(), usize::from(proposal));
        if let Some(edit) = edits.first() {
            assert_eq!(edit.path, r"C:\workspace\sample.txt");
            let lines = &edit.hunks[0].lines;
            assert_eq!(
                (lines[0].kind, lines[0].text.as_str()),
                (ChatDiffLineKind::Remove, "before")
            );
            assert_eq!(
                (lines[1].kind, lines[1].text.as_str()),
                (ChatDiffLineKind::Add, "after")
            );
            assert!(lines.iter().all(|line| line.no_newline));
        }
        assert!(events.iter().all(|event| match event {
            EventKind::ToolUpdated {
                detail: Some(detail),
                ..
            } => super::read_patches(detail.payload()).is_empty(),
            EventKind::FilesChanged { .. } => false,
            _ => true,
        }));
        assert_eq!(
            opened
                .runtime
                .respond(InteractionResponse {
                    generation: GENERATION,
                    request: approval.request.clone(),
                    answer: InteractionAnswer::NativeApproval(choice.into()),
                })
                .await,
            RespondOutcome::Sent
        );
        assert_eq!(
            peer.written().await["result"]["outcome"]["optionId"],
            choice
        );
        let mut update = json!({"sessionUpdate": "tool_call_update", "toolCallId": call,
            "status": if choice == "deny" { "failed" } else { "completed" }});
        if completion {
            update["content"] = json!([{
                "type": "diff", "path": "/C:/workspace/sample.txt",
                "oldText": "before\r\n", "newText": "after\r\n"
            }]);
        }
        send(
            &mut peer,
            &json!({
                "jsonrpc": "2.0", "method": "session/update",
                "params": {"sessionId": "session-1", "update": update}
            }),
        )
        .await;
        let events = drain(&mut opened.events).await;
        let patches = events
            .iter()
            .find_map(|event| match event {
                EventKind::ToolUpdated {
                    item,
                    detail: Some(detail),
                    ..
                } if item.0 == call => Some(super::read_patches(detail.payload())),
                _ => None,
            })
            .unwrap();
        if applied {
            assert_eq!(
                patches,
                vec![ChatFilePatch {
                    path: r"C:\workspace\sample.txt".to_owned(),
                    change: ChatPatch::Snapshot {
                        before: "before\r\n".to_owned(),
                        after: "after\r\n".to_owned()
                    },
                }]
            );
        } else {
            assert!(patches.is_empty());
        }
        assert!(events.iter().all(|event| {
            match event {
                EventKind::FilesChanged { files, .. } => {
                    choice != "deny"
                        && files
                            .iter()
                            .all(|file| file.confirmed && file.path == r"C:\workspace\sample.txt")
                }
                _ => true,
            }
        }));
    }
    close(opened, peer).await;
}

#[tokio::test]
async fn step_pictures_use_completed_inline_evidence_and_keep_offloads_unavailable() {
    use crate::step_pictures::{Pictures, StepPictureKind, StepPictureSource, read_step_pictures};
    use base64::{Engine, engine::general_purpose::STANDARD};

    let (mut peer, io) = pipes();
    let request = request(SessionStart::New);
    let chat_id = request.chat_id.clone();
    let pictures = Pictures::default();
    let session = pictures.session(chat_id.clone());
    let opening = tokio::spawn(runtime::open_with_pictures(
        io,
        request,
        settings::OWN.to_owned(),
        session,
    ));
    startup(&mut peer, PROMPT).await;
    let mut opened = opening.await.unwrap().unwrap();
    assert_eq!(
        opened.runtime.submit(start_turn("pictures")).await,
        DispatchOutcome::Written
    );
    let _ = peer.written().await;
    let data = include_str!("../../tests/fixtures/codex/step_picture.jsonl")
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|frame| {
            frame["server"]["params"]["item"]["result"]
                .as_str()
                .map(str::to_owned)
        })
        .expect("valid PNG fixture");
    let folder = tempfile::tempdir().unwrap();
    let generated = folder.path().join(".system_generated/steps/2");
    std::fs::create_dir_all(&generated).unwrap();
    let image = generated.join("media_0.png");
    let png = STANDARD.decode(&data).unwrap();
    std::fs::write(&image, &png).unwrap();
    let offload = format!(
        "[Resource offloaded to file:///{}]",
        image
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    );
    for (call, status, content, expected_source, reports_offload) in [
        (
            "pending",
            "in_progress",
            json!({"type": "image", "mimeType": "image/png", "data": data}),
            None,
            false,
        ),
        (
            "typed",
            "completed",
            json!({"type": "image", "mimeType": "image/png", "data": data}),
            Some(StepPictureSource::Inline),
            false,
        ),
        (
            "offload",
            "completed",
            json!({"type": "text", "text": offload}),
            Some(StepPictureSource::UnverifiedFile),
            true,
        ),
        (
            "offload",
            "completed",
            json!({"type": "image", "mimeType": "image/jpeg", "data": data}),
            Some(StepPictureSource::UnverifiedFile),
            false,
        ),
        (
            "offload",
            "",
            json!({"type": "image", "mimeType": "image/png", "data": data}),
            Some(StepPictureSource::Inline),
            false,
        ),
    ] {
        send(
            &mut peer,
            &json!({
                "jsonrpc": "2.0", "method": "session/update", "params": {
                    "sessionId": "session-1", "update": {
                        "sessionUpdate": "tool_call_update", "toolCallId": call,
                        "name": (!status.is_empty()).then_some("mcp__browser__take_screenshot"),
                        "title": (!status.is_empty()).then_some("Take screenshot"),
                        "status": (!status.is_empty()).then_some(status),
                        "rawOutput": reports_offload.then_some(&offload),
                        "content": [{"type": "content", "content": content}]
                    }
                }
            }),
        )
        .await;
        let (detail, output) = drain(&mut opened.events)
            .await
            .into_iter()
            .find_map(|event| match event {
                EventKind::ToolUpdated {
                    item,
                    detail: Some(detail),
                    output,
                    ..
                } if item.0 == call => Some((detail, output)),
                _ => None,
            })
            .unwrap();
        assert!(!detail.payload().contains("media_0.png"));
        assert!(!detail.payload().contains(&data));
        let observed = read_step_pictures(detail.payload());
        assert_eq!(observed.len(), usize::from(expected_source.is_some()));
        if let Some(source) = expected_source {
            let picture = &observed[0];
            assert_eq!(picture.kind, StepPictureKind::Screenshot);
            assert_eq!(picture.source, source);
            assert_eq!(
                pictures.read(&chat_id, &picture.id, true).as_deref(),
                (source == StepPictureSource::Inline).then_some(png.as_slice()),
            );
            assert_eq!(pictures.read("unrelated chat", &picture.id, true), None);
        }
        if expected_source == Some(StepPictureSource::UnverifiedFile) {
            assert_eq!(
                output.as_deref(),
                Some("Antigravity did not provide a verified image preview.")
            );
        } else if expected_source == Some(StepPictureSource::Inline) {
            assert!(output.as_deref().is_none_or(str::is_empty));
        }
    }
    assert!(read_step_pictures(r#"{"name":"take_screenshot","status":"completed"}"#).is_empty());
    assert!(
        super::read_patches(
            r#"{"content":[{"type":"diff","path":"sample.txt","oldText":"","newText":""}]}"#
        )
        .is_empty()
    );
    assert!(super::read_patches(r#"["command",null,0]"#).is_empty());
    close(opened, peer).await;
}

async fn next_approval(events: &mut EventStream) -> NativeRequestId {
    drain(events)
        .await
        .into_iter()
        .find_map(|kind| match kind {
            EventKind::InteractionRequested(request) => Some(request.request),
            _ => None,
        })
        .expect("the harness's approval is shown")
}

#[tokio::test(start_paused = true)]
async fn excess_approvals_are_refused_and_the_next_prompt_accepts_approvals() {
    use crate::InteractionResolution;

    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("saturation")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;
    let mut permission = recorded_permission();
    permission["id"] = json!("approval-0");
    send(&mut peer, &permission).await;
    let answered = next_approval(&mut opened.events).await;
    let mut pending = Vec::new();
    for number in 1..32 {
        permission["id"] = json!(format!("approval-{number}"));
        send(&mut peer, &permission).await;
        pending.push(next_approval(&mut opened.events).await);
    }
    let stale = pending[0].clone();
    let allow = |request| InteractionResponse {
        generation: GENERATION,
        request,
        answer: InteractionAnswer::NativeApproval("allow".into()),
    };
    assert_eq!(
        opened.runtime.respond(allow(answered)).await,
        RespondOutcome::Sent
    );
    assert_eq!(
        peer.written().await,
        json!({"jsonrpc": "2.0", "id": "approval-0", "result": {
            "outcome": {"outcome": "selected", "optionId": "allow"}
        }})
    );

    permission["id"] = json!("approval-1");
    send(&mut peer, &permission).await;
    permission["id"] = json!("overflow");
    send(&mut peer, &permission).await;
    assert_eq!(
        peer.written().await,
        json!({"jsonrpc": "2.0", "id": "overflow", "error": {
            "code": -32000, "message": "ticketd has reached the Antigravity approval limit for this turn"
        }})
    );
    assert!(
        !drain(&mut opened.events)
            .await
            .iter()
            .any(|kind| matches!(kind, EventKind::InteractionRequested(_)))
    );

    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;
    let (outcome, events) = prompt_end(&mut opened.events, "saturation").await;
    assert_eq!(outcome, TurnOutcome::Completed, "approval-cap Prompt");
    let mut withdrawn: Vec<_> = events
        .into_iter()
        .filter_map(|kind| match kind {
            EventKind::InteractionResolved {
                request,
                resolution: InteractionResolution::Withdrawn,
            } => Some(request),
            _ => None,
        })
        .collect();
    withdrawn.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    pending.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(withdrawn, pending);
    assert_eq!(
        opened.runtime.submit(start_turn("recovery")).await,
        DispatchOutcome::Written
    );
    let recovery = peer.written().await;
    assert_eq!(recovery["method"], "session/prompt");
    permission["id"] = json!("approval-1");
    send(&mut peer, &permission).await;
    let next = next_approval(&mut opened.events).await;
    assert_eq!(
        opened.runtime.respond(allow(stale)).await,
        RespondOutcome::NotSent(Refusal::UnknownRequest)
    );
    assert_eq!(
        opened.runtime.respond(allow(next)).await,
        RespondOutcome::Sent
    );
    assert_eq!(
        peer.written().await,
        json!({"jsonrpc": "2.0", "id": "approval-1", "result": {
            "outcome": {"outcome": "selected", "optionId": "allow"}
        }})
    );
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": recovery["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;
    let (outcome, _) = prompt_end(&mut opened.events, "recovery").await;
    assert_eq!(outcome, TurnOutcome::Completed, "recovery Prompt");
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn a_saturated_reply_queue_ends_the_prompt_without_stalling_wire_reads() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("saturation")).await,
        DispatchOutcome::Written
    );
    assert_eq!(peer.written().await["method"], "session/prompt");
    send(&mut peer, &recorded_permission()).await;
    let pending = next_approval(&mut opened.events).await;

    // This reply cannot fit in the scripted stdin pipe until the peer reads it.
    let blocked =
        json!({"jsonrpc": "2.0", "method": "fixture/unsupported", "id": "x".repeat(128 * 1024)});
    send(&mut peer, &blocked).await;
    send(
        &mut peer,
        &text_update("agent_message_chunk", "still reading"),
    )
    .await;
    assert!(drain(&mut opened.events).await.iter().any(|kind| matches!(
        kind, EventKind::TextDelta { text, .. } if text == "still reading"
    )));
    let reply = peer.written().await;
    assert_eq!(reply["id"], blocked["id"]);
    assert_eq!(reply["error"]["code"], -32601);

    send(&mut peer, &blocked).await;
    let backlog = (0..32)
        .map(|id| {
            format!(
                "{}\n",
                json!({"jsonrpc": "2.0", "method": "fixture/unsupported", "id": id})
            )
        })
        .collect::<String>();
    peer.send(&backlog).await;
    let loss = tokio::time::timeout(crate::WRITE_TIMEOUT + Duration::from_secs(3), async {
        while let Some(event) = opened.events.recv().await {
            if let EventKind::RuntimeLost { diagnostics, .. } = event.kind {
                return diagnostics;
            }
        }
        panic!("the runtime must report the loss");
    })
    .await
    .expect("the queue overflow must close the runtime");
    assert!(loss.contains("the harness response queue filled"), "{loss}");
    assert_eq!(
        opened
            .runtime
            .respond(InteractionResponse {
                generation: GENERATION,
                request: pending,
                answer: InteractionAnswer::NativeApproval("allow".into()),
            })
            .await,
        RespondOutcome::NotSent(Refusal::RuntimeClosed)
    );
}

#[tokio::test]
async fn large_approval_input_keeps_the_exact_command() {
    let command = "printf '%s' 'fixture command'";
    let path = format!("/workspace/{}", "a".repeat(3500));
    let (step, _) = compacted_command_approval(
        json!({
            "CommandLine": command,
            "AbsolutePath": path,
            "TargetFile": path,
            "SourcePath": path,
            "DestinationPath": path,
            "WorkingDirectory": path
        }),
        Some(json!({"exit_code": 7})),
        None,
    )
    .await;
    let shell = step.command.expect("missing exact command");
    assert_eq!(shell.exact, command);
    assert_eq!(shell.working_directory.as_deref(), Some(path.as_str()));
    assert_eq!(shell.exit_code, Some(7));
}

#[tokio::test]
async fn approval_keeps_the_exact_command_at_the_detail_limit() {
    let command = format!("echo {}x", "é".repeat(8188));
    let (step, approval) =
        compacted_command_approval(json!({"command": command}), None, None).await;
    let shell = step.command.expect("missing exact command");
    assert!(shell.exact == command, "exact command text changed");
    assert!(matches!(
        approval.kind,
        InteractionKind::NativeApproval { reason: None, .. }
    ));
}

#[tokio::test]
async fn approval_explains_when_the_command_cannot_fit_and_keeps_execute_facts() {
    let commands = [
        format!("printf '%s' '{}'", "\\".repeat(8192)),
        format!("echo {}", "z".repeat(16384)),
    ];
    for command in commands {
        let (step, approval) = compacted_command_approval(
            json!({"CommandLine": command, "Cwd": "/workspace/fixtures"}),
            Some(json!({"exit_code": 7})),
            Some("Review the command before approving."),
        )
        .await;
        assert_eq!(
            step.action,
            crate::StepAction::Run(crate::RunAction::CommandUnavailable {
                working_directory: Some("/workspace/fixtures".to_owned()),
                exit_code: Some(7),
            })
        );
        assert!(step.command.is_none());
        let InteractionKind::NativeApproval {
            options, reason, ..
        } = approval.kind
        else {
            panic!("expected provider approval");
        };
        assert_eq!(options[0].id, "native-allow");
        assert_eq!(
            reason.as_deref().unwrap().lines().collect::<Vec<_>>(),
            [
                "The command is too large for ticketd to show in full.",
                "Review the command before approving.",
            ]
        );
    }
}

async fn compacted_command_approval(
    raw_input: Value,
    raw_output: Option<Value>,
    warning: Option<&str>,
) -> (crate::ToolStep, crate::InteractionRequest) {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("tool")).await,
        DispatchOutcome::Written
    );
    assert_eq!(peer.written().await["method"], "session/prompt");

    send(
        &mut peer,
        &json!({
            "jsonrpc": "2.0",
            "id": "permission-1",
            "method": "session/request_permission",
            "params": {
                "sessionId": "session-1",
                "warning": warning,
                "toolCall": {
                    "toolCallId": "tool-1",
                    "title": "Print a marker",
                    "kind": "execute",
                    "rawInput": raw_input,
                    "rawOutput": raw_output
                },
                "options": [{"optionId": "native-allow", "name": "Allow", "kind": "allow_once"}]
            }
        }),
    )
    .await;

    let events = drain(&mut opened.events).await;
    let [
        ..,
        EventKind::ToolUpdated {
            title,
            output,
            detail: Some(detail),
            ..
        },
        EventKind::InteractionRequested(approval),
    ] = events.as_slice()
    else {
        panic!("expected tool evidence followed by approval");
    };
    assert!(detail.payload().len() <= crate::MAX_PROVIDER_DETAIL_BYTES);
    let mut steps = crate::read_tool_steps(
        ticketd_core::harnesses::ANTIGRAVITY.key.as_str(),
        crate::ToolEvidence {
            name: title,
            input: detail.payload(),
            output: output.as_deref(),
            state: ticketd_core::ChatToolState::Running,
            working_directory: "/workspace",
        },
    );
    assert_eq!(steps.len(), 1);
    assert!(detail.truncated());
    close(opened, peer).await;
    (steps.remove(0), approval.clone())
}

#[tokio::test]
async fn keeps_native_warnings_with_their_choices_and_sends_the_chosen_id() {
    let (mut peer, mut opened) = open(
        RESUME,
        SessionStart::Resume(NativeSessionId::new("session-1")),
        settings::OWN,
    )
    .await;
    assert_eq!(
        opened.runtime.submit(start_turn("tool")).await,
        DispatchOutcome::Written
    );
    assert_eq!(peer.written().await["method"], "session/prompt");
    let command = "echo 'fixture command'";
    send(
        &mut peer,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "session-1",
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "tool-1",
                    "title": "Print fixture",
                    "kind": "execute",
                    "rawInput": {"CommandLine": command, "Cwd": "/workspace/fixtures"}
                }
            }
        }),
    )
    .await;
    send(
        &mut peer,
        &json!({
            "jsonrpc": "2.0",
            "id": "permission-1",
            "method": "session/request_permission",
            "params": {
                "sessionId": "session-1",
                "reason": "Permission needed to run this command",
                "warning": "Review the command before approving",
                "toolCall": {
                    "toolCallId": "tool-1",
                    "title": "echo fixture",
                    "kind": "execute",
                    "rawInput": { "toolSummary": "Print a fixture marker" }
                },
                "options": [
                    { "optionId": "allow", "name": "Allow", "kind": "allow_once" },
                    {
                        "optionId": "provider-option-7",
                        "name": "Allow always",
                        "kind": "allow_always",
                        "_meta": { "agy.security.warning": "Allowing this command always adds an Antigravity permission rule." }
                    },
                    {
                        "optionId": "provider-option-9",
                        "name": "Deny always",
                        "kind": "reject_always",
                        "_meta": { "agy.security.warning": "Denying this command always adds an Antigravity permission rule." }
                    }
                ]
            }
        }),
    )
    .await;
    let events = drain(&mut opened.events).await;
    let [
        ..,
        EventKind::ToolUpdated {
            title,
            detail: Some(detail),
            ..
        },
        EventKind::InteractionRequested(approval),
    ] = events.as_slice()
    else {
        panic!("expected tool evidence followed by approval");
    };
    let steps = crate::read_tool_steps(
        ticketd_core::harnesses::ANTIGRAVITY.key.as_str(),
        crate::ToolEvidence {
            name: title,
            input: detail.payload(),
            output: None,
            state: ticketd_core::ChatToolState::Running,
            working_directory: "/workspace",
        },
    );
    let shell = steps[0].command.as_ref().unwrap();
    assert_eq!(shell.exact, command);
    assert_eq!(
        shell.working_directory.as_deref(),
        Some("/workspace/fixtures")
    );
    let InteractionKind::NativeApproval {
        options, reason, ..
    } = &approval.kind
    else {
        panic!("expected provider approval");
    };
    assert_eq!(
        reason.as_deref().unwrap().lines().collect::<Vec<_>>(),
        [
            "Permission needed to run this command",
            "Review the command before approving",
            "Print a fixture marker",
        ]
    );
    assert_eq!(
        options
            .iter()
            .map(|option| (
                option.id.as_str(),
                option.label.as_str(),
                option.warning.as_deref(),
                option.kind,
            ))
            .collect::<Vec<_>>(),
        [
            ("allow", "Allow", None, Some(ApprovalOptionKind::AllowOnce)),
            (
                "provider-option-7",
                "Allow always",
                Some("Allowing this command always adds an Antigravity permission rule."),
                Some(ApprovalOptionKind::AllowAlways),
            ),
            (
                "provider-option-9",
                "Deny always",
                Some("Denying this command always adds an Antigravity permission rule."),
                Some(ApprovalOptionKind::RejectAlways),
            ),
        ],
    );
    let reply = || InteractionResponse {
        generation: GENERATION,
        request: approval.request.clone(),
        answer: InteractionAnswer::NativeApproval(options[1].id.clone()),
    };
    peer.assert_nothing_written().await;
    assert_eq!(opened.runtime.respond(reply()).await, RespondOutcome::Sent);
    assert_eq!(
        peer.written().await,
        json!({"jsonrpc":"2.0","id":"permission-1","result":{"outcome":{"outcome":"selected","optionId":"provider-option-7"}}}),
    );
    assert!(matches!(
        opened.runtime.respond(reply()).await,
        RespondOutcome::NotSent(_)
    ));
    close(opened, peer).await;
}

#[tokio::test]
async fn native_permissions_follow_config_updates_and_require_confirmation_when_reselected() {
    let (mut peer, mut opened) = open(MODES, SessionStart::New, settings::OWN).await;
    let settings = next_settings(&mut opened.events).await;
    let permission = settings.permission.unwrap();
    assert_eq!(permission.current.as_deref(), Some("own"));
    assert!(permission.options.iter().any(|option| option.id == "plan"));
    assert!(settings.model.is_some());
    assert!(settings.effort.is_some());

    let frames = recorded(MODES);
    let index = frames
        .iter()
        .position(|frame| frame["client"]["method"] == "session/set_config_option")
        .unwrap();
    let native_default = frames
        .iter()
        .find_map(|frame| {
            let notice = &frame["server"]["params"]["update"];
            let configs = notice["configOptions"].as_array()?;
            configs
                .iter()
                .any(|option| option["category"] == "mode" && option["currentValue"] == "default")
                .then_some(&frame["server"])
        })
        .unwrap();

    let exchange = async |peer: &mut Peer, mut reply: Value| {
        let expected = &frames[index]["client"];
        let sent = peer.written().await;
        assert_eq!(sent["method"], expected["method"]);
        assert_eq!(sent["params"], expected["params"]);
        reply["id"] = sent["id"].clone();
        send(peer, &reply).await;
    };
    let (outcome, ()) = tokio::join!(
        opened
            .runtime
            .change_setting(permission_change("accept-edits")),
        exchange(&mut peer, frames[index + 1]["server"].clone())
    );
    assert_eq!(outcome, SettingOutcome::Applied);
    assert_current_permission(&mut opened.events, "accept-edits").await;
    send(&mut peer, native_default).await;
    assert_current_permission(&mut opened.events, "default").await;

    let mismatched = json!({
        "jsonrpc": "2.0",
        "result": {"configOptions": native_default["params"]["update"]["configOptions"]}
    });
    let (outcome, ()) = tokio::join!(
        opened
            .runtime
            .change_setting(permission_change("accept-edits")),
        exchange(&mut peer, mismatched)
    );
    assert!(matches!(outcome, SettingOutcome::Refused { .. }));
    assert_current_permission(&mut opened.events, "default").await;

    let native_plan = frames
        .iter()
        .find(|frame| frame["server"]["params"]["update"]["currentModeId"] == "plan")
        .unwrap();
    send(&mut peer, &native_plan["server"]).await;
    assert_current_permission(&mut opened.events, "plan").await;
    let (outcome, ()) = tokio::join!(
        opened
            .runtime
            .change_setting(permission_change("accept-edits")),
        exchange(&mut peer, frames[index + 1]["server"].clone())
    );
    assert_eq!(outcome, SettingOutcome::Applied);
    assert_current_permission(&mut opened.events, "accept-edits").await;
    assert_eq!(
        opened
            .runtime
            .change_setting(permission_change("full-access"))
            .await,
        SettingOutcome::ReopenSession
    );
    close(opened, peer).await;
}

#[tokio::test]
async fn resume_refuses_to_open_if_confirming_effort_changes_the_selected_model() {
    let (mut peer, io) = pipes();
    let mut request = request(SessionStart::Resume(NativeSessionId::new("session-1")));
    request.settings.model = Some("gemini-4-neon".to_owned());
    request.settings.effort = Some("high".to_owned());
    let opening = tokio::spawn(runtime::open(io, request, settings::FULL.to_owned()));
    startup(&mut peer, RESUME).await;

    let frames = recorded(RESUME);
    let mut configs = frames
        .iter()
        .find_map(|frame| frame["server"]["result"]["configOptions"].as_array())
        .unwrap()
        .clone();
    for (id, value) in [("model", "gemini-4-neon"), ("thought_level", "high")] {
        let call = peer.written().await;
        assert_eq!(call["method"], "session/set_config_option");
        assert_eq!(
            call["params"],
            json!({"sessionId": "session-1", "configId": id, "value": value})
        );
        for config in &mut configs {
            if config["id"] == id {
                config["currentValue"] = json!(value);
            } else if id == "thought_level" && config["id"] == "model" {
                config["currentValue"] = json!("gemini-3.1-pro");
            }
        }
        send(
            &mut peer,
            &json!({
                "jsonrpc": "2.0",
                "id": call["id"],
                "result": {"configOptions": configs}
            }),
        )
        .await;
    }
    // Keep the connection alive until startup checks the final settings and closes it.
    let (result, ()) = tokio::join!(opening, exit_on_eof(peer));
    let problem = result.unwrap().unwrap_err();
    assert_eq!(problem.kind, ProblemKind::Other);
    assert_eq!(
        problem.message,
        "Antigravity did not confirm the requested setting"
    );
}

#[tokio::test]
async fn native_mode_changes_keep_the_own_and_full_access_policies() {
    let frames = recorded(MODES);
    let update = frames
        .iter()
        .find(|frame| {
            frame["server"]["params"]["update"]["sessionUpdate"] == "config_option_update"
        })
        .unwrap();
    for (policy, other) in [
        (settings::OWN, settings::FULL),
        (settings::FULL, settings::OWN),
    ] {
        let (mut peer, mut opened) = open(MODES, SessionStart::New, policy).await;
        assert_current_permission(&mut opened.events, policy).await;
        send(&mut peer, &update["server"]).await;
        assert_current_permission(&mut opened.events, policy).await;
        assert_eq!(
            opened
                .runtime
                .change_setting(permission_change(policy))
                .await,
            SettingOutcome::Applied
        );
        assert_eq!(
            opened
                .runtime
                .change_setting(permission_change(other))
                .await,
            SettingOutcome::ReopenSession
        );
        close(opened, peer).await;
    }
}

fn permission_change(value: &str) -> SettingChange {
    SettingChange {
        generation: GENERATION,
        setting: SettingKey::Permission,
        value: value.to_owned(),
    }
}

async fn assert_current_permission(events: &mut EventStream, expected: &str) {
    let permission = next_settings(events).await.permission.unwrap();
    assert_eq!(permission.current.as_deref(), Some(expected));
}

async fn next_settings(events: &mut EventStream) -> HarnessSettings {
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = events.recv().await {
            if let EventKind::SettingsState(settings) = event.kind {
                return settings;
            }
        }
        panic!("Antigravity runtime stopped before reporting settings");
    })
    .await
    .expect("Antigravity runtime reports settings")
}

#[tokio::test(start_paused = true)]
async fn resume_errors_distinguish_missing_history_from_other_native_failures() {
    let missing = "Failed to read session session-missing; retry, or load it with session/load";
    for (fixture, expected, message) in [
        (
            MISSING_RESUME.to_owned(),
            ProblemKind::NativeHistoryUnavailable,
            missing,
        ),
        (
            MISSING_RESUME.replace(
                "Failed to read session session-missing",
                "Failed to read session another-session",
            ),
            ProblemKind::Other,
            "Failed to read session another-session; retry, or load it with session/load",
        ),
        (
            MISSING_RESUME.replace(missing, "Configured model not found"),
            ProblemKind::Other,
            "Configured model not found",
        ),
        (
            MISSING_RESUME
                .replace(missing, "Method not found")
                .replace("-32603", "-32601"),
            ProblemKind::NativeHistoryUnavailable,
            "Method not found",
        ),
    ] {
        let (mut peer, io) = pipes();
        let native_session = NativeSessionId::new("session-missing");
        let resume = request(SessionStart::Resume(native_session));
        let opening = tokio::spawn(runtime::open(io, resume, settings::OWN.to_owned()));
        startup(&mut peer, &fixture).await;
        let (result, ()) = tokio::join!(opening, exit_on_eof(peer));
        let problem = result.unwrap().unwrap_err();
        assert_eq!(problem.message, message);
        assert_eq!(problem.kind, expected, "native error: {message}");
    }
}

#[tokio::test]
async fn signed_out_reports_login_required_without_attempting_authentication() {
    let detail = "Authentication required: the credentials for this profile expired";
    for (fixture, expected_message) in [
        (SIGNED_OUT.to_owned(), ANTIGRAVITY.sign_in_guidance),
        (
            SIGNED_OUT.replace("Authentication required", detail),
            detail,
        ),
    ] {
        let (mut peer, io) = pipes();
        let opening = tokio::spawn(runtime::open(
            io,
            request(SessionStart::New),
            settings::OWN.to_owned(),
        ));
        startup(&mut peer, &fixture).await;
        let (result, ()) = tokio::join!(opening, exit_on_eof(peer));
        let problem = result.unwrap().unwrap_err();
        assert_eq!(problem.kind, ProblemKind::LoginRequired);
        assert_eq!(problem.message, expected_message);
    }
}

use std::sync::Arc;

use async_trait::async_trait;

use crate::conformance::{NewTurn, Provider, Steering, SubAgentApprovals, SubAgentFrames};
use crate::{EventStream, HarnessRuntime, NativeRequestId, NativeTurnId, RuntimeGeneration};

struct AcpProvider {
    peer: Peer,
    opened: OpenedRuntime,
    prompt: Option<Value>,
    steer: Option<Value>,
}

pub(crate) async fn provider() -> Box<dyn Provider> {
    let session = SessionStart::Resume(NativeSessionId::new("session-1"));
    let (peer, mut opened) = open(RESUME, session, settings::OWN).await;
    drain(&mut opened.events).await;
    Box::new(AcpProvider {
        peer,
        opened,
        prompt: None,
        steer: None,
    })
}

#[async_trait]
impl Provider for AcpProvider {
    fn new_turn(&self) -> NewTurn {
        NewTurn::WrittenThenProcessing
    }

    fn steering(&self) -> Steering {
        Steering::Supported
    }

    fn accepted_steer(&self, _: &NativeTurnId) -> DispatchOutcome {
        // A concurrent Prompt has no reply until it settles: the write is all there is.
        DispatchOutcome::Written
    }

    async fn submit_steer(&mut self, id: &str, turn: &NativeTurnId) -> DispatchOutcome {
        let outcome = self.submit_steer_unanswered(id, turn).await;
        // agy answers the Prompt the steer overtook, and goes on with the steer.
        let earlier = self.prompt.take().expect("the first prompt")["id"].clone();
        send(&mut self.peer, &end_turn_reply(&earlier)).await;
        outcome
    }

    async fn submit_steer_unanswered(&mut self, id: &str, turn: &NativeTurnId) -> DispatchOutcome {
        let outcome = self
            .opened
            .runtime
            .submit(crate::conformance::steer(id, turn))
            .await;
        let written = self.peer.written().await;
        assert_eq!(written["method"], "session/prompt");
        self.steer = Some(written);
        // The steer closes what was open before it; that is the dispatch's own evidence.
        let flushed = drain(&mut self.opened.events).await;
        assert!(
            flushed.iter().all(|kind| matches!(
                kind,
                EventKind::MessageCompleted { .. } | EventKind::ReasoningUpdated { .. }
            )),
            "{flushed:?}"
        );
        outcome
    }

    async fn refuse_steer_late(&mut self, _id: &str) {
        let id = self.steer.take().expect("a steer in flight")["id"].clone();
        send(
            &mut self.peer,
            &json!({"jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Invalid params"}}),
        )
        .await;
    }

    async fn interrupt_turn(&mut self, turn: &NativeTurnId) -> crate::InterruptOutcome {
        let outcome = self
            .opened
            .runtime
            .interrupt(crate::InterruptRequest {
                generation: GENERATION,
                expected_turn: turn.clone(),
            })
            .await;
        assert_eq!(self.peer.written().await["method"], "session/cancel");
        outcome
    }

    fn loss(&self) -> (Option<i32>, &'static str) {
        (Some(23), "")
    }

    fn loss_dispatch(&self) -> DispatchOutcome {
        // ACP has no separate write acknowledgment. A successful write is reported
        // before the process loss, and the Chat still lacks evidence of processing.
        DispatchOutcome::Written
    }

    fn approval_answer(
        &self,
        request: &NativeRequestId,
        generation: RuntimeGeneration,
    ) -> InteractionResponse {
        InteractionResponse {
            request: request.clone(),
            generation,
            answer: InteractionAnswer::NativeApproval("allow".to_owned()),
        }
    }

    fn runtime(&self) -> Arc<dyn HarnessRuntime> {
        self.opened.runtime.clone()
    }

    fn events(&mut self) -> &mut EventStream {
        &mut self.opened.events
    }

    fn sub_agent_frames(&self) -> SubAgentFrames {
        SubAgentFrames::EndWithThePrompt
    }

    fn sub_agent_approvals(&self) -> SubAgentApprovals {
        SubAgentApprovals::EndsWithTheTurn
    }

    async fn play_sub_agent_approval(&mut self, _id: &str) -> NativeRequestId {
        // A child conversation's command asks, named by the prefix of its tool call.
        let frames = recorded(RESUME);
        let mut permission = frames
            .iter()
            .find(|frame| frame["server"]["method"] == "session/request_permission")
            .unwrap()["server"]
            .clone();
        permission["params"]["toolCall"]["toolCallId"] = json!("child_1:call_1");
        send(&mut self.peer, &permission).await;
        drain(&mut self.opened.events)
            .await
            .into_iter()
            .find_map(|kind| match kind {
                EventKind::InteractionRequested(request) => {
                    assert_eq!(
                        request.owner,
                        Some(crate::NativeSubAgentId::new("child_1")),
                        "it names the child conversation"
                    );
                    Some(request.request)
                }
                _ => None,
            })
            .expect("agy asked on the child's behalf")
    }

    async fn end_parent_turn(&mut self, _id: &str) {
        let id = self.prompt.take().expect("a prompt in flight")["id"].clone();
        send(&mut self.peer, &end_turn_reply(&id)).await;
    }

    async fn play_sub_agent_at_rest(&mut self) {
        // The frames of a sub-agent's tool call, named by its prefix, after the prompt
        // that held it has ended: nothing of it is a turn or a sub-agent.
        for frame in [
            json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"session-1","update":{
                "sessionUpdate":"tool_call","toolCallId":"child_1:call_1","title":"Read rate-limit.ts",
                "kind":"read","status":"in_progress","rawInput":{"AbsolutePath":"/work/chat-1/src/rate-limit.ts"}
            }}}),
            json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"session-1","update":{
                "sessionUpdate":"tool_call_update","toolCallId":"child_1:call_1","status":"completed"
            }}}),
        ] {
            send(&mut self.peer, &frame).await;
        }
    }

    async fn start_turn(&mut self, id: &str) -> DispatchOutcome {
        let outcome = self.opened.runtime.submit(start_turn(id)).await;
        let prompt = self.peer.written().await;
        assert_eq!(prompt["method"], "session/prompt");
        self.prompt = Some(prompt);
        outcome
    }

    async fn show_processing(&mut self, _id: &str) -> NativeTurnId {
        let frames = recorded(PROMPT);
        let message = frames
            .iter()
            .find(|frame| {
                frame["server"]["params"]["update"]["sessionUpdate"] == "agent_message_chunk"
            })
            .unwrap();
        send(&mut self.peer, &message["server"]).await;
        drain(&mut self.opened.events)
            .await
            .into_iter()
            .find_map(|kind| match kind {
                EventKind::TextDelta { turn, .. } => Some(turn),
                _ => None,
            })
            .unwrap()
    }

    async fn submit_unanswered(&mut self, id: &str) -> DispatchOutcome {
        self.start_turn(id).await
    }

    async fn refuse_late(&mut self, _id: &str) {
        let id = self.prompt.take().unwrap()["id"].clone();
        send(
            &mut self.peer,
            &json!({
                "jsonrpc":"2.0","id":id,"error":{"code":-32602,"message":"Invalid params"}
            }),
        )
        .await;
    }

    async fn submit_and_lose_process(&mut self, id: &str) -> DispatchOutcome {
        let outcome = self.start_turn(id).await;
        self.peer.exit(23);
        outcome
    }

    async fn request_approval(&mut self) -> NativeRequestId {
        assert_eq!(self.start_turn("approval").await, DispatchOutcome::Written);
        let frames = recorded(RESUME);
        let permission = frames
            .iter()
            .find(|frame| frame["server"]["method"] == "session/request_permission")
            .unwrap();
        send(&mut self.peer, &permission["server"]).await;
        drain(&mut self.opened.events)
            .await
            .into_iter()
            .find_map(|kind| match kind {
                EventKind::InteractionRequested(request) => Some(request.request),
                _ => None,
            })
            .unwrap()
    }

    async fn respond(&mut self, response: InteractionResponse) -> RespondOutcome {
        let outcome = self.opened.runtime.respond(response).await;
        if outcome == RespondOutcome::Sent {
            assert_eq!(
                self.peer.written().await["result"]["outcome"]["optionId"],
                "allow"
            );
        }
        outcome
    }

    async fn assert_nothing_else_written(&mut self) {
        self.peer.assert_nothing_written().await;
    }
}

#[tokio::test]
async fn a_native_question_reaches_the_person_as_an_antigravity_message() {
    let (mut peer, mut opened) = open(QUESTION, SessionStart::New, settings::OWN).await;
    let frames = recorded(QUESTION);
    let mut input = start_turn("question");
    input.text = frames[6]["client"]["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(opened.runtime.submit(input).await, DispatchOutcome::Written);
    let outgoing = peer.written().await;
    for frame in &frames[7..] {
        let mut incoming = frame["server"].clone();
        if incoming.get("result").is_some() {
            incoming["id"] = outgoing["id"].clone();
        }
        send(&mut peer, &incoming).await;
    }
    assert!(drain(&mut opened.events).await.iter().any(|kind| matches!(
        kind,
        EventKind::MessageCompleted { text, .. }
            if text.contains("What fixture color should I use?\n- [1] Indigo\n- [2] Moss")
    )));
    assert_eq!(
        opened.runtime.submit(start_turn("answer")).await,
        DispatchOutcome::Written
    );
    assert_eq!(peer.written().await["method"], "session/prompt");
    close(opened, peer).await;
}

async fn prompt_end(events: &mut EventStream, submission: &str) -> (TurnOutcome, Vec<EventKind>) {
    let mut preceding = Vec::new();
    let outcome = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event = events
                .recv()
                .await
                .unwrap_or_else(|| panic!("event stream closed before Prompt {submission} ended"));
            match event.kind {
                EventKind::TurnEnded {
                    outcome,
                    submissions,
                    ..
                } if submissions.iter().any(|id| id.0 == submission) => {
                    return outcome;
                }
                kind => preceding.push(kind),
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Prompt {submission} did not end within five seconds"));
    (outcome, preceding)
}

// The cancel notification cannot fit in this pipe without the peer reading.
async fn interruption_peer() -> (Peer, OpenedRuntime, Value, NativeTurnId, NativeRequestId) {
    let (mut peer, io) = crate::scripted::pipes_with_input_capacity(32);
    let opening = tokio::spawn(runtime::open(
        io,
        request(SessionStart::New),
        settings::OWN.to_owned(),
    ));
    startup(&mut peer, PROMPT).await;
    let mut opened = opening.await.unwrap().unwrap();
    let (write, prompt) = tokio::join!(
        opened.runtime.submit(start_turn("old-prompt")),
        peer.written()
    );
    assert_eq!(write, DispatchOutcome::Written);
    let mut permission = recorded_permission();
    permission["id"] = json!("already-answered");
    send(&mut peer, &permission).await;
    let answered = next_approval(&mut opened.events).await;
    let (outcome, reply) = tokio::join!(
        opened.runtime.respond(allow_approval(answered)),
        peer.written(),
    );
    assert_eq!(outcome, RespondOutcome::Sent);
    assert_eq!(reply["id"], "already-answered");
    assert_eq!(reply["result"]["outcome"]["outcome"], "selected");
    permission["id"] = json!("old-first");
    send(&mut peer, &permission).await;
    let first = next_approval(&mut opened.events).await;
    permission["id"] = json!("old-second");
    send(&mut peer, &permission).await;
    let turn = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let EventKind::InteractionRequested(approval) =
                opened.events.recv().await.expect("permission event").kind
            {
                return approval.turn.expect("approval's Turn");
            }
        }
    })
    .await
    .expect("the second unanswered approval must be shown");
    (peer, opened, prompt, turn, first)
}

fn allow_approval(request: NativeRequestId) -> InteractionResponse {
    InteractionResponse {
        generation: GENERATION,
        request,
        answer: InteractionAnswer::NativeApproval("allow".to_owned()),
    }
}

#[tokio::test(start_paused = true)]
async fn interrupt_answers_the_original_permissions_after_its_prompt_ends() {
    use std::{
        future::{Future, poll_fn},
        pin::pin,
        task::Poll,
    };

    use crate::{InteractionResolution, InterruptOutcome, InterruptRequest};

    let (mut peer, mut opened, original, turn, pending) = interruption_peer().await;
    let stop = InterruptRequest {
        generation: GENERATION,
        expected_turn: turn,
    };
    let mut interrupt = pin!(opened.runtime.interrupt(stop.clone()));
    poll_fn(|cx| {
        assert!(interrupt.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    let mut duplicate = recorded_permission();
    duplicate["id"] = json!("already-answered");
    send(&mut peer, &duplicate).await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": original["id"], "result": {"stopReason": "cancelled"}}),
    )
    .await;
    let (outcome, events) = prompt_end(&mut opened.events, "old-prompt").await;
    assert_eq!(outcome, TurnOutcome::Interrupted);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event,
                EventKind::InteractionResolved {
                    resolution: InteractionResolution::Withdrawn,
                    ..
                }
            ))
            .count(),
        2
    );

    let read = async {
        assert_eq!(peer.written().await["method"], "session/cancel");
        let mut cancelled = Vec::new();
        for _ in 0..2 {
            let reply = peer.written().await;
            assert_eq!(
                reply["result"]["outcome"]["outcome"], "cancelled",
                "{reply}"
            );
            cancelled.push(reply["id"].as_str().unwrap().to_owned());
        }
        cancelled.sort_unstable();
        assert_eq!(cancelled, ["old-first", "old-second"]);
        assert_eq!(peer.written().await["method"], "session/prompt");
    };
    let (outcome, wrote, stale, ()) = tokio::join!(
        interrupt,
        opened.runtime.submit(start_turn("next-prompt")),
        opened.runtime.respond(allow_approval(pending)),
        read,
    );
    assert_eq!(outcome, InterruptOutcome::Acknowledged);
    assert_eq!(wrote, DispatchOutcome::Written);
    assert_eq!(stale, RespondOutcome::NotSent(Refusal::UnknownRequest));
    assert!(matches!(
        opened.runtime.interrupt(stop).await,
        InterruptOutcome::NotSent(Refusal::TurnMismatch { active: Some(_) })
    ));

    let mut permission = recorded_permission();
    permission["id"] = json!("old-first");
    send(&mut peer, &permission).await;
    let selected = next_approval(&mut opened.events).await;
    let (outcome, reply) = tokio::join!(
        opened.runtime.respond(allow_approval(selected)),
        peer.written(),
    );
    assert_eq!(outcome, RespondOutcome::Sent);
    assert_eq!(reply["id"], "old-first");
    assert_eq!(reply["result"]["outcome"]["outcome"], "selected");
    peer.assert_nothing_written().await;
}

#[tokio::test(start_paused = true)]
async fn interrupt_is_unconfirmed_if_a_captured_permission_reply_cannot_be_written() {
    use std::{
        future::{Future, poll_fn},
        pin::pin,
        task::Poll,
    };

    use crate::{InterruptOutcome, InterruptRequest};

    let (mut peer, mut opened, original, turn, _) = interruption_peer().await;
    let mut interrupt = pin!(opened.runtime.interrupt(InterruptRequest {
        generation: GENERATION,
        expected_turn: turn,
    }));
    poll_fn(|cx| {
        assert!(interrupt.as_mut().poll(cx).is_pending());
        Poll::Ready(())
    })
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": original["id"], "result": {"stopReason": "cancelled"}}),
    )
    .await;
    assert_eq!(
        prompt_end(&mut opened.events, "old-prompt").await.0,
        TurnOutcome::Interrupted
    );
    let read_cancel = async {
        assert_eq!(peer.written().await["method"], "session/cancel");
        drop(peer);
    };
    let (outcome, ()) = tokio::join!(interrupt, read_cancel);
    assert_eq!(outcome, InterruptOutcome::Unconfirmed);
}

#[tokio::test]
async fn stop_notifies_antigravity_and_cancels_its_unanswered_permission() {
    use crate::{InteractionResolution, InterruptOutcome, InterruptRequest, ToolStatus};
    let (mut peer, mut opened) = open(
        RESUME,
        SessionStart::Resume(NativeSessionId::new("session-1")),
        settings::OWN,
    )
    .await;
    assert_eq!(
        opened.runtime.submit(start_turn("stop")).await,
        DispatchOutcome::Written
    );
    let outgoing = peer.written().await;
    let frames = recorded(RESUME);
    let permission = frames
        .iter()
        .find(|frame| frame["server"]["method"] == "session/request_permission")
        .unwrap();
    let update = |update: Value| {
        json!({"jsonrpc":"2.0","method":"session/update","params":{
            "sessionId":"session-1","update": update
        }})
    };
    send(
        &mut peer,
        &update(
            json!({"sessionUpdate":"tool_call","toolCallId":"earlier-failure",
            "title":"Earlier command","kind":"execute","status":"failed"}),
        ),
    )
    .await;
    let mut call = permission["server"]["params"]["toolCall"].clone();
    call["status"] = json!("in_progress");
    send(&mut peer, &update(call)).await;
    let tool = &permission["server"]["params"]["toolCall"]["toolCallId"];
    let tool_update = |status: &str| {
        update(json!({"sessionUpdate":"tool_call_update","toolCallId":tool,"status":status}))
    };
    send(&mut peer, &tool_update("pending")).await;
    send(&mut peer, &permission["server"]).await;
    let events = drain(&mut opened.events).await;
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::ToolUpdated { item, status: ToolStatus::Failed, output: None, .. }
            if item.0 == "earlier-failure"
    )));
    let approval = events
        .iter()
        .find_map(|kind| match kind {
            EventKind::InteractionRequested(request) => Some(request.clone()),
            _ => None,
        })
        .unwrap();
    let turn = approval.turn.unwrap();

    let outcome = opened
        .runtime
        .interrupt(InterruptRequest {
            generation: GENERATION,
            expected_turn: turn,
        })
        .await;
    assert_eq!(outcome, InterruptOutcome::Acknowledged);
    assert_eq!(
        peer.written().await,
        json!({
            "jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"session-1"}
        })
    );
    assert_eq!(
        peer.written().await,
        json!({
            "jsonrpc":"2.0","id":"1","result":{"outcome":{"outcome":"cancelled"}}
        })
    );

    // agy reports the cancelled permission as an in-progress tool, then a failure.
    send(&mut peer, &tool_update("in_progress")).await;
    send(&mut peer, &tool_update("failed")).await;
    let failure_output = "output from the earlier failed command";
    send(
        &mut peer,
        &update(
            json!({"sessionUpdate":"tool_call_update","toolCallId":"earlier-failure",
            "rawOutput":{"exit_code":1,"output":failure_output}}),
        ),
    )
    .await;
    let before_reply = drain(&mut opened.events).await;
    assert!(
        !before_reply
            .iter()
            .any(|kind| matches!(kind, EventKind::TurnEnded { .. })),
        "the turn ended before the cancelled Prompt reply"
    );
    let last_tool_update = |id: &str| {
        before_reply.iter().rev().find_map(|kind| match kind {
            EventKind::ToolUpdated {
                item,
                status,
                output,
                ..
            } if item.0 == id => Some((*status, output.as_deref())),
            _ => None,
        })
    };
    assert!(matches!(
        last_tool_update(tool.as_str().unwrap()),
        Some((ToolStatus::FailedAfterInterrupt, _))
    ));
    assert_eq!(
        last_tool_update("earlier-failure"),
        Some((ToolStatus::Failed, Some(failure_output)))
    );

    send(
        &mut peer,
        &json!({"jsonrpc":"2.0","id":outgoing["id"],"result":{"stopReason":"cancelled"}}),
    )
    .await;
    let after_reply = drain(&mut opened.events).await;

    assert_eq!(
        crate::outcome::read_end(&after_reply),
        Some(TurnOutcome::Interrupted)
    );
    assert!(before_reply.iter().chain(&after_reply).any(|kind| matches!(
        kind,
        EventKind::InteractionResolved { request, resolution: InteractionResolution::Withdrawn }
            if request == &approval.request
    )));
    close(opened, peer).await;
}

#[cfg(unix)]
#[tokio::test]
async fn inspection_probes_login_via_cli_status_with_auto_update_disabled_and_options_skips_it() {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use crate::{HarnessAdapter, Inspection, LoginState};

    const CHILD: &str = "TICKETD_TEST_ANTIGRAVITY_LOGIN_PROBE";
    const TEST: &str = "antigravity::tests::inspection_probes_login_via_cli_status_with_auto_update_disabled_and_options_skips_it";
    if let Some(marker) = std::env::var_os(CHILD) {
        let marker = PathBuf::from(marker);
        let inspection = super::Antigravity::default().inspect().await;
        assert!(
            matches!(
                &inspection,
                Inspection::Installed {
                    version: Some(version),
                    login: LoginState::SignedIn,
                    ..
                } if version == "1.5.22"
            ),
            "{inspection:?}"
        );
        assert_eq!(fs::read_to_string(&marker).unwrap_or_default(), "status\n");

        let adapter = super::Antigravity::default();
        let options = adapter.options().await.unwrap();
        assert_eq!(options.models.len(), 1);
        let again = adapter.options().await.unwrap();
        assert_eq!(again.models, options.models);
        assert_eq!(
            fs::read_to_string(&marker).unwrap_or_default(),
            "status\nmodels\n",
            "options() must skip login --status, avoid acp, and cache agy models per version"
        );
        return;
    }

    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("agy");
    let marker = directory.path().join("calls");
    fs::write(
        &executable,
        r#"#!/bin/sh
[ "$AGY_CLI_DISABLE_AUTO_UPDATE" = true ] || exit 3
case "$1" in
  --version)
    printf '1.5.22\n'
    ;;
  login)
    [ "$2" = --status ] || exit 2
    printf 'status\n' >> "$TICKETD_TEST_ANTIGRAVITY_LOGIN_PROBE"
    printf 'Signed in as user@example.test (Google OAuth).\n'
    ;;
  models)
    printf 'models\n' >> "$TICKETD_TEST_ANTIGRAVITY_LOGIN_PROBE"
    printf 'gemini-4-neon-high  Gemini 4 Neon (High)\n'
    ;;
  acp)
    printf 'acp\n' >> "$TICKETD_TEST_ANTIGRAVITY_LOGIN_PROBE"
    exit 9
    ;;
  *)
    exit 2
    ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&executable, Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST])
        .env("PATH", directory.path())
        .env("SHELL", "/usr/bin/false")
        .env("HOME", directory.path())
        .env(CHILD, &marker)
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "0")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
}

#[tokio::test]
async fn ask_question_keeps_preceding_message_together_and_emits_no_step_across_turns() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    let update = |body| {
        json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {"sessionId": "session-1", "update": body}
        })
    };

    // Turn 1: prose explanation followed by ask_question and its formatted options.
    assert_eq!(
        opened.runtime.submit(start_turn("grill-1")).await,
        DispatchOutcome::Written
    );
    let first_prompt = peer.written().await;
    send(
        &mut peer,
        &text_update("agent_message_chunk", "Here are the tradeoffs."),
    )
    .await;
    send(
        &mut peer,
        &update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_q1",
            "name": "ask_question",
            "status": "in_progress",
            "kind": "other",
            "title": "Run ask_question"
        })),
    )
    .await;
    send(
        &mut peer,
        &update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_q1",
            "name": "ask_question",
            "status": "pending",
            "kind": "other",
            "title": "Run ask_question"
        })),
    )
    .await;
    send(
        &mut peer,
        &text_update(
            "agent_message_chunk",
            "\nWhich option?\n- [1] Alpha\n- [2] Beta\n",
        ),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": first_prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, turn1_events) = prompt_end(&mut opened.events, "grill-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    assert!(
        !turn1_events
            .iter()
            .any(|kind| matches!(kind, EventKind::ToolUpdated { .. })),
        "ask_question should not emit a tool step: {turn1_events:?}"
    );
    let turn1_messages: Vec<_> = turn1_events
        .iter()
        .filter_map(|kind| match kind {
            EventKind::MessageCompleted { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        turn1_messages,
        vec!["Here are the tradeoffs.\n\nWhich option?\n- [1] Alpha\n- [2] Beta\n"]
    );
    let streamed: String = turn1_events
        .iter()
        .filter_map(|kind| match kind {
            EventKind::TextDelta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(streamed, turn1_messages[0]);

    // Turn 2: agy closes Turn 1's ask_question via tool_call_update (with or without `name`).
    assert_eq!(
        opened.runtime.submit(start_turn("grill-2")).await,
        DispatchOutcome::Written
    );
    let second_prompt = peer.written().await;
    send(
        &mut peer,
        &update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_q1",
            "name": "ask_question",
            "status": "in_progress"
        })),
    )
    .await;
    send(
        &mut peer,
        &update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_q1",
            "status": "completed"
        })),
    )
    .await;
    send(
        &mut peer,
        &text_update("agent_message_chunk", "Locked in Alpha."),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": second_prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, turn2_events) = prompt_end(&mut opened.events, "grill-2").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    assert!(
        !turn2_events
            .iter()
            .any(|kind| matches!(kind, EventKind::ToolUpdated { .. })),
        "follow-up ask_question completion should not emit a tool step: {turn2_events:?}"
    );
    let turn2_messages: Vec<_> = turn2_events
        .iter()
        .filter_map(|kind| match kind {
            EventKind::MessageCompleted { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(turn2_messages, vec!["Locked in Alpha."]);
    close(opened, peer).await;
}

#[tokio::test]
async fn mid_turn_thought_chunks_do_not_split_the_message() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("thought-split")).await,
        DispatchOutcome::Written
    );
    let outgoing = peer.written().await;
    send(
        &mut peer,
        &text_update("agent_thought_chunk", "Initial thought"),
    )
    .await;
    send(
        &mut peer,
        &text_update("agent_message_chunk", "### Research\n\nFindings."),
    )
    .await;
    send(
        &mut peer,
        &text_update("agent_thought_chunk", "\nFollow-up check"),
    )
    .await;
    send(
        &mut peer,
        &text_update("agent_message_chunk", "\n\nTypecheck passed."),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": outgoing["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "thought-split").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    let messages: Vec<_> = events
        .iter()
        .filter_map(|kind| match kind {
            EventKind::MessageCompleted { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        messages,
        vec!["### Research\n\nFindings.\n\nTypecheck passed."]
    );
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::ReasoningUpdated { running: false, text: Some(text), .. }
            if text == "Initial thought\nFollow-up check"
    )));
    close(opened, peer).await;
}

#[test]
fn stored_ask_question_tool_reads_as_no_steps() {
    use ticketd_core::{ChatToolState, harnesses::ANTIGRAVITY};

    use crate::{ToolEvidence, read_tool_steps};

    let input = json!({
        "toolCallId": "call_q1",
        "title": "Run ask_question",
        "name": "ask_question",
        "status": "completed",
        "rawInput": {}
    })
    .to_string();
    let steps = read_tool_steps(
        ANTIGRAVITY.key.as_str(),
        ToolEvidence {
            name: "Run ask_question",
            input: &input,
            state: ChatToolState::Completed,
            output: None,
            working_directory: "/workspace",
        },
    );
    assert!(steps.is_empty(), "expected no steps, got {steps:?}");

    let child_input = json!({
        "toolCallId": "child-1:call_q1",
        "title": "Run ask_question",
        "name": "ask_question",
        "status": "completed",
        "rawInput": {}
    })
    .to_string();
    let child_steps = read_tool_steps(
        ANTIGRAVITY.key.as_str(),
        ToolEvidence {
            name: "Run ask_question",
            input: &child_input,
            state: ChatToolState::Completed,
            output: None,
            working_directory: "/workspace",
        },
    );
    assert!(
        !child_steps.is_empty(),
        "child-owned ask_question step should remain visible"
    );
}

#[tokio::test]
async fn ordinary_tool_reusing_a_prior_ask_question_id_keeps_its_completion_updates() {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    let update = |update| {
        json!({
            "jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": "session-1", "update": update}
        })
    };

    // Turn 1 leaves both IDs tracked as `ask_question` when the turn ends.
    assert_eq!(
        opened.runtime.submit(start_turn("reuse-1")).await,
        DispatchOutcome::Written
    );
    let first_prompt = peer.written().await;
    for id in ["call_reused", "call_perm_reused"] {
        send(
            &mut peer,
            &update(json!({
                "sessionUpdate": "tool_call",
                "toolCallId": id,
                "name": "ask_question",
                "status": "in_progress",
                "kind": "other",
                "title": "Run ask_question"
            })),
        )
        .await;
    }
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": first_prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;
    let (outcome, _) = prompt_end(&mut opened.events, "reuse-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    // Turn 2 reuses `call_reused` via `tool_call` and `call_perm_reused` via `request_permission`,
    // then finishes both with unnamed `tool_call_update` completions.
    assert_eq!(
        opened.runtime.submit(start_turn("reuse-2")).await,
        DispatchOutcome::Written
    );
    let second_prompt = peer.written().await;
    send(
        &mut peer,
        &update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_reused",
            "name": "run_command",
            "status": "in_progress",
            "kind": "execute",
            "title": "Run cargo test"
        })),
    )
    .await;
    let mut permission = recorded_permission();
    permission["id"] = json!("approval-reuse");
    permission["params"]["sessionId"] = json!("session-1");
    permission["params"]["toolCall"]["toolCallId"] = json!("call_perm_reused");
    send(&mut peer, &permission).await;
    for id in ["call_reused", "call_perm_reused"] {
        send(
            &mut peer,
            &update(json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": id,
                "status": "completed"
            })),
        )
        .await;
    }
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": second_prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "reuse-2").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    for id in ["call_reused", "call_perm_reused"] {
        assert!(
            events.iter().any(|kind| matches!(
                kind,
                EventKind::ToolUpdated {
                    item,
                    status: crate::ToolStatus::Succeeded,
                    ..
                } if item.0 == id
            )),
            "ordinary tool `{id}` reusing an ask_question ID lost its completion update: {events:?}"
        );
    }
    close(opened, peer).await;
}

async fn open_with_brain(
    fixture: &str,
    start: SessionStart,
    mode: &str,
    brain_root: Option<PathBuf>,
) -> (Peer, OpenedRuntime) {
    let (mut peer, io) = pipes();
    let opening = tokio::spawn(runtime::open_with_brain_root(
        io,
        request(start),
        mode.to_owned(),
        brain_root,
    ));
    startup(&mut peer, fixture).await;
    (peer, opening.await.unwrap().unwrap())
}

fn ensure_brain_session(root: &std::path::Path, conv_id: &str) {
    let sys = root.join(conv_id).join(".system_generated");
    std::fs::create_dir_all(sys.join("logs")).unwrap();
    std::fs::create_dir_all(sys.join("subagents")).unwrap();
    std::fs::create_dir_all(sys.join("swarm")).unwrap();
}

fn append_brain_jsonl(root: &std::path::Path, conv_id: &str, entry: &Value) {
    ensure_brain_session(root, conv_id);
    let path = root
        .join(conv_id)
        .join(".system_generated/logs/transcript.jsonl");
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{entry}").unwrap();
}

fn write_brain_subagent_meta(
    root: &std::path::Path,
    parent_id: &str,
    child_id: &str,
    role: &str,
    type_name: &str,
    state: &str,
    spawn_step_index: u64,
) {
    ensure_brain_session(root, parent_id);
    let path = root
        .join(parent_id)
        .join(".system_generated/subagents")
        .join(format!("{child_id}.json"));
    let payload = json!({
        "conversationId": child_id,
        "subagentDescriptor": {
            "typeName": type_name,
            "role": role,
        },
        "state": state,
        "spawnStepIndex": spawn_step_index,
    });
    std::fs::write(path, payload.to_string()).unwrap();
}

fn write_brain_swarm_members(root: &std::path::Path, root_id: &str, members: Value) {
    ensure_brain_session(root, root_id);
    let path = root
        .join(root_id)
        .join(".system_generated/swarm/members.json");
    std::fs::write(path, json!({ "members": members }).to_string()).unwrap();
}

fn session_update(update: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": "session-1",
            "update": update,
        }
    })
}

async fn next_matching_event<T>(
    events: &mut crate::EventStream,
    description: &str,
    mut predicate: impl FnMut(EventKind) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event = events
                .recv()
                .await
                .unwrap_or_else(|| panic!("event stream closed while waiting for {description}"));
            if let Some(found) = predicate(event.kind) {
                return found;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {description}"))
}

#[tokio::test]
async fn full_access_brain_subagent_emits_full_fidelity_before_turn_end() {
    use crate::{FileChangeKind, SubAgentOutcome, ToolStatus};

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-full-1";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("full-1")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_full",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Auth Auditor",
                "TypeName": "research",
                "Prompt": "Inspect auth middleware for fixation bugs."
            }
        })),
    )
    .await;

    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Auth Auditor",
        "research",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "model": "gemini-3-pro",
            "thinking": "Reading middleware first.",
            "tool_calls": [
                {"name": "view_file", "args": {"AbsolutePath": "\"/workspace/src/auth.rs\""}},
                {"name": "write_to_file", "args": {"TargetFile": "\"/workspace/notes.md\""}}
            ]
        }),
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "fn login() {}"
        }),
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "GENERIC",
            "step_index": 3,
            "status": "DONE",
            "content": "Wrote notes.md"
        }),
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 4,
            "model": "gemini-3-pro",
            "content": "Confirmed session id is rotated after login."
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": format!("<SYSTEM_MESSAGE>\nSubagent {child_id} has gone idle.\n</SYSTEM_MESSAGE>")
        }),
    );

    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "full-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentStarted(start)
            if start.sub_agent.0 == child_id
                && !start.background
                && start.tool.as_ref().is_some_and(|id| id.0 == "call_launch_full")
                && start.native["description"] == "Auth Auditor"
                && start.native["subagent_type"] == "research"
                && start.native["prompt"] == "Inspect auth middleware for fixation bugs."
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentUpdated {
            sub_agent,
            native: Some(native),
            ..
        } if sub_agent.0 == child_id && native["model"] == "gemini-3-pro"
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentReasoningUpdated { sub_agent, text: Some(text), .. }
            if sub_agent.0 == child_id && text == "Reading middleware first."
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentToolUpdated {
            sub_agent,
            status: ToolStatus::Succeeded,
            title,
            detail: Some(detail),
            ..
        } if sub_agent.0 == child_id
            && title == "view_file"
            && detail.payload().contains("auth.rs")
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentFilesChanged { sub_agent, files, .. }
            if sub_agent.0 == child_id
                && files.iter().any(|file| file.path == "/workspace/notes.md" && file.kind == FileChangeKind::Added)
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentMessage { sub_agent, text, .. }
            if sub_agent.0 == child_id && text == "Confirmed session id is rotated after login."
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded { sub_agent, outcome: SubAgentOutcome::Completed, .. }
            if sub_agent.0 == child_id
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn ask_for_approval_deduplicates_acp_permissioned_child_call() {
    use crate::{SubAgentOutcome, ToolStatus};

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-perm-1";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::OWN,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("perm-1")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_perm",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Test Runner",
                "TypeName": "self",
                "Prompt": "Run cargo test and read lib.rs"
            }
        })),
    )
    .await;

    let mut permission = recorded_permission();
    permission["id"] = json!("perm-child-cmd");
    permission["params"]["sessionId"] = json!("session-1");
    permission["params"]["toolCall"]["toolCallId"] = json!(format!("{child_id}:call_perm"));
    permission["params"]["toolCall"]["name"] = json!("run_command");
    permission["params"]["toolCall"]["title"] = json!("Run cargo test");
    permission["params"]["toolCall"]["kind"] = json!("execute");
    permission["params"]["toolCall"]["rawInput"] = json!({"CommandLine": "cargo test"});
    send(&mut peer, &permission).await;

    let req_id = next_approval(&mut opened.events).await;
    assert_eq!(
        opened.runtime.respond(allow_approval(req_id)).await,
        RespondOutcome::Sent
    );
    let _perm_reply = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": format!("{child_id}:call_perm"),
            "status": "completed",
            "rawOutput": "test result: ok"
        })),
    )
    .await;

    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Test Runner",
        "self",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "model": "gemini-3-flash",
            "tool_calls": [
                {"name": "run_command", "args": {"CommandLine": "\"cargo test\""}},
                {"name": "view_file", "args": {"AbsolutePath": "\"/workspace/src/lib.rs\""}}
            ]
        }),
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "test result: ok"
        }),
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "GENERIC",
            "step_index": 3,
            "status": "DONE",
            "content": "pub fn lib_entry() {}"
        }),
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 4,
            "model": "gemini-3-flash",
            "content": "All tests pass."
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": format!("Subagent {child_id} has gone idle.")
        }),
    );

    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "perm-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    let acp_cmd_updates: Vec<_> = events
        .iter()
        .filter(|kind| {
            matches!(
                kind,
                EventKind::SubAgentToolUpdated { sub_agent, item, status: ToolStatus::Succeeded, .. }
                    if sub_agent.0 == child_id && item.0 == format!("{child_id}:call_perm")
            )
        })
        .collect();
    assert!(!acp_cmd_updates.is_empty(), "{events:?}");

    let brain_dup_cmd = events.iter().any(|kind| {
        matches!(
            kind,
            EventKind::SubAgentToolUpdated { sub_agent, item, detail: Some(detail), .. }
                if sub_agent.0 == child_id
                    && item.0.starts_with("brain:")
                    && detail.payload().contains("run_command")
        )
    });
    assert!(
        !brain_dup_cmd,
        "permissioned ACP command must not duplicate as a brain step: {events:?}"
    );

    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentToolUpdated {
            sub_agent,
            item,
            status: ToolStatus::Succeeded,
            title,
            detail: Some(detail),
            ..
        } if sub_agent.0 == child_id
            && item.0.starts_with("brain:")
            && title == "view_file"
            && detail.payload().contains("lib.rs")
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentMessage { sub_agent, text, .. }
            if sub_agent.0 == child_id && text == "All tests pass."
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded { sub_agent, outcome: SubAgentOutcome::Completed, .. }
            if sub_agent.0 == child_id
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn parallel_and_recursive_grandchild_launches_preserve_attribution() {
    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let alpha_id = "child-alpha";
    let beta_id = "child-beta";
    let gamma_id = "child-gamma";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("parallel-1")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;

    for (call_id, role, brief) in [
        ("call_alpha", "Alpha", "Check frontend routes"),
        ("call_beta", "Beta", "Check backend handlers"),
    ] {
        send(
            &mut peer,
            &session_update(json!({
                "sessionUpdate": "tool_call",
                "toolCallId": call_id,
                "name": "invoke_subagent",
                "status": "completed",
                "kind": "other",
                "title": "Run invoke_subagent",
                "rawInput": {
                    "Role": role,
                    "TypeName": "research",
                    "Prompt": brief
                }
            })),
        )
        .await;
    }

    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "tool_calls": [
                {"name": "invoke_subagent", "args": {"Role": "\"Alpha\"", "TypeName": "\"research\"", "Prompt": "\"Check frontend routes\""}},
                {"name": "invoke_subagent", "args": {"Role": "\"Beta\"", "TypeName": "\"research\"", "Prompt": "\"Check backend handlers\""}}
            ]
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": format!("Created the following subagent:\n{}", json!({"conversationId": alpha_id}))
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "GENERIC",
            "step_index": 3,
            "status": "DONE",
            "content": format!("Created the following subagent:\n{}", json!({"conversationId": beta_id}))
        }),
    );
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        alpha_id,
        "Alpha",
        "research",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        beta_id,
        "Beta",
        "research",
        "CONVERSATION_STATE_ALIVE",
        3,
    );

    append_brain_jsonl(
        &brain_root,
        alpha_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "tool_calls": [
                {"name": "invoke_subagent", "args": {"Role": "\"Gamma\"", "TypeName": "\"self\"", "Prompt": "\"Inspect router helper\""}}
            ]
        }),
    );
    append_brain_jsonl(
        &brain_root,
        alpha_id,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": format!("Created the following subagent:\n{}", json!({"conversationId": gamma_id}))
        }),
    );
    write_brain_subagent_meta(
        &brain_root,
        alpha_id,
        gamma_id,
        "Gamma",
        "self",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    append_brain_jsonl(
        &brain_root,
        gamma_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "content": "Router helper verified."
        }),
    );
    append_brain_jsonl(
        &brain_root,
        alpha_id,
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": format!("Subagent {gamma_id} has gone idle.")
        }),
    );

    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "parallel-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentStarted(start)
            if start.sub_agent.0 == alpha_id
                && start.parent.is_none()
                && start.tool.as_ref().is_some_and(|id| id.0 == "call_alpha")
                && start.native["prompt"] == "Check frontend routes"
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentStarted(start)
            if start.sub_agent.0 == beta_id
                && start.parent.is_none()
                && start.tool.as_ref().is_some_and(|id| id.0 == "call_beta")
                && start.native["prompt"] == "Check backend handlers"
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentStarted(start)
            if start.sub_agent.0 == gamma_id
                && start.parent.as_ref().is_some_and(|parent| parent.0 == alpha_id)
                && start.tool.as_ref().is_some_and(|id| id.0.starts_with("brain:child-alpha:"))
                && start.native["description"] == "Gamma"
    )));
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentMessage { sub_agent, text, .. }
            if sub_agent.0 == gamma_id && text == "Router helper verified."
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn send_message_wakeup_opens_second_subagent_run() {
    use crate::SubAgentOutcome;

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-wake-1";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("wake-1")).await,
        DispatchOutcome::Written
    );
    let p1 = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_wake",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Responder",
                "TypeName": "research",
                "Prompt": "Initial check"
            }
        })),
    )
    .await;
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Responder",
        "research",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "content": "First run answer."
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": format!("Subagent {child_id} has gone idle.")
        }),
    );
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p1["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome1, events1) = prompt_end(&mut opened.events, "wake-1").await;
    assert_eq!(outcome1, TurnOutcome::Completed);

    let run1 = events1
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id => start.run.clone(),
            _ => None,
        })
        .expect("run 1 started");
    assert!(events1.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded { sub_agent, outcome: SubAgentOutcome::Completed, .. }
            if sub_agent.0 == child_id
    )));

    assert_eq!(
        opened.runtime.submit(start_turn("wake-2")).await,
        DispatchOutcome::Written
    );
    let p2 = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_wake_child",
            "name": "send_message",
            "status": "completed",
            "kind": "other",
            "title": "Run send_message",
            "rawInput": {
                "Recipient": child_id,
                "Message": "Please follow up."
            }
        })),
    )
    .await;
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 2,
            "thinking": "Follow-up reasoning.",
            "content": "Second run answer."
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 4,
            "content": format!("Subagent {child_id} has gone idle.")
        }),
    );
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p2["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome2, events2) = prompt_end(&mut opened.events, "wake-2").await;
    assert_eq!(outcome2, TurnOutcome::Completed);

    let run2 = events2
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id => start.run.clone(),
            _ => None,
        })
        .expect("run 2 started");
    assert_ne!(run1, run2);
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentReasoningUpdated { sub_agent, text: Some(text), .. }
            if sub_agent.0 == child_id && text == "Follow-up reasoning."
    )));
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentMessage { sub_agent, text, .. }
            if sub_agent.0 == child_id && text == "Second run answer."
    )));
    assert!(
        !events2.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentMessage { sub_agent, text, .. }
                if sub_agent.0 == child_id && text == "First run answer."
        )),
        "run 1 message must not replay in run 2: {events2:?}"
    );
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded { sub_agent, outcome: SubAgentOutcome::Completed, .. }
            if sub_agent.0 == child_id
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn swarm_members_emit_running_completed_wakeup_and_stopped() {
    use crate::{SubAgentOutcome, SubAgentStopper};

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let worker_id = "swarm-w1";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("swarm-turn")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;

    write_brain_swarm_members(
        &brain_root,
        "session-1",
        json!({
            "w1": {
                "conversation_id": worker_id,
                "role": "Researcher",
                "model": "gemini-3-pro",
                "phase": "working"
            }
        }),
    );
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_swarm",
            "name": "swarm",
            "status": "completed",
            "kind": "other",
            "title": "Run swarm",
            "rawInput": {"action": "add", "name": "w1"}
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "swarm-turn").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    let (run1, start_native) = events
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start)
                if start.sub_agent.0 == worker_id && start.background =>
            {
                Some((start.run.clone()?, start.native.clone()))
            }
            _ => None,
        })
        .expect("swarm sub-agent started as background sub-agent");
    assert_eq!(
        start_native.get("description").and_then(Value::as_str),
        Some("w1")
    );
    assert_eq!(
        start_native.get("subagent_type").and_then(Value::as_str),
        Some("swarm")
    );
    assert!(
        !events
            .iter()
            .any(|kind| matches!(kind, EventKind::SubAgentEnded { sub_agent, .. } if sub_agent.0 == worker_id)),
        "running swarm worker must remain running across TurnEnded: {events:?}"
    );

    write_brain_swarm_members(
        &brain_root,
        "session-1",
        json!({
            "w1": {
                "conversation_id": worker_id,
                "role": "Researcher",
                "model": "gemini-3-pro",
                "phase": "idle"
            }
        }),
    );
    next_matching_event(
        &mut opened.events,
        "swarm idle completion",
        |kind| match kind {
            EventKind::SubAgentEnded {
                sub_agent,
                outcome: SubAgentOutcome::Completed,
                ..
            } if sub_agent.0 == worker_id => Some(()),
            _ => None,
        },
    )
    .await;

    write_brain_swarm_members(
        &brain_root,
        "session-1",
        json!({
            "w1": {
                "conversation_id": worker_id,
                "role": "Researcher",
                "model": "gemini-3-pro",
                "phase": "working"
            }
        }),
    );
    let run2 = next_matching_event(
        &mut opened.events,
        "swarm wakeup start",
        |kind| match kind {
            EventKind::SubAgentStarted(start)
                if start.sub_agent.0 == worker_id && start.background =>
            {
                start.run
            }
            _ => None,
        },
    )
    .await;
    assert_ne!(Some(run2), Some(run1));

    write_brain_swarm_members(
        &brain_root,
        "session-1",
        json!({
            "w1": {
                "conversation_id": worker_id,
                "role": "Researcher",
                "model": "gemini-3-pro",
                "phase": "killed"
            }
        }),
    );
    next_matching_event(&mut opened.events, "swarm killed stop", |kind| match kind {
        EventKind::SubAgentEnded {
            sub_agent,
            outcome: SubAgentOutcome::Stopped(SubAgentStopper::MainAgent),
            ..
        } if sub_agent.0 == worker_id => Some(()),
        _ => None,
    })
    .await;

    close(opened, peer).await;
}

#[tokio::test]
async fn pure_acp_fallback_without_brain_files_keeps_invoke_subagent_readable() {
    use ticketd_core::{ChatToolState, harnesses::ANTIGRAVITY};

    use crate::{StepAction, SubAgentOutcome, ToolEvidence, ToolStatus, read_tool_steps};

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();

    let (mut peer, mut opened) =
        open_with_brain(PROMPT, SessionStart::New, settings::OWN, Some(brain_root)).await;

    // Turn 1: no brain/ files and no ACP child calls; invoke_subagent remains readable with zero synthetic IDs.
    assert_eq!(
        opened.runtime.submit(start_turn("fallback-1")).await,
        DispatchOutcome::Written
    );
    let p1 = peer.written().await;
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_unclaimed",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Audit",
                "TypeName": "research",
                "Prompt": "Check auth"
            }
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p1["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome1, events1) = prompt_end(&mut opened.events, "fallback-1").await;
    assert_eq!(outcome1, TurnOutcome::Completed);
    assert!(
        !events1
            .iter()
            .any(|kind| matches!(kind, EventKind::SubAgentStarted(_))),
        "fallback without child frames must emit no synthetic sub-agents: {events1:?}"
    );
    let raw_input = events1
        .iter()
        .find_map(|kind| match kind {
            EventKind::ToolUpdated {
                item,
                status: ToolStatus::Succeeded,
                detail: Some(detail),
                ..
            } if item.0 == "call_unclaimed" => Some(detail.payload().to_owned()),
            _ => None,
        })
        .expect("invoke_subagent tool step");
    let parsed: Value = serde_json::from_str(&raw_input).unwrap();
    assert_eq!(parsed["rawInput"]["Role"], "Audit");
    assert_eq!(parsed["rawInput"]["TypeName"], "research");
    assert_eq!(parsed["rawInput"]["Prompt"], "Check auth");

    let steps = read_tool_steps(
        ANTIGRAVITY.key.as_str(),
        ToolEvidence {
            name: "Run invoke_subagent",
            input: &raw_input,
            state: ChatToolState::Completed,
            output: None,
            working_directory: "/workspace",
        },
    );
    assert_eq!(steps.len(), 1);
    assert_eq!(
        steps[0].action,
        StepAction::Other {
            name: "Sub-agent: Audit (research)".to_owned()
        }
    );

    // Turn 2: pure-ACP child call `<child>:call_1` still opens a sub-agent and ends with Prompt.
    assert_eq!(
        opened.runtime.submit(start_turn("fallback-2")).await,
        DispatchOutcome::Written
    );
    let p2 = peer.written().await;
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_2",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Helper",
                "TypeName": "self",
                "Prompt": "Inspect routes"
            }
        })),
    )
    .await;
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "acp-child:call_1",
            "name": "view_file",
            "status": "completed",
            "kind": "read",
            "title": "View lib.rs"
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p2["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome2, events2) = prompt_end(&mut opened.events, "fallback-2").await;
    assert_eq!(outcome2, TurnOutcome::Completed);
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentStarted(start) if start.sub_agent.0 == "acp-child"
    )));
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded { sub_agent, outcome: SubAgentOutcome::Completed, .. }
            if sub_agent.0 == "acp-child"
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn native_acp_subagents_capability_yields_brain_observer() {
    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-native-yield";

    let native_fixture = PROMPT.replacen(
        "\"promptCapabilities\":",
        "\"subagents\":true,\"promptCapabilities\":",
        1,
    );
    assert_ne!(native_fixture, PROMPT);

    let (mut peer, mut opened) = open_with_brain(
        &native_fixture,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("yield-1")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_yield",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Yielded",
                "TypeName": "research",
                "Prompt": "Should not be read from brain"
            }
        })),
    )
    .await;

    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Yielded",
        "research",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "thinking": "Ignored thinking",
            "content": "Ignored message"
        }),
    );

    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "yield-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    assert!(
        !events.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentStarted(_)
                | EventKind::SubAgentMessage { .. }
                | EventKind::SubAgentReasoningUpdated { .. }
        )),
        "brain observer must stay disabled when ACP advertises subagents capability: {events:?}"
    );

    close(opened, peer).await;
}

#[tokio::test]
async fn acp_first_parallel_and_grandchild_recover_parent_tool_and_brief() {
    use crate::ToolStatus;

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let alpha_id = "acp-first-alpha";
    let beta_id = "acp-first-beta";
    let gamma_id = "acp-first-gamma";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::OWN,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("acp-first-1")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;

    // Parent fires two parallel launches, so single-launch ACP fallback cannot match either.
    for (call_id, role, brief) in [
        ("call_alpha", "Alpha", "Check frontend routes"),
        ("call_beta", "Beta", "Check backend handlers"),
    ] {
        send(
            &mut peer,
            &session_update(json!({
                "sessionUpdate": "tool_call",
                "toolCallId": call_id,
                "name": "invoke_subagent",
                "status": "completed",
                "kind": "other",
                "title": "Run invoke_subagent",
                "rawInput": {
                    "Role": role,
                    "TypeName": "research",
                    "Prompt": brief
                }
            })),
        )
        .await;
    }

    // ACP child updates arrive BEFORE any brain/ files exist for alpha or gamma.
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": format!("{alpha_id}:call_acp_1"),
            "name": "view_file",
            "status": "completed",
            "kind": "read",
            "title": "View app.tsx",
            "rawInput": { "AbsolutePath": "/workspace/src/app.tsx" }
        })),
    )
    .await;
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": format!("{alpha_id}:call_launch_gamma"),
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Gamma",
                "TypeName": "self",
                "Prompt": "Inspect router helper"
            }
        })),
    )
    .await;
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": format!("{gamma_id}:call_acp_gamma"),
            "name": "view_file",
            "status": "completed",
            "kind": "read",
            "title": "View router.ts",
            "rawInput": { "AbsolutePath": "/workspace/src/router.ts" }
        })),
    )
    .await;

    // Wait briefly by reading ACP-first events already in the stream to ensure both opened on ACP.
    let initial_events = drain(&mut opened.events).await;
    let alpha_acp_run = initial_events
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == alpha_id => start.run.clone(),
            _ => None,
        })
        .expect("alpha opened on ACP");
    let gamma_acp_run = initial_events
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == gamma_id => start.run.clone(),
            _ => None,
        })
        .expect("gamma opened on ACP");

    // Now brain/ files appear with parent links, launch briefs, and duplicate view_file for alpha.
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        alpha_id,
        "Alpha",
        "research",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        beta_id,
        "Beta",
        "research",
        "CONVERSATION_STATE_ALIVE",
        3,
    );
    write_brain_subagent_meta(
        &brain_root,
        alpha_id,
        gamma_id,
        "Gamma",
        "self",
        "CONVERSATION_STATE_ALIVE",
        3,
    );
    append_brain_jsonl(
        &brain_root,
        alpha_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "tool_calls": [
                {"name": "view_file", "args": {"AbsolutePath": "\"/workspace/src/app.tsx\""}},
                {"name": "invoke_subagent", "args": {"Role": "\"Gamma\"", "TypeName": "\"self\"", "Prompt": "\"Inspect router helper\""}}
            ]
        }),
    );
    append_brain_jsonl(
        &brain_root,
        alpha_id,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "app content"
        }),
    );
    append_brain_jsonl(
        &brain_root,
        alpha_id,
        &json!({
            "type": "GENERIC",
            "step_index": 3,
            "status": "DONE",
            "content": format!("Created the following subagent:\n{}", json!({"conversationId": gamma_id}))
        }),
    );
    append_brain_jsonl(
        &brain_root,
        gamma_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "content": "Grandchild router verified."
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "tool_calls": [
                {"name": "invoke_subagent", "args": {"Role": "\"Alpha\"", "TypeName": "\"research\"", "Prompt": "\"Check frontend routes\""}},
                {"name": "invoke_subagent", "args": {"Role": "\"Beta\"", "TypeName": "\"research\"", "Prompt": "\"Check backend handlers\""}}
            ]
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": format!("Created the following subagent:\n{}", json!({"conversationId": alpha_id}))
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "GENERIC",
            "step_index": 3,
            "status": "DONE",
            "content": format!("Created the following subagent:\n{}", json!({"conversationId": beta_id}))
        }),
    );

    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, tail_events) = prompt_end(&mut opened.events, "acp-first-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    let all_events: Vec<EventKind> = initial_events.into_iter().chain(tail_events).collect();

    // Reusing the ACP run keeps every SubAgentStarted for alpha and gamma on their original run IDs.
    assert!(all_events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentStarted(start)
            if start.sub_agent.0 == alpha_id
                && start.run.as_ref() == Some(&alpha_acp_run)
                && start.parent.is_none()
                && start.tool.as_ref().is_some_and(|id| id.0 == "call_alpha")
                && start.native["description"] == "Alpha"
    )));
    assert!(all_events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentUpdated { sub_agent, native: Some(native), .. }
            if sub_agent.0 == alpha_id && native["prompt"] == "Check frontend routes"
    )));
    assert!(all_events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentStarted(start)
            if start.sub_agent.0 == gamma_id
                && start.run.as_ref() == Some(&gamma_acp_run)
                && start.parent.as_ref().is_some_and(|p| p.0 == alpha_id)
                && start.tool.as_ref().is_some_and(|id| id.0 == format!("{alpha_id}:call_launch_gamma"))
                && start.native["description"] == "Gamma"
    )));
    assert!(all_events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentUpdated { sub_agent, native: Some(native), .. }
            if sub_agent.0 == gamma_id && native["prompt"] == "Inspect router helper"
    )));
    assert!(all_events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentMessage { sub_agent, text, .. }
            if sub_agent.0 == gamma_id && text == "Grandchild router verified."
    )));

    let alpha_view_count = all_events
        .iter()
        .filter(|kind| {
            matches!(
                kind,
                EventKind::SubAgentToolUpdated {
                    sub_agent,
                    item,
                    status: ToolStatus::Succeeded,
                    ..
                } if sub_agent.0 == alpha_id
                    && (item.0 == format!("{alpha_id}:call_acp_1") || item.0.starts_with("brain:"))
            )
        })
        .count();
    assert_eq!(
        alpha_view_count, 1,
        "alpha ACP view_file must not duplicate as brain step: {all_events:?}"
    );
    assert!(
        !all_events.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentToolUpdated { sub_agent, item, .. }
                if sub_agent.0 == alpha_id && item.0.starts_with("brain:")
        )),
        "expected zero brain-duplicate tool events for alpha: {all_events:?}"
    );

    close(opened, peer).await;
}

#[tokio::test]
async fn brain_before_acp_permissioned_tool_deduplicates_without_duplicate_step() {
    use crate::ToolStatus;

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-race-1";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::OWN,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("race-1")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;

    // Write brain/ PLANNER_RESPONSE *before* ACP permission arrives.
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Tester",
        "self",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "model": "gemini-3-pro",
            "tool_calls": [
                {"name": "run_command", "args": {"CommandLine": "\"cargo test\""}}
            ]
        }),
    );

    // Waking the poller on invoke_subagent causes brain/ to poll run_command BEFORE ACP permission.
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_race",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Tester",
                "TypeName": "self",
                "Prompt": "Run tests"
            }
        })),
    )
    .await;

    let mut pre_perm_events = Vec::new();
    next_matching_event(&mut opened.events, "brain SubAgentStarted", |kind| {
        let done =
            matches!(&kind, EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id);
        pre_perm_events.push(kind);
        done.then_some(())
    })
    .await;
    assert!(
        !pre_perm_events.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentToolUpdated { sub_agent, .. } if sub_agent.0 == child_id
        )),
        "permission-gated brain tool must stay deferred while ACP permission may arrive: {pre_perm_events:?}"
    );

    // Now ACP sends the permission request and tool completion for the same command.
    let mut permission = recorded_permission();
    permission["id"] = json!("perm-race-cmd");
    permission["params"]["sessionId"] = json!("session-1");
    permission["params"]["toolCall"]["toolCallId"] = json!(format!("{child_id}:call_perm"));
    permission["params"]["toolCall"]["name"] = json!("run_command");
    permission["params"]["toolCall"]["title"] = json!("Run cargo test");
    permission["params"]["toolCall"]["kind"] = json!("execute");
    permission["params"]["toolCall"]["rawInput"] = json!({"CommandLine": "cargo test"});
    send(&mut peer, &permission).await;

    let req_id = next_approval(&mut opened.events).await;
    assert_eq!(
        opened.runtime.respond(allow_approval(req_id)).await,
        RespondOutcome::Sent
    );
    let _perm_reply = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": format!("{child_id}:call_perm"),
            "status": "completed",
            "rawOutput": "test result: ok"
        })),
    )
    .await;
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "GENERIC",
            "step_index": 2,
            "status": "DONE",
            "content": "test result: ok"
        }),
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 3,
            "content": "Tests passed cleanly."
        }),
    );
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, tail_events) = prompt_end(&mut opened.events, "race-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    assert!(tail_events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentToolUpdated {
            sub_agent,
            item,
            status: ToolStatus::Succeeded,
            ..
        } if sub_agent.0 == child_id && item.0 == format!("{child_id}:call_perm")
    )));
    assert!(
        !tail_events.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentToolUpdated { sub_agent, item, .. }
                if sub_agent.0 == child_id && item.0.starts_with("brain:")
        )),
        "brain run_command observed before ACP must deduplicate with <childId>:call_perm: {tail_events:?}"
    );
    assert!(tail_events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentMessage { sub_agent, text, .. }
            if sub_agent.0 == child_id && text == "Tests passed cleanly."
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn failed_turn_retires_observer_children_so_later_send_message_wakes_run_two() {
    use crate::SubAgentOutcome;

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-fail-1";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("fail-1")).await,
        DispatchOutcome::Written
    );
    let p1 = peer.written().await;

    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Investigator",
        "self",
        "CONVERSATION_STATE_ALIVE",
        2,
    );
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "content": "Partial finding."
        }),
    );
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_fail",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Investigator",
                "TypeName": "self",
                "Prompt": "Investigate issue"
            }
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p1["id"], "result": {"stopReason": "max_tokens"}}),
    )
    .await;

    let (outcome1, events1) = prompt_end(&mut opened.events, "fail-1").await;
    assert!(matches!(outcome1, TurnOutcome::Failed(_)));
    let run1 = events1
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id => start.run.clone(),
            _ => None,
        })
        .expect("run 1 started on turn 1");
    assert!(
        !events1.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentEnded {
                sub_agent,
                outcome: SubAgentOutcome::Completed,
                ..
            } if sub_agent.0 == child_id
        )),
        "failed turn must not mark child completed: {events1:?}"
    );

    // Turn 2 wakes the child with send_message; it must open run 2 cleanly without replaying run 1.
    assert_eq!(
        opened.runtime.submit(start_turn("wake-after-fail")).await,
        DispatchOutcome::Written
    );
    let p2 = peer.written().await;

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_wake_fail",
            "name": "send_message",
            "status": "completed",
            "kind": "other",
            "title": "Run send_message",
            "rawInput": {
                "Recipient": child_id,
                "Message": "Finish the check."
            }
        })),
    )
    .await;
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 2,
            "content": "Recovered answer."
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 4,
            "content": format!("Subagent {child_id} has gone idle.")
        }),
    );
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p2["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome2, events2) = prompt_end(&mut opened.events, "wake-after-fail").await;
    assert_eq!(outcome2, TurnOutcome::Completed);

    let run2 = events2
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id => start.run.clone(),
            _ => None,
        })
        .expect("run 2 started on turn 2");
    assert_ne!(run1, run2);
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentMessage { sub_agent, text, .. }
            if sub_agent.0 == child_id && text == "Recovered answer."
    )));
    assert!(
        !events2.iter().any(|kind| matches!(
            kind,
            EventKind::SubAgentMessage { sub_agent, text, .. }
                if sub_agent.0 == child_id && text == "Partial finding."
        )),
        "run 1 partial message must not replay in run 2: {events2:?}"
    );
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded {
            sub_agent,
            outcome: SubAgentOutcome::Completed,
            ..
        } if sub_agent.0 == child_id
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn acp_first_second_run_in_same_prompt_gets_distinct_run_id() {
    use crate::SubAgentOutcome;

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-acp-seq";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::OWN,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("acp-seq-1")).await,
        DispatchOutcome::Written
    );
    let p1 = peer.written().await;

    // Run 1 opens ACP-first on a child tool call.
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Worker",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": format!("{child_id}:call_run1"),
            "name": "run_command",
            "status": "completed",
            "kind": "execute",
            "title": "Run 1 command",
            "rawInput": { "CommandLine": "echo run1" }
        })),
    )
    .await;

    // Brain ends Run 1 mid-prompt via idle notice, then poller delivers SubAgentEnded(run 1).
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "content": "Run 1 done.",
            "tool_calls": []
        }),
    );
    append_brain_jsonl(
        &brain_root,
        "session-1",
        &json!({
            "type": "SYSTEM_MESSAGE",
            "step_index": 3,
            "content": format!("Subagent {child_id} has gone idle.")
        }),
    );

    let mut run1_id = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let next = tokio::time::timeout_at(deadline, opened.events.recv())
            .await
            .expect("run 1 should end via brain poller")
            .expect("event stream open");
        match next.kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id => {
                run1_id.get_or_insert(start.run);
            }
            EventKind::SubAgentEnded {
                sub_agent,
                outcome: SubAgentOutcome::Completed,
                ..
            } if sub_agent.0 == child_id => break,
            _ => {}
        }
    }
    let run1_id = run1_id.flatten().expect("run 1 id recorded");

    // Same Prompt: child makes an ACP tool call for Run 2 before brain discovers Run 2.
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": format!("{child_id}:call_run2"),
            "name": "run_command",
            "status": "completed",
            "kind": "execute",
            "title": "Run 2 command",
            "rawInput": { "CommandLine": "echo run2" }
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p1["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, rest) = prompt_end(&mut opened.events, "acp-seq-1").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    let run2_id = rest
        .iter()
        .find_map(|kind| match kind {
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id => start.run.clone(),
            _ => None,
        })
        .expect("run 2 should open with a new SubAgentStarted");
    assert_ne!(
        run1_id, run2_id,
        "second ACP-first run in the same Prompt must get a distinct run id"
    );

    close(opened, peer).await;
}

#[tokio::test]
async fn oversized_final_brain_drain_delivers_all_events_before_turn_ended() {
    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-many-msgs";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("many-msgs")).await,
        DispatchOutcome::Written
    );
    let p1 = peer.written().await;

    // Write 1,200 small messages (> EVENT_BUFFER = 1,028) into the child transcript before the
    // final drain triggers on PromptResponse.
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Bulk",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let total_messages = 1_200usize;
    for step in 1..=total_messages {
        append_brain_jsonl(
            &brain_root,
            child_id,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "content": format!("m-{step}"),
                "tool_calls": []
            }),
        );
    }

    // Trigger activation and immediately finish the Prompt so all 1,200 messages land in the
    // single final-drain RPC batch ahead of TurnEnded.
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_many",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "Bulk",
                "TypeName": "self",
                "Prompt": "Emit many messages"
            }
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p1["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "many-msgs").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    assert!(
        !events
            .iter()
            .any(|kind| matches!(kind, EventKind::RuntimeLost { .. })),
        "oversized final drain must not cause RuntimeLost"
    );
    let child_messages: Vec<&str> = events
        .iter()
        .filter_map(|kind| match kind {
            EventKind::SubAgentMessage {
                sub_agent, text, ..
            } if sub_agent.0 == child_id => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let expected: Vec<String> = (1..=total_messages)
        .map(|step| format!("m-{step}"))
        .collect();
    let expected_refs: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_eq!(child_messages, expected_refs);

    // Submit a follow-up prompt on the same runtime to prove it stayed open and healthy.
    assert_eq!(
        opened.runtime.submit(start_turn("after-many-msgs")).await,
        DispatchOutcome::Written
    );
    let p2 = peer.written().await;
    send(
        &mut peer,
        &text_update("agent_message_chunk", "Still healthy."),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p2["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;
    let (outcome2, events2) = prompt_end(&mut opened.events, "after-many-msgs").await;
    assert_eq!(outcome2, TurnOutcome::Completed);
    assert!(events2.iter().any(|kind| matches!(
        kind,
        EventKind::MessageCompleted { text, .. } if text == "Still healthy."
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn failed_acp_manage_subagents_does_not_stop_child_until_completed() {
    use crate::{SubAgentOutcome, SubAgentStopper};

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-kill-confirm";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("kill-confirm")).await,
        DispatchOutcome::Written
    );
    let p1 = peer.written().await;

    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "Worker",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_k",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": { "Role": "Worker", "TypeName": "self", "Prompt": "Work" }
        })),
    )
    .await;

    // Wait for the child to start via brain poller.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let next = tokio::time::timeout_at(deadline, opened.events.recv())
            .await
            .expect("child should start")
            .expect("stream open");
        if matches!(
            &next.kind,
            EventKind::SubAgentStarted(start) if start.sub_agent.0 == child_id
        ) {
            break;
        }
    }

    // Send a manage_subagents kill call that FAILS -> child must NOT be stopped.
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_kill_fail",
            "name": "manage_subagents",
            "status": "in_progress",
            "kind": "other",
            "title": "Run manage_subagents",
            "rawInput": { "Action": "kill", "ConversationIds": [child_id] }
        })),
    )
    .await;
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_kill_fail",
            "name": "manage_subagents",
            "status": "failed"
        })),
    )
    .await;

    // Append a child message AFTER the failed kill to confirm the child is still active.
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 1,
            "status": "DONE",
            "content": "Still alive after failed kill.",
            "tool_calls": []
        }),
    );

    send(
        &mut peer,
        &text_update("agent_message_chunk", "checkpoint-after-failed-kill"),
    )
    .await;

    let mut saw_child_msg = false;
    let mut saw_checkpoint_1 = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !(saw_child_msg && saw_checkpoint_1) {
        let next = tokio::time::timeout_at(deadline, opened.events.recv())
            .await
            .expect("child message and checkpoint 1 should arrive")
            .expect("stream open");
        assert!(
            !matches!(
                &next.kind,
                EventKind::SubAgentEnded {
                    sub_agent,
                    outcome: SubAgentOutcome::Stopped(_),
                    ..
                } if sub_agent.0 == child_id
            ),
            "failed manage_subagents call must not stop the child"
        );
        if matches!(
            &next.kind,
            EventKind::SubAgentMessage { sub_agent, text, .. }
                if sub_agent.0 == child_id && text == "Still alive after failed kill."
        ) {
            saw_child_msg = true;
        }
        if matches!(
            &next.kind,
            EventKind::TextDelta { text, .. } if text.contains("checkpoint-after-failed-kill")
        ) {
            saw_checkpoint_1 = true;
        }
    }

    // Send a second manage_subagents call in_progress WITHOUT completing it yet; verify another
    // child message and ACP checkpoint arrive with NO premature stop before confirmation.
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_kill_ok",
            "name": "manage_subagents",
            "status": "in_progress",
            "kind": "other",
            "title": "Run manage_subagents",
            "rawInput": { "Action": "kill", "ConversationIds": [child_id] }
        })),
    )
    .await;
    append_brain_jsonl(
        &brain_root,
        child_id,
        &json!({
            "type": "PLANNER_RESPONSE",
            "step_index": 2,
            "status": "DONE",
            "content": "Still alive before confirmation.",
            "tool_calls": []
        }),
    );
    send(
        &mut peer,
        &text_update("agent_message_chunk", "checkpoint-before-kill-confirmed"),
    )
    .await;

    let mut saw_child_msg_2 = false;
    let mut saw_checkpoint_2 = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !(saw_child_msg_2 && saw_checkpoint_2) {
        let next = tokio::time::timeout_at(deadline, opened.events.recv())
            .await
            .expect("second child message and checkpoint 2 should arrive")
            .expect("stream open");
        assert!(
            !matches!(
                &next.kind,
                EventKind::SubAgentEnded {
                    sub_agent,
                    outcome: SubAgentOutcome::Stopped(_),
                    ..
                } if sub_agent.0 == child_id
            ),
            "unconfirmed in_progress manage_subagents call must not stop the child"
        );
        if matches!(
            &next.kind,
            EventKind::SubAgentMessage { sub_agent, text, .. }
                if sub_agent.0 == child_id && text == "Still alive before confirmation."
        ) {
            saw_child_msg_2 = true;
        }
        if matches!(
            &next.kind,
            EventKind::TextDelta { text, .. } if text.contains("checkpoint-before-kill-confirmed")
        ) {
            saw_checkpoint_2 = true;
        }
    }

    // Now confirm completion of manage_subagents -> child stops with MainAgent before TurnEnded.
    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call_kill_ok",
            "name": "manage_subagents",
            "status": "completed"
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p1["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "kill-confirm").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded {
            sub_agent,
            outcome: SubAgentOutcome::Stopped(SubAgentStopper::MainAgent),
            ..
        } if sub_agent.0 == child_id
    )));

    close(opened, peer).await;
}

#[tokio::test]
async fn turn_end_drains_multi_chunk_foreground_backlog_before_turn_ended() {
    use crate::SubAgentOutcome;

    let temp = tempfile::tempdir().unwrap();
    let brain_root = temp.path().join("brain");
    std::fs::create_dir_all(&brain_root).unwrap();
    let child_id = "child-backlog";

    let (mut peer, mut opened) = open_with_brain(
        PROMPT,
        SessionStart::New,
        settings::FULL,
        Some(brain_root.clone()),
    )
    .await;

    assert_eq!(
        opened.runtime.submit(start_turn("backlog-turn")).await,
        DispatchOutcome::Written
    );
    let p1 = peer.written().await;

    // Write 40 x 80 KiB messages (~3.2 MiB > single 2 MiB poll cap) before PromptResponse arrives.
    write_brain_subagent_meta(
        &brain_root,
        "session-1",
        child_id,
        "BulkReader",
        "self",
        "SUBAGENT_STATE_ALIVE",
        2,
    );
    let pad = "b".repeat(80 * 1024);
    for step in 1usize..=40 {
        append_brain_jsonl(
            &brain_root,
            child_id,
            &json!({
                "type": "PLANNER_RESPONSE",
                "step_index": step,
                "status": "DONE",
                "content": format!("chunk-{step}-{pad}"),
                "tool_calls": []
            }),
        );
    }

    send(
        &mut peer,
        &session_update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_launch_backlog",
            "name": "invoke_subagent",
            "status": "completed",
            "kind": "other",
            "title": "Run invoke_subagent",
            "rawInput": {
                "Role": "BulkReader",
                "TypeName": "self",
                "Prompt": "Read large output"
            }
        })),
    )
    .await;
    send(
        &mut peer,
        &json!({"jsonrpc": "2.0", "id": p1["id"], "result": {"stopReason": "end_turn"}}),
    )
    .await;

    let (outcome, events) = prompt_end(&mut opened.events, "backlog-turn").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    let msg_count = events
        .iter()
        .filter(|kind| {
            matches!(
                kind,
                EventKind::SubAgentMessage {
                    sub_agent, text, ..
                } if sub_agent.0 == child_id && text.starts_with("chunk-")
            )
        })
        .count();
    assert_eq!(
        msg_count, 40,
        "all 40 foreground messages (~3.2 MiB) must drain strictly before TurnEnded"
    );
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentEnded {
            sub_agent,
            outcome: SubAgentOutcome::Completed,
            ..
        } if sub_agent.0 == child_id
    )));

    close(opened, peer).await;
}

// ---------------------------------------------------------------------------
// Backgrounded `execute` calls
// ---------------------------------------------------------------------------

const BACKGROUND_EXECUTE: &str =
    include_str!("../../tests/fixtures/antigravity/background_execute.jsonl");

fn execute_frame(kind: &str, id: &str, status: &str, raw: Option<Value>) -> Value {
    let command = "sleep 30; echo done";
    let mut update = json!({
        "sessionUpdate": kind, "toolCallId": id, "name": "run_command",
        "status": status, "kind": "execute", "title": command,
        "rawInput": {"CommandLine": command, "WaitMsBeforeAsync": 3000}
    });
    if let Some(raw) = raw {
        update["rawOutput"] = raw;
    }
    json!({"jsonrpc": "2.0", "method": "session/update",
        "params": {"sessionId": "session-1", "update": update}})
}

fn plan_frame() -> Value {
    json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "session-1",
        "update": {"sessionUpdate": "plan",
            "entries": [{"content": "Next", "priority": "medium", "status": "pending"}]}}})
}

fn read_frame(id: &str) -> Value {
    json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "session-1",
        "update": {"sessionUpdate": "tool_call", "toolCallId": id, "name": "view_file",
            "status": "completed", "kind": "read", "title": "Read a file"}}})
}

fn is_task(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::BackgroundTaskStarted(_)
            | EventKind::BackgroundTaskUpdated(_)
            | EventKind::BackgroundTaskProgress(_)
            | EventKind::BackgroundTaskOutputDelta(_)
            | EventKind::BackgroundTaskEnded(_)
            | EventKind::BackgroundTasksSnapshot(_)
    )
}

fn tasks(events: &[EventKind]) -> Vec<&EventKind> {
    events.iter().filter(|kind| is_task(kind)).collect()
}

/// A Prompt in flight over the plain Prompt recording's startup.
async fn prompting() -> (Peer, OpenedRuntime, Value) {
    let (mut peer, opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("bg")).await,
        DispatchOutcome::Written
    );
    let prompt = peer.written().await;
    (peer, opened, prompt)
}

async fn reply(peer: &mut Peer, prompt: &Value, stop: &str) {
    send(
        peer,
        &json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": stop}}),
    )
    .await;
}

/// The next `count` task events, with the check that nothing else arrived before them:
/// a report between Prompts is the task's alone and opens no turn.
async fn next_tasks(events: &mut EventStream, count: usize) -> Vec<EventKind> {
    let mut found = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while found.len() < count {
            let event = events.recv().await.expect("event stream closed");
            assert!(
                is_task(&event.kind),
                "a task report opened {:?}",
                event.kind
            );
            found.push(event.kind);
        }
    })
    .await
    .expect("task events did not arrive");
    found
}

fn started(kind: &EventKind) -> &crate::BackgroundTaskStart {
    match kind {
        EventKind::BackgroundTaskStarted(start) => start,
        other => panic!("not a start: {other:?}"),
    }
}

fn ended(kind: &EventKind) -> &crate::BackgroundTaskEnd {
    match kind {
        EventKind::BackgroundTaskEnded(end) => end,
        other => panic!("not an end: {other:?}"),
    }
}

fn told(kind: &EventKind) -> &str {
    match kind {
        EventKind::BackgroundTaskOutputDelta(delta) => &delta.text,
        other => panic!("not output: {other:?}"),
    }
}

#[tokio::test]
async fn a_command_the_agent_moved_on_from_is_a_task_that_reports_after_the_prompt() {
    let frames = recorded(BACKGROUND_EXECUTE);
    let (mut peer, mut opened, prompt) = prompting().await;
    // Everything the recording says up to the Prompt's reply: the command is
    // `in_progress` when the agent speaks.
    let reply_at = frames
        .iter()
        .position(|frame| frame["server"]["result"]["stopReason"].is_string())
        .unwrap();
    let prompt_at = frames
        .iter()
        .position(|frame| frame["client"]["method"] == "session/prompt")
        .unwrap();
    for frame in &frames[prompt_at + 1..reply_at] {
        send(&mut peer, &frame["server"]).await;
    }
    reply(&mut peer, &prompt, "end_turn").await;
    let (outcome, before) = prompt_end(&mut opened.events, "bg").await;
    assert_eq!(outcome, TurnOutcome::Completed);

    let before = tasks(&before);
    assert_eq!(before.len(), 2, "{before:?}");
    let start = started(before[0]);
    assert_eq!(start.task.0, "tool-1");
    assert_eq!(start.kind, crate::BackgroundTaskKind::Command);
    assert_eq!(start.owner, None);
    assert_eq!(start.tool.as_ref().unwrap().0, "tool-1");
    assert_eq!(start.command.as_deref(), Some("sleep 30; echo done"));
    assert_eq!(told(before[1]), "started\n");

    // After the reply: output, then the end, with no Prompt running.
    for frame in &frames[reply_at + 1..] {
        send(&mut peer, &frame["server"]).await;
    }
    let after = next_tasks(&mut opened.events, 3).await;
    assert_eq!(told(&after[0]), "tick\n");
    assert_eq!(told(&after[1]), "done\n");
    let end = ended(&after[2]);
    assert_eq!(end.task.0, "tool-1");
    assert_eq!(end.outcome, crate::BackgroundTaskOutcome::Completed);
    assert_eq!(end.exit_code, Some(0));
    close(opened, peer).await;
}

#[tokio::test]
async fn each_planner_advance_promotes_a_running_command() {
    for advance in [
        text_update("agent_message_chunk", "Moving on."),
        text_update("agent_thought_chunk", "Thinking."),
        plan_frame(),
        read_frame("tool-2"),
    ] {
        let (mut peer, mut opened, prompt) = prompting().await;
        send(
            &mut peer,
            &execute_frame("tool_call", "tool-1", "in_progress", None),
        )
        .await;
        send(&mut peer, &advance).await;
        // The advance alone promotes it: the start arrives before the Prompt replies.
        let promoted = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let event = opened.events.recv().await.expect("event stream closed");
                if let EventKind::BackgroundTaskStarted(start) = event.kind {
                    return start;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{advance}: no start before the reply"));
        assert_eq!(promoted.task.0, "tool-1");
        reply(&mut peer, &prompt, "end_turn").await;
        let (_, events) = prompt_end(&mut opened.events, "bg").await;
        assert!(tasks(&events).is_empty(), "{advance}: {events:?}");
        close(opened, peer).await;
    }
}

fn content_frame(kind: &str, id: &str, status: &str, text: &str) -> Value {
    let mut frame = execute_frame(kind, id, status, None);
    frame["params"]["update"]["content"] =
        json!([{"type": "content", "content": {"type": "text", "text": text}}]);
    frame
}

#[tokio::test]
async fn a_command_that_has_not_started_is_no_task_until_it_runs() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "pending", None),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Waiting.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    assert!(tasks(&events).is_empty(), "{events:?}");
    close(opened, peer).await;

    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "pending", None),
    )
    .await;
    send(
        &mut peer,
        &execute_frame("tool_call_update", "tool-1", "in_progress", None),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Waiting.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    assert_eq!(tasks(&events).len(), 1, "{events:?}");
    close(opened, peer).await;
}

#[tokio::test]
async fn output_an_update_without_output_leaves_behind_still_reaches_the_task_log() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame(
            "tool_call",
            "tool-1",
            "in_progress",
            Some(json!({"output": "first\n"})),
        ),
    )
    .await;
    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "tool-1",
            "in_progress",
            Some(json!({"status": "running"})),
        ),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Later.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    let found = tasks(&events);
    assert_eq!(found.len(), 2, "{events:?}");
    assert_eq!(told(found[1]), "first\n");
    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "tool-1",
            "in_progress",
            Some(json!({"output": "first\nsecond\n"})),
        ),
    )
    .await;
    assert_eq!(
        told(&next_tasks(&mut opened.events, 1).await[0]),
        "second\n"
    );
    close(opened, peer).await;
}

#[tokio::test]
async fn output_reported_only_as_content_reaches_the_task_log() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &content_frame("tool_call", "tool-1", "in_progress", "hi\n"),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Later.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    let found = tasks(&events);
    assert_eq!(found.len(), 2, "{events:?}");
    assert_eq!(told(found[1]), "hi\n");
    // Between Prompts, a content-only update extends it.
    send(
        &mut peer,
        &content_frame("tool_call_update", "tool-1", "in_progress", "hi\nmore\n"),
    )
    .await;
    assert_eq!(told(&next_tasks(&mut opened.events, 1).await[0]), "more\n");
    close(opened, peer).await;
}

#[tokio::test]
async fn a_final_status_without_an_exit_code_keeps_the_last_one_reported() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "in_progress", None),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Later.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, before) = prompt_end(&mut opened.events, "bg").await;
    assert_eq!(tasks(&before).len(), 1);
    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "tool-1",
            "in_progress",
            Some(json!({"exit_code": 3})),
        ),
    )
    .await;
    send(
        &mut peer,
        &execute_frame("tool_call_update", "tool-1", "completed", None),
    )
    .await;
    let after = next_tasks(&mut opened.events, 1).await;
    let end = ended(&after[0]);
    assert_eq!(end.outcome, crate::BackgroundTaskOutcome::Failed);
    assert_eq!(end.exit_code, Some(3));
    close(opened, peer).await;
}

#[tokio::test]
async fn content_only_output_after_raw_output_reaches_the_log_during_a_prompt() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame(
            "tool_call",
            "tool-1",
            "in_progress",
            Some(json!({"output": "one\n"})),
        ),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Later.")).await;
    send(
        &mut peer,
        &content_frame("tool_call_update", "tool-1", "in_progress", "one\ntwo\n"),
    )
    .await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    let found = tasks(&events);
    assert_eq!(found.len(), 3, "{events:?}");
    assert_eq!(told(found[1]), "one\n");
    assert_eq!(told(found[2]), "two\n");
    close(opened, peer).await;
}

#[tokio::test]
async fn a_command_that_finishes_before_the_agent_moves_on_is_no_task() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "in_progress", None),
    )
    .await;
    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "tool-1",
            "completed",
            Some(json!({"output": "ok\n", "exit_code": 0})),
        ),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Done.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    assert!(tasks(&events).is_empty(), "{events:?}");
    close(opened, peer).await;
}

#[tokio::test]
async fn a_command_running_when_the_prompt_completes_is_a_task_but_not_when_it_was_cancelled() {
    for (stop, becomes_task) in [("end_turn", true), ("cancelled", false)] {
        let (mut peer, mut opened, prompt) = prompting().await;
        send(
            &mut peer,
            &execute_frame(
                "tool_call",
                "tool-1",
                "in_progress",
                Some(json!({"output": "first\n"})),
            ),
        )
        .await;
        reply(&mut peer, &prompt, stop).await;
        let (_, events) = prompt_end(&mut opened.events, "bg").await;
        let found = tasks(&events);
        // A start, and the output it had.
        assert_eq!(
            found.len(),
            if becomes_task { 2 } else { 0 },
            "{stop}: {events:?}"
        );
        if becomes_task {
            // It was running with the output it had; it is not told a second time.
            send(
                &mut peer,
                &execute_frame(
                    "tool_call_update",
                    "tool-1",
                    "in_progress",
                    Some(json!({"output": "first\nsecond\n"})),
                ),
            )
            .await;
            assert_eq!(
                told(&next_tasks(&mut opened.events, 1).await[0]),
                "second\n"
            );
        }
        close(opened, peer).await;
    }
}

#[tokio::test]
async fn a_sub_agents_command_belongs_to_that_sub_agent() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "child_1:call-1", "in_progress", None),
    )
    .await;
    // The main agent speaking does not leave the child's command behind.
    send(&mut peer, &text_update("agent_message_chunk", "Waiting.")).await;
    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "child_1:call-1",
            "in_progress",
            Some(json!({"output": "warming\n"})),
        ),
    )
    .await;
    // Its own next call does.
    send(&mut peer, &read_frame("child_1:call-2")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    let found = tasks(&events);
    assert_eq!(found.len(), 2, "{events:?}");
    let start = started(found[0]);
    assert_eq!(start.task.0, "child_1:call-1");
    assert_eq!(start.owner.as_ref().unwrap().0, "child_1");
    assert_eq!(start.tool.as_ref().unwrap().0, "child_1:call-1");
    assert_eq!(told(found[1]), "warming\n");
    // The Step is the sub-agent's too.
    assert!(events.iter().any(|kind| matches!(
        kind,
        EventKind::SubAgentToolUpdated { sub_agent, item, .. }
            if sub_agent.0 == "child_1" && item.0 == "child_1:call-1"
    )));

    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "child_1:call-1",
            "completed",
            Some(json!({"output": "warming\nready\n", "exit_code": 0})),
        ),
    )
    .await;
    let after = next_tasks(&mut opened.events, 2).await;
    assert_eq!(told(&after[0]), "ready\n");
    assert_eq!(ended(&after[1]).task.0, "child_1:call-1");
    close(opened, peer).await;
}

#[tokio::test]
async fn a_main_agents_command_is_not_left_behind_by_a_sub_agents_call() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "in_progress", None),
    )
    .await;
    send(&mut peer, &read_frame("child_1:call-1")).await;
    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "tool-1",
            "completed",
            Some(json!({"output": "ok\n", "exit_code": 0})),
        ),
    )
    .await;
    reply(&mut peer, &prompt, "end_turn").await;
    let (_, events) = prompt_end(&mut opened.events, "bg").await;
    assert!(tasks(&events).is_empty(), "{events:?}");
    close(opened, peer).await;
}

#[tokio::test]
async fn a_failing_exit_code_fails_the_task_and_both_output_spellings_are_read() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "in_progress", None),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Later.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    // The start came before the reply.
    let (_, before) = prompt_end(&mut opened.events, "bg").await;
    assert_eq!(tasks(&before).len(), 1);

    // The schema's camel-case names, as well as the recordings' snake case.
    send(
        &mut peer,
        &execute_frame(
            "tool_call_update",
            "tool-1",
            "completed",
            Some(json!({"combinedOutput": "boom\n", "exitCode": 2})),
        ),
    )
    .await;
    let after = next_tasks(&mut opened.events, 2).await;
    assert_eq!(told(&after[0]), "boom\n");
    let end = ended(&after[1]);
    assert_eq!(end.outcome, crate::BackgroundTaskOutcome::Failed);
    assert_eq!(end.exit_code, Some(2));
    close(opened, peer).await;
}

#[tokio::test]
async fn a_task_that_failed_without_an_exit_code_fails() {
    let (mut peer, mut opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "in_progress", None),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Later.")).await;
    reply(&mut peer, &prompt, "end_turn").await;
    // The start came before the reply.
    let (_, before) = prompt_end(&mut opened.events, "bg").await;
    assert_eq!(tasks(&before).len(), 1);
    send(
        &mut peer,
        &execute_frame("tool_call_update", "tool-1", "failed", None),
    )
    .await;
    let after = next_tasks(&mut opened.events, 1).await;
    let end = ended(&after[0]);
    assert_eq!(end.outcome, crate::BackgroundTaskOutcome::Failed);
    assert_eq!(end.exit_code, None);
    close(opened, peer).await;
}

#[tokio::test]
async fn stopping_one_task_is_refused_and_sends_nothing() {
    let (mut peer, opened, prompt) = prompting().await;
    send(
        &mut peer,
        &execute_frame("tool_call", "tool-1", "in_progress", None),
    )
    .await;
    send(&mut peer, &text_update("agent_message_chunk", "Later.")).await;
    reply(&mut peer, &prompt, "end_turn").await;

    for owner in [None, Some(crate::NativeSubAgentId::new("child_1"))] {
        let outcome = opened
            .runtime
            .stop_background_task(crate::StopBackgroundTaskRequest {
                generation: GENERATION,
                task: crate::NativeBackgroundTaskId::new("tool-1"),
                owner,
            })
            .await;
        assert_eq!(
            outcome,
            crate::StopBackgroundTaskOutcome::NotSent(Refusal::Unsupported)
        );
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(100), peer.written())
            .await
            .is_err(),
        "a stop request reached agy"
    );
    assert!(!ticketd_core::harnesses::ANTIGRAVITY.background_tasks.stop);
    close(opened, peer).await;
}

fn end_turn_reply(id: &Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":"end_turn","usage":{
        "inputTokens":1,"outputTokens":1,"cachedReadTokens":0,"cachedWriteTokens":0,
        "thoughtTokens":0,"totalTokens":2}}})
}

fn usage_update() -> Value {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"session-1","update":{
        "sessionUpdate":"usage_update","used":10,"size":1000}}})
}

/// A started turn with the first Prompt's wire frame, after `before` text chunks.
async fn running(chunks: &[(&str, &str)]) -> (Peer, OpenedRuntime, Value, NativeTurnId) {
    let (mut peer, mut opened) = open(PROMPT, SessionStart::New, settings::OWN).await;
    assert_eq!(
        opened.runtime.submit(start_turn("first")).await,
        DispatchOutcome::Written
    );
    let first = peer.written().await;
    for (kind, text) in chunks {
        send(&mut peer, &text_update(kind, text)).await;
    }
    let turn = drain(&mut opened.events)
        .await
        .into_iter()
        .find_map(|kind| match kind {
            EventKind::TextDelta { turn, .. } | EventKind::ReasoningUpdated { turn, .. } => {
                Some(turn)
            }
            _ => None,
        })
        .expect("the turn is shown");
    (peer, opened, first, turn)
}

async fn steer_now(
    opened: &OpenedRuntime,
    peer: &mut Peer,
    id: &str,
    turn: &NativeTurnId,
) -> Value {
    assert_eq!(
        opened
            .runtime
            .submit(crate::conformance::steer(id, turn))
            .await,
        DispatchOutcome::Written
    );
    let frame = peer.written().await;
    assert_eq!(frame["method"], "session/prompt");
    frame
}

#[test]
fn antigravity_advertises_steering_that_does_not_interrupt_tools() {
    assert_eq!(
        super::capabilities().steering.behavior().copied(),
        Some(crate::SteeringBehavior {
            interrupts_tools: false
        })
    );
}

#[tokio::test]
async fn a_steer_runs_beside_the_prompt_it_overtook_and_the_turn_ends_once() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let steer = steer_now(&opened, &mut peer, "steer", &turn).await;
    assert_ne!(steer["id"], first["id"]);
    assert_eq!(steer["params"]["prompt"][0]["text"], "hello");
    peer.assert_nothing_written().await;

    send(&mut peer, &end_turn_reply(&first["id"])).await;
    let shown = drain(&mut opened.events).await;
    assert!(
        !shown
            .iter()
            .any(|k| matches!(k, EventKind::TurnEnded { .. })),
        "{shown:?}"
    );
    // An earlier Prompt answering proves nothing about the steer written after it.
    assert!(
        !shown
            .iter()
            .any(|k| matches!(k, EventKind::SubmissionEvidence { submission, .. } if submission.0 == "steer")),
        "{shown:?}"
    );

    send(&mut peer, &end_turn_reply(&steer["id"])).await;
    let shown = drain(&mut opened.events).await;
    assert!(
        shown
            .iter()
            .any(|k| matches!(k, EventKind::SubmissionEvidence {
        submission, evidence: DeliveryEvidence::Processing { .. }
    } if submission.0 == "steer")),
        "{shown:?}"
    );
    let ends: Vec<_> = shown
        .iter()
        .filter_map(|k| match k {
            EventKind::TurnEnded {
                turn: ended,
                outcome,
                submissions,
            } => Some((ended.clone(), outcome.clone(), submissions.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1, "{shown:?}");
    assert_eq!(ends[0].0, turn);
    assert_eq!(ends[0].1, TurnOutcome::Completed);
    assert!(
        ends[0].2.iter().any(|id| id.0 == "first") && ends[0].2.iter().any(|id| id.0 == "steer")
    );
    close(opened, peer).await;
}

#[tokio::test]
async fn a_steer_never_cancels_and_a_stopped_turn_refuses_one() {
    let (mut peer, opened, _first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    steer_now(&opened, &mut peer, "steer", &turn).await;
    peer.assert_nothing_written().await; // no session/cancel

    opened
        .runtime
        .interrupt(crate::InterruptRequest {
            generation: GENERATION,
            expected_turn: turn.clone(),
        })
        .await;
    assert_eq!(peer.written().await["method"], "session/cancel");
    assert_eq!(
        opened
            .runtime
            .submit(crate::conformance::steer("late", &turn))
            .await,
        DispatchOutcome::NotSent(Refusal::TurnMismatch { active: Some(turn) })
    );
    peer.assert_nothing_written().await;
    close(opened, peer).await;
}

#[tokio::test]
async fn a_steer_closes_the_open_message_and_thought_and_opens_a_segment_of_its_own() {
    let (mut peer, mut opened, first, turn) = running(&[
        ("agent_thought_chunk", "Thinking before"),
        ("agent_message_chunk", "Before"),
    ])
    .await;
    steer_now(&opened, &mut peer, "steer", &turn).await;
    send(&mut peer, &text_update("agent_message_chunk", "After")).await;
    send(
        &mut peer,
        &text_update("agent_thought_chunk", "Thinking after"),
    )
    .await;
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    let shown = drain(&mut opened.events).await;
    let items = |pick: fn(&EventKind) -> Option<(String, String, bool)>| {
        shown.iter().filter_map(pick).collect::<Vec<_>>()
    };
    let completed = items(|k| match k {
        EventKind::MessageCompleted { item, text, .. } => {
            Some((item.0.clone(), text.clone(), true))
        }
        _ => None,
    });
    assert_eq!(
        completed,
        vec![(format!("{}:message:0", turn.0), "Before".to_owned(), true)]
    );
    let deltas = items(|k| match k {
        EventKind::TextDelta { item, text, .. } => Some((item.0.clone(), text.clone(), true)),
        _ => None,
    });
    assert_eq!(
        deltas,
        vec![(
            format!("{}:seg1:message:0", turn.0),
            "After".to_owned(),
            true
        )]
    );
    let closed = items(|k| match k {
        EventKind::ReasoningUpdated {
            item,
            running: false,
            text,
            ..
        } => Some((item.0.clone(), text.clone().unwrap_or_default(), false)),
        _ => None,
    });
    assert_eq!(
        closed,
        vec![(
            format!("{}:thought", turn.0),
            "Thinking before".to_owned(),
            false
        )]
    );
    let running_new = items(|k| match k {
        EventKind::ReasoningUpdated {
            item,
            running: true,
            text,
            ..
        } if item.0.contains("seg1") => {
            Some((item.0.clone(), text.clone().unwrap_or_default(), true))
        }
        _ => None,
    });
    assert_eq!(
        running_new,
        vec![(
            format!("{}:seg1:thought", turn.0),
            "Thinking after".to_owned(),
            true
        )]
    );
    close(opened, peer).await;
}

#[tokio::test]
async fn a_usage_update_closes_pre_steer_text_that_arrived_after_the_steer() {
    let (mut peer, mut opened, _first, turn) = running(&[("agent_message_chunk", "Done")]).await;
    steer_now(&opened, &mut peer, "steer", &turn).await;
    send(&mut peer, &text_update("agent_message_chunk", " trailing")).await;
    send(&mut peer, &usage_update()).await;
    let shown = drain(&mut opened.events).await;
    let usage = shown
        .iter()
        .position(|k| matches!(k, EventKind::ContextUsage(_)))
        .expect("usage");
    let closed = shown
        .iter()
        .position(|k| {
            matches!(k,
        EventKind::MessageCompleted { item, text, .. }
            if item.0 == format!("{}:seg1:message:0", turn.0) && text == " trailing")
        })
        .expect("closed");
    assert!(closed < usage, "{shown:?}");
    // Without a steer outstanding a usage update closes nothing.
    close(opened, peer).await;
}

#[tokio::test]
async fn a_steer_refused_before_processing_is_rejected_and_the_turn_runs_on() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let steer = steer_now(&opened, &mut peer, "steer", &turn).await;
    send(
        &mut peer,
        &json!({"jsonrpc":"2.0","id":steer["id"],"error":{"code":-32602,"message":"No"}}),
    )
    .await;
    let shown = drain(&mut opened.events).await;
    assert!(
        shown
            .iter()
            .any(|k| matches!(k, EventKind::SubmissionEvidence {
        submission, evidence: DeliveryEvidence::Rejected { .. } } if submission.0 == "steer")),
        "{shown:?}"
    );
    assert!(
        !shown
            .iter()
            .any(|k| matches!(k, EventKind::TurnEnded { .. })),
        "{shown:?}"
    );
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    let (outcome, _) = prompt_end(&mut opened.events, "first").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    close(opened, peer).await;
}

#[tokio::test]
async fn a_steer_the_harness_rejects_as_an_invalid_request_is_rejected() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let steer = steer_now(&opened, &mut peer, "steer", &turn).await;
    send(
        &mut peer,
        &json!({"jsonrpc":"2.0","id":steer["id"],"error":{"code":-32600,"message":"No"}}),
    )
    .await;
    let shown = drain(&mut opened.events).await;
    assert!(
        shown
            .iter()
            .any(|k| matches!(k, EventKind::SubmissionEvidence {
        submission, evidence: DeliveryEvidence::Rejected { .. } } if submission.0 == "steer")),
        "{shown:?}"
    );
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    prompt_end(&mut opened.events, "first").await;
    close(opened, peer).await;
}

/// An internal error can come after the harness started the steer, so it is neither
/// rejected (the queue would send it again) nor shown as processing.
#[tokio::test]
async fn a_steer_that_fails_with_an_internal_error_is_left_unconfirmed() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let steer = steer_now(&opened, &mut peer, "steer", &turn).await;
    send(
        &mut peer,
        &json!({"jsonrpc":"2.0","id":steer["id"],"error":{"code":-32603,"message":"boom"}}),
    )
    .await;
    let mut shown = drain(&mut opened.events).await;
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    shown.extend(drain(&mut opened.events).await);
    assert!(
        !shown.iter().any(|k| matches!(
            k,
            EventKind::SubmissionEvidence { submission, .. } if submission.0 == "steer"
        )),
        "{shown:?}"
    );
    close(opened, peer).await;
}

/// The Turn's list of submissions is what the supervisor settles as delivered: a steer
/// that failed with an error that proves nothing must not be in it.
#[tokio::test]
async fn a_steer_left_unconfirmed_is_not_listed_as_processed_when_the_turn_ends() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let steer = steer_now(&opened, &mut peer, "steer", &turn).await;
    send(
        &mut peer,
        &json!({"jsonrpc":"2.0","id":steer["id"],"error":{"code":-32603,"message":"boom"}}),
    )
    .await;
    drain(&mut opened.events).await;
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    let ended = turn_ended_submissions(&mut opened.events).await;
    assert_eq!(ended, ["first"]);
    close(opened, peer).await;
}

#[tokio::test]
async fn a_refused_steer_is_not_listed_as_processed_when_the_turn_ends() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let steer = steer_now(&opened, &mut peer, "steer", &turn).await;
    send(
        &mut peer,
        &json!({"jsonrpc":"2.0","id":steer["id"],"error":{"code":-32602,"message":"No"}}),
    )
    .await;
    drain(&mut opened.events).await;
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    let ended = turn_ended_submissions(&mut opened.events).await;
    assert_eq!(ended, ["first"]);
    close(opened, peer).await;
}

/// The Prompt answered first and the last steer is refused afterwards: the Turn ends
/// with the Prompt's own outcome, and what the Prompt had streamed is closed.
#[tokio::test]
async fn a_refused_last_steer_ends_the_turn_with_the_prompts_outcome() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let steer = steer_now(&opened, &mut peer, "steer", &turn).await;
    send(&mut peer, &text_update("agent_message_chunk", " more")).await;
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    let shown = drain(&mut opened.events).await;
    assert!(
        !shown
            .iter()
            .any(|k| matches!(k, EventKind::TurnEnded { .. })),
        "the steer is still in flight: {shown:?}"
    );
    send(
        &mut peer,
        &json!({"jsonrpc":"2.0","id":steer["id"],"error":{"code":-32602,"message":"No"}}),
    )
    .await;
    let (outcome, preceding) = prompt_end(&mut opened.events, "first").await;
    assert_eq!(outcome, TurnOutcome::Completed);
    let rejected = preceding.iter().position(|k| {
        matches!(k, EventKind::SubmissionEvidence {
            submission, evidence: DeliveryEvidence::Rejected { .. } } if submission.0 == "steer")
    });
    assert!(rejected.is_some(), "{preceding:?}");
    assert!(
        preceding
            .iter()
            .any(|k| matches!(k, EventKind::MessageCompleted { text, .. } if text == " more")),
        "the Prompt's streamed message is closed: {preceding:?}"
    );
    close(opened, peer).await;
}

async fn turn_ended_submissions(events: &mut EventStream) -> Vec<String> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event = events.recv().await.expect("event stream closed");
            if let EventKind::TurnEnded { submissions, .. } = event.kind {
                return submissions.into_iter().map(|id| id.0.to_string()).collect();
            }
        }
    })
    .await
    .expect("the turn did not end within five seconds")
}

#[tokio::test]
async fn a_wire_id_reused_by_a_steer_segment_still_asks_for_approval() {
    let (mut peer, mut opened, first, turn) = running(&[("agent_message_chunk", "Working")]).await;
    let mut permission = recorded_permission();
    permission["id"] = json!("same");
    send(&mut peer, &permission).await;
    next_approval(&mut opened.events).await;
    steer_now(&opened, &mut peer, "steer", &turn).await;
    send(&mut peer, &end_turn_reply(&first["id"])).await;
    send(&mut peer, &permission).await;
    let shown = drain(&mut opened.events).await;
    assert!(
        shown
            .iter()
            .any(|k| matches!(k, EventKind::InteractionRequested(_))),
        "{shown:?}"
    );
    close(opened, peer).await;
}

#[tokio::test]
async fn branching_is_refused_as_unsupported() {
    let (mut peer, io) = pipes();
    let opening = tokio::spawn(runtime::open(
        io,
        request(SessionStart::Branch {
            session: NativeSessionId::new("session-1"),
            up_to: "msg-1".into(),
        }),
        settings::OWN.to_owned(),
    ));
    let init = peer.written().await;
    assert_eq!(init["method"], "initialize");
    send(
        &mut peer,
        &json!({
            "jsonrpc": "2.0",
            "id": init["id"],
            "result": {
                "protocolVersion": 1,
                "agentCapabilities": {"promptCapabilities": {}, "sessionCapabilities": {}}
            }
        }),
    )
    .await;
    let err = opening
        .await
        .unwrap()
        .expect_err("antigravity refuses branch");
    assert!(err.message.to_lowercase().contains("branch"), "{err:?}");
}
