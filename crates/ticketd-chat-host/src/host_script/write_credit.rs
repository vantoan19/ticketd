//! Write credit through the whole host: scripted harness traffic opens shell Steps, and at
//! the marks the **real** `ticketd` CLI runs against the temporary Workspace as the
//! harness's command would, with the Chat and per-call variables in its environment. What
//! the Workspace then says each write is credited to is asserted.
//!
//! The CLI is the executable `cargo build -p ticketd-cli` leaves beside the test binaries
//! (`cargo test --workspace` builds it too). It only ever sees the temporary Workspace:
//! `TICKETD_TEST_WORKSPACE` and `XDG_DATA_HOME` are set in the same command.

use std::path::PathBuf;
use std::process::Command;

use super::{HostScript, fixture};
use ticketd_core::{
    CHAT_ID_VARIABLE, ChatWriteCredit, DocumentPatch, InstructionTopic, TicketWorkState,
    WriteRequest, WriteResult,
};

fn ticketd_binary() -> PathBuf {
    let test = std::env::current_exe().expect("the test executable");
    let binary = test
        .parent()
        .and_then(std::path::Path::parent)
        .expect("target/debug")
        .join(if cfg!(windows) {
            "ticketd.exe"
        } else {
            "ticketd"
        });
    assert!(
        binary.exists(),
        "{} is missing: run `cargo build -p ticketd-cli` first",
        binary.display()
    );
    binary
}

