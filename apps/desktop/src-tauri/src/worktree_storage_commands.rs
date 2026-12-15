use std::collections::HashMap;

use serde::Serialize;
use tauri_plugin_opener::OpenerExt;
use ticketd_core::{
    ManagedWorktree, WorktreeAvailability, WorktreeRemovalOutcome, WorktreeRemovalPreview,
    WorktreeStorageMeasurement,
};
use uuid::Uuid;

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

#[tauri::command]
pub async fn worktree_storage_list() -> Result<Vec<StorageWorktree>, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(|| {
        let workspace = open_workspace()?;
        let projects: HashMap<_, _> = workspace
            .list_projects()?
            .into_iter()
            .map(|project| (project.id, (project.name, project.archived)))
            .collect();
        Ok(workspace
            .managed_worktrees()?
            .into_iter()
            .map(|worktree| {
                let project = projects.get(&worktree.project_id);
                StorageWorktree {
                    in_use: if worktree.availability == WorktreeAvailability::Available {
                        workspace.managed_worktree_in_use(worktree.id).ok()
                    } else {
                        None
                    },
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

#[tauri::command]
pub async fn worktree_storage_measure(
    ids: Vec<Uuid>,
) -> Result<Vec<StorageMeasurement>, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        ids.into_iter()
            .map(|id| {
                let measurement = open_workspace()?.measure_managed_worktree(id)?;
                Ok(StorageMeasurement { id, measurement })
            })
            .collect()
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command(async)]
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

#[tauri::command]
pub async fn worktree_storage_preview_removal(
    id: Uuid,
) -> Result<WorktreeRemovalPreview, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(open_workspace()?.preview_managed_worktree_removal(id)?)
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command]
pub async fn worktree_storage_remove(
    id: Uuid,
    review: String,
    acknowledge_ignored: bool,
) -> Result<WorktreeRemovalOutcome, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        Ok(open_workspace()?.remove_managed_worktree(id, &review, acknowledge_ignored)?)
    })
    .await
    .map_err(BridgeFailure::from)?
}

command_family![
    worktree_storage_list,
    worktree_storage_measure,
    worktree_storage_open_folder,
    worktree_storage_preview_removal,
    worktree_storage_remove,
];
