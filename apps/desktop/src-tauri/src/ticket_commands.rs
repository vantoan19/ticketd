use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    BatchOperation, MetadataSelection, Status, StatusCounts, Ticket, TicketChange, TicketFilter,
    TicketPatch, WriteRequest, WriteResult,
};

#[derive(serde::Serialize)]
pub(super) struct ShownTicket {
    #[serde(flatten)]
    ticket: Ticket,
    progress_summary: Option<ticketd_core::LatestUpdate>,
}

#[tauri::command]
pub(super) fn show_ticket(reference: String) -> Result<ShownTicket, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.show_ticket_with_update(&reference))
        .map(|result| ShownTicket {
            ticket: result.ticket,
            progress_summary: result.latest_update,
        })
        .map_err(BridgeFailure::from)
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum TicketPage {
    Full(Vec<ticketd_core::TicketWithUpdate>),
    Metadata(ticketd_core::TicketMetadataPage),
}

#[tauri::command]
fn find_tickets_with_updates(
    filter: TicketFilter,
    projection: Option<String>,
    ids: Option<Vec<String>>,
    references: Option<Vec<String>>,
) -> Result<TicketPage, BridgeFailure> {
    if projection
        .as_deref()
        .is_some_and(|value| value != "metadata")
    {
        return Err("Unknown Ticket projection".into());
    }
    let selection = match (ids.as_deref(), references.as_deref()) {
        (Some(_), Some(_)) => return Err("Name tickets by id or by reference, not both".into()),
        (Some(ids), None) => Some(MetadataSelection::Ids(ids)),
        (None, Some(references)) => Some(MetadataSelection::References(references)),
        (None, None) => None,
    };
    open_workspace()
        .and_then(|w| match projection.as_deref() {
            Some(_) => w
                .find_ticket_metadata(&filter, selection, false)
                .map(TicketPage::Metadata),
            None => w.find_tickets_with_updates(&filter).map(TicketPage::Full),
        })
        .map_err(BridgeFailure::from)
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum CompactTicketPage {
    Rows(Vec<ticketd_core::TicketRow>),
    WithContinuation(ticketd_core::TicketRowPage),
}

/// Compact List rows or a Board page with a continuation from the same read.
#[tauri::command]
fn find_ticket_rows(
    filter: TicketFilter,
    with_continuation: Option<bool>,
) -> Result<CompactTicketPage, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            if with_continuation.unwrap_or(false) {
                w.find_ticket_row_page(&filter)
                    .map(CompactTicketPage::WithContinuation)
            } else {
                w.find_ticket_rows(&filter).map(CompactTicketPage::Rows)
            }
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn count_tickets(filter: TicketFilter) -> Result<StatusCounts, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.count_tickets(&filter))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn search_tickets(
    query: String,
    project: Option<String>,
    unlinked: bool,
    limit: u32,
    offset: u32,
) -> Result<Vec<Ticket>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.search_tickets(&query, project.as_deref(), unlinked, limit, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn list_trash() -> Result<Vec<Ticket>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.list_trash())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_trashed(reference: String, trashed: bool) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.set_trashed(&reference, trashed, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Preserve named IPC fields while adding an optional retry ID.
fn create_ticket(
    title: String,
    body: String,
    status: Status,
    project_id: Option<String>,
    plan_id: Option<String>,
    tags: Vec<String>,
    follow: bool,
    request_id: Option<String>,
    blockers: Option<Vec<String>>,
) -> Result<Ticket, BridgeFailure> {
    match open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                request_id.as_deref(),
                WriteRequest::CreateTicketWithContent {
                    title,
                    body,
                    status,
                    project_id,
                    plan_id,
                    tags,
                    follow,
                    blockers: blockers.unwrap_or_default(),
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected ticket creation result".into()),
    }
}

#[tauri::command]
fn bulk_change(
    references: Vec<String>,
    change: TicketChange,
    request_id: String,
) -> Result<Vec<Ticket>, BridgeFailure> {
    let operations = references
        .into_iter()
        .map(|ticket| BatchOperation::Change {
            ticket,
            change: Box::new(change.clone()),
        })
        .collect();
    match open_workspace()
        .and_then(|mut workspace| {
            workspace.write(Some(&request_id), WriteRequest::Batch { operations })
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Tickets(tickets) => Ok(tickets),
        _ => Err(BridgeFailure::plain("Unexpected batch result")),
    }
}

#[tauri::command]
fn bulk_status(
    references: Vec<String>,
    status: Status,
    request_id: String,
) -> Result<Vec<Ticket>, BridgeFailure> {
    let operations = references
        .into_iter()
        .map(|ticket| BatchOperation::Change {
            ticket,
            change: Box::new(TicketChange {
                patch: TicketPatch {
                    status: Some(status),
                    ..Default::default()
                },
                ..Default::default()
            }),
        })
        .collect();
    match open_workspace()
        .and_then(|mut workspace| {
            workspace.write(Some(&request_id), WriteRequest::Batch { operations })
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Tickets(tickets) => Ok(tickets),
        _ => Err(BridgeFailure::plain("Unexpected batch result")),
    }
}

#[tauri::command]
pub(super) fn change_ticket(
    reference: String,
    patch: TicketPatch,
    request_id: Option<String>,
) -> Result<Ticket, BridgeFailure> {
    match open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                request_id.as_deref(),
                WriteRequest::ChangeTicket { reference, patch },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected ticket result".into()),
    }
}

#[tauri::command]
fn add_tag(reference: String, tag: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.add_tag(&reference, &tag))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn remove_tag(reference: String, tag: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.remove_tag(&reference, &tag))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn preview_duplicate_dependencies(
    source: String,
    canonical: String,
    separate: Option<bool>,
) -> Result<ticketd_core::DuplicateDependencyPreview, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| {
            if separate.unwrap_or(false) {
                workspace.preview_dependency_move(&source, &canonical)
            } else {
                workspace.preview_duplicate_dependencies(&source, &canonical)
            }
        })
        .map_err(BridgeFailure::from)
}

