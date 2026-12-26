//! Artifacts in the Workspace's work: links, `ticketd://artifact/` links and the review
//! of older Files.

use crate::{BridgeFailure, open_workspace};
use serde::{Deserialize, Serialize};
use ticketd_core::{
    ArtifactGroupingPlan, ArtifactGroupingResult, ArtifactGroupingUndo, ArtifactOlderChoice,
    ArtifactOlderCount, ArtifactOlderFiles, ArtifactOwner, ArtifactPin, ArtifactResolution,
    ArtifactType, ArtifactView,
};

/// A record an Artifact is linked from.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", content = "record", rename_all = "snake_case")]
pub(crate) enum ArtifactOwnerInput {
    Ticket(String),
    Plan(String),
    Document(String),
}

impl From<ArtifactOwnerInput> for ArtifactOwner {
    fn from(owner: ArtifactOwnerInput) -> Self {
        match owner {
            ArtifactOwnerInput::Ticket(record) => Self::Ticket(record),
            ArtifactOwnerInput::Plan(record) => Self::Plan(record),
            ArtifactOwnerInput::Document(record) => Self::Document(record),
        }
    }
}

/// An Artifact that a record lists.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct ArtifactLinked {
    id: String,
    /// Absent when this Workspace does not have the Artifact.
    title: Option<String>,
    artifact_type: Option<ArtifactType>,
    /// The number the link pins; absent when it follows current.
    pinned: Option<u32>,
    /// What following the row opens.
    uri: String,
}

/// Where a `ticketd://artifact/` link leads.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct ArtifactLinkTarget {
    title: Option<String>,
    current_version_id: Option<String>,
    resolution: ArtifactResolution,
}

#[tauri::command]
fn link_artifact(
    id: String,
    owner: ArtifactOwnerInput,
    version_id: Option<String>,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            let pin = version_id.map_or(ArtifactPin::Default, ArtifactPin::Version);
            w.link_artifact(&id, &owner.into(), &pin, None)?;
            w.artifact_view(&id, None)
        })
        .map_err(BridgeFailure::from)
}

/// `version_id` names the pinned link; empty for the one that follows current.
#[tauri::command]
fn unlink_artifact(
    id: String,
    owner: ArtifactOwnerInput,
    version_id: String,
) -> Result<ArtifactView, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.unlink_artifact(&id, &owner.into(), Some(&version_id))?;
            w.artifact_view(&id, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn linked_artifacts(owner: ArtifactOwnerInput) -> Result<Vec<ArtifactLinked>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            Ok(w.linked_artifacts(&owner.into())?
                .into_iter()
                .filter_map(|artifact| {
                    // A link that follows current stands for the Artifact; a pin only
                    // when there is no other.
                    let reference = artifact
                        .references
                        .iter()
                        .find(|reference| reference.pinned_version_id.is_none())
                        .or(artifact.references.first())?;
                    let pinned = match (&reference.pinned_version_id, &reference.target) {
                        (Some(_), ticketd_core::ArtifactTarget::Version { number, .. })
                        | (Some(_), ticketd_core::ArtifactTarget::Released { number, .. }) => {
                            Some(*number)
                        }
                        _ => None,
                    };
                    Some(ArtifactLinked {
                        uri: reference.uri.clone(),
                        pinned,
                        id: artifact.id,
                        title: artifact.title,
                        artifact_type: artifact.artifact_type,
                    })
                })
                .collect())
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn resolve_artifact_link(uri: String) -> Result<ArtifactLinkTarget, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            let resolution = w.resolve_artifact_uri(&uri)?;
            // A missing Artifact has no name; the resolution already says it is missing.
            let artifact = w.artifact(&resolution.artifact_id, None).ok();
            Ok(ArtifactLinkTarget {
                current_version_id: artifact.as_ref().map(|a| a.current_version_id.clone()),
                title: artifact.map(|a| a.title),
                resolution,
            })
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_older_count() -> Result<ArtifactOlderCount, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_older_count())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_older_files() -> Result<ArtifactOlderFiles, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_older_files())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn group_older_files(
    request_id: String,
    choices: Vec<ArtifactOlderChoice>,
) -> Result<ArtifactGroupingResult, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.confirm_artifact_groups(&request_id, ArtifactGroupingPlan::reviewed(choices)?, None)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn undo_artifact_grouping(id: String) -> Result<ArtifactGroupingUndo, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.undo_artifact_grouping(&id))
        .map_err(BridgeFailure::from)
}

command_family![
    link_artifact: blocking,
    unlink_artifact: blocking,
    linked_artifacts: blocking,
    resolve_artifact_link: blocking,
    artifact_older_count: blocking,
    artifact_older_files: blocking,
    group_older_files: blocking,
    undo_artifact_grouping: blocking,
];
