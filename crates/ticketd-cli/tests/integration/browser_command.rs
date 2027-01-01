#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ticketd_core::app_channel::{Acknowledgement, AppReply, AppRequest, SESSION_VARIABLE};
use ticketd_core::browser_use::{BrowserAction, KeepOn, Reference, ScrollTo, Step};
use ticketd_core::terminal_ipc::{
    PROTOCOL_VERSION, TerminalEndpointMetadata, endpoint_path_for_workspace, generate_token,
    write_endpoint_metadata,
};
use uuid::Uuid;

const FIXTURE_PROOF: &str = "46e669b9-243a-4955-a656-a72209be99fa";

fn command(directory: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
    command
        .arg("browser")
        .args(args)
        .current_dir(directory)
        .env(
            "TICKETD_TEST_WORKSPACE",
            directory.join("workspace.sqlite3"),
        )
        .env(ticketd_core::CHAT_ID_VARIABLE, "chat-42")
        .env(SESSION_VARIABLE, FIXTURE_PROOF)
        .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE);
    command
}

fn invoke(directory: &Path, args: &[&str]) -> Output {
    command(directory, args).output().unwrap()
}

/// A desktop that gives each request the next reply and returns what arrived.
fn desktop(directory: &Path, replies: Vec<AppReply>) -> JoinHandle<Vec<(Uuid, BrowserAction)>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    write_endpoint_metadata(
        &endpoint_path_for_workspace(&directory.join("workspace.sqlite3")),
        &TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port: listener.local_addr().unwrap().port(),
            token: generate_token(),
            pid: std::process::id(),
        },
    )
    .unwrap();
    thread::spawn(move || {
        replies
            .into_iter()
            .map(|reply| {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let request: AppRequest = serde_json::from_str(&line).unwrap();
                assert_eq!(request.proof.as_deref(), Some(FIXTURE_PROOF));
                assert_eq!(request.claims.chat_id.as_deref(), Some("chat-42"));
                let action = BrowserAction::from_command(&request.command).unwrap();
                serde_json::to_writer(&mut stream, &reply).unwrap();
                stream.write_all(b"\n").unwrap();
                if !matches!(reply, AppReply::Error { .. }) {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    let receipt: Acknowledgement = serde_json::from_str(&line).unwrap();
                    assert_eq!(receipt.got, request.command.id);
                }
                (request.command.id, action)
            })
            .collect()
    })
}

