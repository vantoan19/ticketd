//! A Chat-hosted agent reaches ticketd only through this executable. No desktop
//! process runs in these tests; a person's edits are made through the core, as the
//! desktop makes them.
// Clippy exempts #[test] functions but not the helpers they share; those unwrap so a
// broken setup fails the test loudly.
#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use ticketd_chat_host::{cli::CliStatus, context};
use ticketd_core::{
    ChatLink, ChatLinkKind, DocumentPatch, InstructionTopic, NewChat, TicketPatch, Workspace,
    WriteRequest, WriteResult,
};

fn workspace_path(directory: &Path) -> PathBuf {
    directory.join("workspace.sqlite3")
}

fn invoke(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(directory)
        .env("TICKETD_TEST_WORKSPACE", workspace_path(directory))
        .output()
        .unwrap()
}

fn text(directory: &Path, args: &[&str]) -> String {
    let output = invoke(directory, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn data(directory: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&text(directory, args)).unwrap()
}

fn refused(directory: &Path, args: &[&str]) -> String {
    let output = invoke(directory, args);
    assert_eq!(output.status.code(), Some(1), "{args:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn cli() -> CliStatus {
    CliStatus {
        found: true,
        on_path: true,
        path: Some(env!("CARGO_BIN_EXE_ticketd").into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        version_matches: Some(true),
        workspace_path: None,
        workspace_matches: Some(true),
        app_version: env!("CARGO_PKG_VERSION").into(),
        app_workspace_path: None,
        suggested_directory: String::new(),
    }
}

/// The commands a context block offers, each as the arguments after `ticketd`.
fn offered_commands(block: &str) -> Vec<Vec<String>> {
    block
        .lines()
        .filter(|line| line.starts_with("- "))
        .flat_map(|line| line.split('`').skip(1).step_by(2))
        .filter_map(|command| command.strip_prefix("ticketd "))
        .map(|arguments| arguments.split(' ').map(str::to_owned).collect())
        .collect()
}

#[test]
fn the_commands_a_chat_offers_return_records_as_they_are_now() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(workspace_path(dir.path())).unwrap();
    let ticket = workspace.create_ticket("Fix the cache").unwrap();
    let document = workspace
        .create_document(Some("Design"), "First draft")
        .unwrap();
    let project = workspace
        .create_project("App", dir.path().to_str().unwrap())
        .unwrap();
    workspace
        .change_ticket(
            "T-KQ1",
            TicketPatch {
                project_id: Some(Some(project.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
    let link = |kind, id: &str| ChatLink {
        kind,
        id: id.into(),
    };
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.path().display().to_string(),
                folder_managed: false,
                links: vec![
                    link(ChatLinkKind::Ticket, &ticket.id),
                    link(ChatLinkKind::Document, &document.id),
                    link(ChatLinkKind::Project, &project.id),
                ],
            },
        )
        .unwrap();
    let block = context::for_chat(&workspace, &chat.id, &cli(), None).unwrap();

    // A person changes the linked records after the Chat was created.
    workspace
        .change_ticket(
            "T-KQ1",
            TicketPatch {
                body: Some("Now with reproduction steps".into()),
                ..Default::default()
            },
        )
        .unwrap();
    workspace
        .change_document(
            &document.id,
            DocumentPatch {
                body: Some("Second draft".into()),
                ..Default::default()
            },
        )
        .unwrap();
    drop(workspace);

    let results: Vec<Value> = offered_commands(&block)
        .iter()
        .map(|arguments| {
            let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
            data(dir.path(), &arguments)
        })
        .collect();
    let [shown, read, shown_project, listed] = results.as_slice() else {
        panic!("expected four commands in:\n{block}");
    };
    assert_eq!(shown["body"], "Now with reproduction steps");
    assert_eq!(read["body"], "Second draft");
    assert_eq!(shown_project["name"], "App");
    assert_eq!(listed[0]["reference"], "T-KQ1");

    // The guide the block names is bundled with this same executable.
    assert!(block.contains("`ticketd skills get chat`"));
    let guide = text(dir.path(), &["skills", "get", "chat"]);
    for expected in [
        concat!("ticketd CLI version: ", env!("CARGO_PKG_VERSION")),
        "Read the linked records before starting",
        "ticketd chat rename",
        "Use the agent guide sent with the Chat",
        "ticketd work start TICKET",
        "ticketd change TICKET --status",
        "ticketd activity add TICKET",
        "ticketd skills get context",
        "ticketd evidence add T-KQ1",
        "It is not the Chat's identity",
        "externally owned",
    ] {
        assert!(guide.contains(expected), "missing {expected:?}");
    }
}

#[test]
fn an_agent_can_rename_only_its_current_chat() {
    let dir = tempfile::tempdir().unwrap();
    let path = workspace_path(dir.path());
    let mut workspace = Workspace::open(&path).unwrap();
    let input = || NewChat {
        title: Some("Original title".into()),
        harness: "codex".into(),
        execution_folder: dir.path().display().to_string(),
        folder_managed: false,
        links: Vec::new(),
    };
    let current = workspace.create_chat(None, input()).unwrap();
    let other = workspace.create_chat(None, input()).unwrap();
    let run = |chat_id: Option<&str>, title: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(["chat", "rename", title])
            .env("TICKETD_TEST_WORKSPACE", &path)
            .env_remove(ticketd_core::CHAT_ID_VARIABLE);
        if let Some(id) = chat_id {
            command.env(ticketd_core::CHAT_ID_VARIABLE, id);
        }
        command.output().unwrap()
    };
    let missing = run(None, "New title");
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("from a ticketd Chat"));

    for title in [" ", "Two\nlines", &"x".repeat(1001)] {
        let invalid = run(Some(&current.id), title);
        assert_eq!(invalid.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&invalid.stderr).contains("one non-empty line"));
    }
    assert_eq!(workspace.chat(&current.id).unwrap(), current);

    let title = "Cache sign-in follow-up";
    let renamed = run(Some(&current.id), "  Cache sign-in follow-up  ");
    assert!(renamed.status.success(), "{:?}", renamed.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&renamed.stdout).unwrap(),
        json!({"id": current.id, "title": title})
    );
    let saved = workspace.chat(&current.id).unwrap();
    assert_eq!(saved.title.as_deref(), Some(title));
    assert!(saved.title_is_custom);
    assert_eq!(workspace.chat(&other.id).unwrap(), other);

    let sequence = workspace.chat_change_sequence().unwrap();
    assert!(run(Some(&current.id), title).status.success());
    assert_eq!(workspace.chat_change_sequence().unwrap(), sequence);

    workspace.set_chat_trashed(&current.id, true).unwrap();
    let trashed = run(Some(&current.id), "A different title");
    assert_eq!(trashed.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&trashed.stderr).contains("trash"));
    assert_eq!(workspace.chat(&current.id).unwrap().title, saved.title);
}

#[test]
fn an_unlinked_chat_names_commands_for_the_latest_topic_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(workspace_path(dir.path())).unwrap();
    let WriteResult::Document(topic) = workspace
        .write(
            None,
            WriteRequest::CreateTopicInstructions {
                topic: InstructionTopic::Updates,
            },
        )
        .unwrap()
    else {
        panic!("expected instructions for updates");
    };
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: dir.path().display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let block = context::for_chat(&workspace, &chat.id, &cli(), None).unwrap();
    let commands = offered_commands(&block);
    assert_eq!(commands, [vec!["instructions", "updates", "--workspace"]]);
    assert!(!block.contains("Two sentences:"));

    workspace
        .change_document(
            &topic.id,
            DocumentPatch {
                body: Some("Include the current review status.".into()),
                ..Default::default()
            },
        )
        .unwrap();
    let args: Vec<_> = commands[0].iter().map(String::as_str).collect();
    assert!(text(dir.path(), &args).contains("Include the current review status."));
}

