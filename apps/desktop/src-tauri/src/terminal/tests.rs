#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ticketd_core::app_channel::{
    AppCommand, AppReply, AppRequest, CallerClaims, SESSION_VARIABLE, SessionSecret, call_endpoint,
};
use ticketd_core::terminal_ipc::{
    TerminalEndpointMetadata, TerminalIpcAction, endpoint_path_for_workspace,
    read_endpoint_metadata,
};
use ticketd_core::{
    CHAT_ID_VARIABLE, ChatLink, ChatLinkKind, ManagedWorktree, NewChat, NewManagedWorktree,
    Workspace, WorktreeRemovalOutcome,
};
use tokio::sync::mpsc;

use super::registry::{
    MainObjectOwner, TerminalFolderSource, TerminalRegistry, TerminalStatus, TerminalStreamEvent,
    canonicalize_best_effort, resolve_terminal_folder,
};
use super::settings::{TerminalSettings, load_from_path, normalize_default_folder, save_to_path};
use crate::app_channel::AppChannelServer;

fn git_repo(path: &std::path::Path) {
    fs::create_dir_all(path).unwrap();
    let run = |args: &[&str]| {
        let status = Command::new("git")
            .current_dir(path)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);
    fs::write(path.join("README.md"), "hello\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "init"]);
}

#[test]
fn settings_save_reload_and_validate_default_folder() {
    let dir = tempfile::tempdir().unwrap();
    let prefs_file = dir.path().join("nested").join("terminal.json");
    assert_eq!(load_from_path(&prefs_file), TerminalSettings::default());

    let folder = dir.path().join("workspace-folder");
    fs::create_dir_all(&folder).unwrap();
    let normalized = normalize_default_folder(Some(format!("  {}  ", folder.display()))).unwrap();
    let expected = canonicalize_best_effort(&folder);
    assert_eq!(normalized.as_deref(), expected.to_str());

    let custom = TerminalSettings {
        default_folder: normalized,
    };
    save_to_path(&prefs_file, &custom).unwrap();
    assert_eq!(load_from_path(&prefs_file), custom);

    // Blank clears to None, missing folder fails validation, corrupt file falls back.
    assert_eq!(normalize_default_folder(Some("   ".into())).unwrap(), None);
    let missing = dir.path().join("does-not-exist");
    assert!(normalize_default_folder(Some(missing.display().to_string())).is_err());

    fs::write(&prefs_file, "{bad json").unwrap();
    assert_eq!(load_from_path(&prefs_file), TerminalSettings::default());
}

#[test]
fn resolves_folders_by_owner_override_default_and_home() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();

    let chat_folder = dir.path().join("chat-dir");
    let repo_a = dir.path().join("repo-a");
    let repo_b = dir.path().join("repo-b");
    let override_dir = dir.path().join("override-dir");
    let default_dir = dir.path().join("default-dir");
    let home_dir = dir.path().join("home-dir");
    for d in [&chat_folder, &override_dir, &default_dir, &home_dir] {
        fs::create_dir_all(d).unwrap();
    }
    git_repo(&repo_a);
    git_repo(&repo_b);

    let proj_a = workspace
        .create_project("Alpha", repo_a.to_str().unwrap())
        .unwrap();
    let proj_b = workspace
        .create_project("Beta", repo_b.to_str().unwrap())
        .unwrap();

    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Chat".into()),
                harness: "codex".into(),
                execution_folder: chat_folder.to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();

    // Ticket in Project Alpha
    let t_alpha = workspace
        .create_ticket_in_project("Alpha ticket", Some(&proj_a.id))
        .unwrap();
    // Ticket with no project
    let t_none = workspace.create_ticket("Unassigned").unwrap();

    // Plan with 2 Beta tickets and 1 Alpha ticket -> picks Beta!
    let plan = workspace.create_plan("Mixed Plan").unwrap();
    for i in 0..2 {
        workspace
            .create_ticket_in_context(&format!("Beta {i}"), Some(&proj_b.id), Some(&plan.id))
            .unwrap();
    }
    workspace
        .create_ticket_in_context("Alpha in plan", Some(&proj_a.id), Some(&plan.id))
        .unwrap();

    // 1. Chat resolves to Chat's execution folder.
    let resolved_chat = resolve_terminal_folder(
        &workspace,
        &MainObjectOwner::Chat {
            id: chat.id.clone(),
        },
        None,
        Some(default_dir.to_str().unwrap()),
        Some(home_dir.clone()),
    )
    .unwrap();
    assert_eq!(resolved_chat.source, TerminalFolderSource::Chat);
    assert_eq!(
        PathBuf::from(&resolved_chat.folder),
        canonicalize_best_effort(&chat_folder)
    );

    // 2. Ticket resolves to its Project checkout folder (also accepts reference or UUID).
    let resolved_ticket = resolve_terminal_folder(
        &workspace,
        &MainObjectOwner::Ticket {
            id: t_alpha.id.clone(),
        },
        None,
        Some(default_dir.to_str().unwrap()),
        Some(home_dir.clone()),
    )
    .unwrap();
    assert_eq!(resolved_ticket.source, TerminalFolderSource::TicketProject);
    assert_eq!(
        PathBuf::from(&resolved_ticket.folder),
        canonicalize_best_effort(&repo_a)
    );

    // 3. Plan resolves to the Project most of its tickets belong to.
    let resolved_plan = resolve_terminal_folder(
        &workspace,
        &MainObjectOwner::Plan {
            id: plan.id.clone(),
        },
        None,
        Some(default_dir.to_str().unwrap()),
        Some(home_dir.clone()),
    )
    .unwrap();
    assert_eq!(resolved_plan.source, TerminalFolderSource::PlanProject);
    assert_eq!(
        PathBuf::from(&resolved_plan.folder),
        canonicalize_best_effort(&repo_b)
    );

    // 4. Unassigned ticket falls back to default_setting, or home when default is unset/missing.
    let resolved_default = resolve_terminal_folder(
        &workspace,
        &MainObjectOwner::Ticket {
            id: t_none.id.clone(),
        },
        None,
        Some(default_dir.to_str().unwrap()),
        Some(home_dir.clone()),
    )
    .unwrap();
    assert_eq!(
        resolved_default.source,
        TerminalFolderSource::DefaultSetting
    );
    assert_eq!(
        PathBuf::from(&resolved_default.folder),
        canonicalize_best_effort(&default_dir)
    );

    let resolved_home = resolve_terminal_folder(
        &workspace,
        &MainObjectOwner::Ticket {
            id: t_none.id.clone(),
        },
        None,
        Some(dir.path().join("missing-default").to_str().unwrap()),
        Some(home_dir.clone()),
    )
    .unwrap();
    assert_eq!(resolved_home.source, TerminalFolderSource::Home);
    assert_eq!(
        PathBuf::from(&resolved_home.folder),
        canonicalize_best_effort(&home_dir)
    );

    // 5. Explicit override wins over owner and rejects nonexistent override.
    let resolved_override = resolve_terminal_folder(
        &workspace,
        &MainObjectOwner::Chat { id: chat.id },
        Some(override_dir.to_str().unwrap()),
        Some(default_dir.to_str().unwrap()),
        Some(home_dir.clone()),
    )
    .unwrap();
    assert_eq!(resolved_override.source, TerminalFolderSource::Override);
    assert_eq!(
        PathBuf::from(&resolved_override.folder),
        canonicalize_best_effort(&override_dir)
    );

    assert!(
        resolve_terminal_folder(
            &workspace,
            &MainObjectOwner::Ticket { id: t_none.id },
            Some(dir.path().join("missing-override").to_str().unwrap()),
            None,
            Some(home_dir),
        )
        .is_err()
    );
}