fn answer(text: &str) -> AppReply {
    AppReply::Success {
        output: text.into(),
    }
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[test]
fn each_browser_command_sends_its_action_and_prints_the_answer() {
    let act = |step, expect: Option<&str>, confirm| BrowserAction::Act {
        step,
        expect: expect.map(str::to_owned),
        confirm,
    };
    let on = Reference::new(3);
    let id = Uuid::new_v4();
    let cases: Vec<(Vec<&str>, BrowserAction)> = vec![
        (vec!["status"], BrowserAction::Status),
        (
            vec!["keep", "1", "3", "--ticket", "T-12", "--name", "Save"],
            BrowserAction::Keep {
                pictures: vec![1, 3],
                on: KeepOn::Ticket("T-12".into()),
                name: Some("Save".into()),
            },
        ),
        (
            vec!["open", "http://localhost:1/issues/42", "--for", "A rename"],
            BrowserAction::Open {
                address: "http://localhost:1/issues/42".into(),
                purpose: "A rename".into(),
                record: None,
                confirm: false,
            },
        ),
        (
            vec![
                "open",
                "address",
                "--for",
                "A save",
                "--record",
                "42",
                "--confirm",
            ],
            BrowserAction::Open {
                address: "address".into(),
                purpose: "A save".into(),
                record: Some("42".into()),
                confirm: true,
            },
        ),
        (
            vec!["snapshot"],
            BrowserAction::Snapshot {
                part: None,
                find: None,
            },
        ),
        (
            vec!["snapshot", "e3", "--find", "Save"],
            BrowserAction::Snapshot {
                part: Some(on),
                find: Some("Save".into()),
            },
        ),
        (
            vec!["wait"],
            BrowserAction::Wait {
                expect: None,
                seconds: 3,
            },
        ),
        (
            vec!["wait", "--expect", "Saved", "--seconds", "15"],
            BrowserAction::Wait {
                expect: Some("Saved".into()),
                seconds: 15,
            },
        ),
        (
            vec!["click", "@e3", "--expect", "Saved", "--confirm"],
            act(Step::Click { on }, Some("Saved"), true),
        ),
        (
            vec!["fill", "e3", "-5 degrees"],
            act(
                Step::Fill {
                    on,
                    text: "-5 degrees".into(),
                },
                None,
                false,
            ),
        ),
        (
            vec!["select", "e3", "Done"],
            act(
                Step::Select {
                    on,
                    option: "Done".into(),
                },
                None,
                false,
            ),
        ),
        (
            vec!["press", "Enter"],
            act(
                Step::Press {
                    key: "Enter".into(),
                },
                None,
                false,
            ),
        ),
        (
            vec!["scroll", "down"],
            act(Step::Scroll { to: ScrollTo::Down }, None, false),
        ),
        (
            vec!["scroll", "e3", "--confirm"],
            act(
                Step::Scroll {
                    to: ScrollTo::Control(on),
                },
                None,
                true,
            ),
        ),
        (
            vec!["screenshot", "e3"],
            BrowserAction::Screenshot {
                part: Some(on),
                scale: 1,
            },
        ),
        (
            vec!["screenshot", "--scale", "2"],
            BrowserAction::Screenshot {
                part: None,
                scale: 2,
            },
        ),
        (vec!["close"], BrowserAction::Close),
    ];
    let directory = tempfile::tempdir().unwrap();
    let replies = cases
        .iter()
        .map(|_| answer("sent\nSaved\n"))
        .collect::<Vec<_>>();
    let served = desktop(directory.path(), replies);
    let outputs: Vec<_> = cases
        .iter()
        .map(|(args, _)| invoke(directory.path(), args))
        .collect();
    let requests = served.join().unwrap();
    for (((args, action), output), (sent, received)) in cases.iter().zip(outputs).zip(requests) {
        assert_eq!(&received, action, "{args:?}");
        assert!(output.status.success(), "{args:?}");
        assert_eq!(text(&output.stdout), "sent\nSaved\n", "{args:?}");
        let announced = if matches!(action, BrowserAction::Status) {
            String::new()
        } else {
            format!("request {sent}\n")
        };
        assert_eq!(text(&output.stderr), announced, "{args:?}");
    }

    let served = desktop(directory.path(), vec![answer("sent")]);
    let chosen = invoke(directory.path(), &["click", "e3", "--id", &id.to_string()]);
    assert_eq!(text(&chosen.stderr), format!("request {id}\n"));
    assert_eq!(served.join().unwrap()[0].0, id);
}

#[test]
fn a_late_answer_is_looked_up_and_refusals_exit_with_one() {
    let directory = tempfile::tempdir().unwrap();
    let served = desktop(
        directory.path(),
        vec![
            AppReply::Waiting { id: Uuid::nil() },
            answer("unclear"),
            AppReply::error(
                "refused",
                "Only a Turn that a person started can use a browser.",
            ),
            AppReply::error("unknown_part", "That app channel command is unavailable."),
        ],
    );

    let waiting = invoke(directory.path(), &["click", "e3"]);
    assert_eq!(waiting.status.code(), Some(1));
    let id = text(&waiting.stderr)
        .trim()
        .strip_prefix("request ")
        .unwrap()
        .to_owned();
    assert_eq!(
        text(&waiting.stdout),
        format!(
            "No answer yet. Read it with `ticketd browser result {id}`; nothing has to be sent again.\n"
        )
    );

    let late = invoke(directory.path(), &["result", &id]);
    assert!(late.status.success());
    assert_eq!(text(&late.stdout), "unclear\n");
    assert!(late.stderr.is_empty());

    let refused = invoke(directory.path(), &["status"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(refused.stdout.is_empty());
    assert_eq!(
        text(&refused.stderr),
        "error: Only a Turn that a person started can use a browser.\n"
    );

    let older = invoke(directory.path(), &["status"]);
    assert_eq!(older.status.code(), Some(1));
    assert!(text(&older.stderr).contains("Update ticketd, restart it"));

    let requests = served.join().unwrap();
    assert_eq!(requests[1].1, BrowserAction::Result { id: requests[0].0 });
}

#[test]
fn fill_reads_standard_input_without_its_last_line_end() {
    let directory = tempfile::tempdir().unwrap();
    let served = desktop(directory.path(), vec![answer("sent")]);
    let mut child = command(directory.path(), &["fill", "e1", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"first\nsecond\r\n")
        .unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    assert_eq!(
        served.join().unwrap()[0].1,
        BrowserAction::Act {
            step: Step::Fill {
                on: Reference::new(1),
                text: "first\nsecond".into(),
            },
            expect: None,
            confirm: false,
        }
    );
}

#[test]
fn nothing_is_announced_without_an_open_app_and_a_proof() {
    let directory = tempfile::tempdir().unwrap();
    let closed = invoke(directory.path(), &["close"]);
    assert_eq!(closed.status.code(), Some(1));
    assert!(text(&closed.stderr).starts_with("error: Open ticketd desktop"));

    let served = desktop(directory.path(), Vec::new());
    served.join().unwrap();
    let unproven = command(directory.path(), &["close"])
        .env_remove(SESSION_VARIABLE)
        .output()
        .unwrap();
    assert_eq!(unproven.status.code(), Some(1));
    assert!(text(&unproven.stderr).starts_with("error: "));
    assert!(!text(&unproven.stderr).contains("request "));
}
