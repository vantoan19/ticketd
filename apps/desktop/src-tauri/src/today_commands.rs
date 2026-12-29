use super::{BridgeFailure, open_workspace};
use chrono::{Local, TimeZone};
use serde::Serialize;
use ticketd_core::{
    WriteRequest, WriteResult,
    today::{TodayAction, TodayBucket, TodayChange, TodayRow},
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

command_family![
    today_list: blocking,
    today_write: blocking,
    today_defer_reviews: blocking,
];