fn test_registry(db_path: PathBuf, default_folder: Option<PathBuf>) -> Arc<TerminalRegistry> {
    let session = Arc::new(crate::workspace_session::Session::new());
    let open = Arc::new(move || session.open(|| Workspace::open(&db_path)));
    let default = Arc::new(move || default_folder.clone());
    // An empty zsh config folder: a developer's prompt that sets the window title
    // would otherwise replace the titles these tests check.
    static EMPTY_ZDOTDIR: std::sync::LazyLock<tempfile::TempDir> =
        std::sync::LazyLock::new(|| tempfile::tempdir().unwrap());
    Arc::new(TerminalRegistry::new(open, default).with_shell_env(vec![
        (
            "ZDOTDIR".into(),
            EMPTY_ZDOTDIR.path().as_os_str().to_owned(),
        ),
        (SESSION_VARIABLE.into(), "injected-test-value".into()),
    ]))
}

fn channel_sink() -> (
    super::registry::TerminalEventSink,
    mpsc::UnboundedReceiver<TerminalStreamEvent>,
) {
    let (tx, rx) = mpsc::unbounded_channel();
    let sink = Arc::new(move |event| tx.send(event).is_ok());
    (sink, rx)
}

async fn wait_for_output_contains(
    rx: &mut mpsc::UnboundedReceiver<TerminalStreamEvent>,
    needle: &str,
    timeout: Duration,
) -> String {
    let started = Instant::now();
    let mut collected = String::new();
    while !collected.contains(needle) {
        let remaining = timeout.saturating_sub(started.elapsed());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for output {needle:?}; got {collected:?}"
        );
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(TerminalStreamEvent::Output { data_base64, .. })) => {
                use base64::Engine;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(&data_base64)
                    .unwrap();
                collected.push_str(&String::from_utf8_lossy(&bytes));
            }
            Ok(Some(_)) => {}
            Ok(None) => panic!("channel closed before {needle:?}; got {collected:?}"),
            Err(_) => panic!("timed out waiting for {needle:?}; got {collected:?}"),
        }
    }
    collected
}

#[cfg(unix)]
async fn wait_for_title(
    rx: &mut mpsc::UnboundedReceiver<TerminalStreamEvent>,
    expected: &str,
    timeout: Duration,
) {
    let started = Instant::now();
    loop {
        let remaining = timeout.saturating_sub(started.elapsed());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for title {expected:?}"
        );
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(TerminalStreamEvent::Title { title, .. })) if title == expected => return,
            Ok(Some(_)) => {}
            Ok(None) => panic!("channel closed before title {expected:?}"),
            Err(_) => panic!("timed out waiting for title {expected:?}"),
        }
    }
}

async fn wait_for_exit(
    rx: &mut mpsc::UnboundedReceiver<TerminalStreamEvent>,
    timeout: Duration,
) -> u32 {
    let started = Instant::now();
    loop {
        let remaining = timeout.saturating_sub(started.elapsed());
        assert!(!remaining.is_zero(), "timed out waiting for exit event");
        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(TerminalStreamEvent::Exit { code, .. })) => return code,
            Ok(Some(_)) => {}
            Ok(None) => panic!("channel closed before exit event"),
            Err(_) => panic!("timed out waiting for exit event"),
        }
    }
}

const TEST_WAIT: Duration = Duration::from_secs(30);

async fn wait_for_shell_ready(
    registry: &TerminalRegistry,
    id: &str,
    rx: &mut mpsc::UnboundedReceiver<TerminalStreamEvent>,
    timeout: Duration,
) {
    // Interactive login shells (notably zsh/ZLE) may flush early PTY typeahead
    // while sourcing rc files before drawing the first prompt. Probe until the
    // shell executes a harmless marker so subsequent test commands are not lost.
    #[cfg(unix)]
    let probe: &[u8] = b"printf '__SH_%s__\\n' 'RDY'\n";
    #[cfg(windows)]
    let probe: &[u8] = b"echo __SH_^R^D^Y__\r\n";

    let started = Instant::now();
    let mut collected = String::new();
    let mut next_probe = Instant::now();
    while !collected.contains("__SH_RDY__") {
        let now = Instant::now();
        let remaining = timeout.saturating_sub(started.elapsed());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for shell readiness; got {collected:?}"
        );
        if now >= next_probe {
            registry.write(id, probe).unwrap();
            next_probe = now + Duration::from_millis(500);
        }
        let step = remaining.min(next_probe.saturating_duration_since(Instant::now()));
        match tokio::time::timeout(step, rx.recv()).await {
            Ok(Some(TerminalStreamEvent::Output { data_base64, .. })) => {
                use base64::Engine;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(&data_base64)
                    .unwrap();
                collected.push_str(&String::from_utf8_lossy(&bytes));
            }
            Ok(Some(_)) => {}
            Ok(None) => panic!("channel closed before shell became ready; got {collected:?}"),
            Err(_) => {}
        }
    }
}

