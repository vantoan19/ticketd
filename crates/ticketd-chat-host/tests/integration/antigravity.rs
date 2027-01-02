//! The real Antigravity registration and Chat host against a synthetic agy on PATH.
#![allow(clippy::unwrap_used, clippy::panic)] // test setup and assertions

use std::{
    collections::HashSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use ticketd_chat_host::{
    ApprovalDecision, ChatHost, ChatProblem, ChatView, HostResources, InteractionAnswer,
    InteractionKind, ProblemKind, SendMode, SettingChangeState, SettingKey, StartSettings,
    registration,
};
use ticketd_core::{
    Chat, ChatItem, ChatOwner, ChatRole, ChatSubAgentState, ChatTurnState, NewChat, Workspace,
    WorkspaceSession,
};

const HARNESS: &str = "antigravity";
const FIXTURE_DIR: &str = "TICKETD_TEST_AGY_PERMISSION_FIXTURE";

fn chat_at(workspace: &Path, folder: &Path) -> Chat {
    fs::create_dir(folder).unwrap();
    Workspace::open(workspace.join("workspace.sqlite3"))
        .unwrap()
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: HARNESS.to_owned(),
                execution_folder: folder.to_str().unwrap().to_owned(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap()
}

fn host_at(workspace: &Path) -> ChatHost {
    ticketd_chat_host::test_hooks::raise_input_checkout_timeout();
    let path = workspace.join("workspace.sqlite3");
    let adapter = (registration(HARNESS).unwrap().make_adapter)(&HostResources {
        executable_directory: None,
        locator: None,
    })
    .unwrap();
    ChatHost::new(
        Arc::new(move || WorkspaceSession::for_file(&path)?.workspace()),
        vec![adapter],
    )
    .unwrap()
}

async fn wait_for(host: &ChatHost, chat: &Chat, matches: impl Fn(&ChatView) -> bool) -> ChatView {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (view, mut updates) = host.attach(&chat.id).await.unwrap();
            if matches(&view) {
                return view;
            }
            updates.next().await.unwrap();
        }
    })
    .await
    .unwrap()
}

async fn wait_for_turn(host: &ChatHost, chat: &Chat, completed: usize) -> ChatView {
    let view = wait_for(host, chat, |view| {
        view.live.problem.is_some()
            || view
                .snapshot
                .items
                .iter()
                .filter(|item| {
                    matches!(item, ChatItem::Turn(turn) if turn.state == ChatTurnState::Completed)
                })
                .count()
                == completed
    })
    .await;
    assert_eq!(view.live.problem, None);
    view
}

fn assert_permission(view: &ChatView, permission: &str) {
    let settings = view.live.settings.as_ref().unwrap();
    let shown = settings.reported.permission.as_ref().unwrap();
    assert_eq!(shown.current.as_deref(), Some(permission));
}

