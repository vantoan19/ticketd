//! Tauri commands for a version while it is written (ADR 0062).

use crate::{BridgeFailure, open_workspace};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ticketd_core::{
    ArtifactAttempt, ArtifactAttemptDetail, ArtifactAttemptFinish, ArtifactCombined,
    ArtifactCombinedSave, ArtifactLibraryAttempt, ArtifactLibraryQuery, ArtifactSaveStatus,
    CombineSide,
};

/// Where a save that met a newer version should go.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum ArtifactAttemptChoice {
    /// Save onto the version that is current now.
    Onto { version_id: String },
    /// Keep current and make a separate Artifact.
    Alternative { title: String },
    /// Save the combined result the person looked at onto `version_id`.
    Combined {
        version_id: String,
        candidate: String,
        decisions: BTreeMap<String, CombineSide>,
    },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct ArtifactAttemptSaved {
    /// `saved`, `unchanged`, or `conflict` when current moved again.
    #[cfg_attr(test, ts(type = "\"saved\" | \"unchanged\" | \"conflict\""))]
    status: ArtifactSaveStatus,
    artifact_id: String,
    version_id: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct ArtifactAttemptRetried {
    /// `conflict` when current moved on: nothing was saved and the attempt is kept.
    #[cfg_attr(test, ts(type = "\"saved\" | \"unchanged\" | \"conflict\""))]
    status: ArtifactSaveStatus,
}

#[tauri::command]
fn artifact_attempts(artifact_id: Option<String>) -> Result<Vec<ArtifactAttempt>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_attempts(artifact_id.as_deref()))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_library_attempts(
    query: ArtifactLibraryQuery,
) -> Result<Vec<ArtifactLibraryAttempt>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_library_attempts(&query))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn artifact_attempt(id: String) -> Result<ArtifactAttemptDetail, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.artifact_attempt(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn stop_artifact_attempt(id: String) -> Result<ArtifactAttempt, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.stop_artifact_attempt(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn retry_artifact_attempt(id: String) -> Result<ArtifactAttemptRetried, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.retry_artifact_attempt(&id))
        .map(|status| ArtifactAttemptRetried { status })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn finish_artifact_attempt(
    request_id: String,
    id: String,
    choice: ArtifactAttemptChoice,
) -> Result<ArtifactAttemptSaved, BridgeFailure> {
    let finish = match choice {
        ArtifactAttemptChoice::Onto { version_id } => ArtifactAttemptFinish {
            expected_version_id: Some(version_id),
            ..ArtifactAttemptFinish::default()
        },
        ArtifactAttemptChoice::Alternative { title } => ArtifactAttemptFinish {
            alternative: true,
            title: Some(title),
            ..ArtifactAttemptFinish::default()
        },
        ArtifactAttemptChoice::Combined {
            version_id,
            candidate,
            decisions,
        } => ArtifactAttemptFinish {
            expected_version_id: Some(version_id),
            combined: Some(ArtifactCombinedSave {
                candidate,
                decisions,
            }),
            ..ArtifactAttemptFinish::default()
        },
    };
    let saved = open_workspace()
        .and_then(|mut w| w.save_failed_artifact_attempt_as(&request_id, &id, finish))
        .map_err(BridgeFailure::from)?;
    Ok(ArtifactAttemptSaved {
        status: saved.status,
        artifact_id: saved.artifact.id,
        version_id: saved.artifact.version.id,
    })
}

/// What an unfinished Design and current make together, written as its candidate.
#[tauri::command]
fn combine_artifact_attempt(
    id: String,
    decisions: BTreeMap<String, CombineSide>,
) -> Result<ArtifactCombined, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.combine_artifact_attempt(&id, &decisions))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn discard_artifact_attempt(id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.discard_artifact_attempt(&id))
        .map_err(BridgeFailure::from)
}

command_family![
    artifact_attempts: blocking,
    artifact_library_attempts: blocking,
    artifact_attempt: blocking,
    stop_artifact_attempt: blocking,
    retry_artifact_attempt: blocking,
    finish_artifact_attempt: blocking,
    combine_artifact_attempt: blocking,
    discard_artifact_attempt: blocking,
];
