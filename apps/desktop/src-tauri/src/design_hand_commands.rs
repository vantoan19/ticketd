//! A Design's edits by hand: the draft on this computer, and saving it as a version.

use tauri::{AppHandle, Emitter as _};
use ticketd_core::{
    CombineSide, DesignControlValue, DesignEdit, DesignHand, DesignHandSave, DesignWords,
};

use crate::{BridgeFailure, open_workspace};

/// Told to every window when the edits of the Design it names changed.
const CHANGED: &str = "design-hand-changed";

fn changed(app: &AppHandle, artifact_id: &str) {
    if app.emit(CHANGED, artifact_id).is_err() {
        tracing::warn!("could not tell the windows that a Design's edits changed");
    }
}

#[tauri::command]
fn design_hand(artifact_id: String) -> Result<Option<DesignHand>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_hand(&artifact_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn design_hand_keep(
    app: AppHandle,
    artifact_id: String,
    version_id: String,
    edits: Vec<DesignEdit>,
) -> Result<DesignHand, BridgeFailure> {
    let hand = open_workspace()
        .and_then(|mut workspace| workspace.keep_design_hand(&artifact_id, &version_id, edits))
        .map_err(BridgeFailure::from)?;
    changed(&app, &artifact_id);
    Ok(hand)
}

/// Undo with `back`, or redo.
#[tauri::command]
fn design_hand_step(
    app: AppHandle,
    artifact_id: String,
    back: bool,
) -> Result<Option<DesignHand>, BridgeFailure> {
    let hand = open_workspace()
        .and_then(|mut workspace| workspace.step_design_hand(&artifact_id, back))
        .map_err(BridgeFailure::from)?;
    changed(&app, &artifact_id);
    Ok(hand)
}

/// Whether the words shown at `address` can be changed in place.
#[tauri::command]
fn design_words(
    artifact_id: String,
    version_id: String,
    screen: String,
    words: String,
    address: String,
) -> Result<DesignWords, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            workspace.design_words(&artifact_id, &version_id, &screen, &words, &address)
        })
        .map_err(BridgeFailure::from)
}

/// What the controls of a screen find in its page.
#[tauri::command]
fn design_controls(
    artifact_id: String,
    version_id: String,
    screen: String,
) -> Result<Vec<DesignControlValue>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.design_controls(&artifact_id, &version_id, &screen))
        .map_err(BridgeFailure::from)
}

/// Takes the steps that a Cancel gives up out of the draft.
#[tauri::command]
fn design_hand_drop(
    app: AppHandle,
    artifact_id: String,
    edits: Vec<DesignEdit>,
) -> Result<Option<DesignHand>, BridgeFailure> {
    let hand = open_workspace()
        .and_then(|mut workspace| workspace.drop_design_hand(&artifact_id, &edits))
        .map_err(BridgeFailure::from)?;
    changed(&app, &artifact_id);
    Ok(hand)
}

/// Takes a side on something the draft and a newer version both changed.
#[tauri::command]
fn design_hand_decide(
    app: AppHandle,
    artifact_id: String,
    choice: String,
    side: CombineSide,
) -> Result<Option<DesignHand>, BridgeFailure> {
    let hand = open_workspace()
        .and_then(|mut workspace| workspace.decide_design_hand(&artifact_id, &choice, side))
        .map_err(BridgeFailure::from)?;
    changed(&app, &artifact_id);
    Ok(hand)
}

#[tauri::command]
fn design_hand_discard(app: AppHandle, artifact_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.discard_design_hand(&artifact_id))
        .map_err(BridgeFailure::from)?;
    changed(&app, &artifact_id);
    Ok(())
}

#[tauri::command]
fn design_hand_save(
    app: AppHandle,
    request_id: String,
    artifact_id: String,
    note: String,
) -> Result<DesignHandSave, BridgeFailure> {
    let saved = open_workspace()
        .and_then(|mut workspace| workspace.save_design_hand(&request_id, &artifact_id, &note))
        .map_err(BridgeFailure::from)?;
    changed(&app, &artifact_id);
    Ok(saved)
}

command_family![
    design_hand: blocking,
    design_hand_keep: blocking,
    design_hand_step: blocking,
    design_hand_discard: blocking,
    design_hand_save: blocking,
    design_hand_decide: blocking,
    design_words: blocking,
    design_controls: blocking,
    design_hand_drop: blocking,
];