/// What the harness's command does: `ticketd activity add` as the Chat's agent.
fn add_activity(h: &HostScript, call_key: Option<&str>, brief: &str) {
    let output = run_ticketd(h, call_key, &["activity", "add", "T-KQ1", "--brief", brief]);
    assert!(
        output.status.success(),
        "ticketd failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn run_ticketd(h: &HostScript, call_key: Option<&str>, arguments: &[&str]) -> std::process::Output {
    let path = h.workspace_path();
    let mut command = Command::new(ticketd_binary());
    command
        .args(arguments)
        .env("TICKETD_TEST_WORKSPACE", path)
        .env("XDG_DATA_HOME", path.parent().expect("a folder"))
        .env(CHAT_ID_VARIABLE, h.chat_id())
        .env_remove("CODEX_TOOL_CALL_ID")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("ANTIGRAVITY_SOURCE_METADATA");
    if let Some(key) = call_key {
        command.env("CODEX_TOOL_CALL_ID", key);
    }
    command.output().expect("ticketd runs")
}

/// The sub-agent each Activity is credited to, by brief; `None` is the Chat alone.
fn credits(h: &HostScript) -> Vec<(String, Option<String>)> {
    let core = h.core();
    let credits = core.ticket_write_credits("T-KQ1").expect("credits");
    let mut found: Vec<(String, Option<String>)> = core
        .activities("T-KQ1", 100, 0)
        .expect("activities")
        .into_iter()
        .filter_map(|activity| {
            let ChatWriteCredit { sub_agent, .. } = credits.activities.get(&activity.id)?.clone();
            Some((activity.brief, sub_agent))
        })
        .collect();
    found.sort();
    found
}

fn entry(brief: &str, sub_agent: Option<&str>) -> (String, Option<String>) {
    (brief.to_owned(), sub_agent.map(str::to_owned))
}

#[tokio::test(start_paused = true)]
async fn claude_writes_are_credited_by_the_shell_step_windows_open_when_they_commit() {
    let mut h = HostScript::claude()
        .process([
            fixture!("claude", "handshake"),
            fixture!("claude", "sub_agent_shell"),
        ])
        .start();
    let ticket = h.core().create_ticket("Review the rate limiter").unwrap();
    assert_eq!(ticket.reference, "T-KQ1");
    h.send("Review the rate limiter").await;
    h.play_to("the SDK took the input").await;

    // One sub-agent's command is open: its write is that sub-agent's.
    h.play_to("the first sub-agent's command started").await;
    add_activity(&h, None, "Inside one window");
    // No command is open: the Chat's alone.
    h.play_to("the first command ended").await;
    add_activity(&h, None, "Outside every window");
    // Two commands are open, and only one names an Activity: that one's.
    h.play_to("one sub-agent runs ticketd while the other runs tests")
        .await;
    add_activity(&h, None, "Only one names an Activity");
    h.play_to("both sub-agents run ticketd").await;
    // Both name an Activity: the Chat, with the sub-agent unknown.
    add_activity(&h, None, "Either could have written this");
    h.play_all().await;
    h.finish().await;

    assert_eq!(
        credits(&h),
        [
            entry("Either could have written this", None),
            entry("Inside one window", Some("task_a")),
            entry("Only one names an Activity", Some("task_a")),
            entry("Outside every window", None),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_codex_write_is_credited_to_the_child_whose_command_the_key_names() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent"),
        ])
        .start();
    h.core().create_ticket("Review the rate limiter").unwrap();
    h.send("Have a sub-agent run echo hi").await;
    h.play_to("the sub-agent runs its command").await;

    // The command's own key names its Step, so its sub-agent.
    add_activity(
        &h,
        Some("exec-00000000-0000-4000-8000-000000000005"),
        "From the child's command",
    );
    // A key no Step has is never guessed from the window that happens to be open.
    add_activity(&h, Some("exec-unknown"), "A command nobody recorded");
    h.play_all().await;
    h.finish().await;

    assert_eq!(
        credits(&h),
        [
            entry("A command nobody recorded", None),
            entry(
                "From the child's command",
                Some("00000000-0000-4000-8000-000000000003")
            ),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn codex_pickup_follows_the_worker_and_a_retry_preserves_one_record() {
    const CHILD: &str = "exec-00000000-0000-4000-8000-000000000005";
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent"),
        ])
        .start();
    let mut core = h.core();
    let first = core.create_ticket("Review the rate limiter").unwrap();
    let second = core.create_ticket("Reproduce a flaky test").unwrap();
    h.send("Have a sub-agent run echo hi").await;
    h.play_to("the sub-agent runs its command").await;

    let pickup = [
        "work",
        "start",
        &first.reference,
        "--task",
        "Check the retry path",
        "--request-id",
        "pickup",
    ];
    let original = work(&h, Some(CHILD), &pickup);
    assert_eq!(work(&h, Some(CHILD), &pickup), original);
    assert_eq!(
        original["worker"]["native_id"],
        "00000000-0000-4000-8000-000000000003"
    );

    let next = [
        "work",
        "start",
        &second.reference,
        "--task",
        "Find the failing assertion",
    ];
    let second_work = work(&h, Some(CHILD), &next);
    assert_eq!(work(&h, Some(CHILD), &next), second_work);
    assert_eq!(
        core.ticket_work_attempts(&first.reference).unwrap()[0].state,
        TicketWorkState::ChangedFocus
    );
    assert_eq!(
        core.ticket_work_attempts(&second.reference).unwrap()[0].state,
        TicketWorkState::Working
    );
    let progress = [
        "work",
        "progress",
        &second.reference,
        "--brief",
        "Reproduced the failure",
    ];
    work(&h, Some(CHILD), &progress);
    let finish = [
        "work",
        "finish",
        &second.reference,
        "--brief",
        "Verified the fixed assertion",
    ];
    let result = work(&h, Some(CHILD), &finish);
    let attempts = core.ticket_work_attempts(&second.reference).unwrap();
    assert_eq!(attempts[0].state, TicketWorkState::Finished);
    assert_eq!(
        attempts[0].result_activity_id.as_deref(),
        result["activity"]["id"].as_str()
    );
    assert_eq!(
        core.latest_update(&second.reference)
            .unwrap()
            .unwrap()
            .brief
            .text,
        "Verified the fixed assertion"
    );
    assert_eq!(core.activities(&first.reference, 100, 0).unwrap().len(), 1);
    assert_eq!(core.activities(&second.reference, 100, 0).unwrap().len(), 3);
    assert_eq!(
        core.show_ticket(&second.reference).unwrap().status,
        second.status
    );

    h.play_all().await;
    h.finish().await;
    assert_eq!(work(&h, Some(CHILD), &pickup), original);
    let late = run_ticketd(&h, Some(CHILD), &next);
    assert!(
        !late.status.success(),
        "an ended worker cannot pick up another ticket"
    );
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_worker_leaves_the_other_worker_and_their_activities_intact() {
    const FIRST: &str = "exec-00000000-0000-4000-8000-000000000005";
    const SECOND: &str = "exec-00000000-0000-4000-8000-000000000008";
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "sub_agent_stop_one"),
        ])
        .start();
    let mut core = h.core();
    let ticket = core.create_ticket("Review the rate limiter").unwrap();
    let reference = ticket.reference.as_str();
    h.send("Start two sub-agents on the slow checks and wait for them")
        .await;
    h.play_to("two sub-agents run commands").await;

    let first = work(
        &h,
        Some(FIRST),
        &["work", "start", reference, "--task", "Review tests"],
    );
    let second = work(
        &h,
        Some(SECOND),
        &["work", "start", reference, "--task", "Review API docs"],
    );
    let ambiguous = work(
        &h,
        None,
        &["work", "start", reference, "--task", "Check the edge case"],
    );
    assert_eq!(ambiguous["worker"]["kind"], "unidentified_sub_agent");
    let another_ambiguous = work(
        &h,
        None,
        &["work", "start", reference, "--task", "Check the edge case"],
    );
    assert_eq!(
        another_ambiguous["worker"]["kind"],
        "unidentified_sub_agent"
    );
    assert_ne!(another_ambiguous["attempt_id"], ambiguous["attempt_id"]);
    assert_eq!(core.visible_ticket_work().unwrap().len(), 4);

    h.stop_sub_agent(first["worker"]["native_id"].as_str().unwrap())
        .await;
    h.play_to("the first sub-agent was stopped").await;
    let first_id = first["attempt_id"].as_str().unwrap();
    let second_id = second["attempt_id"].as_str().unwrap();
    let visible = core.visible_ticket_work().unwrap();
    assert!(
        visible
            .iter()
            .any(|work| work.id == first_id && work.state == TicketWorkState::Interrupted)
    );
    assert!(
        visible
            .iter()
            .any(|work| work.id == second_id && work.state == TicketWorkState::Working)
    );
    core.dismiss_ticket_work(first_id).unwrap();
    assert_eq!(core.visible_ticket_work().unwrap().len(), 3);
    assert_eq!(core.activities(reference, 100, 0).unwrap().len(), 4);

    h.play_all().await;
    h.finish().await;
    assert!(core.visible_ticket_work().unwrap().is_empty());
    assert_eq!(core.show_ticket(reference).unwrap().status, ticket.status);
}

