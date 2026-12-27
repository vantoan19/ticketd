use crate::{BridgeFailure, open_workspace};
use std::collections::BTreeMap;
use ticketd_core::{
    Plan, PlanCountOutcome, PlanTicketMove, PlanView, Ticket, WriteRequest, WriteResult,
};

#[tauri::command]
fn move_plan_tickets(
    references: Vec<String>,
    from_plan_id: Option<String>,
    to_plan_id: Option<String>,
    skip_conflicts: bool,
    request_id: String,
) -> Result<PlanTicketMove, BridgeFailure> {
    match open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::MovePlanTickets {
                    references,
                    from_plan_id,
                    to_plan_id,
                    skip_conflicts,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::PlanTicketMove(result) => Ok(result),
        _ => Err(BridgeFailure::plain("Unexpected Plan move result")),
    }
}

#[tauri::command]
fn list_plans(limit: Option<u32>, offset: Option<u32>) -> Result<Vec<Plan>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.list_plans_bounded(true, limit.map(|value| value.min(100)), offset.unwrap_or(0))
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn active_plan_counts(
    ids: Vec<String>,
) -> Result<BTreeMap<String, PlanCountOutcome>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.active_plan_counts(&ids))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_plan_document(
    plan_id: String,
    document_id: String,
    present: bool,
    request_id: String,
) -> Result<Plan, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetPlanDocument {
                    plan_id,
                    document_id,
                    present,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Plan(plan) => Ok(plan),
        _ => Err("Unexpected Plan result".into()),
    }
}

#[tauri::command]
fn set_plan_spec(
    plan_id: String,
    document_id: Option<String>,
    request_id: String,
) -> Result<Plan, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetPlanSpec {
                    plan_id,
                    document_id,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Plan(plan) => Ok(plan),
        _ => Err("Unexpected Plan result".into()),
    }
}

#[tauri::command]
fn show_plan(
    id: String,
    limit: Option<u32>,
    offset: Option<u32>,
    include_members: Option<bool>,
    work_summary: Option<bool>,
) -> Result<PlanView, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            let offset = offset.unwrap_or(0);
            let include_members = include_members.unwrap_or(true);
            if work_summary.unwrap_or(false) {
                w.show_plan_index(&id)
            } else if limit.is_none() && offset == 0 && include_members {
                w.show_plan_overview(&id)
            } else {
                w.show_plan_bounded(
                    &id,
                    limit.map(|value| value.min(501)),
                    offset,
                    include_members,
                )
            }
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn plan_flow(id: String) -> Result<ticketd_core::PlanFlow, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.plan_flow(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn plan_activity(id: String, limit: u32) -> Result<Vec<ticketd_core::PlanActivity>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.latest_plan_activity(&id, limit))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn plan_files(id: String) -> Result<Vec<ticketd_core::PlanTicketFiles>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.plan_files(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn open_plan_pull_request(
    app: tauri::AppHandle,
    id: String,
    url: String,
) -> Result<(), BridgeFailure> {
    use tauri_plugin_opener::OpenerExt;

    let current = open_workspace()
        .and_then(|workspace| workspace.plan_pull_request(&id))
        .map_err(BridgeFailure::from)?;
    if current.as_deref() != Some(url.as_str()) {
        return Err(
            "The Plan's pull request changed. Reopen the Plan to see the current link.".into(),
        );
    }
    let parsed: tauri::Url = url
        .parse()
        .map_err(|_| BridgeFailure::from("The pull request link is invalid"))?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.has_host()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("The pull request link is invalid".into());
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|_| "Could not open the pull request in the browser".into())
}

#[tauri::command]
fn create_plan(name: String) -> Result<Plan, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.create_plan(&name))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn change_plan(
    id: String,
    name: Option<String>,
    archived: Option<bool>,
) -> Result<Plan, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.change_plan(&id, name.as_deref(), archived))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_plan_purpose(id: String, purpose: String) -> Result<Plan, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.set_plan_purpose(&id, &purpose))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_plan(reference: String, plan: Option<String>) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.set_plan(&reference, plan.as_deref(), None))
        .map_err(BridgeFailure::from)
}

command_family![
    list_plans: blocking,
    active_plan_counts: blocking,
    show_plan: blocking,
    plan_flow: blocking,
    plan_activity: blocking,
    plan_files: blocking,
    open_plan_pull_request: blocking,
    set_plan_document: blocking,
    set_plan_spec: blocking,
    create_plan: blocking,
    change_plan: blocking,
    set_plan_purpose: blocking,
    set_plan: blocking,
    move_plan_tickets: blocking,
];
