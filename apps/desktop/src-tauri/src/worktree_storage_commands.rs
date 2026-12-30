use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::State;
use tauri_plugin_opener::OpenerExt;
use ticketd_core::{
    ManagedWorktree, Workspace, WorktreeAvailability, WorktreeRemovalOutcome,
    WorktreeRemovalPreview, WorktreeStorageMeasurement,
};
use uuid::Uuid;

use crate::command_dispatch::blocking;
use crate::terminal::registry::OpenWorkspaceFn;
use crate::terminal::{MainObjectOwner, TerminalInfo, TerminalRegistry};
use crate::{BridgeFailure, open_workspace};

#[derive(Serialize)]
pub struct StorageWorktree {
    #[serde(flatten)]
    worktree: ManagedWorktree,
    project_name: Option<String>,
    project_archived: bool,
    in_use: Option<bool>,
}

#[derive(Serialize)]
pub struct StorageMeasurement {
    id: Uuid,
    measurement: Option<WorktreeStorageMeasurement>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct WorktreeRunningTerminal {
    pub id: String,
    pub title: String,
    pub shell_name: String,
    pub owner: MainObjectOwner,
}

impl From<TerminalInfo> for WorktreeRunningTerminal {
    fn from(info: TerminalInfo) -> Self {
        Self {
            id: info.id,
            title: info.title,
            shell_name: info.shell_name,
            owner: info.owner,
        }
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub struct StorageWorktreeRemovalPreview {
    #[serde(flatten)]
    pub preview: WorktreeRemovalPreview,
    pub running_terminals: Vec<WorktreeRunningTerminal>,
}

#[tauri::command]
pub async fn worktree_storage_list() -> Result<Vec<StorageWorktree>, BridgeFailure> {
    blocking(|| {
        let workspace = open_workspace()?;
        let worktrees = workspace.managed_worktrees()?;
        if worktrees.is_empty() {
            return Ok(Vec::new());
        }
        let projects: HashMap<_, _> = workspace
            .list_projects()?
            .into_iter()
            .map(|project| (project.id, (project.name, project.archived)))
            .collect();
        let available_ids: Vec<String> = worktrees
            .iter()
            .filter(|worktree| worktree.availability == WorktreeAvailability::Available)
            .map(|worktree| worktree.id.to_string())
            .collect();
        let available_id_refs: Vec<&str> = available_ids.iter().map(String::as_str).collect();
        let in_use_by_id = if available_id_refs.is_empty() {
            HashMap::new()
        } else {
            workspace
                .managed_worktrees_in_use(&available_id_refs)
                .unwrap_or_default()
        };
        Ok(worktrees
            .into_iter()
            .map(|worktree| {
                let project = projects.get(&worktree.project_id);
                let in_use = if worktree.availability == WorktreeAvailability::Available {
                    in_use_by_id.get(&worktree.id.to_string()).copied()
                } else {
                    None
                };
                StorageWorktree {
                    in_use,
                    project_name: project.map(|(name, _)| name.clone()),
                    project_archived: project.is_some_and(|(_, archived)| *archived),
                    worktree,
                }
            })
            .collect())
    })
    .await
    .map_err(BridgeFailure::from)?
}

fn clone_measurement(measurement: &WorktreeStorageMeasurement) -> WorktreeStorageMeasurement {
    WorktreeStorageMeasurement {
        size_bytes: measurement.size_bytes,
        size_complete: measurement.size_complete,
        last_file_edit: measurement.last_file_edit,
        edit_complete: measurement.edit_complete,
    }
}

#[tauri::command]
pub async fn worktree_storage_measure(
    ids: Vec<Uuid>,
) -> Result<Vec<StorageMeasurement>, BridgeFailure> {
    blocking(move || {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut unique = Vec::with_capacity(ids.len());
        let mut index_by_id: HashMap<Uuid, usize> = HashMap::with_capacity(ids.len());
        for &id in &ids {
            if let std::collections::hash_map::Entry::Vacant(entry) = index_by_id.entry(id) {
                entry.insert(unique.len());
                unique.push(id);
            }
        }
        // Phase 1: short checkout to collect currently available worktree paths, then drop.
        let available_paths = {
            let workspace = open_workspace()?;
            workspace.available_managed_worktree_paths(&unique)?
        };
        if available_paths.is_empty() {
            return Ok(ids
                .into_iter()
                .map(|id| StorageMeasurement {
                    id,
                    measurement: None,
                })
                .collect());
        }
        let to_measure: Vec<(usize, Uuid, PathBuf)> = unique
            .iter()
            .enumerate()
            .filter_map(|(idx, &id)| available_paths.get(&id).map(|path| (idx, id, path.clone())))
            .collect();

        // Phase 2: parallel filesystem measurement with zero WorkspaceGuards held.
        let raw_measurements: Vec<(usize, Uuid, PathBuf, WorktreeStorageMeasurement)> =
            if to_measure.len() == 1 {
                let (idx, id, path) = to_measure
                    .into_iter()
                    .next()
                    .ok_or_else(|| BridgeFailure::plain("Worktree measurement entry missing."))?;
                let measurement = Workspace::measure_managed_worktree_path(&path);
                vec![(idx, id, path, measurement)]
            } else {
                let worker_count = to_measure.len().min(4);
                let next = std::sync::atomic::AtomicUsize::new(0);
                let worker_outputs = std::thread::scope(|scope| {
                    let to_measure_ref = &to_measure;
                    let handles: Vec<_> = (0..worker_count)
                        .map(|_| {
                            scope.spawn(|| {
                                let mut local = Vec::new();
                                loop {
                                    let slot =
                                        next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    let Some((idx, id, path)) = to_measure_ref.get(slot) else {
                                        break;
                                    };
                                    let measurement =
                                        Workspace::measure_managed_worktree_path(path);
                                    local.push((*idx, *id, path.clone(), measurement));
                                }
                                local
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|handle| {
                            handle.join().map_err(|_| {
                                BridgeFailure::plain(
                                    "Measuring worktree storage stopped unexpectedly.",
                                )
                            })
                        })
                        .collect::<Result<Vec<_>, BridgeFailure>>()
                })?;
                worker_outputs.into_iter().flatten().collect()
            };

        // Phase 3: short checkout to re-verify each measured ID is still Available at its path.
        let measured_ids: Vec<Uuid> = raw_measurements.iter().map(|(_, id, _, _)| *id).collect();
        let still_available = {
            let workspace = open_workspace()?;
            workspace.available_managed_worktree_paths(&measured_ids)?
        };
        let mut measured: Vec<Option<WorktreeStorageMeasurement>> =
            (0..unique.len()).map(|_| None).collect();
        for (idx, id, path, measurement) in raw_measurements {
            if still_available.get(&id) == Some(&path) {
                measured[idx] = Some(measurement);
            }
        }
        if unique.len() == ids.len() {
            Ok(unique
                .into_iter()
                .zip(measured)
                .map(|(id, measurement)| StorageMeasurement { id, measurement })
                .collect())
        } else {
            Ok(ids
                .into_iter()
                .map(|id| {
                    let measurement = index_by_id
                        .get(&id)
                        .and_then(|&idx| measured.get(idx))
                        .and_then(|entry| entry.as_ref().map(clone_measurement));
                    StorageMeasurement { id, measurement }
                })
                .collect())
        }
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command]
pub fn worktree_storage_open_folder(app: tauri::AppHandle, id: Uuid) -> Result<(), BridgeFailure> {
    let folder = open_workspace()?
        .managed_worktree(id)?
        .filter(|worktree| worktree.availability == WorktreeAvailability::Available)
        .ok_or_else(|| {
            BridgeFailure::coded("unavailable", "The worktree folder is unavailable.".into())
        })?
        .path;
    app.opener()
        .open_path(folder.to_string_lossy(), None::<&str>)
        .map_err(|error| BridgeFailure::from(format!("Couldn’t open the worktree folder: {error}")))
}

pub(crate) async fn preview_removal_with_registry(
    open_workspace: OpenWorkspaceFn,
    registry: &Arc<TerminalRegistry>,
    id: Uuid,
) -> Result<StorageWorktreeRemovalPreview, BridgeFailure> {
    let registry = Arc::clone(registry);
    blocking(move || {
        let workspace = open_workspace().map_err(BridgeFailure::from)?;
        let Some(worktree) = workspace
            .managed_worktree(id)
            .map_err(BridgeFailure::from)?
        else {
            let preview = workspace
                .preview_managed_worktree_removal(id)
                .map_err(BridgeFailure::from)?;
            return Ok(StorageWorktreeRemovalPreview {
                preview,
                running_terminals: Vec::new(),
            });
        };
        let folder = worktree.path.to_string_lossy();
        let (running, marker_ids) = registry.running_in_folder_with_markers(&folder);
        let preview = workspace
            .preview_managed_worktree_removal_excluding_terminals(id, &marker_ids)
            .map_err(BridgeFailure::from)?;
        Ok(StorageWorktreeRemovalPreview {
            preview,
            running_terminals: running
                .into_iter()
                .map(WorktreeRunningTerminal::from)
                .collect(),
        })
    })
    .await
    .map_err(BridgeFailure::from)?
}

pub(crate) async fn remove_with_registry(
    open_workspace: OpenWorkspaceFn,
    registry: &Arc<TerminalRegistry>,
    id: Uuid,
    review: String,
    acknowledge_ignored: bool,
    close_running_terminals: bool,
) -> Result<WorktreeRemovalOutcome, BridgeFailure> {
    let open_for_lookup = Arc::clone(&open_workspace);
    let worktree_path = blocking(move || -> Result<Option<PathBuf>, BridgeFailure> {
        let workspace = open_for_lookup().map_err(BridgeFailure::from)?;
        Ok(workspace
            .managed_worktree(id)
            .map_err(BridgeFailure::from)?
            .map(|worktree| worktree.path))
    })
    .await
    .map_err(BridgeFailure::from)??;

    let Some(worktree_path) = worktree_path else {
        return blocking(move || {
            open_workspace()
                .map_err(BridgeFailure::from)?
                .remove_managed_worktree(id, &review, acknowledge_ignored)
                .map_err(BridgeFailure::from)
        })
        .await
        .map_err(BridgeFailure::from)?;
    };

    let folder_str = worktree_path.to_string_lossy().into_owned();
    let barrier = registry.begin_worktree_removal(&folder_str).await;

    let (running, marker_ids) = registry.running_in_folder_with_markers(&folder_str);
    if !running.is_empty() && !close_running_terminals {
        drop(barrier);
        return Ok(WorktreeRemovalOutcome::ReviewAgain);
    }

    if !running.is_empty() || !marker_ids.is_empty() {
        let open_for_check = Arc::clone(&open_workspace);
        let check_markers = marker_ids;
        let unrelated_use = blocking(move || -> Result<bool, BridgeFailure> {
            let workspace = open_for_check().map_err(BridgeFailure::from)?;
            workspace
                .managed_worktree_unrelated_use(id, &check_markers)
                .map_err(BridgeFailure::from)
        })
        .await
        .map_err(BridgeFailure::from)??;
        if unrelated_use {
            drop(barrier);
            return Ok(WorktreeRemovalOutcome::ReviewAgain);
        }

        let _ = registry
            .stop_terminals_in_folder_during_removal(&folder_str, &barrier)
            .await?;
    }

    let outcome = blocking(move || {
        open_workspace()
            .map_err(BridgeFailure::from)?
            .remove_managed_worktree(id, &review, acknowledge_ignored)
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)??;

    if matches!(outcome, WorktreeRemovalOutcome::Removed { .. }) {
        let _ = registry
            .stop_terminals_in_folder_during_removal(&folder_str, &barrier)
            .await?;
    }

    drop(barrier);
    Ok(outcome)
}

#[tauri::command]
pub async fn worktree_storage_preview_removal(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: Uuid,
) -> Result<StorageWorktreeRemovalPreview, BridgeFailure> {
    preview_removal_with_registry(Arc::new(open_workspace), &registry, id).await
}

#[tauri::command]
pub async fn worktree_storage_remove(
    registry: State<'_, Arc<TerminalRegistry>>,
    id: Uuid,
    review: String,
    acknowledge_ignored: bool,
    close_running_terminals: bool,
) -> Result<WorktreeRemovalOutcome, BridgeFailure> {
    remove_with_registry(
        Arc::new(open_workspace),
        &registry,
        id,
        review,
        acknowledge_ignored,
        close_running_terminals,
    )
    .await
}

command_family![
    worktree_storage_list,
    worktree_storage_measure,
    worktree_storage_open_folder: blocking,
    worktree_storage_preview_removal,
    worktree_storage_remove,
];

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use base64::Engine;
    use ticketd_core::{
        ManagedWorktree, NewChat, NewManagedWorktree, Workspace, WorktreeRemovalBlocker,
        WorktreeRemovalOutcome,
    };
    use tokio::sync::mpsc;

    use super::{preview_removal_with_registry, remove_with_registry};
    use crate::terminal::registry::{
        MainObjectOwner, OpenWorkspaceFn, TerminalEventSink, TerminalRegistry, TerminalStreamEvent,
    };

    const TEST_WAIT: Duration = Duration::from_secs(10);

    fn git_repo(path: &Path) {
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
        fs::create_dir_all(path.join("packages/sub")).unwrap();
        fs::write(path.join("packages/sub/file.txt"), "nested\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-m", "init"]);
    }

    fn channel_sink() -> (
        TerminalEventSink,
        mpsc::UnboundedReceiver<TerminalStreamEvent>,
    ) {
        let (tx, rx) = mpsc::unbounded_channel();
        let sink: TerminalEventSink = Arc::new(move |event| tx.send(event).is_ok());
        (sink, rx)
    }

    async fn wait_for_output_contains(
        rx: &mut mpsc::UnboundedReceiver<TerminalStreamEvent>,
        needle: &str,
        timeout: Duration,
    ) {
        let deadline = Instant::now() + timeout;
        let mut combined = String::new();
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Some(TerminalStreamEvent::Output { data_base64, .. })) => {
                    if let Ok(bytes) =
                        base64::engine::general_purpose::STANDARD.decode(&data_base64)
                    {
                        combined.push_str(&String::from_utf8_lossy(&bytes));
                        if combined.contains(needle) {
                            return;
                        }
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(_) => break,
            }
        }
        panic!("timed out waiting for {needle:?}; saw:\n{combined}");
    }

    fn echo_line(text: &str) -> Vec<u8> {
        #[cfg(windows)]
        {
            format!("echo {text}\r\n").into_bytes()
        }
        #[cfg(not(windows))]
        {
            format!("echo {text}\n").into_bytes()
        }
    }

    fn open_fn(db: PathBuf) -> OpenWorkspaceFn {
        let session = Arc::new(crate::workspace_session::Session::new());
        Arc::new(move || session.open(|| Workspace::open(&db)))
    }

    fn setup_worktree_fixture(
        branch: &str,
    ) -> (
        tempfile::TempDir,
        PathBuf,
        ManagedWorktree,
        PathBuf,
        Arc<TerminalRegistry>,
        OpenWorkspaceFn,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("workspace.sqlite3");
        let repo = dir.path().join("repo");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        git_repo(&repo);

        let worktree = {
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
                        branch: branch.into(),
                    },
                )
                .unwrap()
        };

        let opener = open_fn(db.clone());
        let registry = Arc::new(TerminalRegistry::new(
            Arc::clone(&opener),
            Arc::new(|| None),
        ));
        (dir, db, worktree, outside, registry, opener)
    }

    #[tokio::test]
    async fn preview_and_confirmed_remove_stop_cross_owner_terminals_before_git_removal() {
        let (_dir, db, worktree, outside, registry, opener) =
            setup_worktree_fixture("wt-cross-owner");
        let sub = worktree.path.join("packages/sub");

        let chat = {
            let mut workspace = Workspace::open(&db).unwrap();
            workspace
                .create_chat(
                    None,
                    NewChat {
                        title: Some("Worktree Chat".into()),
                        harness: "codex".into(),
                        execution_folder: worktree.path.to_str().unwrap().into(),
                        folder_managed: true,
                        links: Vec::new(),
                    },
                )
                .unwrap()
        };

        let chat_owner = MainObjectOwner::Chat { id: chat.id };
        let ticket_owner = MainObjectOwner::Ticket {
            id: "T-CROSS-1".into(),
        };
        let plan_owner = MainObjectOwner::Plan {
            id: "plan-outside-1".into(),
        };

        let (s1, _r1) = channel_sink();
        let (s2, _r2) = channel_sink();
        let (s3, mut r3) = channel_sink();

        let t_chat = registry
            .spawn(chat_owner.clone(), None, 80, 24, s1)
            .await
            .unwrap();
        // Cross-owner terminal opened inside a subdirectory via Terminal in…
        let t_ticket = registry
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

        {
            let workspace = Workspace::open(&db).unwrap();
            assert!(workspace.managed_worktree_in_use(worktree.id).unwrap());
        }

        // Preview detects both running terminals across owners and does NOT hard-block.
        let preview = preview_removal_with_registry(Arc::clone(&opener), &registry, worktree.id)
            .await
            .unwrap();
        assert_eq!(preview.preview.blocker, None);
        let review = preview
            .preview
            .review
            .clone()
            .expect("only-terminal claims must leave review token ready");
        let reported_ids: Vec<&str> = preview
            .running_terminals
            .iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(reported_ids, vec![t_chat.id.as_str(), t_ticket.id.as_str()]);
        assert_eq!(preview.running_terminals[0].owner, chat_owner);
        assert_eq!(preview.running_terminals[1].owner, ticket_owner);

        // Confirmed removal stops both worktree terminals, releases their claims, and removes the worktree.
        let outcome = remove_with_registry(
            Arc::clone(&opener),
            &registry,
            worktree.id,
            review,
            true,
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            outcome,
            WorktreeRemovalOutcome::Removed {
                branch: "wt-cross-owner".into()
            }
        );
        assert!(!worktree.path.exists());
        assert!(registry.running_for_owner(&chat_owner).is_empty());
        assert!(registry.running_for_owner(&ticket_owner).is_empty());

        // Outside shell keeps running untouched and still executes commands.
        let outside_running = registry.running_for_owner(&plan_owner);
        assert_eq!(outside_running.len(), 1);
        assert_eq!(outside_running[0].id, t_outside.id);
        registry
            .write(&t_outside.id, &echo_line("OUTSIDE_STILL_ALIVE"))
            .unwrap();
        wait_for_output_contains(&mut r3, "OUTSIDE_STILL_ALIVE", TEST_WAIT).await;

        registry.shutdown_all().await;
    }

    #[tokio::test]
    async fn unconfirmed_remove_and_cancel_preserve_worktree_and_running_shells() {
        let (_dir, _db, worktree, _outside, registry, opener) = setup_worktree_fixture("wt-cancel");
        let owner = MainObjectOwner::Ticket {
            id: "T-CANCEL-1".into(),
        };
        let (sink, mut rx) = channel_sink();
        let term = registry
            .spawn(
                owner.clone(),
                Some(worktree.path.to_str().unwrap().to_owned()),
                80,
                24,
                sink,
            )
            .await
            .unwrap();

        let preview = preview_removal_with_registry(Arc::clone(&opener), &registry, worktree.id)
            .await
            .unwrap();
        assert_eq!(preview.preview.blocker, None);
        assert_eq!(preview.running_terminals.len(), 1);
        let review = preview.preview.review.unwrap();

        // Unconfirmed removal (`close_running_terminals = false`) refuses removal and keeps shell alive.
        let outcome = remove_with_registry(
            Arc::clone(&opener),
            &registry,
            worktree.id,
            review,
            true,
            false,
        )
        .await
        .unwrap();
        assert_eq!(outcome, WorktreeRemovalOutcome::ReviewAgain);
        assert!(worktree.path.exists());
        assert_eq!(registry.running_for_owner(&owner).len(), 1);
        registry
            .write(&term.id, &echo_line("STILL_RUNNING_AFTER_CANCEL"))
            .unwrap();
        wait_for_output_contains(&mut rx, "STILL_RUNNING_AFTER_CANCEL", TEST_WAIT).await;

        registry.shutdown_all().await;
    }

    #[tokio::test]
    async fn unrelated_active_claim_blocks_removal_without_killing_terminals_or_claim() {
        let (_dir, db, worktree, _outside, registry, opener) =
            setup_worktree_fixture("wt-unrelated-claim");
        let owner = MainObjectOwner::Ticket {
            id: "T-UNRELATED-1".into(),
        };
        let (sink, mut rx) = channel_sink();
        let term = registry
            .spawn(
                owner.clone(),
                Some(worktree.path.to_str().unwrap().to_owned()),
                80,
                24,
                sink,
            )
            .await
            .unwrap();

        // Capture a valid review before the unrelated claim appears (TOCTOU test).
        let ready_preview =
            preview_removal_with_registry(Arc::clone(&opener), &registry, worktree.id)
                .await
                .unwrap();
        assert_eq!(ready_preview.preview.blocker, None);
        let prior_review = ready_preview.preview.review.unwrap();

        // Now an unrelated process (e.g., running Chat harness) acquires a ManagedWorktreeUse claim.
        let unrelated_claim = {
            let workspace = Workspace::open(&db).unwrap();
            workspace
                .acquire_managed_worktree_use(&worktree.path)
                .unwrap()
                .expect("expected active managed worktree use claim")
        };

        // Preview MUST report ActiveUse blocker and withhold review token.
        let blocked = preview_removal_with_registry(Arc::clone(&opener), &registry, worktree.id)
            .await
            .unwrap();
        assert_eq!(
            blocked.preview.blocker,
            Some(WorktreeRemovalBlocker::ActiveUse)
        );
        assert_eq!(blocked.preview.review, None);
        assert_eq!(blocked.running_terminals.len(), 1);

        // Even with a stale review + close_running_terminals=true, removal MUST refuse without killing the shell!
        let outcome = remove_with_registry(
            Arc::clone(&opener),
            &registry,
            worktree.id,
            prior_review,
            true,
            true,
        )
        .await
        .unwrap();
        assert_eq!(outcome, WorktreeRemovalOutcome::ReviewAgain);
        assert!(worktree.path.exists());
        assert_eq!(registry.running_for_owner(&owner).len(), 1);
        registry
            .write(&term.id, &echo_line("UNTOUCHED_BY_BLOCKED_REMOVE"))
            .unwrap();
        wait_for_output_contains(&mut rx, "UNTOUCHED_BY_BLOCKED_REMOVE", TEST_WAIT).await;

        // Once the unrelated claim drops, preview unblocks and confirmed removal succeeds.
        drop(unrelated_claim);
        let unblocked = preview_removal_with_registry(Arc::clone(&opener), &registry, worktree.id)
            .await
            .unwrap();
        assert_eq!(unblocked.preview.blocker, None);
        assert_eq!(unblocked.running_terminals.len(), 1);
        let outcome = remove_with_registry(
            Arc::clone(&opener),
            &registry,
            worktree.id,
            unblocked.preview.review.unwrap(),
            true,
            true,
        )
        .await
        .unwrap();
        assert_eq!(
            outcome,
            WorktreeRemovalOutcome::Removed {
                branch: "wt-unrelated-claim".into()
            }
        );
        assert!(!worktree.path.exists());
        assert!(registry.running_for_owner(&owner).is_empty());

        registry.shutdown_all().await;
    }

    #[tokio::test]
    async fn removal_barrier_rejects_new_shell_spawn_during_cleanup() {
        let (_dir, _db, worktree, outside, registry, _opener) =
            setup_worktree_fixture("wt-barrier");
        let sub = worktree.path.join("packages/sub");
        let wt_str = worktree.path.to_str().unwrap().to_owned();

        let owner1 = MainObjectOwner::Ticket {
            id: "T-BARRIER-1".into(),
        };
        let owner2 = MainObjectOwner::Ticket {
            id: "T-BARRIER-2".into(),
        };
        let owner3 = MainObjectOwner::Plan {
            id: "P-BARRIER-OUT".into(),
        };

        let (s1, _r1) = channel_sink();
        registry
            .spawn(owner1, Some(wt_str.clone()), 80, 24, s1)
            .await
            .unwrap();

        // Acquire per-worktree removal barrier.
        let barrier = registry.begin_worktree_removal(&wt_str).await;

        // Attempting to spawn into the worktree root or a subdirectory is rejected cleanly.
        let (s_root, _r_root) = channel_sink();
        let root_err = registry
            .spawn(owner2.clone(), Some(wt_str.clone()), 80, 24, s_root)
            .await
            .expect_err("spawn in worktree root must be rejected while barrier is held");
        assert!(
            root_err.message.contains("being removed"),
            "unexpected error: {}",
            root_err.message
        );

        let (s_sub, _r_sub) = channel_sink();
        let sub_err = registry
            .spawn(
                owner2.clone(),
                Some(sub.to_str().unwrap().to_owned()),
                80,
                24,
                s_sub,
            )
            .await
            .expect_err("spawn in worktree subdir must be rejected while barrier is held");
        assert!(
            sub_err.message.contains("being removed"),
            "unexpected error: {}",
            sub_err.message
        );

        // Spawning outside the worktree is NOT blocked by this worktree's barrier.
        let (s_out, _r_out) = channel_sink();
        let outside_term = registry
            .spawn(
                owner3,
                Some(outside.to_str().unwrap().to_owned()),
                80,
                24,
                s_out,
            )
            .await
            .unwrap();
        assert_eq!(registry.running_in_folder(&wt_str).len(), 1);

        let closed = registry
            .stop_terminals_in_folder_during_removal(&wt_str, &barrier)
            .await
            .unwrap();
        assert_eq!(closed, 1);
        assert!(registry.running_in_folder(&wt_str).is_empty());
        drop(barrier);

        // Outside shell is still alive; after barrier drops (and worktree still exists), spawning works again.
        assert_eq!(registry.list(None).len(), 1);
        assert_eq!(registry.list(None)[0].id, outside_term.id);

        registry.shutdown_all().await;
    }
}
