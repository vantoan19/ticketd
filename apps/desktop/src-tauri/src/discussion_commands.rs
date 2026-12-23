//! Tauri commands for discussions on a Document, a File or a Plan. Reading or writing one never starts a
//! Chat or a Turn.

use super::{BridgeFailure, open_workspace};
use ticketd_core::{
    Discussion, DiscussionEntry, DiscussionOutcome, DiscussionPage, DiscussionSource,
    DiscussionThread, FileLocator, NewSelection, OutcomeTicket, Ticket, TicketDiscussionOrigin,
    WriteRequest, WriteResult,
};

const THREADS_PER_PAGE: u32 = 50;
const ENTRIES_PER_PAGE: u32 = 100;

fn write(request_id: &str, request: WriteRequest) -> Result<WriteResult, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.write(Some(request_id), request))
        .map_err(BridgeFailure::from)
}

fn discussion_of(result: WriteResult) -> Result<Discussion, BridgeFailure> {
    match result {
        WriteResult::Discussion(discussion) => Ok(discussion),
        _ => Err("Unexpected discussion result".into()),
    }
}

#[tauri::command]
fn document_discussions(
    document_id: String,
    include_resolved: bool,
    offset: u32,
) -> Result<DiscussionPage, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            workspace.discussions(
                &DiscussionSource::document(document_id),
                include_resolved,
                THREADS_PER_PAGE,
                offset,
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn plan_discussions(
    plan_id: String,
    include_resolved: bool,
    offset: u32,
) -> Result<DiscussionPage, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            workspace.discussions(
                &DiscussionSource::plan(plan_id),
                include_resolved,
                THREADS_PER_PAGE,
                offset,
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn plan_discussion_start(
    plan_id: String,
    body: String,
    request_id: String,
) -> Result<Discussion, BridgeFailure> {
    discussion_of(write(
        &request_id,
        WriteRequest::StartDiscussion {
            source: DiscussionSource::plan(plan_id),
            selection: None,
            body,
            agent: None,
        },
    )?)
}

#[tauri::command]
fn discussion_thread(id: String, offset: u32) -> Result<DiscussionThread, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.discussion(&id, ENTRIES_PER_PAGE, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn discussion_start(
    document_id: String,
    selection: Option<NewSelection>,
    body: String,
    request_id: String,
) -> Result<Discussion, BridgeFailure> {
    discussion_of(write(
        &request_id,
        WriteRequest::StartDiscussion {
            source: DiscussionSource::document(document_id),
            selection,
            body,
            agent: None,
        },
    )?)
}

#[tauri::command]
fn file_discussions(
    attachment_id: String,
    include_resolved: bool,
    offset: u32,
) -> Result<DiscussionPage, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            workspace.discussions(
                &DiscussionSource::attachment(attachment_id),
                include_resolved,
                THREADS_PER_PAGE,
                offset,
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn file_discussion_start(
    attachment_id: String,
    revision_id: Option<String>,
    locator: FileLocator,
    expected_locator: Option<String>,
    body: String,
    request_id: String,
) -> Result<Discussion, BridgeFailure> {
    discussion_of(write(
        &request_id,
        WriteRequest::StartFileDiscussion {
            attachment_id,
            revision_id,
            locator,
            expected_locator,
            body,
            agent: None,
        },
    )?)
}

#[tauri::command]
fn file_discussion_relocate(
    id: String,
    revision_id: Option<String>,
    locator: FileLocator,
    expected_locator: Option<String>,
    request_id: String,
) -> Result<Discussion, BridgeFailure> {
    discussion_of(write(
        &request_id,
        WriteRequest::RelocateFileDiscussion {
            id,
            revision_id,
            locator,
            expected_locator,
        },
    )?)
}

#[tauri::command]
fn discussion_reply(
    id: String,
    parent_id: Option<String>,
    body: String,
    request_id: String,
) -> Result<DiscussionEntry, BridgeFailure> {
    match write(
        &request_id,
        WriteRequest::ReplyToDiscussion {
            id,
            parent_id,
            body,
            agent: None,
        },
    )? {
        WriteResult::DiscussionEntry(entry) => Ok(entry),
        _ => Err("Unexpected comment result".into()),
    }
}

#[tauri::command]
fn discussion_set_resolved(
    id: String,
    resolved: bool,
    request_id: String,
) -> Result<Discussion, BridgeFailure> {
    discussion_of(write(
        &request_id,
        WriteRequest::SetDiscussionResolved { id, resolved },
    )?)
}

#[tauri::command]
fn discussion_relocate(
    id: String,
    selection: Option<NewSelection>,
    request_id: String,
) -> Result<Discussion, BridgeFailure> {
    discussion_of(write(
        &request_id,
        WriteRequest::RelocateDiscussion { id, selection },
    )?)
}

/// `action_id` names the outcome, so repeating it returns the ticket already made.
#[tauri::command]
fn discussion_create_ticket(
    id: String,
    action_id: String,
    ticket: OutcomeTicket,
) -> Result<Ticket, BridgeFailure> {
    match write(
        &action_id,
        WriteRequest::CreateTicketFromDiscussion {
            action_id: action_id.clone(),
            discussion_id: id,
            ticket,
        },
    )? {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected ticket result".into()),
    }
}

#[tauri::command]
fn discussion_outcome(action_id: String) -> Result<Option<DiscussionOutcome>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.discussion_outcome(&action_id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn ticket_discussion_origins(
    reference: String,
) -> Result<Vec<TicketDiscussionOrigin>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.ticket_discussion_origins(&reference))
        .map_err(BridgeFailure::from)
}

command_family![
    document_discussions: blocking,
    plan_discussions: blocking,
    plan_discussion_start: blocking,
    discussion_thread: blocking,
    discussion_start: blocking,
    discussion_reply: blocking,
    discussion_set_resolved: blocking,
    discussion_relocate: blocking,
    file_discussions: blocking,
    file_discussion_start: blocking,
    file_discussion_relocate: blocking,
    discussion_create_ticket: blocking,
    discussion_outcome: blocking,
    ticket_discussion_origins: blocking,
];