#[tokio::test(start_paused = true)]
async fn the_pickup_and_outcome_example_records_two_activities_for_the_main_agent() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "work_pickup_outcome"),
        ])
        .start();
    let mut core = h.core();
    let ticket = core
        .create_ticket("Investigate the sign-in timeout")
        .unwrap();
    assert_eq!(ticket.reference, "T-KQ1");
    let guide = "Track pickup and outcome for ticket work.";
    choose_guide(&mut core, "Pickup and outcome", guide);
    assert!(ticketd_text(&h, None, &["instructions"]).contains(guide));

    h.send("Investigate the sign-in timeout on T-KQ1. Reproduce it and record the outcome.")
        .await;
    h.play_to("the main turn is active").await;
    let receipts = run_guide_example(&h, None, "Example with pickup and outcome");
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[0]["worker"]["kind"], "main");
    assert_eq!(receipts[1]["attempt_id"], receipts[0]["attempt_id"]);
    let attempts = core.ticket_work_attempts(&ticket.reference).unwrap();
    assert_eq!(attempts[0].state, TicketWorkState::Finished);
    assert_eq!(core.activities(&ticket.reference, 100, 0).unwrap().len(), 2);
    assert!(core.evidence(&ticket.reference, 100, 0).unwrap().is_empty());
    assert_eq!(
        core.show_ticket(&ticket.reference).unwrap().status,
        ticket.status
    );

    h.play_all().await;
    h.finish().await;
}

