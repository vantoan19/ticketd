use super::{BridgeFailure, open_workspace};
use crate::chat_commands::ChatBridge;
use crate::chats::{ChatFailure, TodayGiveInput, TodayGiven, TodayStartStatus};
use chrono::{Local, TimeZone};
use serde::Serialize;
use tauri::State;
use ticketd_core::{
    WriteRequest, WriteResult,
    today::{
        TodayAction, TodayBucket, TodayChange, TodayChoices, TodayCompletedTicket, TodayPastDay,
        TodayReminderChange, TodayRow, TodayTarget, TodayTicketWork, TodayUpcomingDay,
    },
};

#[derive(Serialize)]
struct TodayList {
    day: chrono::NaiveDate,
    next_read_ms: u64,
    rows: Vec<TodayRow>,
    device_id: String,
    device_label: Option<String>,
    ticket_work: Vec<TodayTicketWork>,
    completed_tickets: Vec<TodayCompletedTicket>,
}

#[tauri::command]
fn today_change_reminder(
    change: TodayReminderChange,
    action: Option<TodayAction>,
    request_id: String,
) -> Result<Option<TodayChange>, BridgeFailure> {
    match open_workspace()?.write(
        Some(&request_id),
        WriteRequest::TodayChangeReminder { change, action },
    )? {
        WriteResult::TodayReminder(result) => Ok(result),
        _ => Err(BridgeFailure::plain(
            "Unexpected Today reminder write result",
        )),
    }
}

#[tauri::command]
fn today_past(
    before: chrono::NaiveDate,
    offset: u32,
    limit: u32,
) -> Result<Vec<TodayPastDay>, BridgeFailure> {
    Ok(open_workspace()?.today_past(before, offset, limit.min(32))?)
}

#[tauri::command]
fn today_upcoming(after: chrono::NaiveDate) -> Result<Vec<TodayUpcomingDay>, BridgeFailure> {
    Ok(open_workspace()?.today_upcoming(after, Local::now())?)
}