#[tokio::test]
async fn spawns_writes_resizes_tracks_osc_title_reattaches_restarts_and_exits() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let folder = dir.path().join("project");
    fs::create_dir_all(&folder).unwrap();

    let mut workspace = Workspace::open(&db).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Chat".into()),
                harness: "codex".into(),
                execution_folder: folder.to_str().unwrap().into(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    drop(workspace);

    let registry = test_registry(db, None);
    let owner = MainObjectOwner::Chat { id: chat.id };
    let (sink1, mut rx1) = channel_sink();

    let info = registry
        .spawn(owner.clone(), None, 80, 24, sink1)
        .await
        .unwrap();
    assert_eq!(info.owner, owner);
    assert_eq!(info.status, TerminalStatus::Running);
    assert!(!info.shell_name.is_empty());
    assert!(!info.hidden_from_agents);

    registry.resize(&info.id, 100, 32).unwrap();
    wait_for_shell_ready(&registry, &info.id, &mut rx1, TEST_WAIT).await;

    #[cfg(unix)]
    let cmd = "printf '\\033]2;build-title\\007__REG_%s__\\n' 'OUT'\n";
    #[cfg(windows)]
    let cmd = {
        // ConPTY can include the expanded echo command in a title before painting its output.
        fs::write(folder.join("registry-output.txt"), b"__REG_OUT__\r\n").unwrap();
        "type registry-output.txt\r\n"
    };

    registry.write(&info.id, cmd.as_bytes()).unwrap();
    wait_for_output_contains(&mut rx1, "__REG_OUT__", TEST_WAIT).await;

    #[cfg(unix)]
    wait_for_title(&mut rx1, "build-title", TEST_WAIT).await;

    // Re-attach replays buffered output + title cleanly and keeps receiving live output.
    let (sink2, mut rx2) = channel_sink();
    let attached = registry.attach(&info.id, sink2).await.unwrap();
    #[cfg(unix)]
    assert_eq!(attached.title, "build-title");
    assert_eq!(attached.status, TerminalStatus::Running);
    wait_for_output_contains(&mut rx2, "__REG_OUT__", TEST_WAIT).await;

    // Paged output contains clean plain text.
    let page = registry
        .read_output_paged(&info.id, None, Some(200))
        .unwrap();
    assert!(
        page.lines.iter().any(|line| line.contains("__REG_OUT__")),
        "expected __REG_OUT__ in {:?}",
        page.lines
    );

    // Nonzero exit preserves output and allows restart.
    #[cfg(unix)]
    registry.write(&info.id, b"exit 5\n").unwrap();
    #[cfg(windows)]
    registry.write(&info.id, b"exit 5\r\n").unwrap();
    assert_eq!(wait_for_exit(&mut rx2, TEST_WAIT).await, 5);
    assert_eq!(
        registry.list(Some(&owner))[0].status,
        TerminalStatus::Exited { code: 5 }
    );
    assert!(registry.running_for_owner(&owner).is_empty());

    let (sink3, mut rx3) = channel_sink();
    let restarted = registry.restart(&info.id, 80, 24, sink3).await.unwrap();
    assert_eq!(restarted.id, info.id);
    assert_eq!(restarted.status, TerminalStatus::Running);
    wait_for_shell_ready(&registry, &info.id, &mut rx3, TEST_WAIT).await;

    #[cfg(unix)]
    registry
        .write(&info.id, b"printf '__AFTER_%s__\\n' 'RESTART'; exit 0\n")
        .unwrap();
    #[cfg(windows)]
    registry
        .write(&info.id, b"echo __AFTER_^R^E^S^T^A^R^T__ & exit 0\r\n")
        .unwrap();
    wait_for_output_contains(&mut rx3, "__AFTER_RESTART__", TEST_WAIT).await;
    assert_eq!(wait_for_exit(&mut rx3, TEST_WAIT).await, 0);

    assert!(registry.close(&info.id).await.unwrap());
    assert!(registry.list(Some(&owner)).is_empty());
}

#[tokio::test]
async fn ownership_isolation_and_hide_from_agents() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let shared_folder = dir.path().join("shared");
    fs::create_dir_all(&shared_folder).unwrap();
    let _workspace = Workspace::open(&db).unwrap();

    let registry = test_registry(db, None);
    let chat_owner = MainObjectOwner::Chat {
        id: "chat-1".into(),
    };
    let ticket_owner = MainObjectOwner::Ticket {
        id: "ticket-1".into(),
    };
    let plan_owner = MainObjectOwner::Plan {
        id: "plan-1".into(),
    };

    let shared = Some(shared_folder.to_str().unwrap().to_owned());
    let (s1, _r1) = channel_sink();
    let (s2, _r2) = channel_sink();
    let (s3, _r3) = channel_sink();
    let (s4, _r4) = channel_sink();

    let t_chat = registry
        .spawn(chat_owner.clone(), shared.clone(), 80, 24, s1)
        .await
        .unwrap();
    let t_ticket_1 = registry
        .spawn(ticket_owner.clone(), shared.clone(), 80, 24, s2)
        .await
        .unwrap();
    let t_ticket_2 = registry
        .spawn(ticket_owner.clone(), shared.clone(), 80, 24, s3)
        .await
        .unwrap();
    let t_plan = registry
        .spawn(plan_owner.clone(), shared, 80, 24, s4)
        .await
        .unwrap();

    assert_eq!(registry.list(Some(&chat_owner)).len(), 1);
    assert_eq!(registry.list(Some(&ticket_owner)).len(), 2);
    assert_eq!(registry.list(Some(&plan_owner)).len(), 1);
    assert_eq!(registry.running_for_owner(&ticket_owner).len(), 2);

    // Hide one terminal from agents while keeping it visible in the UI list.
    let updated = registry
        .set_hidden_from_agents(&t_ticket_1.id, true)
        .unwrap();
    assert!(updated.hidden_from_agents);
    assert_eq!(registry.list(Some(&ticket_owner)).len(), 2);

    let agent_visible = registry.list_for_owners(&[chat_owner.clone(), ticket_owner.clone()]);
    let agent_ids: Vec<&str> = agent_visible.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(agent_ids, vec![t_chat.id.as_str(), t_ticket_2.id.as_str()]);
    assert!(
        registry
            .read_agent_output_paged_for_owners(
                &t_ticket_1.id,
                std::slice::from_ref(&ticket_owner),
                None,
                None,
            )
            .is_err()
    );
    assert!(
        registry
            .read_agent_output_paged_for_owners(
                &t_plan.id,
                std::slice::from_ref(&chat_owner),
                None,
                None,
            )
            .is_err()
    );

    // Closing one owner leaves other owners running even in the same folder.
    let closed = registry.close_owner_terminals(&ticket_owner).await.unwrap();
    assert_eq!(closed, 2);
    assert!(registry.list(Some(&ticket_owner)).is_empty());
    assert_eq!(registry.running_for_owner(&chat_owner).len(), 1);
    assert_eq!(registry.running_for_owner(&plan_owner).len(), 1);

    registry.shutdown_all().await;
}

