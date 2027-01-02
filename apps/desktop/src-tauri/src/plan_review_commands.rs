//! A Plan's review: ticket by ticket or once. Only the app chooses and answers.

use super::{BridgeFailure, open_workspace};
use ticketd_core::{
    PlanChangeRoute, PlanChangeTarget, PlanReview, PlanReviewChange, ReportSwitch,
    WaitingPlanReport,
};

#[tauri::command]
fn plan_review(plan_id: String) -> Result<PlanReview, BridgeFailure> {
    // The read that follows the last ticket's close may come before the runner
    // looked: put a due report in line, so the card does not offer to start it.
    open_workspace()
        .and_then(|mut w| {
            // While another write holds the Workspace the runner does it a little later.
            let _ = w.queue_step_arrivals();
            w.plan_review(&plan_id)
        })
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

#[tauri::command]
fn plan_change_route(
    plan_id: String,
    target: PlanChangeTarget,
) -> Result<PlanChangeRoute, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.plan_change_route(&plan_id, &target))
        .map_err(BridgeFailure::from)
}

/// The person starts the Agent that writes the report.
#[tauri::command]
fn start_plan_report(request_id: String, plan_id: String) -> Result<String, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.start_plan_report(&request_id, &plan_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn plan_report_switches() -> Result<Vec<ReportSwitch>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.plan_report_switches())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn switch_plan_report(plan_id: String, on: bool) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.switch_plan_report(&plan_id, on))
        .map_err(BridgeFailure::from)
}

command_family![
    plan_review: blocking,
    change_plan_review: blocking,
    waiting_plan_reports: blocking,
    plan_change_route: blocking,
    start_plan_report: blocking,
    plan_report_switches: blocking,
    switch_plan_report: blocking,
];
