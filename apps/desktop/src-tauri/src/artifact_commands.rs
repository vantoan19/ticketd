//! Artifacts: deliverables saved as complete versions of exact Files.

use crate::artifact_organize_commands::ArtifactOwnerInput;
use crate::chat_commands::ChatBridge;
use crate::{BridgeFailure, open_workspace};
use serde::{Deserialize, Serialize};
use ticketd_core::{
    ArtifactCard, ArtifactCleanup, ArtifactEdit, ArtifactFeedback, ArtifactLibraryFilters,
    ArtifactLibraryPage, ArtifactLibraryQuery, ArtifactPin, ArtifactReleaseOutcome,
    ArtifactSaveOptions, ArtifactSaveStatus, ArtifactSource, ArtifactType, ArtifactView,
    ArtifactViewVersion, ChatArtifact, ChatArtifactFile, ChatFileCopy, NewArtifact,
    NewArtifactMember, Workspace,
};

/// Where a saved File comes from: one the Workspace already manages, one chosen on disk,
/// or a private file of a Chat, which this save copies in.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ArtifactSourceInput {
    File {
        id: String,
    },
    Path {
        path: String,
    },
    ChatFile {
        chat_id: String,
        file: ChatArtifactFile,
    },
    StepPicture {
        chat_id: String,
        id: String,
    },
}

impl ArtifactSourceInput {
    /// The member source, with the copy that holds a Chat file's bytes until saved.
    fn resolve(
        self,
        workspace: &Workspace,
        bridge: &ChatBridge,
    ) -> Result<(ArtifactSource, Option<ChatFileCopy>), ticketd_core::Error> {
        Ok(match self {
            Self::File { id } => (ArtifactSource::File { id, revision: None }, None),
            Self::Path { path } => (ArtifactSource::Path(path.into()), None),
            Self::ChatFile { chat_id, file } => {
                let copy = workspace.chat_file_copy(&chat_id, &file)?;
                (copy.source.clone(), Some(copy))
            }
            Self::StepPicture { chat_id, id } => {
                let bytes = bridge
                    .step_picture_original(&chat_id, &id)
                    .map_err(|failure| ticketd_core::Error::Artifact(failure.message))?;
                if bytes.is_empty() {
                    return Err(ticketd_core::Error::Artifact(
                        "The picture is no longer available.".into(),
                    ));
                }
                let copy = workspace.chat_step_picture_copy(&chat_id, &id, &bytes)?;
                (copy.source.clone(), Some(copy))
            }
        })
    }
}

/// A new Artifact of one File.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
pub(crate) struct ArtifactSaveInput {
    title: String,
    artifact_type: ArtifactType,
    source: ArtifactSourceInput,
    /// A record to link the new Artifact to.
    link: Option<ArtifactOwnerInput>,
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
fn artifact_feedback(discussion_id: String) -> Result<Vec<ArtifactFeedback>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_feedback(&discussion_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_version_feedback(
    id: String,
    version_id: String,
) -> Result<Vec<ArtifactFeedback>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_version_feedback(&id, &version_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn chat_artifacts(chat_id: String) -> Result<Vec<ChatArtifact>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.chat_artifacts(&chat_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_card(id: String, version_id: String) -> Result<Option<ArtifactCard>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_card(&id, &version_id))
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
        ArtifactSourceInput::ChatFile { chat_id, file } => open_workspace()
            .and_then(|w| w.chat_artifact_save_options(&chat_id, &file))
            .map_err(BridgeFailure::from),
        ArtifactSourceInput::StepPicture { chat_id, .. } => open_workspace()
            .and_then(|w| w.chat_artifact_save_options_for_name(&chat_id, "screenshot.png".into()))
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
                links: Vec::new(),
            })
        }
    }
}

#[tauri::command]
fn save_artifact(
    bridge: tauri::State<'_, ChatBridge>,
    request_id: String,
    input: ArtifactSaveInput,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let (source, _copy) = input.source.resolve(&w, &bridge)?;
            let saved = w.save_artifact(
                &request_id,
                NewArtifact {
                    title: input.title,
                    summary: None,
                    artifact_type: input.artifact_type,
                    members: vec![NewArtifactMember {
                        name: None,
                        role: "primary".into(),
                        source,
                    }],
                    primary: None,
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )?;
            // A retry replays the save above and then makes the same link.
            if let Some(owner) = input.link {
                w.link_artifact(&saved.id, &owner.into(), &ArtifactPin::Default, None)?;
            }
            w.artifact_view(&saved.id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn add_artifact_version(
    bridge: tauri::State<'_, ChatBridge>,
    request_id: String,
    id: String,
    expected_version_id: String,
    source: ArtifactSourceInput,
) -> Result<ArtifactVersionSave, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let (source, _copy) = source.resolve(&w, &bridge)?;
            let save =
                w.replace_artifact_primary(&request_id, &id, &expected_version_id, source, None)?;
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

/// Save the next version with the Files of an earlier one.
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

/// Save the next version with current's Files and what a saved draft changed.
#[tauri::command]
fn artifact_apply_draft(
    request_id: String,
    id: String,
    draft_version_id: String,
    expected_version_id: String,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.apply_artifact_draft(
                &request_id,
                &id,
                &draft_version_id,
                &expected_version_id,
                None,
            )?;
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
    artifact_feedback: blocking,
    artifact_version_feedback: blocking,
    chat_artifacts: blocking,
    artifact_card: blocking,
    artifact_versions: blocking,
    artifact_save_options: blocking,
    save_artifact: blocking,
    add_artifact_version: blocking,
    edit_artifact: blocking,
    set_artifact_favorite: blocking,
    set_artifact_archived: blocking,
    artifact_approve: blocking,
    artifact_restore: blocking,
    artifact_apply_draft: blocking,
    artifact_choose: blocking,
    artifact_save_alternative: blocking,
    artifact_cleanup: blocking,
    artifact_release_size: blocking,
    artifact_release: blocking,
];