#[allow(clippy::panic)] // A missing retry signal fails the test with the child's trace.
fn wait_for_write_retry(child: &mut std::process::Child) -> std::thread::JoinHandle<String> {
    use std::io::{BufRead, BufReader};
    use std::sync::mpsc;
    use std::time::Duration;

    let stderr = child.stderr.take().unwrap();
    let (retried, first_retry) = mpsc::channel();
    let logs = std::thread::spawn(move || {
        let mut logs = String::new();
        for line in BufReader::new(stderr).lines() {
            let line = line.unwrap();
            if line.contains("workspace request waiting for write access") {
                let _ = retried.send(());
            }
            logs.push_str(&line);
            logs.push('\n');
        }
        logs
    });
    if first_retry.recv_timeout(Duration::from_secs(40)).is_err() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("the CLI never reported a retry: {}", logs.join().unwrap());
    }
    logs
}

#[test]
fn an_activity_write_waits_for_the_workspace_and_replays_its_committed_result() {
    use std::process::Stdio;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let mut workspace = Workspace::open(workspace_path(path)).unwrap();
    let ticket = workspace.create_ticket("Verify the fix").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: path.display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let activity = |brief: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args([
                "activity",
                "add",
                &ticket.reference,
                "--brief",
                brief,
                "--agent",
                "codex",
                "--request-id",
                "activity-during-contention",
            ])
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", workspace_path(path))
            .env(ticketd_core::CHAT_ID_VARIABLE, &chat.id)
            .env("TICKETD_LOG", "off");
        command
    };
    let writer = rusqlite::Connection::open(workspace_path(path)).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut child = activity("Fixed the cache")
        .env("TICKETD_LOG", "info")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let logs = wait_for_write_retry(&mut child);
    assert!(child.try_wait().unwrap().is_none());
    assert_eq!(
        workspace.activity_update_count(&ticket.reference).unwrap(),
        0
    );
    writer.execute_batch("ROLLBACK").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", logs.join().unwrap());
    let first: ticketd_core::Activity = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(first.brief, "Fixed the cache");
    assert_eq!(first.editing_agent.as_deref(), Some("codex"));
    assert_eq!(
        workspace.activity(&ticket.reference, &first.id).unwrap(),
        first
    );
    let credit = workspace.ticket_write_credits(&ticket.reference).unwrap();
    assert_eq!(credit.activities[&first.id].chat_id, chat.id);

    let replay = activity("Fixed the cache").output().unwrap();
    assert!(replay.status.success(), "{replay:?}");
    assert_eq!(replay.stdout, output.stdout);
    let conflict = activity("Different Activity").output().unwrap();
    assert_eq!(conflict.status.code(), Some(1));
    assert!(conflict.stdout.is_empty());
    assert_eq!(
        String::from_utf8(conflict.stderr).unwrap().trim(),
        "error: request ID was already used for different content: activity-during-contention"
    );
    assert_eq!(
        workspace.activity_update_count(&ticket.reference).unwrap(),
        1
    );
}

#[test]
fn a_json_write_waits_when_a_competing_writer_blocks_workspace_open() {
    use std::io::Write;
    use std::process::Stdio;

    let directory = tempfile::tempdir().unwrap();
    let path = workspace_path(directory.path());
    let workspace = Workspace::open(&path).unwrap();
    let writer = rusqlite::Connection::open(&path).unwrap();
    // In WAL mode an exclusive writer cannot block the CLI's initial schema reads.
    writer
        .pragma_update(None, "journal_mode", "DELETE")
        .unwrap();
    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["write", "-", "--request-id", "create-after-open"])
        .current_dir(directory.path())
        .env("TICKETD_TEST_WORKSPACE", &path)
        .env("TICKETD_LOG", "info")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"operation":"create_ticket","title":"Created after checkout"}"#)
        .unwrap();
    let logs = wait_for_write_retry(&mut child);
    assert!(child.try_wait().unwrap().is_none());
    writer.execute_batch("ROLLBACK").unwrap();

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", logs.join().unwrap());
    let WriteResult::Ticket(ticket) = serde_json::from_slice(&output.stdout).unwrap() else {
        panic!("expected a Ticket: {output:?}");
    };
    assert_eq!(ticket.title, "Created after checkout");
    assert_eq!(workspace.show_ticket(&ticket.reference).unwrap(), ticket);
    assert_eq!(workspace.list_tickets().unwrap().len(), 1);
}

#[test]
fn a_replayable_write_returns_the_original_validation_error() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let mut workspace = Workspace::open(workspace_path(path)).unwrap();
    let ticket = workspace.create_ticket("Verify the fix").unwrap();
    let started = std::time::Instant::now();
    let output = invoke(
        path,
        &[
            "activity",
            "add",
            &ticket.reference,
            "--brief",
            " ",
            "--request-id",
            "invalid-activity",
        ],
    );

    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{output:?}"
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().lines().last(),
        Some("error: activity brief must not be empty")
    );
    assert_eq!(
        workspace.activity_update_count(&ticket.reference).unwrap(),
        0
    );
}

