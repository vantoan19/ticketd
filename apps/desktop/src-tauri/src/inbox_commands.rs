use crate::{BridgeFailure, open_workspace, sync_commands};
use ticketd_core::{InboxEntry, SidebarCounts, WriteRequest};

#[tauri::command]
fn reminder(reference: String) -> Result<Option<String>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.reminder(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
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

#[tauri::command]
fn inbox(
    offset: u32,
    limit: Option<u32>,
    unread_only: Option<bool>,
) -> Result<Vec<InboxEntry>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.inbox_page(limit.unwrap_or(100), offset, unread_only.unwrap_or(false)))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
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

#[tauri::command]
fn is_following(reference: String) -> Result<bool, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.is_following(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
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

#[tauri::command]
fn set_inbox_read(ids: Vec<i64>, read: bool, request_id: String) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::SetInboxRead { ids, read }))
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_reviews_dismissed(
    ids: Vec<String>,
    dismissed: bool,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetReviewsDismissed { ids, dismissed },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

/// Every Inbox entry, newest first, along with review state and active reminders, in one read.
#[tauri::command]
fn inbox_attention() -> Result<ticketd_core::InboxAttention, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.inbox_attention())
        .map_err(BridgeFailure::from)
}

command_family![
    inbox_attention: blocking,
    reminder: blocking,
    set_reminder: blocking,
    inbox: blocking,
    is_following: blocking,
    set_following: blocking,
    set_inbox_read: blocking,
    set_reviews_dismissed: blocking,
    sidebar_counts: blocking,
];
