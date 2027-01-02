//! A Plan's review: ticket by ticket or once. Only the app chooses and answers.

use super::{BridgeFailure, open_workspace};
use ticketd_core::{PlanReview, PlanReviewChange, WaitingPlanReport};

#[tauri::command]
fn plan_review(plan_id: String) -> Result<PlanReview, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.plan_review(&plan_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn change_plan_review(
    request_id: String,
    plan_id: String,
    change: PlanReviewChange,
) -> Result<PlanReview, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.change_plan_review(&request_id, &plan_id, change))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn waiting_plan_reports() -> Result<Vec<WaitingPlanReport>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.waiting_plan_reports())
        .map_err(BridgeFailure::from)
}

command_family![
    plan_review: blocking,
    change_plan_review: blocking,
    waiting_plan_reports: blocking,
];
