//! Commands for proposed changes and configuration history. The rules live in the
//! core; these translate.

use ticketd_core::{AppliedChange, Proposal, ProposalReview, Revision};

use crate::open_workspace;

#[tauri::command]
pub fn proposal_list() -> Result<Vec<Proposal>, String> {
    open_workspace()
        .and_then(|workspace| workspace.proposals(false))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn proposal_review(id: String) -> Result<ProposalReview, String> {
    open_workspace()
        .and_then(|workspace| workspace.review_proposal(&id))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn proposal_accept(id: String, seen: String) -> Result<AppliedChange, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.accept_proposal(&id, &seen))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn proposal_decline(id: String) -> Result<Proposal, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.decline_proposal(&id))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn revision_list(target_id: String) -> Result<Vec<Revision>, String> {
    open_workspace()
        .and_then(|workspace| workspace.revisions(&target_id))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn revision_restore(id: String) -> Result<AppliedChange, String> {
    open_workspace()
        .and_then(|mut workspace| workspace.restore_revision(&id))
        .map_err(|error| error.to_string())
}

command_family![
    proposal_list: blocking,
    proposal_review: blocking,
    proposal_accept: blocking,
    proposal_decline: blocking,
    revision_list: blocking,
    revision_restore: blocking,
];
