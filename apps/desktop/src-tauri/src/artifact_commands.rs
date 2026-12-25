//! Artifacts: deliverables saved as complete versions of exact Files.

use crate::{BridgeFailure, open_workspace};
use serde::{Deserialize, Serialize};
use ticketd_core::{
    ArtifactCleanup, ArtifactEdit, ArtifactLibraryFilters, ArtifactLibraryPage,
    ArtifactLibraryQuery, ArtifactReleaseOutcome, ArtifactSaveOptions, ArtifactSaveStatus,
    ArtifactSource, ArtifactType, ArtifactView, ArtifactViewVersion, NewArtifact,
    NewArtifactMember,
};

/// Where a saved File comes from: one the Workspace already manages, or one chosen on disk.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ArtifactSourceInput {
    File { id: String },
    Path { path: String },
}

impl From<ArtifactSourceInput> for ArtifactSource {
    fn from(source: ArtifactSourceInput) -> Self {
        match source {
            ArtifactSourceInput::File { id } => Self::File { id, revision: None },
            ArtifactSourceInput::Path { path } => Self::Path(path.into()),
        }
    }
}

/// A new Artifact of one File.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
pub(crate) struct ArtifactSaveInput {
    title: String,
    artifact_type: ArtifactType,
    source: ArtifactSourceInput,
}

/// A change to an Artifact that adds no version.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
pub(crate) struct ArtifactEditInput {
    title: Option<String>,
    summary: Option<String>,
    #[serde(default)]
    add_tags: Vec<String>,
    #[serde(default)]
    remove_tags: Vec<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct ArtifactVersionSave {
    /// `saved`, `unchanged`, or `conflict` when a newer version is current.
    #[cfg_attr(test, ts(type = "\"saved\" | \"unchanged\" | \"conflict\""))]
    status: ArtifactSaveStatus,
    view: ArtifactView,
    /// On a conflict, the version that keeps the person's save beside current.
    draft_version_id: Option<String>,
}

#[tauri::command]
fn artifact_library(query: ArtifactLibraryQuery) -> Result<ArtifactLibraryPage, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_library(&query))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_library_filters() -> Result<ArtifactLibraryFilters, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_library_filters())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_open(id: String, version_id: Option<String>) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_view(&id, version_id.as_deref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_versions(id: String) -> Result<Vec<ArtifactViewVersion>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_view_versions(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_save_options(
    source: ArtifactSourceInput,
) -> Result<ArtifactSaveOptions, BridgeFailure> {
    match source {
        ArtifactSourceInput::File { id } => open_workspace()
            .and_then(|w| w.artifact_save_options(&id))
            .map_err(BridgeFailure::from),
        ArtifactSourceInput::Path { path } => {
            let filename = std::path::Path::new(&path)
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .ok_or_else(|| BridgeFailure::plain("Choose a file."))?;
            Ok(ArtifactSaveOptions {
                suggested_type: ArtifactType::suggest(&filename),
                filename,
                owner: None,
                continuations: Vec::new(),
            })
        }
    }
}

#[tauri::command]
fn save_artifact(
    request_id: String,
    input: ArtifactSaveInput,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let saved = w.save_artifact(
                &request_id,
                NewArtifact {
                    title: input.title,
                    summary: None,
                    artifact_type: input.artifact_type,
                    members: vec![NewArtifactMember {
                        name: None,
                        role: "primary".into(),
                        source: input.source.into(),
                    }],
                    primary: None,
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )?;
            w.artifact_view(&saved.id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_artifact_version(
    request_id: String,
    id: String,
    expected_version_id: String,
    source: ArtifactSourceInput,
) -> Result<ArtifactVersionSave, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let save = w.replace_artifact_primary(
                &request_id,
                &id,
                &expected_version_id,
                source.into(),
                None,
            )?;
            Ok(ArtifactVersionSave {
                status: save.status,
                draft_version_id: (save.status == ArtifactSaveStatus::Conflict)
                    .then(|| save.artifact.version.id.clone()),
                view: w.artifact_view(&id, None)?,
            })
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_artifact_favorite(id: String, favorite: bool) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.set_artifact_favorite(&id, favorite)?;
            w.artifact_view(&id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_artifact_archived(id: String, archived: bool) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.set_artifact_archived(&id, archived)?;
            w.artifact_view(&id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn edit_artifact(id: String, edit: ArtifactEditInput) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.edit_artifact(
                &id,
                ArtifactEdit {
                    title: edit.title,
                    summary: edit.summary,
                    add_tags: edit.add_tags,
                    remove_tags: edit.remove_tags,
                },
            )?;
            w.artifact_view(&id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_approve(
    request_id: String,
    id: String,
    version_id: String,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.accept_artifact(&request_id, &id, &version_id, None)?;
            w.artifact_view(&id, Some(&version_id))
        })
        .map_err(BridgeFailure::from)
}

/// Save the next version with the Files of an earlier one, or of a saved draft.
#[tauri::command]
fn artifact_restore(
    request_id: String,
    id: String,
    version_id: String,
    expected_version_id: String,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.restore_artifact(&request_id, &id, &version_id, &expected_version_id, None)?;
            w.artifact_view(&id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_choose(
    request_id: String,
    id: String,
    version_id: String,
    seen: Vec<String>,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.choose_artifact_version(&request_id, &id, &version_id, &seen, None)?;
            w.artifact_view(&id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_save_alternative(
    request_id: String,
    id: String,
    version_id: String,
    title: String,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let saved = w.save_artifact_alternative(&request_id, &id, &version_id, &title)?;
            w.artifact_view(&saved.id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_cleanup(id: String) -> Result<ArtifactCleanup, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_cleanup(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_release_size(id: String, version_ids: Vec<String>) -> Result<u64, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_release_size(&id, &version_ids))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_release(
    request_id: String,
    id: String,
    version_ids: Vec<String>,
) -> Result<ArtifactReleaseOutcome, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.release_artifact_versions(&request_id, &id, &version_ids, None))
        .map_err(BridgeFailure::from)
}

command_family![
    artifact_library: blocking,
    artifact_library_filters: blocking,
    artifact_open: blocking,
    artifact_versions: blocking,
    artifact_save_options: blocking,
    save_artifact: blocking,
    add_artifact_version: blocking,
    edit_artifact: blocking,
    set_artifact_favorite: blocking,
    set_artifact_archived: blocking,
    artifact_approve: blocking,
    artifact_restore: blocking,
    artifact_choose: blocking,
    artifact_save_alternative: blocking,
    artifact_cleanup: blocking,
    artifact_release_size: blocking,
    artifact_release: blocking,
];
