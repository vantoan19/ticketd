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
    let block = context::for_chat(&workspace, &chat.id, &cli()).unwrap();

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
        "Use the workflow guide sent with the Chat",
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
    let block = context::for_chat(&workspace, &chat.id, &cli()).unwrap();
    let commands = offered_commands(&block);
    assert_eq!(
        commands,
        [vec!["instructions".to_owned(), "updates".to_owned()]]
    );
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
