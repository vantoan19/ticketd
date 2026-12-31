//! The brief of a handover: the excerpts the next Agent is told, as the person reads and
//! changes them. The rules are core's.

use ticketd_core::{BriefEdit, HandoverBrief};

use crate::{BridgeFailure, open_workspace};

#[tauri::command]
fn chat_handover_brief(handover_id: String) -> Result<HandoverBrief, BridgeFailure> {
    Ok(open_workspace()?.chat_handover_brief(&handover_id)?)
}

/// Saved as they are made. Two windows: the last change of one excerpt stays, and the
/// other excerpts are untouched.
#[tauri::command]
fn edit_chat_handover_brief(
    handover_id: String,
    edits: Vec<BriefEdit>,
) -> Result<HandoverBrief, BridgeFailure> {
    Ok(open_workspace()?.edit_chat_handover_brief(&handover_id, &edits)?)
}

command_family![chat_handover_brief: blocking, edit_chat_handover_brief: blocking];