#[tokio::test(start_paused = true)]
async fn the_milestones_and_review_example_records_the_sub_agents_proof_and_handoff() {
    let mut h = HostScript::codex()
        .process([
            fixture!("codex", "handshake"),
            fixture!("codex", "work_milestones_review"),
        ])
        .start();
    let mut core = h.core();
    let ticket = core.create_ticket("Verify the sign-in fix").unwrap();
    assert_eq!(ticket.reference, "T-KQ1");
    let guide = "Track pickup and milestones, attach the tested revision and check results, and hand off for human review.";
    choose_guide(&mut core, "Milestones and review", guide);
    let WriteResult::Document(topic) = core
        .write(
            None,
            WriteRequest::CreateTopicInstructions {
                topic: InstructionTopic::Evidence,
            },
        )
        .unwrap()
    else {
        panic!("expected evidence instructions");
    };
    assert!(ticketd_text(&h, None, &["instructions"]).contains(guide));
    assert!(ticketd_text(&h, None, &["instructions", "evidence"]).contains(topic.body.trim()));

    h.send("Delegate verification of the sign-in fix on T-KQ1.")
        .await;
    h.play_to("the sub-agent runs its command").await;
    let receipts = run_guide_example(
        &h,
        Some("child_command"),
        "Example with milestones and review",
    );
    assert_eq!(receipts.len(), 6);
    assert_eq!(receipts[0]["worker"]["native_id"], "child_1");
    assert_eq!(receipts[1]["attempt_id"], receipts[0]["attempt_id"]);
    assert_eq!(
        receipts[1]["activity"]["brief"],
        "Reproduced the timeout on the previous revision"
    );
    let credited = credits(&h);
    assert_eq!(credited.len(), 3);
    assert!(
        credited
            .iter()
            .all(|(_, worker)| worker.as_deref() == Some("child_1"))
    );
    let attempts = core.ticket_work_attempts(&ticket.reference).unwrap();
    assert_eq!(attempts[0].state, TicketWorkState::Finished);
    assert_eq!(
        core.latest_update(&ticket.reference)
            .unwrap()
            .unwrap()
            .brief
            .text,
        "Sign-in retry passed on the attached revision. Windows remains unchecked. Please review."
    );
    let evidence = core.evidence(&ticket.reference, 100, 0).unwrap();
    assert_eq!(evidence.len(), 2);
    assert!(
        evidence
            .iter()
            .any(|item| item.value == "0123456789abcdef0123456789abcdef01234567")
    );
    assert!(
        evidence
            .iter()
            .any(|item| item.value == "12 sign-in retry runs passed")
    );
    assert_eq!(receipts[5]["status"], "In review");

    h.play_all().await;
    h.finish().await;
}

fn choose_guide(core: &mut ticketd_core::Workspace, title: &str, body: &str) {
    let WriteResult::Document(guide) = core.write(None, WriteRequest::CreateWorkflowGuide).unwrap()
    else {
        panic!("expected a workflow guide");
    };
    core.change_document(
        &guide.id,
        DocumentPatch {
            title: Some(Some(title.into())),
            body: Some(body.into()),
            ..Default::default()
        },
    )
    .unwrap();
}

fn run_guide_example(h: &HostScript, key: Option<&str>, heading: &str) -> Vec<serde_json::Value> {
    let guide = ticketd_text(h, None, &["skills", "get", "chat"]);
    let section = guide
        .split_once(&format!("\n## {heading}\n"))
        .expect("the bundled guide has this example")
        .1;
    let commands = section
        .split_once("\n```sh\n")
        .expect("the example has shell commands")
        .1
        .split_once("\n```")
        .expect("the shell block ends")
        .0;
    commands
        .lines()
        .map(|line| {
            // The examples use literal arguments and double-quoted phrases.
            // Run the executable directly so the walkthrough works on Windows, too.
            let mut parts = line.split('"');
            let mut arguments: Vec<_> = parts.next().unwrap().split_whitespace().collect();
            while let Some(quoted) = parts.next() {
                arguments.push(quoted);
                arguments.extend(
                    parts
                        .next()
                        .expect("close the quoted argument")
                        .split_whitespace(),
                );
            }
            assert_eq!(arguments.remove(0), "ticketd");
            work(h, key, &arguments)
        })
        .collect()
}