#[tokio::test]
async fn worktree_claims_and_cross_owner_folder_cleanup_allow_removal() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let repo = dir.path().join("repo");
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    git_repo(&repo);

    let worktree: ManagedWorktree = {
        let mut workspace = Workspace::open(&db).unwrap();
        let _project = workspace
            .create_project("Repo", repo.to_str().unwrap())
            .unwrap();
        workspace
            .create_managed_worktree(
                uuid::Uuid::new_v4(),
                &repo,
                None,
                &NewManagedWorktree {
                    base_ref: "main".into(),
                    branch: "wt-terminal".into(),
                },
            )
            .unwrap()
    };

    let sub = worktree.path.join("packages").join("app");
    fs::create_dir_all(&sub).unwrap();

    let mut workspace = Workspace::open(&db).unwrap();
    let chat = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("WT Chat".into()),
                harness: "codex".into(),
                execution_folder: worktree.path.to_str().unwrap().into(),
                folder_managed: true,
                links: Vec::new(),
            },
        )
        .unwrap();
    assert!(!workspace.managed_worktree_in_use(worktree.id).unwrap());

    let registry = test_registry(db.clone(), None);
    let chat_owner = MainObjectOwner::Chat {
        id: chat.id.clone(),
    };
    let ticket_owner = MainObjectOwner::Ticket {
        id: "ticket-wt".into(),
    };
    let plan_owner = MainObjectOwner::Plan {
        id: "plan-outside".into(),
    };

    let (s1, _r1) = channel_sink();
    let (s2, _r2) = channel_sink();
    let (s3, _r3) = channel_sink();

    let t_wt_chat = registry
        .spawn(chat_owner.clone(), None, 80, 24, s1)
        .await
        .unwrap();
    let t_wt_sub = registry
        .spawn(
            ticket_owner.clone(),
            Some(sub.to_str().unwrap().to_owned()),
            80,
            24,
            s2,
        )
        .await
        .unwrap();
    let t_outside = registry
        .spawn(
            plan_owner.clone(),
            Some(outside.to_str().unwrap().to_owned()),
            80,
            24,
            s3,
        )
        .await
        .unwrap();

    // Worktree is actively claimed while shells run inside it.
    assert!(workspace.managed_worktree_in_use(worktree.id).unwrap());

    let in_wt = registry.running_in_folder(worktree.path.to_str().unwrap());
    let in_wt_ids: Vec<&str> = in_wt.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(in_wt_ids, vec![t_wt_chat.id.as_str(), t_wt_sub.id.as_str()]);

    // Preview while running shows ActiveUse blocker.
    let blocked_preview = workspace
        .preview_managed_worktree_removal(worktree.id)
        .unwrap();
    assert!(blocked_preview.blocker.is_some());

    // Closing terminals in the worktree folder stops both cross-owner shells, keeps outside shell,
    // releases claims, and unblocks worktree removal.
    let closed = registry
        .close_terminals_in_folder(worktree.path.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(closed, 2);
    assert!(!workspace.managed_worktree_in_use(worktree.id).unwrap());
    assert_eq!(registry.running_for_owner(&plan_owner).len(), 1);
    assert_eq!(registry.list(Some(&plan_owner))[0].id, t_outside.id);

    let ready_preview = workspace
        .preview_managed_worktree_removal(worktree.id)
        .unwrap();
    assert_eq!(ready_preview.blocker, None);
    let outcome = workspace
        .remove_managed_worktree(worktree.id, ready_preview.review.as_deref().unwrap(), true)
        .unwrap();
    assert!(matches!(outcome, WorktreeRemovalOutcome::Removed { .. }));

    registry.shutdown_all().await;
}

#[tokio::test]
async fn folder_teardown_serializes_against_concurrent_spawn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let repo = dir.path().join("repo");
    git_repo(&repo);

    let worktree: ManagedWorktree = {
        let mut workspace = Workspace::open(&db).unwrap();
        let _project = workspace
            .create_project("Repo", repo.to_str().unwrap())
            .unwrap();
        workspace
            .create_managed_worktree(
                uuid::Uuid::new_v4(),
                &repo,
                None,
                &NewManagedWorktree {
                    base_ref: "main".into(),
                    branch: "wt-race".into(),
                },
            )
            .unwrap()
    };

    let registry = test_registry(db.clone(), None);
    let owner1 = MainObjectOwner::Ticket {
        id: "t-race-1".into(),
    };
    let owner2 = MainObjectOwner::Ticket {
        id: "t-race-2".into(),
    };
    let wt_str = worktree.path.to_str().unwrap().to_owned();

    let (s1, _r1) = channel_sink();
    registry
        .spawn(owner1, Some(wt_str.clone()), 80, 24, s1)
        .await
        .unwrap();

    // Hold folder teardown lock across worktree removal while a concurrent spawn targets the same worktree.
    let (closed, guard) = registry
        .close_terminals_in_folder_held(&wt_str)
        .await
        .unwrap();
    assert_eq!(closed, 1);

    let reg_spawn = Arc::clone(&registry);
    let wt_spawn = wt_str.clone();
    let spawned_in_flight = Arc::new(Mutex::new(false));
    let marker = Arc::clone(&spawned_in_flight);
    let spawn_task = tokio::spawn(async move {
        let (s2, _r2) = channel_sink();
        let res = reg_spawn.spawn(owner2, Some(wt_spawn), 80, 24, s2).await;
        *marker.lock().unwrap() = true;
        res
    });

    // Give the concurrent spawn task time to reach the folder gate; it must stay blocked!
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        !*spawned_in_flight.lock().unwrap(),
        "concurrent spawn bypassed active folder teardown guard"
    );

    let mut workspace = Workspace::open(&db).unwrap();
    let preview = workspace
        .preview_managed_worktree_removal(worktree.id)
        .unwrap();
    let outcome = workspace
        .remove_managed_worktree(worktree.id, preview.review.as_deref().unwrap(), true)
        .unwrap();
    assert!(matches!(outcome, WorktreeRemovalOutcome::Removed { .. }));
    drop(guard);

    let spawn_result = tokio::time::timeout(TEST_WAIT, spawn_task)
        .await
        .unwrap()
        .unwrap();
    assert!(
        spawn_result.is_err(),
        "spawn against removed worktree must fail once unblocked"
    );
}

#[tokio::test]
async fn paged_scrollback_handles_bounds_and_ring_wrap() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let folder = dir.path().join("scroll-dir");
    fs::create_dir_all(&folder).unwrap();
    let _workspace = Workspace::open(&db).unwrap();

    let registry = test_registry(db, None);
    let owner = MainObjectOwner::Ticket {
        id: "t-scroll".into(),
    };
    let (sink, mut rx) = channel_sink();
    let info = registry
        .spawn(
            owner,
            Some(folder.to_str().unwrap().to_owned()),
            80,
            24,
            sink,
        )
        .await
        .unwrap();

    wait_for_shell_ready(&registry, &info.id, &mut rx, TEST_WAIT).await;

    #[cfg(unix)]
    let cmd = b"i=1; while [ $i -le 5300 ]; do echo \"line-$i\"; i=$((i+1)); done; exit 0\n";
    #[cfg(windows)]
    let cmd = {
        // Emit the full scrollback fixture in one operation to bound console overhead.
        let lines: String = (1..=5300).map(|i| format!("line-{i}\r\n")).collect();
        fs::write(folder.join("scroll-lines.txt"), lines).unwrap();
        b"type scroll-lines.txt & exit 0\r\n"
    };

    registry.write(&info.id, cmd).unwrap();
    assert_eq!(wait_for_exit(&mut rx, Duration::from_secs(20)).await, 0);

    let page1 = registry
        .read_output_paged(&info.id, Some(0), Some(150))
        .unwrap();
    assert!(
        page1.truncated,
        "expected ring buffer to truncate earliest lines"
    );
    assert!(page1.offset > 0);
    assert_eq!(page1.lines.len(), 150);
    assert!(page1.has_more);

    let page2 = registry
        .read_output_paged(&info.id, Some(page1.next_offset), Some(200))
        .unwrap();
    assert!(!page2.truncated);
    assert_eq!(page2.offset, page1.next_offset);
    assert!(!page2.lines.is_empty());

    // Last page includes final emitted line.
    let tail_offset = page1.total_lines.saturating_sub(20);
    let tail = registry
        .read_output_paged(&info.id, Some(tail_offset), Some(50))
        .unwrap();
    assert!(
        tail.lines.iter().any(|l| l.contains("line-5300")),
        "expected line-5300 in {:?}",
        tail.lines
    );
    assert!(!tail.has_more);
}