#[test]
fn an_agent_records_progress_while_a_person_edits_the_same_ticket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut workspace = Workspace::open(workspace_path(path)).unwrap();
    workspace.create_ticket("Fix the cache").unwrap();
    let body = |text: &str| TicketPatch {
        body: Some(text.into()),
        ..Default::default()
    };
    workspace.change_ticket("T-KQ1", body("Original")).unwrap();

    // The agent reads, then a person edits before the agent's replacement lands.
    let read = data(path, &["show", "T-KQ1"]);
    workspace
        .change_ticket("T-KQ1", body("A person's edit"))
        .unwrap();
    let write = |name: &str, request: Value| {
        let file = path.join(name);
        std::fs::write(&file, request.to_string()).unwrap();
        file.display().to_string()
    };
    let stale = write(
        "stale.json",
        json!({"operation": "change_ticket", "reference": "T-KQ1",
               "patch": {"body": "The agent's rewrite", "expected_body": read["body"], "editing_agent": "codex"}}),
    );
    let stderr = refused(path, &["write", &stale, "--request-id", "rewrite-1"]);
    assert!(stderr.contains("changed elsewhere"), "{stderr}");

    // Status and an Activity in one retryable write; the replay writes nothing more.
    let progress = write(
        "progress.json",
        json!({"operation": "ticket_change", "reference": "T-KQ1",
               "change": {"status": "In progress", "activities": ["Started on the cache"], "editing_agent": "codex"}}),
    );
    let first = data(path, &["write", &progress, "--request-id", "progress-1"]);
    assert_eq!(
        data(path, &["write", &progress, "--request-id", "progress-1"]),
        first
    );

    let document = data(
        path,
        &[
            "document",
            "create",
            "--title",
            "Findings",
            "--body",
            "The cache was stale.",
            "--request-id",
            "findings-1",
        ],
    );
    let document_id = document["id"].as_str().unwrap();
    let activity = data(
        path,
        &[
            "activity",
            "add",
            "T-KQ1",
            "--brief",
            "Found the cause",
            "--document",
            document_id,
            "--agent",
            "codex",
        ],
    );
    assert_eq!(activity["editing_agent"], "codex");
    let evidence = data(
        path,
        &[
            "evidence",
            "add",
            "T-KQ1",
            "--kind",
            "verification",
            "--name",
            "checks",
            "--value",
            "passed",
            "--agent",
            "codex",
        ],
    );
    assert_eq!(evidence["editing_agent"], "codex");
    // The person keeps editing; neither side's work is lost.
    workspace
        .change_ticket(
            "T-KQ1",
            TicketPatch {
                title: Some("Fix the stale cache".into()),
                ..Default::default()
            },
        )
        .unwrap();

    let shown = data(path, &["show", "T-KQ1"]);
    assert_eq!(shown["title"], "Fix the stale cache");
    assert_eq!(shown["body"], "A person's edit");
    assert_eq!(shown["status"], "In progress");
    let context = data(path, &["context", "T-KQ1", "--activities", "--evidence"]);
    let activities = context["activities"]["items"].as_array().unwrap();
    assert_eq!(activities.len(), 2, "{context}");
    assert!(
        activities
            .iter()
            .all(|activity| activity["editing_agent"]["text"] == "codex"),
        "{context}"
    );
    assert!(
        activities
            .iter()
            .any(|activity| activity["supporting_document_id"] == document_id),
        "{context}"
    );
    assert_eq!(context["evidence"]["items"].as_array().unwrap().len(), 1);
    // Attribution describes the writer on each change the agent made.
    let history = data(path, &["history", "T-KQ1"]);
    let agents: Vec<&Value> = history
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "status" || event["kind"] == "evidence")
        .map(|event| &event["editing_agent"])
        .collect();
    assert_eq!(agents, [&json!("codex"), &json!("codex")]);
}