fn work(h: &HostScript, key: Option<&str>, arguments: &[&str]) -> serde_json::Value {
    serde_json::from_str(&ticketd_text(h, key, arguments)).expect("ticketd JSON output")
}

fn ticketd_text(h: &HostScript, key: Option<&str>, arguments: &[&str]) -> String {
    let output = run_ticketd(h, key, arguments);
    assert!(
        output.status.success(),
        "ticketd {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

#[tokio::test(start_paused = true)]
async fn claude_sub_agent_links_stay_isolated_and_skip_ambiguous_overlaps() {
    let mut h = HostScript::claude()
        .process([
            fixture!("claude", "handshake"),
            fixture!("claude", "sub_agent_auto_link"),
        ])
        .start();
    let mut core = h.core();
    let t_overlap = core.create_ticket("Ambiguous overlap ticket").unwrap();
    let t_edit = core.create_ticket("Sub-agent edit ticket").unwrap();
    let t_readonly = core.create_ticket("Read-only show ticket").unwrap();
    let plan = core.create_plan("Parent Plan").unwrap();
    assert_eq!(t_overlap.reference, "T-KQ1");

    h.send("Review the rate limiter").await;
    h.play_to("the SDK took the input").await;

    // Single sub-agent shell window (task_a): qualifying writes, explicit chat link/links,
    // non-Ticket exit 2, and read-only `show` ignored.
    h.play_to("the first sub-agent's command started").await;
    assert_eq!(
        run_ticketd(&h, None, &["chat", "link", "--plan", &plan.id])
            .status
            .code(),
        Some(2)
    );
    let created = work(
        &h,
        None,
        &["create", "Sub-agent created", "--plan", &plan.id],
    );
    let created_id = created["id"].as_str().unwrap().to_owned();
    ticketd_text(
        &h,
        None,
        &["change", &t_edit.reference, "--title", "Edited by task_a"],
    );
    ticketd_text(
        &h,
        None,
        &[
            "evidence",
            "add",
            &t_edit.reference,
            "--kind",
            "verification",
            "--name",
            "unit",
            "--value",
            "pass",
        ],
    );
    ticketd_text(&h, None, &["show", &t_readonly.reference]);
    let t_explicit = core.create_ticket("Explicit link ticket").unwrap();
    let link_out = work(&h, None, &["chat", "link", &t_explicit.reference]);
    assert_eq!(link_out["scope"], "sub_agent");
    assert_eq!(link_out["sub_agent_id"], "task_a");
    let listed = work(&h, None, &["chat", "links"]);
    assert_eq!(listed["scope"], "sub_agent");
    assert_eq!(listed["sub_agent_id"], "task_a");
    let listed_ids: Vec<&str> = listed["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert_eq!(
        listed_ids,
        vec![
            created_id.as_str(),
            t_edit.id.as_str(),
            t_explicit.id.as_str()
        ]
    );
    assert!(!listed_ids.contains(&t_readonly.id.as_str()));
    let unlink_out = work(&h, None, &["chat", "unlink", &t_explicit.reference]);
    assert_eq!(unlink_out["scope"], "sub_agent");
    assert_eq!(unlink_out["changed"], true);

    h.play_to("the first command ended").await;
    h.play_to("one sub-agent runs ticketd while the other runs tests")
        .await;
    // Overlapping windows where both task_a and task_b run `ticketd activity add T-KQ1`:
    // ambiguous auto-write is skipped without guessing or leaking to parent Chat links.
    h.play_to("both sub-agents run ticketd").await;
    add_activity(&h, None, "Ambiguous overlap update");
    h.play_all().await;
    h.finish().await;

    assert!(core.chat(h.chat_id()).unwrap().links.is_empty());
    let by_agent = core.sub_agent_linked_tickets(h.chat_id()).unwrap();
    let task_a_ids: Vec<&str> = by_agent["task_a"]
        .iter()
        .map(|ticket| ticket.id.as_str())
        .collect();
    assert_eq!(task_a_ids, vec![created_id.as_str(), t_edit.id.as_str()]);
    assert!(!task_a_ids.contains(&t_overlap.id.as_str()));
    assert!(!by_agent.contains_key("task_b"));
}