#[tokio::test]
async fn shutdown_all_terminates_running_shells_and_releases_worktree_claims() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let repo = dir.path().join("repo");
    let plain = dir.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    git_repo(&repo);

    let worktree: ManagedWorktree = {
        let mut workspace = Workspace::open(&db).unwrap();
        let _project = workspace
            .create_project("Repo", repo.to_str().unwrap())
            .unwrap();
        workspace
            .create_managed_worktree(
                uuid::Uuid::new_v4(),
                &repo,
                None,
                &NewManagedWorktree {
                    base_ref: "main".into(),
                    branch: "wt-shutdown".into(),
                },
            )
            .unwrap()
    };

    let registry = test_registry(db.clone(), None);
    let wt_owner = MainObjectOwner::Ticket {
        id: "t-wt-shutdown".into(),
    };
    let plain_owner = MainObjectOwner::Plan {
        id: "p-plain-shutdown".into(),
    };

    let (s1, _r1) = channel_sink();
    let (s2, _r2) = channel_sink();
    let t_wt = registry
        .spawn(
            wt_owner.clone(),
            Some(worktree.path.to_str().unwrap().to_owned()),
            80,
            24,
            s1,
        )
        .await
        .unwrap();
    let t_plain = registry
        .spawn(
            plain_owner.clone(),
            Some(plain.to_str().unwrap().to_owned()),
            80,
            24,
            s2,
        )
        .await
        .unwrap();

    let workspace = Workspace::open(&db).unwrap();
    assert!(workspace.managed_worktree_in_use(worktree.id).unwrap());

    registry.shutdown_all().await;

    assert!(registry.running_for_owner(&wt_owner).is_empty());
    assert!(registry.running_for_owner(&plain_owner).is_empty());
    assert!(registry.list(None).is_empty());
    drop(t_wt);
    drop(t_plain);
    assert!(!workspace.managed_worktree_in_use(worktree.id).unwrap());
    let preview = workspace
        .preview_managed_worktree_removal(worktree.id)
        .unwrap();
    assert_eq!(preview.blocker, None);
}

fn ticketd_cli_binary() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let binary = test
        .parent()
        .and_then(std::path::Path::parent)
        .unwrap()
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