/// N2: an early CLI write carrying a Chat ID counts for its own Turn, even while
/// another Chat of the same harness has an observed Turn.
#[test]
fn writes_made_with_a_chat_id_are_credited_to_that_chat() {
    use ticketd_core::{
        CHAT_ID_VARIABLE, ChatAgentChange, ChatObservation, ChatSubmissionIntent, ChatTurnState,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut workspace = Workspace::open(workspace_path(path)).unwrap();
    let ticket = workspace.create_ticket("Fix the cache").unwrap();
    let mut chats = Vec::new();
    for turn in ["turn-a", "turn-b"] {
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: path.display().to_string(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let input = workspace.save_chat_input(None, &chat.id, "go").unwrap();
        let attempt = format!("attempt-{turn}");
        workspace
            .record_chat_submission(&chat.id, &input.id, &attempt, ChatSubmissionIntent::NewTurn)
            .unwrap();
        chats.push(chat);
    }
    let start = |workspace: &mut Workspace, chat: &ticketd_core::Chat, turn: &str| {
        workspace
            .record_chat_observations(
                &chat.id,
                vec![
                    ChatObservation::TurnStarted {
                        turn_id: turn.into(),
                        native_turn_id: None,
                        origin: None,
                        harness: None,
                        native_session_id: None,
                    },
                    ChatObservation::SubmissionProcessing {
                        attempt_id: format!("attempt-{turn}"),
                        turn_id: turn.into(),
                    },
                ],
            )
            .unwrap();
    };
    let run_as_a = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .args(args)
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", workspace_path(path))
            .env(CHAT_ID_VARIABLE, &chats[0].id)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    workspace
        .add_activity(&ticket.reference, "Before either Turn", Some("codex"))
        .unwrap();
    start(&mut workspace, &chats[1], "turn-b");
    run_as_a(&["change", "T-KQ1", "--status", "In progress"]);
    start(&mut workspace, &chats[0], "turn-a");
    run_as_a(&["activity", "add", "T-KQ1", "--brief", "From A"]);
    workspace
        .add_activity(&ticket.reference, "While both Turns run", Some("codex"))
        .unwrap();
    workspace
        .record_chat_observations(
            &chats[0].id,
            vec![ChatObservation::TurnEnded {
                turn_id: "turn-a".into(),
                state: ChatTurnState::Completed,
                detail: None,
                problem: None,
                problem_resets_at: None,
                ending: None,
            }],
        )
        .unwrap();
    run_as_a(&["activity", "add", "T-KQ1", "--brief", "After A ended"]);
    let next = workspace
        .save_chat_input(None, &chats[0].id, "next")
        .unwrap();
    workspace
        .record_chat_submission(
            &chats[0].id,
            &next.id,
            "attempt-turn-a-next",
            ChatSubmissionIntent::NewTurn,
        )
        .unwrap();
    start(&mut workspace, &chats[0], "turn-a-next");

    // All adjacent CLI writes and Turn boundaries share one stored millisecond.
    rusqlite::Connection::open(workspace_path(path))
        .unwrap()
        .execute_batch(
            "UPDATE ticket_history SET timestamp = '2026-01-01T00:00:00.001Z';
             UPDATE activities SET reported_at = CASE brief
                 WHEN 'Before either Turn' THEN '2026-01-01T00:00:00.000Z'
                 ELSE '2026-01-01T00:00:00.001Z' END;
             UPDATE chat_submission_attempts SET recorded_at = '2026-01-01T00:00:00.001Z';
             UPDATE chat_turns SET started_at = '2026-01-01T00:00:00.001Z',
                 ended_at = CASE WHEN ended_at IS NOT NULL THEN '2026-01-01T00:00:00.001Z' END;",
        )
        .unwrap();
    let credited = |chat: &ticketd_core::Chat, turn: &str| {
        workspace.chat_turn_agent_changes(&chat.id, turn).unwrap()
    };
    assert_eq!(
        credited(&chats[0], "turn-a"),
        [
            ChatAgentChange::Status {
                reference: ticket.reference.clone(),
                title: ticket.title,
                from: "Todo".into(),
                to: "In progress".into(),
                from_project_status: None,
                to_project_status: None,
            },
            ChatAgentChange::Update {
                reference: ticket.reference,
                excerpt: "From A".into(),
            },
        ]
    );
    assert!(credited(&chats[1], "turn-b").is_empty());
    assert!(credited(&chats[0], "turn-a-next").is_empty());
}

/// An Automation run's harness runs this CLI with the run's ID in
/// `TICKETD_AUTOMATION_RUN_ID`; what it writes is logged as made by an Automation, so it
/// cannot trigger Automations. Without the variable the same write is a person's.
#[test]
fn writes_made_inside_an_automation_run_are_logged_with_actor_automation() {
    use ticketd_core::{AUTOMATION_RUN_ID_VARIABLE, WorkspaceActor, WorkspaceEventType};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let workspace = {
        let mut workspace = Workspace::open(workspace_path(path)).unwrap();
        workspace.create_ticket("Fix the cache").unwrap();
        workspace
    };
    let head = workspace.workspace_event_head().unwrap();
    let add = |brief: &str, run: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(["activity", "add", "T-KQ1", "--brief", brief])
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", workspace_path(path))
            .env_remove(AUTOMATION_RUN_ID_VARIABLE);
        if let Some(run) = run {
            command.env(AUTOMATION_RUN_ID_VARIABLE, run);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    add("From the run", Some("run-1"));
    add("From a blank variable", Some(" "));
    add("From a terminal", None);

    let actors: Vec<_> = workspace
        .workspace_events_after(head, 10)
        .unwrap()
        .into_iter()
        .map(|event| (event.kind, event.actor))
        .collect();
    let posted = WorkspaceEventType::ActivityCreated;
    assert_eq!(
        actors,
        [
            (posted, WorkspaceActor::Automation),
            (posted, WorkspaceActor::Person),
            (posted, WorkspaceActor::Person),
        ]
    );
}

/// Codex and Antigravity give each command they run a key; the CLI records it with the write, so the
/// write is credited to the agent whose Step has that ID. A command without the key is
/// credited to the Chat only.
#[test]
fn a_write_made_with_the_harness_call_key_is_credited_to_the_agent_that_ran_the_command() {
    use ticketd_core::{CHAT_ID_VARIABLE, ChatObservation, ChatOwner, ChatToolState};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut workspace = Workspace::open(workspace_path(path)).unwrap();
    let ticket = workspace.create_ticket("Fix the cache").unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: path.display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::Tool {
                    tool_id: "run-1:exec-child".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "child-1".into(),
                    },
                    name: "Command".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::Tool {
                    // Antigravity names a sub-agent's Step `<childId>:<call id>`.
                    tool_id: "run-1:conv-9:call_77".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "conv-9".into(),
                    },
                    name: "run_command".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::Tool {
                    tool_id: "run-1:exec-main".into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    name: "Command".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
            ],
        )
        .unwrap();
    let run = |key: Option<&str>, brief: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(["activity", "add", &ticket.reference, "--brief", brief])
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", workspace_path(path))
            .env(CHAT_ID_VARIABLE, &chat.id)
            .env_remove("CODEX_TOOL_CALL_ID")
            .env_remove("ANTIGRAVITY_SOURCE_METADATA");
        if let Some(key) = key {
            command.env("CODEX_TOOL_CALL_ID", key);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    // Antigravity's variable is JSON; the key is the ID of the tool call inside it.
    let run_antigravity = |metadata: &str, brief: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .args(["activity", "add", &ticket.reference, "--brief", brief])
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", workspace_path(path))
            .env(CHAT_ID_VARIABLE, &chat.id)
            .env_remove("CODEX_TOOL_CALL_ID")
            .env("ANTIGRAVITY_SOURCE_METADATA", metadata)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };
    run(Some("exec-child"), "From the child");
    run(Some("exec-main"), "From the main agent");
    run(Some("  "), "A blank key names nothing");
    run(None, "No key");
    run_antigravity(
        r#"{"tool":{"conversationId":"conv-9","stepIndex":3,"toolCall":{"id":"call_77","name":"run_command"}}}"#,
        "From the Antigravity child",
    );
    run_antigravity("not json", "Metadata that is not JSON names nothing");

    let credits = workspace.ticket_write_credits(&ticket.reference).unwrap();
    let by_brief = |brief: &str| {
        let id = workspace
            .activities(&ticket.reference, 10, 0)
            .unwrap()
            .into_iter()
            .find(|activity| activity.brief == brief)
            .unwrap()
            .id;
        credits.activities[&id].sub_agent.clone()
    };
    assert_eq!(by_brief("From the child").as_deref(), Some("child-1"));
    assert_eq!(by_brief("From the main agent"), None);
    assert_eq!(by_brief("A blank key names nothing"), None);
    assert_eq!(by_brief("No key"), None);
    assert_eq!(
        by_brief("From the Antigravity child").as_deref(),
        Some("conv-9")
    );
    assert_eq!(by_brief("Metadata that is not JSON names nothing"), None);
    assert_eq!(credits.activities.len(), 6);
}

#[test]
fn real_cli_writes_with_chat_id_and_automation_run_auto_link_plans_and_tickets() {
    use ticketd_core::{AUTOMATION_RUN_ID_VARIABLE, CHAT_ID_VARIABLE};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut workspace = Workspace::open(workspace_path(path)).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: path.display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let auto_chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: path.display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();

    let run_chat = |chat_id: &str, automation_run: Option<&str>, args: &[&str]| -> Value {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(args)
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", workspace_path(path))
            .env(CHAT_ID_VARIABLE, chat_id)
            .env_remove("CODEX_TOOL_CALL_ID")
            .env_remove("ANTIGRAVITY_SOURCE_METADATA");
        if let Some(run_id) = automation_run {
            command.env(AUTOMATION_RUN_ID_VARIABLE, run_id);
        } else {
            command.env_remove(AUTOMATION_RUN_ID_VARIABLE);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
    };

    // Separate initially-unlinked targets prove each CLI auto-link trigger independently.
    let pre_change = workspace.create_ticket("Preexisting for change").unwrap();
    let pre_act_add = workspace
        .create_ticket("Preexisting for activity add")
        .unwrap();
    let pre_act_edit = workspace
        .create_ticket("Preexisting for activity edit")
        .unwrap();
    let pre_act_edit_saved = workspace
        .add_activity(&pre_act_edit.reference, "Before chat edit", None)
        .unwrap();
    let pre_ev_add = workspace
        .create_ticket("Preexisting for evidence add")
        .unwrap();
    let pre_ev_edit = workspace
        .create_ticket("Preexisting for evidence edit")
        .unwrap();
    let pre_ev_edit_saved = workspace
        .add_evidence(
            &pre_ev_edit.reference,
            ticketd_core::EvidenceInput {
                kind: ticketd_core::EvidenceKind::Verification,
                name: "pre".into(),
                value: "ok".into(),
                editing_agent: None,
            },
        )
        .unwrap();
    let pre_plan_rename = workspace.create_plan("Pre Rename Plan").unwrap();
    let pre_plan_purpose = workspace.create_plan("Pre Purpose Plan").unwrap();
    let pre_plan_spec = workspace.create_plan("Pre Spec Plan").unwrap();
    let pre_plan_doc = workspace.create_plan("Pre Doc Plan").unwrap();
    let pre_doc_for_spec = workspace.create_document(None, "# Spec").unwrap();
    let pre_doc_for_link = workspace.create_document(None, "# Guide").unwrap();
    let pre_plan_add = workspace.create_plan("Pre Add Plan").unwrap();
    let pre_ticket_for_add = workspace.create_ticket("Existing for plan add").unwrap();

    // Plan lifecycle + Plan-batch restraint via CLI, verifying each initially-unlinked target directly.
    let created_plan = run_chat(&chat.id, None, &["plan", "create", "Autonomous Plan"]);
    let plan_id = created_plan["id"].as_str().unwrap().to_owned();
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Plan,
        id: plan_id.clone(),
    }));
    let member = run_chat(
        &chat.id,
        None,
        &["create", "Plan member", "--plan", &plan_id],
    );
    let member_id = member["id"].as_str().unwrap().to_owned();
    let doc = run_chat(
        &chat.id,
        None,
        &["document", "create", "--title", "Notes", "--body", "Body"],
    );
    let doc_id = doc["id"].as_str().unwrap().to_owned();
    run_chat(
        &chat.id,
        None,
        &["plan", "rename", &pre_plan_rename.id, "Renamed"],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Plan,
        id: pre_plan_rename.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &["plan", "purpose", &pre_plan_purpose.id, "Goal"],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Plan,
        id: pre_plan_purpose.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &["plan", "spec", &pre_plan_spec.id, &pre_doc_for_spec.id],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Plan,
        id: pre_plan_spec.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &["plan", "document", &pre_plan_doc.id, &pre_doc_for_link.id],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Plan,
        id: pre_plan_doc.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &[
            "plan",
            "add",
            &pre_plan_add.id,
            &pre_ticket_for_add.reference,
        ],
    );
    let links_after_add = workspace.chat(&chat.id).unwrap().links;
    assert!(links_after_add.contains(&ChatLink {
        kind: ChatLinkKind::Plan,
        id: pre_plan_add.id.clone(),
    }));
    assert!(
        !links_after_add
            .iter()
            .any(|l| l.id == pre_ticket_for_add.id)
    );

    // Standalone Ticket create + change + activity add/edit + evidence add/edit on separate targets.
    let solo = run_chat(&chat.id, None, &["create", "Standalone"]);
    let solo_id = solo["id"].as_str().unwrap().to_owned();
    let solo_ref = solo["reference"].as_str().unwrap().to_owned();
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: solo_id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &["change", &pre_change.reference, "--status", "In progress"],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: pre_change.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &[
            "activity",
            "add",
            &pre_act_add.reference,
            "--brief",
            "Started",
        ],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: pre_act_add.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &[
            "activity",
            "edit",
            &pre_act_edit.reference,
            &pre_act_edit_saved.id,
            "--brief",
            "Updated",
        ],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: pre_act_edit.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &[
            "evidence",
            "add",
            &pre_ev_add.reference,
            "--kind",
            "verification",
            "--name",
            "unit",
            "--value",
            "pass",
        ],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: pre_ev_add.id.clone(),
    }));
    run_chat(
        &chat.id,
        None,
        &[
            "evidence",
            "edit",
            &pre_ev_edit.reference,
            &pre_ev_edit_saved.id,
            "--kind",
            "verification",
            "--name",
            "unit",
            "--value",
            "all green",
        ],
    );
    assert!(workspace.chat(&chat.id).unwrap().links.contains(&ChatLink {
        kind: ChatLinkKind::Ticket,
        id: pre_ev_edit.id.clone(),
    }));

    let batch_plan = workspace.create_plan("CLI Batch Plan").unwrap();
    let batch_file = path.join("batch.json");
    std::fs::write(
        &batch_file,
        serde_json::to_vec(&json!([
            { "operation": "create", "name": "b1", "title": "Batch ticket" },
            { "operation": "change", "ticket": "$b1", "change": { "plan_id": batch_plan.id } }
        ]))
        .unwrap(),
    )
    .unwrap();
    let batch_out = run_chat(&chat.id, None, &["batch", batch_file.to_str().unwrap()]);
    let batch_ticket_id = batch_out[0]["id"].as_str().unwrap().to_owned();

    // Non-triggering CLI commands must not add links.
    let unrelated = workspace.create_ticket("Unrelated").unwrap();
    let unrelated_plan = workspace.create_plan("Unrelated Plan").unwrap();
    workspace
        .set_plan(&unrelated.reference, Some(&unrelated_plan.id), None)
        .unwrap();
    run_chat(&chat.id, None, &["show", &unrelated.reference]);
    run_chat(&chat.id, None, &["list"]);
    run_chat(&chat.id, None, &["plan", "show", &unrelated_plan.id]);
    run_chat(&chat.id, None, &["add-tag", &unrelated.reference, "triage"]);
    run_chat(&chat.id, None, &["trash", &unrelated.reference]);
    run_chat(&chat.id, None, &["restore", &unrelated.reference]);
    run_chat(&chat.id, None, &["plan", "remove", &unrelated.reference]);
    run_chat(
        &chat.id,
        None,
        &[
            "reminder",
            "set",
            &unrelated.reference,
            "2030-01-01T00:00:00Z",
        ],
    );

    let links = workspace.chat(&chat.id).unwrap().links;
    assert_eq!(
        links,
        vec![
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: plan_id,
            },
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: pre_plan_rename.id,
            },
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: pre_plan_purpose.id,
            },
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: pre_plan_spec.id,
            },
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: pre_plan_doc.id,
            },
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: pre_plan_add.id,
            },
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: solo_id.clone(),
            },
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: pre_change.id,
            },
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: pre_act_add.id,
            },
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: pre_act_edit.id,
            },
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: pre_ev_add.id,
            },
            ChatLink {
                kind: ChatLinkKind::Ticket,
                id: pre_ev_edit.id,
            },
            ChatLink {
                kind: ChatLinkKind::Plan,
                id: batch_plan.id,
            },
        ]
    );
    assert!(!links.iter().any(|l| l.id == member_id));
    assert!(!links.iter().any(|l| l.id == doc_id));
    assert!(!links.iter().any(|l| l.id == pre_doc_for_spec.id));
    assert!(!links.iter().any(|l| l.id == pre_doc_for_link.id));
    assert!(!links.iter().any(|l| l.id == pre_ticket_for_add.id));
    assert!(!links.iter().any(|l| l.id == batch_ticket_id));
    assert!(!links.iter().any(|l| l.id == unrelated.id));

    // Unlink suppression blocks future CLI auto-relinking until manually re-linked.
    let solo_link = ChatLink {
        kind: ChatLinkKind::Ticket,
        id: solo_id,
    };
    workspace
        .set_chat_link(&chat.id, solo_link.clone(), false)
        .unwrap();
    run_chat(
        &chat.id,
        None,
        &["change", &solo_ref, "--title", "Re-edited"],
    );
    assert!(!workspace.chat(&chat.id).unwrap().links.contains(&solo_link));

    // Automation runs with TICKETD_CHAT_ID + TICKETD_AUTOMATION_RUN_ID follow the same rules.
    let auto_ticket = run_chat(
        &auto_chat.id,
        Some("run-auto-1"),
        &["create", "Automation follow-up"],
    );
    assert_eq!(
        workspace.chat(&auto_chat.id).unwrap().links,
        vec![ChatLink {
            kind: ChatLinkKind::Ticket,
            id: auto_ticket["id"].as_str().unwrap().to_owned(),
        }]
    );
}

