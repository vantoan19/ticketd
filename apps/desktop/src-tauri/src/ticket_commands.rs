use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    BatchOperation, MetadataSelection, Status, StatusCounts, Ticket, TicketChange, TicketFilter,
    TicketPatch, WriteRequest, WriteResult,
};

#[tauri::command(async)]
pub(super) fn show_ticket(reference: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.show_ticket(&reference))
        .map_err(BridgeFailure::from)
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum TicketPage {
    Full(Vec<ticketd_core::TicketWithUpdate>),
    Metadata(ticketd_core::TicketMetadataPage),
}

#[tauri::command(async)]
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

/// A page of list or board rows: what `find_tickets_with_updates` finds, without bodies.
#[tauri::command(async)]
fn find_ticket_rows(filter: TicketFilter) -> Result<Vec<ticketd_core::TicketRow>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.find_ticket_rows(&filter))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn count_tickets(filter: TicketFilter) -> Result<StatusCounts, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.count_tickets(&filter))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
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

#[tauri::command(async)]
fn list_trash() -> Result<Vec<Ticket>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.list_trash())
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_trashed(reference: String, trashed: bool) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.set_trashed(&reference, trashed, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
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

#[tauri::command(async)]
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

#[tauri::command(async)]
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

#[tauri::command(async)]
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

#[tauri::command(async)]
fn add_tag(reference: String, tag: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.add_tag(&reference, &tag))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn remove_tag(reference: String, tag: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.remove_tag(&reference, &tag))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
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
#[tauri::command(async)]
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

#[tauri::command(async)]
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

#[tauri::command(async)]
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

#[tauri::command(async)]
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

#[tauri::command(async)]
fn ticket_peek_counts(reference: String) -> Result<ticketd_core::TicketPeekCounts, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.ticket_peek_counts(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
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

#[tauri::command(async)]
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

#[tauri::command(async)]
fn add_dependency(blocker: String, dependent: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.add_dependency(&blocker, &dependent, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn remove_dependency(blocker: String, dependent: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.remove_dependency(&blocker, &dependent, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn detach_child(parent: String, child: String) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.detach_child(&parent, &child, None))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_parent(reference: String, parent: Option<String>) -> Result<Ticket, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| workspace.set_parent(&reference, parent.as_deref(), None))
        .map_err(BridgeFailure::from)
}

command_family![
    show_ticket,
    search_tickets,
    find_tickets_with_updates,
    find_ticket_rows,
    count_tickets,
    list_trash,
    set_trashed,
    create_ticket,
    change_ticket,
    bulk_status,
    bulk_change,
    add_tag,
    remove_tag,
    preview_duplicate_dependencies,
    evaluate_dependency_review,
    mark_duplicate_reviewed,
    edit_dependencies_reviewed,
    remove_duplicate,
    ticket_peek_counts,
    contextual_relationships,
    change_contextual_relationship,
    add_dependency,
    remove_dependency,
    set_parent,
    detach_child,
];