async fn run_cli(
    db_path: PathBuf,
    args: Vec<String>,
    chat_id: Option<String>,
    proof: Option<SessionSecret>,
) -> std::process::Output {
    tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new(ticketd_cli_binary());
        cmd.args(&args)
            .env("TICKETD_TEST_WORKSPACE", &db_path)
            .env_remove(CHAT_ID_VARIABLE)
            .env_remove(SESSION_VARIABLE)
            .env_remove(ticketd_core::AUTOMATION_RUN_ID_VARIABLE);
        if let Some(proof) = proof {
            cmd.env(SESSION_VARIABLE, proof.expose());
        }
        if let Some(chat_id) = chat_id {
            cmd.env(CHAT_ID_VARIABLE, chat_id);
        }
        cmd.output().unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn real_cli_against_desktop_terminal_registry_and_ipc_server() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let shared_folder = dir.path().join("shared-folder");
    fs::create_dir_all(&shared_folder).unwrap();
    let shared_str = shared_folder.to_str().unwrap().to_owned();

    let mut workspace = Workspace::open(&db).unwrap();
    let ticket_linked = workspace.create_ticket("Linked ticket").unwrap();
    let ticket_unlinked = workspace.create_ticket("Unlinked ticket").unwrap();
    let plan_linked = workspace.create_plan("Linked plan").unwrap();
    let plan_unlinked = workspace.create_plan("Unlinked plan").unwrap();
    // Ticket inside the linked Plan, but NOT directly linked to chat_a.
    let ticket_in_linked_plan = workspace
        .create_ticket_in_context("Plan child ticket", None, Some(&plan_linked.id))
        .unwrap();

    let chat_a = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Chat A".into()),
                harness: "codex".into(),
                execution_folder: shared_str.clone(),
                folder_managed: false,
                links: vec![
                    ChatLink {
                        kind: ChatLinkKind::Ticket,
                        id: ticket_linked.id.clone(),
                    },
                    ChatLink {
                        kind: ChatLinkKind::Plan,
                        id: plan_linked.id.clone(),
                    },
                ],
            },
        )
        .unwrap();
    // Different Chat in the exact same folder.
    let chat_b = workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Chat B".into()),
                harness: "codex".into(),
                execution_folder: shared_str.clone(),
                folder_managed: false,
                links: Vec::new(),
            },
        )
        .unwrap();
    drop(workspace);

    let registry = test_registry(db.clone(), None);
    let fake = ticketd_test_support::chat::FakeAdapter::codex();
    let workspace_session = ticketd_core::WorkspaceSession::for_file(&db).unwrap();
    let host = ticketd_chat_host::ChatHost::new(
        Arc::new(move || workspace_session.workspace()),
        vec![Arc::new(fake.clone())],
    )
    .unwrap();
    host.send(
        &chat_a.id,
        None,
        "Read terminal output",
        ticketd_chat_host::SendMode::Auto,
    )
    .await
    .unwrap();
    tokio::time::timeout(TEST_WAIT, fake.wait_for_submissions(1))
        .await
        .unwrap();
    let proof = fake.opens()[0].secret.unwrap();
    let callers = host.clone();
    let (printed, mut receipts) = mpsc::unbounded_channel();
    let fixture_part = crate::app_channel::AppPart::new("fixture", move |caller, command| {
        let printed = printed.clone();
        async move {
            caller.check().unwrap();
            crate::app_channel::PartReply {
                reply: AppReply::Success {
                    output: serde_json::json!(command.words),
                },
                printed: Some(Box::new(move || {
                    let _ = printed.send(command.id);
                })),
            }
        }
    });
    let ipc = AppChannelServer::start(
        &tokio::runtime::Handle::current(),
        &db,
        registry.open_workspace_fn(),
        dialogs_for_test(&db, Arc::new(|_| false)),
        Arc::new(move |proof, claims| callers.admit_caller(proof, claims)),
        vec![super::ipc::part(registry.clone()), fixture_part],
    )
    .unwrap();
    let endpoint_path = endpoint_path_for_workspace(&db);
    assert!(endpoint_path.exists());

    let endpoint = read_endpoint_metadata(&endpoint_path).unwrap();
    let claims = CallerClaims {
        chat_id: Some(chat_a.id.clone()),
        ..CallerClaims::default()
    };
    let command = AppCommand::new("fixture", vec!["A page of text\n".repeat(4096)]);
    let page_id = command.id;
    let page = command.words.clone();
    let mut oversized = command.clone();
    oversized.words[0] = "x".repeat(ticketd_core::terminal_ipc::MAX_REQUEST_BYTES);
    let blocking_endpoint = endpoint.clone();
    let blocking_claims = claims.clone();
    tokio::task::spawn_blocking(move || {
        let oversized_result = call_endpoint(
            &blocking_endpoint,
            blocking_claims.clone(),
            proof,
            oversized,
        );
        assert!(matches!(
            oversized_result,
            Err(ticketd_core::terminal_ipc::TerminalIpcError::RequestTooLarge)
        ));
        let result = call_endpoint(&blocking_endpoint, blocking_claims, proof, command).unwrap();
        assert_eq!(
            result.reply,
            AppReply::Success {
                output: serde_json::json!(page)
            }
        );
        result.acknowledge_printed();
    })
    .await
    .unwrap();
    assert_eq!(
        tokio::time::timeout(TEST_WAIT, receipts.recv())
            .await
            .unwrap(),
        Some(page_id)
    );

    let obsolete = AppRequest {
        version: 1,
        token: endpoint.token.clone(),
        proof: Some(proof.expose()),
        claims,
        command: AppCommand::new("fixture", vec![]),
    };
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut old_cli = tokio::net::TcpStream::connect(("127.0.0.1", endpoint.port))
        .await
        .unwrap();
    let frame = ticketd_core::app_channel::encode_frame(&obsolete, 4096).unwrap();
    old_cli.write_all(&frame).await.unwrap();
    let mut denied = Vec::new();
    BufReader::new(old_cli)
        .read_until(b'\n', &mut denied)
        .await
        .unwrap();
    assert!(matches!(
        serde_json::from_slice::<AppReply>(&denied).unwrap(),
        AppReply::Error { code, .. } if code == "version_mismatch"
    ));

    let (s_chat_a, mut rx_chat_a) = channel_sink();
    let (s_ticket_linked, mut rx_ticket_linked) = channel_sink();
    let (s_plan_linked, mut rx_plan_linked) = channel_sink();
    let (s_chat_b, mut rx_chat_b) = channel_sink();
    let (s_ticket_unlinked, _rx_tu) = channel_sink();
    let (s_plan_unlinked, _rx_pu) = channel_sink();
    let (s_ticket_plan_child, _rx_tpc) = channel_sink();

    let t_chat_a = registry
        .spawn(
            MainObjectOwner::Chat {
                id: chat_a.id.clone(),
            },
            Some(shared_str.clone()),
            80,
            24,
            s_chat_a,
        )
        .await
        .unwrap();
    let t_ticket_linked = registry
        .spawn(
            MainObjectOwner::Ticket {
                id: ticket_linked.id.clone(),
            },
            Some(shared_str.clone()),
            80,
            24,
            s_ticket_linked,
        )
        .await
        .unwrap();
    let t_plan_linked = registry
        .spawn(
            MainObjectOwner::Plan {
                id: plan_linked.id.clone(),
            },
            Some(shared_str.clone()),
            80,
            24,
            s_plan_linked,
        )
        .await
        .unwrap();
    let t_chat_b = registry
        .spawn(
            MainObjectOwner::Chat {
                id: chat_b.id.clone(),
            },
            Some(shared_str.clone()),
            80,
            24,
            s_chat_b,
        )
        .await
        .unwrap();
    let t_ticket_unlinked = registry
        .spawn(
            MainObjectOwner::Ticket {
                id: ticket_unlinked.id.clone(),
            },
            Some(shared_str.clone()),
            80,
            24,
            s_ticket_unlinked,
        )
        .await
        .unwrap();
    let t_plan_unlinked = registry
        .spawn(
            MainObjectOwner::Plan {
                id: plan_unlinked.id.clone(),
            },
            Some(shared_str.clone()),
            80,
            24,
            s_plan_unlinked,
        )
        .await
        .unwrap();
    let t_ticket_plan_child = registry
        .spawn(
            MainObjectOwner::Ticket {
                id: ticket_in_linked_plan.id.clone(),
            },
            Some(shared_str),
            80,
            24,
            s_ticket_plan_child,
        )
        .await
        .unwrap();

    // Wait for the four active shells to finish login rc startup before sending commands.
    wait_for_shell_ready(&registry, &t_chat_a.id, &mut rx_chat_a, TEST_WAIT).await;
    wait_for_shell_ready(
        &registry,
        &t_ticket_linked.id,
        &mut rx_ticket_linked,
        TEST_WAIT,
    )
    .await;
    wait_for_shell_ready(&registry, &t_plan_linked.id, &mut rx_plan_linked, TEST_WAIT).await;
    wait_for_shell_ready(&registry, &t_chat_b.id, &mut rx_chat_b, TEST_WAIT).await;

    // Emit distinct output in chat_a, ticket_linked (multi-line for paging), plan_linked, and chat_b.
    #[cfg(unix)]
    {
        registry
            .write(
                &t_chat_a.id,
                b"printf '\\033]2;npm run dev\\007__CHAT_A_%s__\\n' 'READY'\n",
            )
            .unwrap();
        registry
            .write(
                &t_ticket_linked.id,
                b"i=1; while [ $i -le 18 ]; do printf 'TK_ROW_%02d\\n' $i; i=$((i+1)); done\n",
            )
            .unwrap();
        registry
            .write(&t_plan_linked.id, b"printf '__PLAN_%s__\\n' 'VISIBLE'\n")
            .unwrap();
        registry
            .write(&t_chat_b.id, b"printf '__CHAT_B_%s__\\n' 'SECRET'\n")
            .unwrap();
    }
    #[cfg(windows)]
    {
        registry
            .write(&t_chat_a.id, b"echo __CHAT_A_^R^E^A^D^Y__\r\n")
            .unwrap();
        registry
            .write(
                &t_ticket_linked.id,
                b"for /L %i in (1,1,18) do @echo TK_ROW_%i\r\n",
            )
            .unwrap();
        registry
            .write(&t_plan_linked.id, b"echo __PLAN_^V^I^S^I^B^L^E__\r\n")
            .unwrap();
        registry
            .write(&t_chat_b.id, b"echo __CHAT_B_^S^E^C^R^E^T__\r\n")
            .unwrap();
    }

    wait_for_output_contains(&mut rx_chat_a, "__CHAT_A_READY__", TEST_WAIT).await;
    #[cfg(unix)]
    wait_for_title(&mut rx_chat_a, "npm run dev", TEST_WAIT).await;
    wait_for_output_contains(&mut rx_ticket_linked, "TK_ROW_18", TEST_WAIT).await;
    wait_for_output_contains(&mut rx_plan_linked, "__PLAN_VISIBLE__", TEST_WAIT).await;
    wait_for_output_contains(&mut rx_chat_b, "__CHAT_B_SECRET__", TEST_WAIT).await;

    #[cfg(unix)]
    registry
        .write(
            &t_chat_a.id,
            b"if [ -z \"$TICKETD_SESSION\" ]; then printf '__SESSION_%s__\\n' 'ABSENT'; fi\n",
        )
        .unwrap();
    #[cfg(windows)]
    registry
        .write(
            &t_chat_a.id,
            b"if not defined TICKETD_SESSION echo __SESSION_^A^B^S^E^N^T__\r\n",
        )
        .unwrap();
    wait_for_output_contains(&mut rx_chat_a, "__SESSION_ABSENT__", TEST_WAIT).await;

    // 1. Authorized `ticketd terminal list` for chat_a returns only own Chat + directly linked Ticket & Plan.
    let list_out = run_cli(
        db.clone(),
        vec!["terminal".into(), "list".into()],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(
        list_out.status.success(),
        "{}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    let listed: serde_json::Value = serde_json::from_slice(&list_out.stdout).unwrap();
    let listed_ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        listed_ids,
        vec![
            t_chat_a.id.as_str(),
            t_ticket_linked.id.as_str(),
            t_plan_linked.id.as_str()
        ]
    );

    // 2. Authorized `ticketd terminal read` on own Chat and linked Plan.
    let read_chat_a = run_cli(
        db.clone(),
        vec!["terminal".into(), "read".into(), t_chat_a.id.clone()],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(
        read_chat_a.status.success(),
        "{}",
        String::from_utf8_lossy(&read_chat_a.stderr)
    );
    let page_chat_a: serde_json::Value = serde_json::from_slice(&read_chat_a.stdout).unwrap();
    #[cfg(unix)]
    assert_eq!(page_chat_a["title"], "npm run dev");
    assert_eq!(page_chat_a["owner"]["kind"], "chat");
    assert_eq!(page_chat_a["owner"]["id"], chat_a.id);
    assert!(page_chat_a["lines"].as_array().unwrap().iter().any(|line| {
        line.as_str()
            .is_some_and(|s| s.contains("__CHAT_A_READY__"))
    }));

    let read_plan = run_cli(
        db.clone(),
        vec!["terminal".into(), "read".into(), t_plan_linked.id.clone()],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(
        read_plan.status.success(),
        "{}",
        String::from_utf8_lossy(&read_plan.stderr)
    );
    let page_plan: serde_json::Value = serde_json::from_slice(&read_plan.stdout).unwrap();
    assert_eq!(page_plan["owner"]["kind"], "plan");
    assert!(page_plan["lines"].as_array().unwrap().iter().any(|line| {
        line.as_str()
            .is_some_and(|s| s.contains("__PLAN_VISIBLE__"))
    }));

    // 3. Paging across linked Ticket terminal with --offset and --limit.
    let page1_out = run_cli(
        db.clone(),
        vec![
            "terminal".into(),
            "read".into(),
            t_ticket_linked.id.clone(),
            "--offset".into(),
            "0".into(),
            "--limit".into(),
            "5".into(),
        ],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(page1_out.status.success());
    let page1: serde_json::Value = serde_json::from_slice(&page1_out.stdout).unwrap();
    assert_eq!(page1["lines"].as_array().unwrap().len(), 5);
    assert_eq!(page1["offset"], 0);
    assert_eq!(page1["next_offset"], 5);
    assert_eq!(page1["has_more"], true);

    let page2_out = run_cli(
        db.clone(),
        vec![
            "terminal".into(),
            "read".into(),
            t_ticket_linked.id.clone(),
            "--offset".into(),
            page1["next_offset"].as_u64().unwrap().to_string(),
            "--limit".into(),
            "5".into(),
        ],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(page2_out.status.success());
    let page2: serde_json::Value = serde_json::from_slice(&page2_out.stdout).unwrap();
    assert_eq!(page2["offset"], 5);
    assert_eq!(page2["lines"].as_array().unwrap().len(), 5);
    assert_ne!(page1["lines"], page2["lines"]);

    // 4. Refusals: different Chat in same folder, unlinked Ticket, unlinked Plan,
    //    indirectly linked Plan child Ticket, and absent TICKETD_CHAT_ID.
    for forbidden_id in [
        &t_chat_b.id,
        &t_ticket_unlinked.id,
        &t_plan_unlinked.id,
        &t_ticket_plan_child.id,
    ] {
        let denied = run_cli(
            db.clone(),
            vec!["terminal".into(), "read".into(), forbidden_id.clone()],
            Some(chat_a.id.clone()),
            Some(proof),
        )
        .await;
        assert_eq!(denied.status.code(), Some(1), "should deny {forbidden_id}");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&denied.stdout),
            String::from_utf8_lossy(&denied.stderr)
        );
        assert!(!combined.contains("__CHAT_B_SECRET__"));
    }
    let no_chat = run_cli(
        db.clone(),
        vec!["terminal".into(), "list".into()],
        None,
        None,
    )
    .await;
    assert_eq!(no_chat.status.code(), Some(1));

    // 5. Hide from agents removes from list and blocks direct read; show restores both.
    registry.set_hidden_from_agents(&t_chat_a.id, true).unwrap();
    let list_after_hide = run_cli(
        db.clone(),
        vec!["terminal".into(), "list".into()],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(list_after_hide.status.success());
    let hidden_ids: Vec<String> =
        serde_json::from_slice::<serde_json::Value>(&list_after_hide.stdout)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect();
    assert!(!hidden_ids.contains(&t_chat_a.id));

    let read_hidden = run_cli(
        db.clone(),
        vec!["terminal".into(), "read".into(), t_chat_a.id.clone()],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert_eq!(read_hidden.status.code(), Some(1));

    registry
        .set_hidden_from_agents(&t_chat_a.id, false)
        .unwrap();
    let read_restored = run_cli(
        db.clone(),
        vec!["terminal".into(), "read".into(), t_chat_a.id.clone()],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(read_restored.status.success());

    // 6. Immediate revocation after unlinking Ticket and Plan (live Workspace re-read!).
    {
        let mut ws = Workspace::open(&db).unwrap();
        ws.cli_chat_unlink(
            &chat_a.id,
            None,
            ticketd_core::ChatLinkTarget::Ticket(ticket_linked.id.clone()),
        )
        .unwrap();
        ws.cli_chat_unlink(
            &chat_a.id,
            None,
            ticketd_core::ChatLinkTarget::Plan(plan_linked.id.clone()),
        )
        .unwrap();
    }
    let list_after_unlink = run_cli(
        db.clone(),
        vec!["terminal".into(), "list".into()],
        Some(chat_a.id.clone()),
        Some(proof),
    )
    .await;
    assert!(list_after_unlink.status.success());
    let post_unlink_ids: Vec<String> =
        serde_json::from_slice::<serde_json::Value>(&list_after_unlink.stdout)
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect();
    assert_eq!(post_unlink_ids, vec![t_chat_a.id.clone()]);

    for revoked in [&t_ticket_linked.id, &t_plan_linked.id] {
        let denied = run_cli(
            db.clone(),
            vec!["terminal".into(), "read".into(), revoked.clone()],
            Some(chat_a.id.clone()),
            Some(proof),
        )
        .await;
        assert_eq!(denied.status.code(), Some(1), "revoked {revoked} must fail");
    }

    // 7. Invalid bearer token is rejected at the IPC boundary.
    let mut bad_meta: TerminalEndpointMetadata = read_endpoint_metadata(&endpoint_path).unwrap();
    bad_meta.token = "0".repeat(64);
    let chat_a_id_for_bad = chat_a.id.clone();
    let bad_resp = tokio::task::spawn_blocking(move || {
        call_endpoint(
            &bad_meta,
            CallerClaims {
                chat_id: Some(chat_a_id_for_bad),
                ..CallerClaims::default()
            },
            proof,
            TerminalIpcAction::List.command(),
        )
        .unwrap()
        .reply
    })
    .await
    .unwrap();
    assert!(matches!(
        bad_resp,
        AppReply::Error { ref code, .. } if code == "unauthorized"
    ));

    let mismatched = run_cli(
        db.clone(),
        vec!["terminal".into(), "list".into()],
        Some(chat_b.id),
        Some(proof),
    )
    .await;
    assert!(!mismatched.status.success());
    assert!(String::from_utf8_lossy(&mismatched.stderr).contains("does not match"));

    let outside = run_cli(
        db.clone(),
        vec!["terminal".into(), "list".into()],
        Some(chat_a.id.clone()),
        None,
    )
    .await;
    assert!(!outside.status.success());
    assert!(String::from_utf8_lossy(&outside.stderr).contains(SESSION_VARIABLE));

    // 8. Shutting down the IPC server cleans up metadata; CLI reports desktop not running.
    ipc.shutdown();
    assert!(!endpoint_path.exists());
    let after_shutdown = run_cli(
        db.clone(),
        vec!["terminal".into(), "list".into()],
        Some(chat_a.id),
        Some(proof),
    )
    .await;
    assert_eq!(after_shutdown.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&after_shutdown.stderr).contains("not running"),
        "{}",
        String::from_utf8_lossy(&after_shutdown.stderr)
    );

    registry.shutdown_all().await;
}

fn dialogs_for_test(
    db: &std::path::Path,
    notify: Arc<dyn Fn(bool) -> bool + Send + Sync>,
) -> crate::extension_requests::ExtensionDialogs {
    crate::extension_requests::ExtensionDialogs {
        sources: Arc::new(ticketd_core::source::ExtensionRegistry::new(
            db.with_extension("extensions"),
        )),
        pending: Arc::default(),
        open_plugin: Arc::new(|_| Err("No plugin dialog.".into())),
        notify,
    }
}

#[tokio::test]
async fn extension_requests_use_the_live_window_for_the_only_decision() {
    use ticketd_core::{source::ExtensionAction, terminal_ipc::request_extension};
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("workspace.sqlite3");
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../crates/ticketd-core/tests/fixtures/source-extension");
    let (shown, mut notices) = mpsc::unbounded_channel();
    let dialogs = dialogs_for_test(&db, Arc::new(move |show| shown.send(show).is_ok()));
    let _ipc = AppChannelServer::start(
        &tokio::runtime::Handle::current(),
        &db,
        test_registry(db.clone(), None).open_workspace_fn(),
        dialogs.clone(),
        Arc::new(|_, _| Err(ticketd_chat_host::CallerError::Inactive)),
        Vec::new(),
    )
    .unwrap();
    let ask = |action| {
        let path = fixture.clone();
        let db = db.clone();
        tokio::task::spawn_blocking(move || request_extension(&db, action, path))
    };
    let first = ask(ExtensionAction::Link);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(20), notices.recv())
            .await
            .unwrap(),
        Some(true)
    );
    let held = dialogs.pending.command().unwrap();
    assert!(held.consent.extension.development);
    assert!(ask(ExtensionAction::Add).await.unwrap().is_err());
    assert!(dialogs.sources.list().unwrap().is_empty());
    dialogs.pending.cancel(&held.token);
    assert!(first.await.unwrap().is_err());

    // A command that exits while its request is visible leaves no usable decision.
    use tokio::io::AsyncWriteExt;
    let endpoint = read_endpoint_metadata(&endpoint_path_for_workspace(&db)).unwrap();
    let mut client = tokio::net::TcpStream::connect(("127.0.0.1", endpoint.port))
        .await
        .unwrap();
    let request = ticketd_core::terminal_ipc::ExtensionIpcRequest {
        token: endpoint.token,
        action: ExtensionAction::Link,
        folder: fixture.clone(),
    };
    let mut bytes = serde_json::to_vec(&request).unwrap();
    bytes.push(b'\n');
    client.write_all(&bytes).await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(20), notices.recv())
            .await
            .unwrap(),
        Some(true)
    );
    let abandoned = dialogs.pending.command().unwrap();
    drop(client);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(20), notices.recv())
            .await
            .unwrap(),
        Some(false)
    );
    assert!(
        dialogs
            .pending
            .approve(&dialogs.sources, &abandoned.token, &[])
            .is_err()
    );
    assert!(dialogs.sources.list().unwrap().is_empty());

    let next = ask(ExtensionAction::Add);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(20), notices.recv())
            .await
            .unwrap(),
        Some(true)
    );
    let pending = dialogs.pending.command().unwrap();
    assert!(!pending.consent.extension.development);
    tokio::task::spawn_blocking(move || {
        dialogs
            .pending
            .approve(&dialogs.sources, &pending.token, &[])
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(next.await.unwrap().unwrap().id, "scripted");
}