#[test]
fn chat_link_unlink_and_links_manage_chat_links_and_enforce_exit_codes() {
    use ticketd_core::CHAT_ID_VARIABLE;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let ws_path = workspace_path(path);
    let mut workspace = Workspace::open(&ws_path).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "claude-code".into(),
                execution_folder: path.display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let ticket_by_ref = workspace.create_ticket("Ticket by ref").unwrap();
    let ticket_by_id = workspace.create_ticket("Ticket by ID").unwrap();
    let plan = workspace.create_plan("Target Plan").unwrap();
    let document = workspace
        .create_document(Some("Target Doc"), "Doc body")
        .unwrap();
    let proj_dir = path.join("proj");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let project = workspace
        .create_project("Target Project", proj_dir.to_str().unwrap())
        .unwrap();
    let archived_dir = path.join("archived-proj");
    std::fs::create_dir_all(&archived_dir).unwrap();
    let archived_project = workspace
        .create_project("Archived Project", archived_dir.to_str().unwrap())
        .unwrap();
    workspace
        .set_project_archived(&archived_project.id, true)
        .unwrap();

    let run_with_chat = |chat_id: Option<&str>, args: &[&str]| -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(args)
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", &ws_path)
            .env_remove(CHAT_ID_VARIABLE)
            .env_remove("CODEX_TOOL_CALL_ID")
            .env_remove("ANTIGRAVITY_SOURCE_METADATA");
        if let Some(id) = chat_id {
            command.env(CHAT_ID_VARIABLE, id);
        }
        command.output().unwrap()
    };

    // 1. Missing or blank TICKETD_CHAT_ID exits with status 1 and clear message.
    for chat_id in [None, Some(""), Some("   ")] {
        for (subcommand, args) in [
            ("link", vec!["chat", "link", &ticket_by_ref.reference]),
            ("unlink", vec!["chat", "unlink", &ticket_by_ref.reference]),
            ("links", vec!["chat", "links"]),
        ] {
            let out = run_with_chat(chat_id, &args);
            assert_eq!(out.status.code(), Some(1), "{args:?}");
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                err.contains(&format!(
                    "run `ticketd chat {subcommand}` from a ticketd Chat"
                )),
                "{args:?}: {err}"
            );
        }
    }

    // 2. Zero, multiple, or blank target arguments exit with status 2.
    for bad_args in [
        vec!["chat", "link"],
        vec!["chat", "unlink"],
        vec!["chat", "link", &ticket_by_ref.reference, "--plan", &plan.id],
        vec![
            "chat",
            "unlink",
            "--plan",
            &plan.id,
            "--document",
            &document.id,
        ],
        vec!["chat", "link", ""],
        vec!["chat", "link", "   "],
        vec!["chat", "link", "--plan", "  "],
        vec!["chat", "unlink", "--document", ""],
        vec!["chat", "unlink", "--project", "   "],
    ] {
        let out = run_with_chat(Some(&chat.id), &bad_args);
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected exit 2 for {bad_args:?}, stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 3. Unknown Chat, missing record, or archived Project exits with status 1.
    assert_eq!(
        run_with_chat(Some("missing-chat"), &["chat", "links"])
            .status
            .code(),
        Some(1)
    );
    for runtime_fail in [
        vec!["chat", "link", "T-XX99"],
        vec!["chat", "link", "--plan", "missing-plan"],
        vec!["chat", "link", "--document", "missing-doc"],
        vec!["chat", "link", "--project", &archived_project.id],
    ] {
        let out = run_with_chat(Some(&chat.id), &runtime_fail);
        assert_eq!(out.status.code(), Some(1), "{runtime_fail:?}");
    }

    let ok_json = |args: &[&str]| -> Value {
        let out = run_with_chat(Some(&chat.id), args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };

    // 4. Link across all 4 ChatLinkKinds (Ticket by ref and by ID, Plan, Document, Project).
    let linked_ref = ok_json(&["chat", "link", &ticket_by_ref.reference]);
    assert_eq!(
        linked_ref,
        json!({
            "scope": "chat",
            "chat_id": chat.id,
            "kind": "ticket",
            "id": ticket_by_ref.id,
            "reference": ticket_by_ref.reference,
            "changed": true,
        })
    );
    let linked_ref_repeat = ok_json(&["chat", "link", &ticket_by_ref.id]);
    assert_eq!(linked_ref_repeat["changed"], false);

    let linked_id = ok_json(&["chat", "link", &ticket_by_id.id]);
    assert_eq!(linked_id["reference"], ticket_by_id.reference);
    assert_eq!(linked_id["changed"], true);

    let linked_plan = ok_json(&["chat", "link", "--plan", &plan.id]);
    assert_eq!(
        linked_plan,
        json!({
            "scope": "chat",
            "chat_id": chat.id,
            "kind": "plan",
            "id": plan.id,
            "reference": null,
            "changed": true,
        })
    );
    let linked_doc = ok_json(&["chat", "link", "--document", &document.id]);
    assert_eq!(linked_doc["kind"], "document");
    assert_eq!(linked_doc["changed"], true);

    let linked_proj = ok_json(&["chat", "link", "--project", &project.id]);
    assert_eq!(linked_proj["kind"], "project");
    assert_eq!(linked_proj["changed"], true);

    // 5. Inspect links with `ticketd chat links` (including trashed Ticket state).
    workspace
        .set_trashed(&ticket_by_id.reference, true, None)
        .unwrap();
    let listed = ok_json(&["chat", "links"]);
    assert_eq!(listed["scope"], "chat");
    assert_eq!(listed["chat_id"], chat.id);
    let links_arr = listed["links"].as_array().unwrap();
    assert_eq!(links_arr.len(), 5);
    assert_eq!(links_arr[0]["kind"], "ticket");
    assert_eq!(links_arr[0]["id"], ticket_by_ref.id);
    assert_eq!(links_arr[0]["reference"], ticket_by_ref.reference);
    assert_eq!(links_arr[0]["title"], ticket_by_ref.title);
    assert_eq!(links_arr[0]["trashed"], false);
    assert_eq!(links_arr[1]["id"], ticket_by_id.id);
    assert_eq!(links_arr[1]["trashed"], true);

    // 6. Unlink removes the link, records suppression against auto-writes, and re-link clears it.
    let unlinked = ok_json(&["chat", "unlink", &ticket_by_ref.reference]);
    assert_eq!(
        unlinked,
        json!({
            "scope": "chat",
            "chat_id": chat.id,
            "kind": "ticket",
            "id": ticket_by_ref.id,
            "reference": ticket_by_ref.reference,
            "changed": true,
        })
    );
    let unlinked_repeat = ok_json(&["chat", "unlink", &ticket_by_ref.reference]);
    assert_eq!(unlinked_repeat["changed"], false);

    // Qualifying auto-write stays suppressed.
    let edit_out = run_with_chat(
        Some(&chat.id),
        &[
            "change",
            &ticket_by_ref.reference,
            "--status",
            "In progress",
        ],
    );
    assert!(edit_out.status.success());
    let links_after_write = ok_json(&["chat", "links"]);
    assert!(
        !links_after_write["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == ticket_by_ref.id)
    );

    // Explicit re-link clears suppression and restores the link.
    let relinked = ok_json(&["chat", "link", &ticket_by_ref.reference]);
    assert_eq!(relinked["changed"], true);
    let links_after_relink = ok_json(&["chat", "links"]);
    assert!(
        links_after_relink["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == ticket_by_ref.id)
    );
}

#[test]
fn chat_link_unlink_and_links_route_sub_agents_via_env_keys_and_step_windows() {
    use ticketd_core::{
        CHAT_ID_VARIABLE, ChatObservation, ChatOwner, ChatPlannedWrite, ChatPlannedWriteKind,
        ChatSubAgentState, ChatToolState,
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let ws_path = workspace_path(path);
    let mut workspace = Workspace::open(&ws_path).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: path.display().to_string(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let t_codex = workspace.create_ticket("Codex sub-agent ticket").unwrap();
    let t_agy = workspace
        .create_ticket("Antigravity sub-agent ticket")
        .unwrap();
    let t_claude = workspace.create_ticket("Claude sub-agent ticket").unwrap();
    let plan = workspace.create_plan("Forbidden plan").unwrap();

    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::SubAgentStarted {
                    native_id: "sa-codex".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: None,
                    background: false,
                    payload: "{}".into(),
                },
                ChatObservation::Tool {
                    tool_id: "exec-sub".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "sa-codex".into(),
                    },
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::SubAgentStarted {
                    native_id: "conv-agy".into(),
                    parent: None,
                    tool_id: None,
                    turn_id: None,
                    native_run_id: None,
                    background: false,
                    payload: "{}".into(),
                },
                ChatObservation::Tool {
                    tool_id: "conv-agy:call_9".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "conv-agy".into(),
                    },
                    name: "run_command".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
            ],
        )
        .unwrap();

    let invoke_sub = |codex_key: Option<&str>, agy_meta: Option<&str>, args: &[&str]| -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(args)
            .current_dir(path)
            .env("TICKETD_TEST_WORKSPACE", &ws_path)
            .env(CHAT_ID_VARIABLE, &chat.id)
            .env_remove("CODEX_TOOL_CALL_ID")
            .env_remove("ANTIGRAVITY_SOURCE_METADATA");
        if let Some(key) = codex_key {
            command.env("CODEX_TOOL_CALL_ID", key);
        }
        if let Some(meta) = agy_meta {
            command.env("ANTIGRAVITY_SOURCE_METADATA", meta);
        }
        command.output().unwrap()
    };

    // Sub-agent non-Ticket targets exit with status 2; unknown key exits with status 1.
    let bad_plan = invoke_sub(
        Some("exec-sub"),
        None,
        &["chat", "link", "--plan", &plan.id],
    );
    assert_eq!(bad_plan.status.code(), Some(2));
    let unknown_key = invoke_sub(
        Some("exec-unknown"),
        None,
        &["chat", "link", &t_codex.reference],
    );
    assert_eq!(unknown_key.status.code(), Some(1));

    // Codex per-call key routes to sa-codex.
    let linked_codex = invoke_sub(
        Some("exec-sub"),
        None,
        &["chat", "link", &t_codex.reference],
    );
    assert!(linked_codex.status.success());
    let linked_json: Value = serde_json::from_slice(&linked_codex.stdout).unwrap();
    assert_eq!(linked_json["scope"], "sub_agent");
    assert_eq!(linked_json["sub_agent_id"], "sa-codex");
    assert_eq!(linked_json["changed"], true);

    // Antigravity source metadata routes to conv-agy.
    let agy_meta = r#"{"tool":{"conversationId":"conv-agy","stepIndex":1,"toolCall":{"id":"call_9","name":"run_command"}}}"#;
    let linked_agy = invoke_sub(None, Some(agy_meta), &["chat", "link", &t_agy.reference]);
    assert!(linked_agy.status.success());
    let agy_json: Value = serde_json::from_slice(&linked_agy.stdout).unwrap();
    assert_eq!(agy_json["scope"], "sub_agent");
    assert_eq!(agy_json["sub_agent_id"], "conv-agy");

    let listed_agy = invoke_sub(None, Some(agy_meta), &["chat", "links"]);
    assert!(listed_agy.status.success());
    let listed_json: Value = serde_json::from_slice(&listed_agy.stdout).unwrap();
    assert_eq!(listed_json["scope"], "sub_agent");
    assert_eq!(listed_json["sub_agent_id"], "conv-agy");
    assert_eq!(listed_json["links"].as_array().unwrap().len(), 1);
    assert_eq!(listed_json["links"][0]["id"], t_agy.id);

    // Parent Chat links remain empty.
    assert!(workspace.chat(&chat.id).unwrap().links.is_empty());

    // Without a per-call key while sub-agents run and no open window: exit 1 (never guesses Main).
    let no_win = invoke_sub(None, None, &["chat", "links"]);
    assert_eq!(no_win.status.code(), Some(1));

    // Open Claude-style shell Step window routes to sa-codex and unlinks.
    workspace
        .record_chat_observations(
            &chat.id,
            vec![
                ChatObservation::SubAgentEnded {
                    native_id: "conv-agy".into(),
                    native_run_id: None,
                    state: ChatSubAgentState::Completed,
                    stopped_by: None,
                    stop_reason: None,
                    detail: None,
                },
                ChatObservation::Tool {
                    tool_id: "win-claude".into(),
                    turn_id: None,
                    owner: ChatOwner::SubAgent {
                        native_id: "sa-codex".into(),
                    },
                    name: "Bash".into(),
                    input: String::new(),
                    state: ChatToolState::Running,
                    output: None,
                },
                ChatObservation::ShellStep {
                    tool_id: "win-claude".into(),
                    writes: vec![ChatPlannedWrite {
                        kind: ChatPlannedWriteKind::ChatLink,
                        references: vec![t_claude.reference.clone()],
                    }],
                },
            ],
        )
        .unwrap();
    let linked_win = invoke_sub(None, None, &["chat", "link", &t_claude.reference]);
    assert!(linked_win.status.success());
    let win_json: Value = serde_json::from_slice(&linked_win.stdout).unwrap();
    assert_eq!(win_json["scope"], "sub_agent");
    assert_eq!(win_json["sub_agent_id"], "sa-codex");
    assert!(workspace.chat(&chat.id).unwrap().links.is_empty());
}

#[test]
fn a_workflow_chat_finishes_with_one_attributed_result() {
    for harness in ["claude-code", "codex", "antigravity"] {
        workflow_chat_result(harness, false);
    }
}

#[test]
fn a_workflow_chat_cannot_finish_an_earlier_visit() {
    workflow_chat_result("claude-code", true);
}

fn workflow_chat_result(harness: &str, leave_and_return: bool) {
    use ticketd_core::{
        AgentChanges, AgentHarness, CHAT_ID_VARIABLE, ChatObservation, ChatOwner, ChatToolState,
        RunsWith, Status, TicketTagColor,
    };

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(workspace_path(dir.path())).unwrap();
    let step = workspace
        .add_workspace_status(
            "Check the fix",
            Status::InReview,
            TicketTagColor::Teal,
            None,
        )
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Check the fix")
        .unwrap();
    let done = workspace
        .add_workspace_status("Checked", Status::Done, TicketTagColor::Green, None)
        .unwrap()
        .statuses
        .into_iter()
        .find(|status| status.name == "Checked")
        .unwrap();
    let request = serde_json::from_value(json!({
        "changes": [{
            "kind": "save_step", "workflow": "00000000-0000-4000-8000-000000000001", "id": step.id.as_ref().unwrap(),
            "entries": {"who": {"kind": "holder"}, "outcomes": [{
                "id": "398a7d4b-648d-482c-bdb0-3350e9cc5d38", "name": "Passed",
                "to": {"kind": "step", "id": done.id.as_ref().unwrap()}
            }]}
        }]
    })).unwrap();
    workspace.change_setup("test-workflow", &request).unwrap();
    let working_step = step.id.clone();
    let ticket = workspace.create_ticket("Fix the cache").unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                project_status: step.id,
                ..Default::default()
            },
        )
        .unwrap();
    let agent = workspace
        .create_agent(AgentChanges {
            name: Some("Folio".into()),
            runs_with: Some(RunsWith {
                harness: AgentHarness::try_from(harness.to_owned()).unwrap(),
                model: None,
            }),
            ..Default::default()
        })
        .unwrap()
        .agent;
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: harness.into(),
                execution_folder: dir.path().display().to_string(),
                folder_managed: false,
                links: vec![ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: ticket.id.clone(),
                }],
            },
        )
        .unwrap();
    let current = workspace.show_ticket(&ticket.reference).unwrap();
    let (visit, task) = ticketd_core::workflow_chat_task(&current).unwrap();
    assert!(task.contains("Passed"));
    workspace
        .begin_ticket_start_with_visit(
            "workflow-start",
            &chat.id,
            &ticket.id,
            &agent.id,
            Some(&visit),
        )
        .unwrap();
    let mut observations = vec![ChatObservation::TurnStarted {
        turn_id: "workflow-turn".into(),
        native_turn_id: None,
        origin: None,
        harness: None,
        native_session_id: None,
    }];
    if harness == "codex" {
        observations.extend([
            ChatObservation::SubAgentStarted {
                native_id: "worker".into(),
                parent: None,
                tool_id: None,
                turn_id: Some("workflow-turn".into()),
                native_run_id: None,
                background: false,
                payload: "{}".into(),
            },
            ChatObservation::Tool {
                tool_id: "exec-result".into(),
                turn_id: Some("workflow-turn".into()),
                owner: ChatOwner::SubAgent {
                    native_id: "worker".into(),
                },
                name: "Bash".into(),
                input: String::new(),
                state: ChatToolState::Running,
                output: None,
            },
        ]);
    }
    if harness == "antigravity" {
        observations.push(ChatObservation::Tool {
            tool_id: "conv-main:call-result".into(),
            turn_id: Some("workflow-turn".into()),
            owner: ChatOwner::Main,
            name: "run_command".into(),
            input: String::new(),
            state: ChatToolState::Running,
            output: None,
        });
    }
    workspace
        .record_chat_observations(&chat.id, observations)
        .unwrap();

    let in_chat = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(args)
            .env("TICKETD_TEST_WORKSPACE", workspace_path(dir.path()))
            .env(CHAT_ID_VARIABLE, &chat.id)
            .env_remove("TICKETD_AUTOMATION_RUN_ID")
            .env_remove("ANTIGRAVITY_SOURCE_METADATA")
            .env_remove("CODEX_TOOL_CALL_ID");
        if harness == "codex" {
            command.env("CODEX_TOOL_CALL_ID", "exec-result");
        }
        if harness == "antigravity" {
            command.env(
                "ANTIGRAVITY_SOURCE_METADATA",
                r#"{"tool":{"conversationId":"conv-main","stepIndex":1,"toolCall":{"id":"call-result","name":"run_command"}}}"#,
            );
        }
        command.output().unwrap()
    };
    for args in [
        vec!["change", &ticket.reference, "--status", "Checked"],
        vec!["change", &ticket.reference, "--outcome", "Passed"],
        vec![
            "work",
            "finish",
            &ticket.reference,
            "--outcome",
            "Fail",
            "--brief",
            "Wrong name",
        ],
    ] {
        let failure = in_chat(&args);
        assert_eq!(failure.status.code(), Some(1), "{args:?}");
        let error = String::from_utf8_lossy(&failure.stderr);
        assert!(
            error.contains("work finish") || error.contains("Passed"),
            "{error}"
        );
    }
    assert_eq!(
        workspace
            .show_ticket(&ticket.reference)
            .unwrap()
            .place
            .unwrap()
            .step
            .name,
        "Check the fix"
    );
    let finish = [
        "work",
        "finish",
        &ticket.reference,
        "--outcome",
        "pAsSeD",
        "--brief",
        "The cache checks passed.",
    ];
    if leave_and_return {
        workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    project_status: done.id.clone(),
                    ..Default::default()
                },
            )
            .unwrap();
        workspace
            .change_ticket(
                &ticket.reference,
                TicketPatch {
                    project_status: working_step,
                    ..Default::default()
                },
            )
            .unwrap();
        let late = in_chat(&finish);
        assert_eq!(late.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&late.stderr).contains("has moved on"));
        assert_eq!(
            workspace
                .show_ticket(&ticket.reference)
                .unwrap()
                .place
                .unwrap()
                .step
                .name,
            "Check the fix"
        );
        assert!(
            workspace
                .activities(&ticket.reference, 20, 0)
                .unwrap()
                .is_empty()
        );
        return;
    }
    if harness == "codex" {
        let started = in_chat(&[
            "work",
            "start",
            &ticket.reference,
            "--task",
            "Check the fix",
        ]);
        assert!(
            started.status.success(),
            "{}",
            String::from_utf8_lossy(&started.stderr)
        );
    }
    let event_head = workspace.workspace_event_head().unwrap();
    let first = in_chat(&finish);
    assert!(
        first.status.success(),
        "{harness}: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    let replay = in_chat(&finish);
    assert!(
        replay.status.success(),
        "{}",
        String::from_utf8_lossy(&replay.stderr)
    );
    assert_eq!(replay.stdout, first.stdout);
    // A retry after the ticket went to Trash returns the saved result.
    workspace
        .set_trashed(&ticket.reference, true, None)
        .unwrap();
    let after_trash = in_chat(&finish);
    assert!(
        after_trash.status.success(),
        "{}",
        String::from_utf8_lossy(&after_trash.stderr)
    );
    assert_eq!(after_trash.stdout, first.stdout);
    workspace
        .set_trashed(&ticket.reference, false, None)
        .unwrap();

    let receipt: Value = serde_json::from_slice(&first.stdout).unwrap();
    if harness == "codex" {
        assert_eq!(receipt["worker"]["native_id"], "worker");
        let attempts = workspace.ticket_work_attempts(&ticket.reference).unwrap();
        assert_eq!(attempts[0].state, ticketd_core::TicketWorkState::Finished);
        assert_eq!(
            attempts[0].result_activity_id.as_deref(),
            receipt["activity"]["id"].as_str()
        );
    } else {
        assert_eq!(receipt["worker"]["kind"], "main");
    }
    assert!(
        workspace
            .main_turn_has_ticket_work(&chat.id, "workflow-turn")
            .unwrap()
    );
    let duplicate = in_chat(&[
        "work",
        "finish",
        &ticket.reference,
        "--outcome",
        "Passed",
        "--brief",
        "A different report",
    ]);
    assert_eq!(duplicate.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("already gave"));
    let current = workspace.show_ticket(&ticket.reference).unwrap();
    assert_eq!(Some(current.place.unwrap().step.id), done.id);
    let activities = workspace.activities(&ticket.reference, 20, 0).unwrap();
    assert_eq!(
        activities
            .iter()
            .filter(|activity| activity.brief == "The cache checks passed.")
            .count(),
        1
    );
    let result = data(
        dir.path(),
        &[
            "activity",
            "show",
            &ticket.reference,
            receipt["activity"]["id"].as_str().unwrap(),
        ],
    );
    assert_eq!(result["brief"], "The cache checks passed.");
    assert_eq!(result["origin"]["agent_id"], agent.id);
    assert_eq!(result["origin"]["outcome"]["name"], "Passed");
    assert_eq!(result["origin"]["outcome"]["kind"], "outcome");
    let origin_id = result["origin"]["id"].as_str().unwrap();
    let portable = workspace
        .export_sync_record(ticketd_core::SyncKind::RecordOrigin, origin_id)
        .unwrap();
    assert_eq!(
        portable.fields.get("agent"),
        Some(&ticketd_core::SyncValue::Text(agent.id))
    );
    let events = workspace.workspace_events_after(event_head, 10).unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == ticketd_core::WorkspaceEventType::TicketStatusChanged)
            .count(),
        1
    );
    assert!(
        events
            .iter()
            .all(|event| event.actor == ticketd_core::WorkspaceActor::Person)
    );
}
