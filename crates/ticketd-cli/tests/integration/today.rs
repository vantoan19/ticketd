#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;

fn run(directory: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(args)
        .current_dir(directory)
        .env(
            "TICKETD_TEST_WORKSPACE",
            directory.join("workspace.sqlite3"),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn lists_a_previous_day_and_replays_a_write() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    let add = [
        "today",
        "add",
        "Order spare cables",
        "--day",
        "2025-11-03",
        "--note",
        "For the test bench",
        "--request-id",
        "cables-1",
    ];
    let original = run(path, &add);
    assert_eq!(run(path, &add), original);
    let later = run(path, &["today", "--day", "2025-11-04"]);
    assert_eq!(later, serde_json::json!([]));
    let earlier = run(path, &["today", "--day", "2025-11-03"]);
    let rows = earlier.as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["source"]["title"], "Order spare cables");
    assert_eq!(rows[0]["todo"]["note"], "For the test bench");
    assert_eq!(rows[0]["todo"]["origin"]["channel"], "command_line");
}

#[test]
fn suggestion_turn_cannot_use_other_cli_commands_or_an_old_claim() {
    use ticketd_core::{NewChat, Workspace, today::PlanningHelper};

    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let day = "2026-12-29".parse().unwrap();
    let mut workspace = Workspace::open(&database).unwrap();
    let chat = workspace
        .planning_chat(
            day,
            &PlanningHelper::App { id: "codex".into() },
            NewChat {
                title: Some("Plan for Tuesday".into()),
                harness: "codex".into(),
                execution_folder: dir.path().to_string_lossy().into_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    let claim = workspace.begin_planning_turn(&chat.id).unwrap();
    let run = |args: &[&str], claim: &str| {
        Command::new(env!("CARGO_BIN_EXE_ticketd"))
            .args(args)
            .current_dir(dir.path())
            .env("TICKETD_TEST_WORKSPACE", &database)
            .env(ticketd_core::CHAT_ID_VARIABLE, &chat.id)
            .env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, claim)
            .output()
            .unwrap()
    };
    for args in [
        ["today", "add", "Unauthorized"].as_slice(),
        ["today", "ready"].as_slice(),
        ["backup", "forbidden.sqlite3"].as_slice(),
        ["chat", "reply", "--help"].as_slice(),
    ] {
        let result = run(args, &claim);
        // Help may exit before dispatch. A command cannot escape the allowlist.
        assert!(!result.status.success() || args.contains(&"--help"));
    }
    // A claim without its Chat must not fall through to ordinary command dispatch.
    let unbound = Command::new(env!("CARGO_BIN_EXE_ticketd"))
        .args(["today", "add", "Unauthorized"])
        .current_dir(dir.path())
        .env("TICKETD_TEST_WORKSPACE", &database)
        .env_remove(ticketd_core::CHAT_ID_VARIABLE)
        .env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, &claim)
        .output()
        .unwrap();
    assert!(!unbound.status.success());
    let suggest = ["today", "suggest", "Order cable", "--why", "One broke"];
    assert!(!run(&suggest, "today-suggest:forged").status.success());
    assert!(run(&suggest, &claim).status.success());
    assert!(
        run(&["today", "ask", "How many cables?"], &claim)
            .status
            .success()
    );
    assert!(workspace.day_suggestions(day).unwrap().is_empty());
    workspace.finish_planning_turn(&claim, "finished").unwrap();
    assert_eq!(workspace.day_suggestions(day).unwrap().len(), 1);
    assert!(!run(&suggest, &claim).status.success());
}