async fn reopens_with_permission(workspace: &Path, permission: &str) {
    let folder = workspace.join(permission);
    let chat = chat_at(workspace, &folder);
    let host = host_at(workspace);
    host.start_with(
        &chat.id,
        StartSettings {
            permission: Some(permission.to_owned()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    host.send(&chat.id, None, "First prompt", SendMode::Auto)
        .await
        .unwrap();
    let first = wait_for_turn(&host, &chat, 1).await;
    assert_permission(&first, permission);
    assert_eq!(
        first.snapshot.chat.effective_settings.as_deref(),
        Some(format!(r#"{{"permission":"{permission}"}}"#).as_str()),
        "the first confirmed permission is saved with the Chat"
    );
    assert!(host.quit().await.is_empty());
    drop(host);

    let restarted = host_at(workspace);
    let (idle, _) = restarted.attach(&chat.id).await.unwrap();
    assert_permission(&idle, permission);
    restarted
        .send(&chat.id, None, "Second prompt", SendMode::Auto)
        .await
        .unwrap();
    assert_permission(&wait_for_turn(&restarted, &chat, 2).await, permission);
    assert!(restarted.quit().await.is_empty());

    let calls = fs::read_to_string(folder.join("agy.calls")).unwrap();
    let launch = if permission == "full-access" {
        "launch acp --dangerously-skip-permissions --add-dir $TICKETD_SCRATCHPAD"
    } else {
        "launch acp --add-dir $TICKETD_SCRATCHPAD"
    };
    let mut expected = Vec::new();
    for open in ["new", "resume fixture-session"] {
        expected.extend([launch, open]);
        if permission == "accept-edits" {
            expected.push("configure accept-edits");
        }
        expected.push("prompt");
    }
    assert_eq!(calls.lines().collect::<Vec<_>>(), expected);
}

async fn refused_startup_keeps_the_unconfigured_chat(workspace: &Path) {
    let folder = workspace.join("refused");
    let chat = chat_at(workspace, &folder);
    let host = host_at(workspace);
    host.start_with(
        &chat.id,
        StartSettings {
            permission: Some("accept-edits".to_owned()),
            effort: Some("high".to_owned()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    host.send(&chat.id, None, "Held prompt", SendMode::Auto)
        .await
        .unwrap();
    let failed = wait_for(&host, &chat, |view| view.live.problem.is_some()).await;
    assert!(matches!(
        failed.live.problem,
        Some(ChatProblem::OpenFailed { problem, .. })
            if problem.kind == ProblemKind::PermissionUnavailable
    ));
    assert!(!failed.live.running);
    assert_eq!(failed.snapshot.chat.effective_settings, None);
    assert!(host.quit().await.is_empty());
    let calls = fs::read_to_string(folder.join("agy.calls")).unwrap();
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [
            "launch acp --add-dir $TICKETD_SCRATCHPAD",
            "new",
            "configure accept-edits",
            "configure high"
        ]
    );
}

#[tokio::test]
async fn initial_permission_survives_host_restart_once_confirmed() {
    let Some(path) = std::env::var_os(FIXTURE_DIR) else {
        run_with_fixture("initial_permission_survives_host_restart_once_confirmed");
        return;
    };
    let workspace = Path::new(&path);
    for permission in ["full-access", "accept-edits", "own"] {
        reopens_with_permission(workspace, permission).await;
    }
    refused_startup_keeps_the_unconfigured_chat(workspace).await;
}

#[tokio::test]
async fn permission_restart_retains_effort_when_the_held_model_offers_it() {
    let Some(path) = std::env::var_os(FIXTURE_DIR) else {
        run_with_fixture("permission_restart_retains_effort_when_the_held_model_offers_it");
        return;
    };
    let workspace = Path::new(&path);
    for (model, effort) in [("quick", "minimal"), ("balanced", "high")] {
        let (host, chat, folder) = restart_with_held_model(workspace, model, None).await;
        let resumed = wait_for_turn(&host, &chat, 2).await;
        assert_permission(&resumed, "full-access");
        assert_eq!(
            resumed.snapshot.chat.effective_settings.as_deref(),
            Some(r#"{"permission":"full-access"}"#)
        );
        let settings = &resumed.live.settings.as_ref().unwrap().reported;
        assert_eq!(
            settings.model.as_ref().unwrap().current.as_deref(),
            Some(model)
        );
        assert_eq!(
            settings.effort.as_ref().unwrap().current.as_deref(),
            Some(effort)
        );
        assert_eq!(
            resumed.snapshot.chat.native_session_id.as_deref(),
            Some("fixture-session")
        );
        assert!(host.quit().await.is_empty());
        let calls = fs::read_to_string(folder.join("agy.calls")).unwrap();
        let mut expected = restart_calls(model);
        if model == "balanced" {
            expected.push("configure high".to_owned());
        }
        expected.push(format!("prompt {model} {effort}"));
        assert_eq!(calls.lines().collect::<Vec<_>>(), expected);
    }
}

#[tokio::test]
async fn permission_restart_refuses_an_unsupported_explicit_effort_before_the_queued_prompt() {
    let Some(path) = std::env::var_os(FIXTURE_DIR) else {
        run_with_fixture(
            "permission_restart_refuses_an_unsupported_explicit_effort_before_the_queued_prompt",
        );
        return;
    };
    let (host, chat, folder) =
        restart_with_held_model(Path::new(&path), "quick", Some("low")).await;
    let failed = wait_for(&host, &chat, |view| {
        view.live.problem.is_some() && !view.live.saving
    })
    .await;
    assert!(matches!(
        failed.live.problem,
        Some(ChatProblem::OpenFailed { problem, native_resume: true })
            if problem.kind == ProblemKind::Other
    ));
    let (saved, _) = host.attach(&chat.id).await.unwrap();
    assert!(saved.snapshot.chat.queue_paused);
    assert!(host.quit().await.is_empty());
    let calls = fs::read_to_string(folder.join("agy.calls")).unwrap();
    assert_eq!(calls.lines().collect::<Vec<_>>(), restart_calls("quick"));
}

async fn restart_with_held_model(
    workspace: &Path,
    model: &str,
    effort: Option<&str>,
) -> (ChatHost, Chat, PathBuf) {
    let folder = workspace.join(format!("held-{model}"));
    let chat = chat_at(workspace, &folder);
    let host = host_at(workspace);
    host.start_with(
        &chat.id,
        StartSettings {
            effort: Some("high".to_owned()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    host.send(&chat.id, None, "First prompt", SendMode::Auto)
        .await
        .unwrap();
    let first = wait_for(&host, &chat, |view| {
        view.live.problem.is_some()
            || view.snapshot.items.iter().any(
                |item| matches!(item, ChatItem::Turn(turn) if turn.state == ChatTurnState::Active),
            )
    })
    .await;
    assert_eq!(first.live.problem, None);
    for (setting, value) in [
        (SettingKey::Permission, Some("full-access")),
        (SettingKey::Model, Some(model)),
        (SettingKey::Effort, effort),
    ] {
        let Some(value) = value else { continue };
        assert_eq!(
            host.change_setting(&chat.id, setting, value).await.unwrap(),
            SettingChangeState::Held
        );
    }
    host.send(&chat.id, None, "Queued prompt", SendMode::Queue)
        .await
        .unwrap();
    fs::write(folder.join("agy.release"), "").unwrap();
    (host, chat, folder)
}

fn restart_calls(model: &str) -> Vec<String> {
    vec![
        "launch acp --add-dir $TICKETD_SCRATCHPAD".to_owned(),
        "new".to_owned(),
        "configure high".to_owned(),
        "prompt initial high".to_owned(),
        "launch acp --dangerously-skip-permissions --add-dir $TICKETD_SCRATCHPAD".to_owned(),
        "resume fixture-session".to_owned(),
        format!("configure {model}"),
    ]
}

fn run_with_fixture(test: &str) {
    let dir = tempfile::tempdir().unwrap();
    let agy = dir.path().join("agy");
    fs::write(
        &agy,
        include_str!("../fixtures/antigravity/permission-restart.sh"),
    )
    .unwrap();
    fs::set_permissions(&agy, fs::Permissions::from_mode(0o700)).unwrap();
    // A child runs the actual registration without changing other tests' PATH.
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("antigravity::{test}")])
        .env(FIXTURE_DIR, dir.path())
        .env("PATH", dir.path())
        .env("SHELL", "/usr/bin/false")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

async fn try_wait_for_live(
    host: &ChatHost,
    chat: &Chat,
    limit: Duration,
    matches: impl Fn(&ChatView) -> bool,
) -> Result<ChatView, String> {
    tokio::time::timeout(limit, async {
        loop {
            let (view, mut updates) = host.attach(&chat.id).await.unwrap();
            if matches(&view) {
                return view;
            }
            updates.next().await.unwrap();
        }
    })
    .await
    .map_err(|_| format!("timed out after {limit:?} waiting on chat {}", chat.id))
}

async fn try_wait_for_completed_turns(
    host: &ChatHost,
    chat: &Chat,
    completed: usize,
    limit: Duration,
) -> Result<ChatView, String> {
    try_wait_for_live(host, chat, limit, |view| {
        view.live.problem.is_some()
            || view
                .snapshot
                .items
                .iter()
                .filter(|item| {
                    matches!(item, ChatItem::Turn(turn) if turn.state == ChatTurnState::Completed)
                })
                .count()
                >= completed
    })
    .await
}

async fn try_drive_turn_with_auto_approve(
    host: &ChatHost,
    chat: &Chat,
    target_completed_turns: usize,
    limit: Duration,
) -> (Result<ChatView, String>, usize) {
    let mut answered = HashSet::new();
    let mut approved_count = 0usize;
    let res = tokio::time::timeout(limit, async {
        loop {
            let (view, mut updates) = host.attach(&chat.id).await.unwrap();
            let mut responded_now = false;
            for interaction in &view.live.interactions {
                if !answered.insert(interaction.interaction_id.clone()) {
                    continue;
                }
                let answer = match &interaction.kind {
                    InteractionKind::Approval { decisions, .. } => {
                        let decision = if decisions.contains(&ApprovalDecision::Allow) {
                            ApprovalDecision::Allow
                        } else {
                            *decisions.first().unwrap()
                        };
                        InteractionAnswer::Approval(decision)
                    }
                    InteractionKind::NativeApproval { options, .. } => {
                        let option_id = options
                            .iter()
                            .find(|option| {
                                let lower_id = option.id.to_ascii_lowercase();
                                let lower_label = option.label.to_ascii_lowercase();
                                lower_id.contains("allow")
                                    || lower_id.contains("once")
                                    || lower_label.contains("allow")
                                    || lower_label.contains("once")
                            })
                            .or_else(|| options.first())
                            .map(|option| option.id.clone())
                            .unwrap();
                        InteractionAnswer::NativeApproval(option_id)
                    }
                    InteractionKind::Question { questions } => {
                        panic!("unexpected question interaction in live agy test: {questions:?}");
                    }
                };
                host.respond(&chat.id, &interaction.interaction_id, answer)
                    .await
                    .unwrap();
                approved_count += 1;
                responded_now = true;
            }
            let done_turns = view
                .snapshot
                .items
                .iter()
                .filter(|item| {
                    matches!(item, ChatItem::Turn(turn) if turn.state == ChatTurnState::Completed)
                })
                .count();
            if view.live.problem.is_some() || done_turns >= target_completed_turns {
                return view;
            }
            if !responded_now {
                updates.next().await.unwrap();
            }
        }
    })
    .await
    .map_err(|_| format!("timed out after {limit:?} driving turns for {}", chat.id));
    (res, approved_count)
}

fn dump_live_view(label: &str, view: &ChatView) {
    eprintln!(
        "[{label}] problem={:?} running={} live_sub_agents={} total_sub_agents={}",
        view.live.problem,
        view.live.running,
        view.live.sub_agents,
        view.snapshot.sub_agents.len()
    );
    for sub in &view.snapshot.sub_agents {
        let runs: Vec<String> = sub
            .runs
            .iter()
            .map(|r| format!("run#{}:{:?}(tool={:?})", r.run, r.state, r.tool_id))
            .collect();
        eprintln!(
            "  sub_agent={} parent={:?} tool_id={:?} bg={} desc={:?} type={:?} model={:?} prompt={:?} runs=[{}]",
            sub.native_id,
            sub.parent,
            sub.tool_id,
            sub.background,
            sub.said("description"),
            sub.said("subagent_type"),
            sub.said("model"),
            sub.said("prompt"),
            runs.join(", "),
        );
    }
    for item in &view.snapshot.items {
        match item {
            ChatItem::Tool(tool) => {
                if let ChatOwner::SubAgent { native_id } = &tool.owner {
                    eprintln!(
                        "  child_tool sub={} id={} name={} state={:?} input={:?}",
                        native_id, tool.id, tool.name, tool.state, tool.input
                    );
                }
            }
            ChatItem::Message(msg) => match &msg.owner {
                ChatOwner::SubAgent { native_id } => {
                    eprintln!(
                        "  child_msg sub={} role={:?} complete={} text={:?}",
                        native_id, msg.role, msg.complete, msg.text
                    );
                }
                ChatOwner::Main if msg.role == ChatRole::Assistant => {
                    eprintln!("  main_msg complete={} text={:?}", msg.complete, msg.text);
                }
                ChatOwner::Main => {}
            },
            _ => {}
        }
    }
}

fn owned_item_count(view: &ChatView, child_native_id: &str) -> usize {
    view.snapshot
        .items
        .iter()
        .filter(|item| match item {
            ChatItem::Tool(tool) => {
                matches!(&tool.owner, ChatOwner::SubAgent { native_id } if native_id == child_native_id)
            }
            ChatItem::Message(msg) => {
                matches!(&msg.owner, ChatOwner::SubAgent { native_id } if native_id == child_native_id)
            }
            _ => false,
        })
        .count()
}

#[tokio::test]
#[ignore = "contacts live installed agy CLI in a disposable workspace; run explicitly with --ignored"]
async fn live_agy_subagents_and_swarm_work_end_to_end() {
    let temp = tempfile::tempdir().unwrap();
    let live_timeout = Duration::from_secs(180);

    // Scenario 1: full-access sub-agent + send_message wakeup
    {
        let ws = temp.path().join("ws-full");
        fs::create_dir(&ws).unwrap();
        let folder = temp.path().join("folder-full");
        let chat = chat_at(&ws, &folder);
        fs::write(folder.join("alpha.txt"), "sentinel-alpha-42\n").unwrap();
        let host = host_at(&ws);
        host.start_with(
            &chat.id,
            StartSettings {
                permission: Some("full-access".to_owned()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        host.send(
            &chat.id,
            None,
            "Use invoke_subagent with TypeName \"research\" and Role \"Alpha Reader\" to read alpha.txt and return its exact contents (sentinel-alpha-42). In your final reply, include both the sub-agent's conversationId and the file contents.",
            SendMode::Auto,
        )
        .await
        .unwrap();
        let res1 = try_wait_for_completed_turns(&host, &chat, 1, live_timeout).await;
        let res2 = match &res1 {
            Ok(view1) if view1.live.problem.is_none() => {
                dump_live_view("scenario-1-turn-1", view1);
                if let Some(first_child) = view1.snapshot.sub_agents.first() {
                    let target_id = first_child.native_id.clone();
                    host.send(
                        &chat.id,
                        None,
                        &format!(
                            "Do NOT call invoke_subagent again. Call send_message targeting conversationId {target_id} and ask it to reply with the exact token sentinel-wakeup-99. Report its reply."
                        ),
                        SendMode::Auto,
                    )
                    .await
                    .unwrap();
                    let turn2 = try_wait_for_completed_turns(&host, &chat, 2, live_timeout).await;
                    if let Ok(view2) = &turn2 {
                        dump_live_view("scenario-1-turn-2", view2);
                    }
                    Some(turn2)
                } else {
                    None
                }
            }
            Ok(view1) => {
                dump_live_view("scenario-1-turn-1-problem", view1);
                None
            }
            Err(_) => None,
        };
        assert!(host.quit().await.is_empty());

        let view1 = res1.unwrap();
        assert_eq!(view1.live.problem, None);
        assert!(
            !view1.snapshot.sub_agents.is_empty(),
            "expected full-access turn 1 to record at least one sub-agent"
        );
        let child = view1
            .snapshot
            .sub_agents
            .iter()
            .find(|sub| {
                sub.latest().is_some_and(|r| r.state == ChatSubAgentState::Completed)
                    && (sub.said("description").is_some() || sub.said("prompt").is_some())
                    && owned_item_count(&view1, &sub.native_id) > 0
            })
            .unwrap_or_else(|| {
                panic!(
                    "expected a completed sub-agent with metadata and owned items in scenario 1; got {:?}",
                    view1.snapshot.sub_agents
                )
            });
        let child_id = child.native_id.clone();
        if let Some(turn2) = res2 {
            let view2 = turn2.unwrap();
            assert_eq!(view2.live.problem, None);
            let runs = view2
                .snapshot
                .sub_agents
                .iter()
                .find(|s| s.native_id == child_id)
                .map(|s| s.runs.len())
                .unwrap_or(0);
            eprintln!("[scenario-1-turn-2] target child {child_id} runs.len()={runs}");
        }
    }

    // Scenario 2: own (Ask for approval) permissioned child tool deduplication
    {
        let ws = temp.path().join("ws-own");
        fs::create_dir(&ws).unwrap();
        let folder = temp.path().join("folder-own");
        let chat = chat_at(&ws, &folder);
        let host = host_at(&ws);
        host.start_with(
            &chat.id,
            StartSettings {
                permission: Some("own".to_owned()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        host.send(
            &chat.id,
            None,
            "Call invoke_subagent with TypeName \"self\" and Role \"Command Runner\". Instruct the sub-agent to execute the exact shell command `echo agy-dedup-sentinel` via run_command (do not use another command) and return its output.",
            SendMode::Auto,
        )
        .await
        .unwrap();
        let (res, approved_count) =
            try_drive_turn_with_auto_approve(&host, &chat, 1, live_timeout).await;
        assert!(host.quit().await.is_empty());

        let view = res.unwrap();
        eprintln!("[scenario-2-own] approved_count={approved_count}");
        dump_live_view("scenario-2-own", &view);
        assert_eq!(view.live.problem, None);
        assert!(
            !view.snapshot.sub_agents.is_empty(),
            "expected at least one sub-agent in own permission scenario"
        );
        let mut saw_sentinel_tool = false;
        for sub in &view.snapshot.sub_agents {
            let matching_tools = view
                .snapshot
                .items
                .iter()
                .filter(|item| {
                    matches!(
                        item,
                        ChatItem::Tool(tool)
                            if matches!(&tool.owner, ChatOwner::SubAgent { native_id } if native_id == &sub.native_id)
                                && tool.input.contains("agy-dedup-sentinel")
                    )
                })
                .count();
            assert!(
                matching_tools <= 1,
                "duplicate child command step for {}: {matching_tools}",
                sub.native_id
            );
            if matching_tools == 1 {
                saw_sentinel_tool = true;
            }
        }
        assert!(
            saw_sentinel_tool,
            "expected one deduplicated child command step containing agy-dedup-sentinel"
        );
    }

    // Scenario 3a: Parallel sub-agents in one turn
    {
        let ws = temp.path().join("ws-parallel");
        fs::create_dir(&ws).unwrap();
        let folder = temp.path().join("folder-parallel");
        let chat = chat_at(&ws, &folder);
        fs::write(folder.join("a.txt"), "file-a-11\n").unwrap();
        fs::write(folder.join("b.txt"), "file-b-22\n").unwrap();
        let host = host_at(&ws);
        host.start_with(
            &chat.id,
            StartSettings {
                permission: Some("full-access".to_owned()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        host.send(
            &chat.id,
            None,
            "In this single turn, launch two research sub-agents in parallel (two invoke_subagent calls before waiting): Role \"Reader A\" to read a.txt and return file-a-11, and Role \"Reader B\" to read b.txt and return file-b-22. Report both results.",
            SendMode::Auto,
        )
        .await
        .unwrap();
        let res = try_wait_for_completed_turns(&host, &chat, 1, live_timeout).await;
        assert!(host.quit().await.is_empty());

        let view = res.unwrap();
        dump_live_view("scenario-3a-parallel", &view);
        assert_eq!(view.live.problem, None);
        let distinct_ids: HashSet<&str> = view
            .snapshot
            .sub_agents
            .iter()
            .filter(|sub| {
                sub.latest()
                    .is_some_and(|r| r.state == ChatSubAgentState::Completed)
            })
            .map(|sub| sub.native_id.as_str())
            .collect();
        assert!(
            distinct_ids.len() >= 2,
            "expected at least 2 distinct completed sub-agents in parallel scenario, got {:?}",
            view.snapshot.sub_agents
        );
    }

    // Scenario 3b: /swarm probe
    {
        let ws = temp.path().join("ws-swarm");
        fs::create_dir(&ws).unwrap();
        let folder = temp.path().join("folder-swarm");
        let chat = chat_at(&ws, &folder);
        fs::write(folder.join("a.txt"), "file-a-11\n").unwrap();
        let host = host_at(&ws);
        host.start_with(
            &chat.id,
            StartSettings {
                permission: Some("full-access".to_owned()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        host.send(
            &chat.id,
            None,
            "/swarm Spawn one helper named checker to read a.txt and report its content, then finish.",
            SendMode::Auto,
        )
        .await
        .unwrap();
        let mut res = try_wait_for_completed_turns(&host, &chat, 1, live_timeout).await;
        if let Ok(view) = &res
            && view.live.problem.is_none()
            && !view.snapshot.sub_agents.iter().any(|sub| {
                sub.background
                    && sub.said("description").as_deref() == Some("checker")
                    && sub.said("subagent_type").as_deref() == Some("swarm")
                    && sub
                        .latest()
                        .is_some_and(|r| r.state == ChatSubAgentState::Completed)
            })
            && let Ok(settled) = try_wait_for_live(&host, &chat, Duration::from_secs(30), |v| {
                v.live.problem.is_some()
                    || v.snapshot.sub_agents.iter().any(|sub| {
                        sub.background
                            && sub.said("description").as_deref() == Some("checker")
                            && sub.said("subagent_type").as_deref() == Some("swarm")
                            && sub
                                .latest()
                                .is_some_and(|r| r.state == ChatSubAgentState::Completed)
                    })
            })
            .await
        {
            res = Ok(settled);
        }
        assert!(host.quit().await.is_empty());

        let view = res.unwrap();
        dump_live_view("scenario-3b-swarm", &view);
        assert_eq!(view.live.problem, None);
        let checker = view
            .snapshot
            .sub_agents
            .iter()
            .find(|sub| sub.said("description").as_deref() == Some("checker"))
            .unwrap_or_else(|| {
                panic!(
                    "expected swarm member `checker` in scenario 3b; got {:?}",
                    view.snapshot.sub_agents
                )
            });
        assert!(
            checker.background,
            "expected swarm member `checker` to have background=true: {checker:?}"
        );
        assert_eq!(checker.said("subagent_type").as_deref(), Some("swarm"));
    }
}
