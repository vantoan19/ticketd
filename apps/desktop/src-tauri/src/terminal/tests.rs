#![allow(clippy::unwrap_used, clippy::panic)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ticketd_core::{
    ManagedWorktree, NewChat, NewManagedWorktree, Workspace, WorktreeRemovalOutcome,
};
use tokio::sync::mpsc;

use super::registry::{
    MainObjectOwner, TerminalFolderSource, TerminalRegistry, TerminalStatus, TerminalStreamEvent,
    resolve_terminal_folder,
};
use super::settings::{TerminalSettings, load_from_path, normalize_default_folder, save_to_path};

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
    let expected = fs::canonicalize(&folder).unwrap();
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
        fs::canonicalize(&chat_folder).unwrap()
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
        fs::canonicalize(&repo_a).unwrap()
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
        fs::canonicalize(&repo_b).unwrap()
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
        fs::canonicalize(&default_dir).unwrap()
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
        fs::canonicalize(&home_dir).unwrap()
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
        fs::canonicalize(&override_dir).unwrap()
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
    Arc::new(TerminalRegistry::new(open, default))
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

const TEST_WAIT: Duration = Duration::from_secs(10);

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

    #[cfg(unix)]
    let cmd = "printf '\\033]2;build-title\\007__REG_%s__\\n' 'OUT'\n";
    #[cfg(windows)]
    let cmd = "echo __REG_^O^U^T__\r\n";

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
            .read_output_paged_for_owners(
                &t_ticket_1.id,
                std::slice::from_ref(&ticket_owner),
                None,
                None,
            )
            .is_err()
    );
    assert!(
        registry
            .read_output_paged_for_owners(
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

    #[cfg(unix)]
    let cmd = b"i=1; while [ $i -le 5300 ]; do echo \"line-$i\"; i=$((i+1)); done; exit 0\n";
    #[cfg(windows)]
    let cmd = b"for /L %i in (1,1,5300) do @echo line-%i\r\nexit 0\r\n";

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