#[test]
fn planning_messages_authorize_only_the_named_start_and_never_a_permission() {
    use ticketd_core::{
        ChatInteractionKind, ChatObservation, ChatOwner, NewChat, Workspace,
        today::{PlanningAction, PlanningHelper},
    };

    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("workspace.sqlite3");
    let workspace = &mut Workspace::open(&database).unwrap();
    let day = workspace.today_planning_day().unwrap();
    let new = |title: &str| NewChat {
        title: Some(title.into()),
        harness: "codex".into(),
        execution_folder: dir.path().to_string_lossy().into_owned(),
        folder_managed: false,
        links: Vec::new(),
    };
    let planner = workspace
        .planning_chat(
            day,
            &PlanningHelper::App { id: "codex".into() },
            new("Plan for today"),
        )
        .unwrap();
    let worker = workspace.create_chat(None, new("Cabinet maker")).unwrap();
    workspace
        .record_chat_observations(
            &worker.id,
            vec![
                ChatObservation::InteractionRequested {
                    interaction_id: "permission".into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::Approval,
                    native_request_id: None,
                    prompt: "May I overwrite it?".into(),
                    reason: None,
                    tool_id: None,
                },
                ChatObservation::InteractionRequested {
                    interaction_id: "question".into(),
                    turn_id: None,
                    owner: ChatOwner::Main,
                    kind: ChatInteractionKind::Question,
                    native_request_id: None,
                    prompt: "Which finish?".into(),
                    reason: None,
                    tool_id: None,
                },
            ],
        )
        .unwrap();
    let run = |args: &[&str], chat: &str, claim: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ticketd"));
        command
            .args(args)
            .env("TICKETD_TEST_WORKSPACE", &database)
            .env(ticketd_core::CHAT_ID_VARIABLE, chat)
            .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE);
        if let Some(claim) = claim {
            command.env(ticketd_core::AUTOMATION_RUN_ID_VARIABLE, claim);
        }
        command.output().unwrap()
    };
    let claim = workspace
        .begin_planning_message(&planner.id, "Plan my day", true)
        .unwrap();
    let add = run(&["today", "add", "Order paper"], &planner.id, Some(&claim));
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let added: serde_json::Value = serde_json::from_slice(&add.stdout).unwrap();
    let row = added["todo"]["id"].as_str().unwrap();
    assert_eq!(
        workspace
            .today_changes_for_turn(&planner.id, &claim)
            .unwrap()
            .len(),
        1
    );
    assert!(
        run(
            &["today", "ask", "How much time?", "--answer", "Two hours"],
            &planner.id,
            Some(&claim)
        )
        .status
        .success()
    );
    assert!(
        run(
            &["today", "next", "Move the paper order to Monday"],
            &planner.id,
            Some(&claim)
        )
        .status
        .success()
    );
    assert!(
        !run(&["today", "add", "Forged"], &worker.id, Some(&claim))
            .status
            .success()
    );
    assert!(
        !run(&["create", "Unrequested ticket"], &planner.id, Some(&claim))
            .status
            .success()
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();
    let result = workspace
        .planning_conversation(&workspace.latest_planning_turn(day).unwrap().unwrap())
        .unwrap();
    assert_eq!(result.options, ["Two hours"]);
    assert_eq!(
        result.next_step.as_deref(),
        Some("Move the paper order to Monday")
    );
    assert_eq!(result.changes, ["Added Order paper"]);

    let claim = workspace
        .begin_planning_message(
            &planner.id,
            "Create a ticket called Printer maintenance",
            true,
        )
        .unwrap();
    assert!(
        !run(
            &["create", "Printer maintenance", "--field", "Priority=2"],
            &planner.id,
            Some(&claim),
        )
        .status
        .success()
    );
    let created = run(
        &["create", "Printer maintenance"],
        &planner.id,
        Some(&claim),
    );
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    let ticket: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    let reference = ticket["reference"].as_str().unwrap();
    let retry = run(
        &["create", "Printer maintenance"],
        &planner.id,
        Some(&claim),
    );
    assert!(retry.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&retry.stdout).unwrap(),
        ticket,
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();
    let turn = workspace.latest_planning_turn(day).unwrap().unwrap();
    let conversation = workspace.planning_conversation(&turn).unwrap();
    assert_eq!(
        conversation.actions,
        [format!(
            "Created {} · Printer maintenance",
            ticket["reference"].as_str().unwrap()
        )]
    );
    assert!(!conversation.can_undo);

    let claim = workspace
        .begin_planning_message(&planner.id, &format!("Change {reference}"), true)
        .unwrap();
    assert!(
        !run(
            &["change", reference, "--status", "Done"],
            &planner.id,
            Some(&claim)
        )
        .status
        .success()
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();

    let claim = workspace
        .begin_planning_message(
            &planner.id,
            &format!("Change {reference} title to Service the printer"),
            true,
        )
        .unwrap();
    for args in [
        vec!["change", reference, "--title", "Other title"],
        vec![
            "change",
            reference,
            "--title",
            "Service the printer",
            "--status",
            "Done",
        ],
        vec![
            "change",
            reference,
            "--title",
            "Service the printer",
            "--body",
            "extra",
        ],
    ] {
        assert!(
            !run(&args, &planner.id, Some(&claim)).status.success(),
            "{args:?}"
        );
    }
    assert_eq!(
        workspace.show_ticket(reference).unwrap().title,
        "Printer maintenance"
    );
    let renamed = run(
        &["change", reference, "--title", "Service the printer"],
        &planner.id,
        Some(&claim),
    );
    assert!(
        renamed.status.success(),
        "{}",
        String::from_utf8_lossy(&renamed.stderr)
    );
    assert_eq!(
        workspace.show_ticket(reference).unwrap().title,
        "Service the printer"
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();

    let give = ["today", "give", row, "--to", "codex"];
    let outside = run(&give, &worker.id, None);
    assert!(
        outside.status.success(),
        "{}",
        String::from_utf8_lossy(&outside.stderr)
    );
    let suggested = workspace.day_suggestions(day).unwrap().remove(0);
    assert_eq!(suggested.row.as_deref(), Some(row));
    let suggestion_id = suggested.id.parse().unwrap();
    let shown = workspace.today_todo_for_start(row).unwrap();
    let check = |app: &str| {
        workspace.check_today_start(
            suggestion_id,
            row,
            &PlanningHelper::App { id: app.into() },
            Some(&shown.revision),
            None,
            None,
        )
    };
    check("codex").unwrap();
    assert!(check("claude-code").is_err());
    let edited = run(
        &["today", "change", row, "--note", "New details"],
        &worker.id,
        None,
    );
    assert!(
        edited.status.success(),
        "{}",
        String::from_utf8_lossy(&edited.stderr)
    );
    assert!(workspace.day_suggestions(day).unwrap().is_empty());
    assert!(check("codex").is_err());

    assert!(
        !run(&["today", "answer", "question", "Oak"], &worker.id, None)
            .status
            .success()
    );

    let claim = workspace
        .begin_planning_message(&planner.id, "Please give Order paper to Codex", true)
        .unwrap();
    assert!(run(&give, &planner.id, Some(&claim)).status.success());
    assert!(run(&give, &planner.id, Some(&claim)).status.success());
    assert!(matches!(
        workspace.take_planning_action(&planner.id, &claim).unwrap(),
        Some((_, PlanningAction::Give { .. }))
    ));
    assert!(
        workspace
            .take_planning_action(&planner.id, &claim)
            .unwrap()
            .is_none()
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();

    let claim = workspace
        .begin_planning_message(&planner.id, "Answer Cabinet maker: Oak", true)
        .unwrap();
    for request in ["permission", "missing"] {
        assert!(
            !run(
                &["today", "answer", request, "Oak"],
                &planner.id,
                Some(&claim)
            )
            .status
            .success()
        );
    }
    assert!(
        !run(
            &["today", "answer", "question", "Walnut"],
            &planner.id,
            Some(&claim)
        )
        .status
        .success()
    );
    assert!(
        run(
            &["today", "answer", "question", "Oak"],
            &planner.id,
            Some(&claim)
        )
        .status
        .success()
    );
    assert!(
        matches!(workspace.take_planning_action(&planner.id, &claim).unwrap(), Some((_, PlanningAction::Answer { text, .. })) if text == "Oak")
    );
    workspace.finish_planning_turn(&claim, "finished").unwrap();
    assert!(
        !run(
            &["today", "answer", "question", "Oak"],
            &planner.id,
            Some(&claim)
        )
        .status
        .success()
    );
}