/// What a whole set of choices does to each waiting ticket, for the review to show.
#[tauri::command]
fn evaluate_dependency_review(
    source: String,
    canonical: String,
    separate: bool,
    decisions: Vec<ticketd_core::DependencyDecision>,
) -> Result<Vec<ticketd_core::WaitingOutcome>, BridgeFailure> {
    let mode = if separate {
        ticketd_core::ReviewMode::Separate
    } else {
        ticketd_core::ReviewMode::Duplicate
    };
    open_workspace()
        .and_then(|workspace| {
            workspace.evaluate_dependency_review(&source, &canonical, mode, &decisions)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn mark_duplicate_reviewed(
    source: String,
    canonical: String,
    expected_canonical: String,
    decisions: Vec<ticketd_core::DependencyDecision>,
    request_id: String,
) -> Result<Ticket, BridgeFailure> {
    let result = open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::MarkDuplicateReviewed {
                    source,
                    canonical,
                    expected_canonical,
                    decisions,
                    agent: None,
                },
            )
        })
        .map_err(BridgeFailure::from)?;
    match result {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err(BridgeFailure::plain("Unexpected write result")),
    }
}

#[tauri::command]
fn edit_dependencies_reviewed(
    source: String,
    canonical: String,
    expected_canonical: String,
    decisions: Vec<ticketd_core::DependencyDecision>,
    request_id: String,
) -> Result<Ticket, BridgeFailure> {
    let result = open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::EditDependenciesReviewed {
                    source,
                    canonical,
                    expected_canonical,
                    decisions,
                    agent: None,
                },
            )
        })
        .map_err(BridgeFailure::from)?;
    match result {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err(BridgeFailure::plain("Unexpected write result")),
    }
}

#[tauri::command]
fn remove_duplicate(source: String, request_id: String) -> Result<Ticket, BridgeFailure> {
    let result = open_workspace()
        .and_then(|mut workspace| {
            workspace.write(
                Some(&request_id),
                WriteRequest::RemoveDuplicate {
                    source,
                    agent: None,
                },
            )
        })
        .map_err(BridgeFailure::from)?;
    match result {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected write result".into()),
    }
}

#[tauri::command]
fn ticket_peek_counts(reference: String) -> Result<ticketd_core::TicketPeekCounts, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.ticket_peek_counts(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn contextual_relationships(
    reference: String,
    offset: u32,
) -> Result<ticketd_core::TicketContext, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.ticket_context(
                &reference,
                ticketd_core::ContextOptions {
                    relationships: true,
                    offset,
                    ..Default::default()
                },
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn change_contextual_relationship(
    source: String,
    target: String,
    kind: ticketd_core::RelationshipKind,
    add: bool,
    request_id: String,
) -> Result<Ticket, BridgeFailure> {
    let request = if add {
        WriteRequest::AddContextualRelationship {
            source,
            target,
            kind,
            agent: None,
        }
    } else {
        WriteRequest::RemoveContextualRelationship {
            source,
            target,
            kind,
            agent: None,
        }
    };
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), request))
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected write result".into()),
    }
}

#[tauri::command]
fn add_dependency(blocker: String, dependent: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.add_dependency(&blocker, &dependent, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn remove_dependency(blocker: String, dependent: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.remove_dependency(&blocker, &dependent, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn detach_child(parent: String, child: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.detach_child(&parent, &child, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn set_parent(reference: String, parent: Option<String>) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.set_parent(&reference, parent.as_deref(), None))
        .map_err(BridgeFailure::from)
}

command_family![
    show_ticket: blocking,
    search_tickets: blocking,
    find_tickets_with_updates: blocking,
    find_ticket_rows: blocking,
    count_tickets: blocking,
    list_trash: blocking,
    set_trashed: blocking,
    create_ticket: blocking,
    change_ticket: blocking,
    bulk_status: blocking,
    bulk_change: blocking,
    add_tag: blocking,
    remove_tag: blocking,
    preview_duplicate_dependencies: blocking,
    evaluate_dependency_review: blocking,
    mark_duplicate_reviewed: blocking,
    edit_dependencies_reviewed: blocking,
    remove_duplicate: blocking,
    ticket_peek_counts: blocking,
    contextual_relationships: blocking,
    change_contextual_relationship: blocking,
    add_dependency: blocking,
    remove_dependency: blocking,
    set_parent: blocking,
    detach_child: blocking,
];
