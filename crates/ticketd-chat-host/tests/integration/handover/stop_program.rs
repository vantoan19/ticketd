//! Stop and review with real programs: the review opens only once what the Harness's
//! program started has stopped writing, on every system ticketd runs on.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ticketd_core::{BeginHandover, HandoverPhase, HandoverTiming};
use ticketd_test_support::chat::FakeAdapter;

use super::{Fixture, request, settle, turn};
use ticketd_chat_host::{EventKind, TurnOutcome};

const ROLE: &str = "TICKETD_STOP_FIXTURE_ROLE";
const FILE: &str = "TICKETD_STOP_FIXTURE_FILE";
const ARGUMENTS: [&str; 3] = [
    "--exact",
    "handover::stop_program::fixture_program",
    "--nocapture",
];
const WAIT: Duration = Duration::from_secs(30);

/// This test binary again, as one program of the tree.
fn program(role: &str, file: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(ARGUMENTS).env(ROLE, role).env(FILE, file);
    command
}

/// Not a test: what the started programs run. It does nothing in an ordinary run.
#[test]
fn fixture_program() {
    let (Ok(role), Some(file)) = (std::env::var(ROLE), std::env::var_os(FILE)) else {
        return;
    };
    let file = PathBuf::from(file);
    let next = match role.as_str() {
        "harness-of-a-child" => "writer",
        "harness-of-a-grandchild" => "relay",
        "relay" => "writer",
        _ => {
            let mut out = std::fs::File::options()
                .create(true)
                .append(true)
                .open(file)
                .unwrap();
            // Bounded, so that a failed test leaves nothing behind for long.
            let until = Instant::now() + Duration::from_secs(120);
            while Instant::now() < until {
                out.write_all(b".").unwrap();
                std::thread::sleep(Duration::from_millis(3));
            }
            return;
        }
    };
    program(next, &file).spawn().unwrap().wait().unwrap();
}

fn length(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |found| found.len())
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < WAIT, "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Whether the file grows while this watches.
async fn grows(file: &Path) -> bool {
    let before = length(file);
    tokio::time::sleep(Duration::from_millis(500)).await;
    length(file) > before
}

async fn review_opens_only_after_the_writing_stopped(harness_role: &str) {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("written");
    let fake = FakeAdapter::codex();
    fake.run_program_on_open(
        std::env::current_exe().unwrap(),
        ARGUMENTS.map(str::to_owned).to_vec(),
        vec![
            (ROLE.to_owned(), OsString::from(harness_role)),
            (FILE.to_owned(), file.clone().into_os_string()),
        ],
    );
    let f = Fixture::new(fake);
    f.send("first").await;
    until("the program never wrote", || length(&file) > 0).await;

    let handover = f
        .host
        .begin_handover(BeginHandover {
            timing: HandoverTiming::Stop,
            cancel_restart: None,
            ..request("handover", &f.chat)
        })
        .await
        .unwrap();
    settle(&f.host).await;
    let phase = || f.core().chat_handover(&handover.id).unwrap().phase;

    // The Stop is accepted, the Turn has not ended and the program goes on.
    assert!(grows(&file).await);
    assert_eq!(phase(), HandoverPhase::Waiting);

    f.emit(EventKind::TurnEnded {
        turn: turn("turn-1"),
        outcome: TurnOutcome::Interrupted,
        submissions: Vec::new(),
    })
    .await;
    until("the review never opened", || {
        phase() == HandoverPhase::Review
    })
    .await;

    assert!(!grows(&file).await, "something still writes");
    assert!(
        !f.core()
            .chat_program_marks(&f.chat)
            .unwrap()
            .may_be_live()
            .unwrap()
    );
}

#[tokio::test]
async fn a_review_opens_only_after_a_child_of_the_harness_stopped_writing() {
    review_opens_only_after_the_writing_stopped("harness-of-a-child").await;
}

#[tokio::test]
async fn a_review_opens_only_after_a_grandchild_of_the_harness_stopped_writing() {
    review_opens_only_after_the_writing_stopped("harness-of-a-grandchild").await;
}
