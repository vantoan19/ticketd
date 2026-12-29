use super::{BridgeFailure, open_workspace};
use crate::chat_commands::ChatBridge;
use crate::chats::{ChatFailure, TodayGiveInput, TodayGiven, TodayStartStatus};
use chrono::{Local, TimeZone};
use serde::Serialize;
use tauri::State;
use ticketd_core::{
    WriteRequest, WriteResult,
    today::{TodayAction, TodayBucket, TodayChange, TodayChoices, TodayRow, TodayTarget},
};

#[derive(Serialize)]
struct TodayList {
    day: chrono::NaiveDate,
    next_read_ms: u64,
    rows: Vec<TodayRow>,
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
    let rows = match bucket {
        Some(bucket) => workspace.today_list(bucket)?,
        None => workspace.today_list_through(day)?,
    };
    Ok(TodayList {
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

command_family![
    today_give,
    today_give_status: blocking,
    today_convert: blocking,
    today_add_many: blocking,
    today_undo_many: blocking,
    today_choices: blocking,
    today_list: blocking,
    today_write: blocking,
    today_defer_reviews: blocking,
];