#[tauri::command]
fn today_list(bucket: Option<TodayBucket>) -> Result<TodayList, BridgeFailure> {
    let workspace = open_workspace()?;
    let now = Local::now();
    let day = workspace.today_day(now)?;
    let next_read_ms = day
        .succ_opt()
        .and_then(|next| next.and_hms_opt(4, 0, 0))
        .and_then(|next| Local.from_local_datetime(&next).earliest())
        .map_or(60_000, |next| {
            (next - now).num_milliseconds().clamp(1_000, 86_400_000) as u64
        });
    let rows = workspace.today_desktop_rows(
        bucket.unwrap_or(TodayBucket::Date(day)),
        bucket.is_none(),
        now,
    )?;
    let next_read_ms = rows
        .iter()
        .filter_map(|row| row.reminder.as_ref())
        .filter(|reminder| !reminder.due)
        .filter_map(|reminder| chrono::DateTime::parse_from_rfc3339(&reminder.due_at).ok())
        .map(|due| (due.with_timezone(&Local) - now).num_milliseconds().max(1) as u64)
        .fold(next_read_ms, u64::min);
    let (device_id, device_label) = workspace.today_device()?;
    let (ticket_work, completed_tickets) = if bucket.is_none() {
        (
            workspace.today_ticket_work(now)?,
            workspace.today_completed_tickets(day, Local)?,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    Ok(TodayList {
        device_id,
        device_label,
        ticket_work,
        completed_tickets,
        day,
        next_read_ms,
        rows,
    })
}

#[tauri::command]
fn today_write(action: TodayAction, request_id: String) -> Result<TodayChange, BridgeFailure> {
    let mut workspace = open_workspace()?;
    match workspace.write(Some(&request_id), WriteRequest::Today { action })? {
        WriteResult::Today(change) => Ok(change),
        _ => Err(BridgeFailure::plain("Unexpected Today write result")),
    }
}

#[tauri::command]
fn today_defer_reviews(
    ids: Vec<String>,
    day: chrono::NaiveDate,
    undo: bool,
) -> Result<(), BridgeFailure> {
    let mut workspace = open_workspace()?;
    if undo {
        workspace.undo_reviews_deferred(&ids, day)?;
    } else {
        workspace.set_reviews_deferred(&ids, Some(day))?;
    }
    Ok(())
}

#[tauri::command]
fn today_choices(
    query: Option<String>,
    tickets_only: bool,
    offset: u32,
    limit: u32,
) -> Result<TodayChoices, BridgeFailure> {
    let workspace = open_workspace()?;
    Ok(match query {
        Some(query) => workspace.today_find(&query, tickets_only, offset, limit)?,
        None => workspace.today_ready(offset, limit)?,
    })
}

#[tauri::command]
fn today_add_many(
    targets: Vec<TodayTarget>,
    day: Option<TodayBucket>,
    request_id: String,
) -> Result<Vec<TodayChange>, BridgeFailure> {
    today_batch(WriteRequest::TodayAddMany { targets, day }, request_id)
}

#[tauri::command]
fn today_undo_many(batch: String, request_id: String) -> Result<Vec<TodayChange>, BridgeFailure> {
    today_batch(
        WriteRequest::TodayUndoMany { request_id: batch },
        request_id,
    )
}

#[tauri::command]
fn today_convert(
    row: String,
    ticket: String,
    request_id: String,
) -> Result<Vec<TodayChange>, BridgeFailure> {
    today_batch(WriteRequest::TodayConvert { row, ticket }, request_id)
}

fn today_batch(
    request: WriteRequest,
    request_id: String,
) -> Result<Vec<TodayChange>, BridgeFailure> {
    match open_workspace()?.write(Some(&request_id), request)? {
        WriteResult::TodayBatch(changes) => Ok(changes),
        _ => Err(BridgeFailure::plain("Unexpected Today batch result")),
    }
}

#[tauri::command]
async fn today_give(
    bridge: State<'_, ChatBridge>,
    input: TodayGiveInput,
) -> Result<TodayGiven, ChatFailure> {
    bridge.chats().give_today(input).await
}

#[tauri::command]
fn today_give_status(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
) -> Result<TodayStartStatus, ChatFailure> {
    bridge.chats().today_start_status(&chat_id)
}

#[tauri::command]
fn today_planning(
    bridge: State<'_, ChatBridge>,
    day: chrono::NaiveDate,
) -> Result<crate::chats::PlanningView, ChatFailure> {
    bridge.chats().today_planning(day)
}

#[tauri::command]
fn today_planning_settings(
    settings: Option<ticketd_core::today::PlanningSettings>,
    prepare_hint: Option<bool>,
    dismiss_hint: Option<bool>,
) -> Result<ticketd_core::today::PlanningSettings, BridgeFailure> {
    let mut workspace = open_workspace()?;
    let mut current = workspace.planning_settings()?;
    if let Some(mut settings) = settings {
        settings.migration_hint_day = current.migration_hint_day;
        workspace.set_planning_settings(&settings)?;
        crate::wake::CHANGED.notify();
        current = settings;
    } else if dismiss_hint.unwrap_or(false) {
        current.migration_hint_day = Some(String::new());
        workspace.set_planning_settings(&current)?;
    } else if prepare_hint.unwrap_or(false) && current.migration_hint_day.is_none() {
        current.migration_hint_day = Some(workspace.today_day(Local::now())?.to_string());
        workspace.set_planning_settings(&current)?;
    }
    Ok(current)
}

#[tauri::command]
async fn today_planning_start(
    bridge: State<'_, ChatBridge>,
    temporary_helper: Option<ticketd_core::today::PlanningHelper>,
) -> Result<(), ChatFailure> {
    bridge
        .chats()
        .start_today_planning(temporary_helper, false)
        .await
}

#[tauri::command]
async fn today_planning_message(
    bridge: State<'_, ChatBridge>,
    helper: ticketd_core::today::PlanningHelper,
    message: crate::chats::PlanningMessage,
    place: crate::chats::PlanningPlace,
) -> Result<String, ChatFailure> {
    bridge
        .chats()
        .write_today_planning(helper, message, place)
        .await
}

#[tauri::command]
fn today_planning_undo(
    chat: String,
    claim: String,
) -> Result<ticketd_core::today::PlanningUndo, BridgeFailure> {
    Ok(open_workspace()?.undo_planning_changes(&chat, &claim)?)
}

#[tauri::command]
async fn today_planning_stop(
    bridge: State<'_, ChatBridge>,
    day: chrono::NaiveDate,
) -> Result<(), ChatFailure> {
    bridge.chats().stop_today_planning(day).await
}

#[tauri::command]
fn today_planning_dismiss(turn: String) -> Result<(), BridgeFailure> {
    open_workspace()?.finish_planning_turn(&turn, "dismissed")?;
    Ok(())
}

#[tauri::command]
fn today_suggestion_decide(id: String, accepted: bool) -> Result<(), BridgeFailure> {
    open_workspace()?.decide_day_suggestion(&id, accepted)?;
    Ok(())
}

command_family![
    today_planning: blocking,
    today_planning_settings: blocking,
    today_planning_start,
    today_planning_message,
    today_planning_undo: blocking,
    today_planning_stop,
    today_planning_dismiss: blocking,
    today_suggestion_decide: blocking,
    today_give,
    today_give_status: blocking,
    today_convert: blocking,
    today_add_many: blocking,
    today_undo_many: blocking,
    today_choices: blocking,
    today_list: blocking,
    today_change_reminder: blocking,
    today_past: blocking,
    today_upcoming: blocking,
    today_write: blocking,
    today_defer_reviews: blocking,
];
