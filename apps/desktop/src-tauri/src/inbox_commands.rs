use crate::{BridgeFailure, open_workspace, sync_commands};
use ticketd_core::{InboxEntry, SidebarCounts, WriteRequest};

#[tauri::command(async)]
fn reminder(reference: String) -> Result<Option<String>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.reminder(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_reminder(
    reference: String,
    due_at: Option<String>,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetReminder { reference, due_at },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn inbox(
    offset: u32,
    limit: Option<u32>,
    unread_only: Option<bool>,
) -> Result<Vec<InboxEntry>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.inbox_page(limit.unwrap_or(100), offset, unread_only.unwrap_or(false)))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub(super) fn sidebar_counts() -> Result<SidebarCounts, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            let mut counts = w.sidebar_counts()?;
            // The Inbox lists what sync needs read beside its own entries.
            counts.unread_inbox += sync_commands::unread(&w)?;
            Ok(counts)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn is_following(reference: String) -> Result<bool, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.is_following(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_following(
    reference: String,
    following: bool,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetFollowing {
                    reference,
                    following,
                },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_inbox_read(ids: Vec<i64>, read: bool, request_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::SetInboxRead { ids, read }))
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

/// Every Inbox entry with whether it still needs the person, in one read.
#[tauri::command(async)]
fn inbox_attention() -> Result<ticketd_core::InboxAttention, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.inbox_attention())
        .map_err(BridgeFailure::from)
}

command_family![
    inbox_attention,
    reminder,
    set_reminder,
    inbox,
    is_following,
    set_following,
    set_inbox_read,
    sidebar_counts,
];
