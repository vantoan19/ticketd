use crate::chat_commands::ChatBridge;
use crate::{BridgeFailure, open_workspace};
use tauri::State;
use ticketd_core::{
    BatchOperation, MetadataSelection, Status, StatusCounts, Ticket, TicketChange, TicketFilter,
    TicketPatch, WriteRequest, WriteResult,
};

#[derive(serde::Serialize)]
pub(super) struct ShownTicket {
    #[serde(flatten)]
    ticket: Ticket,
    progress_summary: Option<ticketd_core::LatestUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    step_state: Option<ticketd_core::StepState>,
}

#[tauri::command]
pub(super) fn show_ticket(
    bridge: State<'_, ChatBridge>,
    reference: String,
) -> Result<ShownTicket, BridgeFailure> {
    let chats = bridge.chats();
    shown_ticket(&reference, &|app| chats.agent_app_ready(app))
}

pub(super) fn shown_ticket(
    reference: &str,
    app_ready: &dyn Fn(&str) -> bool,
) -> Result<ShownTicket, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.open_ticket(reference, app_ready))
        .map(|opened| ShownTicket {
            ticket: opened.ticket,
            progress_summary: opened.latest_update,
            step_state: opened.step_state,
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn record_ticket_opened(reference: String) -> Result<(), BridgeFailure> {
    open_workspace()?.record_ticket_opened(&reference, chrono::Utc::now())?;
    Ok(())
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

#[derive(serde::Serialize)]
struct CountedTickets {
    #[serde(flatten)]
    counts: StatusCounts,
    layout: ticketd_core::BoardStatusLayout,
    unmapped_statuses: StatusCounts,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    counted: std::collections::BTreeMap<String, Option<Status>>,
    /// The same tickets by the Project status they show, on a Board of them.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    counted_statuses: std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    project_statuses: std::collections::BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ticket_types: Option<Vec<ticketd_core::TicketTypeCount>>,
}

// A refresh may see some pending writes and miss others. Read just those
// identities in the same snapshot as the total, even outside the visible page.
fn count_snapshot(
    workspace: &ticketd_core::Workspace,
    mut filter: TicketFilter,
    moving: &[String],
) -> Result<CountedTickets, ticketd_core::Error> {
    workspace.read(|w| {
        let summary = w.count_board_with_layout(&filter)?;
        let ticket_types = (filter.order == ticketd_core::TicketOrder::Type)
            .then(|| w.count_ticket_types(&filter))
            .transpose()?;
        let mut counted: std::collections::BTreeMap<_, _> =
            moving.iter().map(|id| (id.clone(), None)).collect();
        let mut counted_statuses = std::collections::BTreeMap::new();
        filter.limit = 100;
        filter.offset = 0;
        for ids in moving.chunks(100) {
            for ticket in w
                .find_ticket_metadata(&filter, Some(MetadataSelection::Ids(ids)), false)?
                .items
            {
                if let Some(shown) = ticket.project_status
                    && summary.project_statuses.contains_key(&shown.id)
                {
                    counted_statuses.insert(ticket.id.clone(), shown.id);
                }
                counted.insert(ticket.id, Some(ticket.status));
            }
        }
        Ok(CountedTickets {
            counts: summary.counts,
            layout: summary.layout,
            unmapped_statuses: summary.unmapped_statuses,
            counted,
            counted_statuses,
            project_statuses: summary.project_statuses,
            ticket_types,
        })
    })
}

#[tauri::command]
fn held_agent_filter_choices(
    ids: Vec<String>,
) -> Result<Vec<ticketd_core::AssignedAgent>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.held_agent_filter_choices(&ids))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn board_status_layout(
    filter: TicketFilter,
) -> Result<ticketd_core::BoardStatusLayout, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.board_status_layout(&filter))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
fn count_tickets(
    filter: TicketFilter,
    moving: Option<Vec<String>>,
) -> Result<CountedTickets, BridgeFailure> {
    open_workspace()
        .and_then(|w| count_snapshot(&w, filter, moving.as_deref().unwrap_or_default()))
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
    project_status: Option<String>,
    ticket_type: Option<String>,
    fields: Option<std::collections::BTreeMap<String, serde_json::Value>>,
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
                    project_status,
                    ticket_type,
                    fields: fields.unwrap_or_default(),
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
    project_status: Option<String>,
    expected: Option<std::collections::HashMap<String, String>>,
) -> Result<Vec<Ticket>, BridgeFailure> {
    let operations = references
        .into_iter()
        .map(|ticket| {
            let expected_project_status = expected.as_ref().and_then(|e| e.get(&ticket).cloned());
            BatchOperation::Change {
                ticket,
                change: Box::new(TicketChange {
                    patch: TicketPatch {
                        status: Some(status),
                        project_status: project_status.clone(),
                        expected_project_status,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            }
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
) -> Result<ChangedTicket, BridgeFailure> {
    let mut workspace = open_workspace()?;
    let text_edit = patch.title.is_some() || patch.body.is_some();
    let result = workspace.write(
        request_id.as_deref(),
        WriteRequest::ChangeTicket { reference, patch },
    )?;
    let WriteResult::Ticket(ticket) = result else {
        return Err("Unexpected ticket result".into());
    };
    // A committed save still succeeds if the supplemental read fails. Omission
    // means unknown, while an explicit null clears removed progress.
    let progress_summary = if text_edit {
        workspace.latest_update(&ticket.reference).ok()
    } else {
        None
    };
    Ok(ChangedTicket {
        ticket,
        progress_summary,
    })
}

#[derive(serde::Serialize)]
pub(super) struct ChangedTicket {
    #[serde(flatten)]
    ticket: Ticket,
    #[serde(skip_serializing_if = "Option::is_none")]
    progress_summary: Option<Option<ticketd_core::LatestUpdate>>,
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
    record_ticket_opened: blocking,
    search_tickets: blocking,
    find_tickets_with_updates: blocking,
    find_ticket_rows: blocking,
    count_tickets: blocking,
    board_status_layout: blocking,
    held_agent_filter_choices: blocking,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_board_reports_exact_counts_and_the_layout_in_one_snapshot()
    -> Result<(), ticketd_core::Error> {
        let dir = tempfile::tempdir()?;
        let mut w = ticketd_core::Workspace::open(dir.path().join("tickets.sqlite3"))?;
        let ticket = w.create_ticket("Draft")?;
        let statuses = w.add_workspace_status(
            "Editing",
            Status::InProgress,
            ticketd_core::TicketTagColor::Teal,
            None,
        )?;
        let id = statuses
            .statuses
            .iter()
            .find(|status| status.name == "Editing")
            .and_then(|status| status.id.clone())
            .ok_or_else(|| ticketd_core::Error::NotFound("Editing".into()))?;
        w.change_ticket(
            &ticket.reference,
            TicketPatch {
                project_status: Some(id.clone()),
                ..Default::default()
            },
        )?;
        let snapshot = count_snapshot(
            &w,
            TicketFilter::default(),
            std::slice::from_ref(&ticket.id),
        )?;
        let wire = serde_json::to_value(snapshot)?;
        assert_eq!(wire["layout"]["scope"], "workspace");
        assert_eq!(wire["in_progress"], 1);
        assert_eq!(wire["unmapped_statuses"]["in_progress"], 0);
        assert_eq!(wire["project_statuses"][&id], 1);
        assert_eq!(wire["counted_statuses"][&ticket.id], id);
        Ok(())
    }

    #[test]
    fn grouped_totals_report_which_pending_cards_the_snapshot_counted()
    -> Result<(), ticketd_core::Error> {
        let dir = tempfile::tempdir()?;
        let mut workspace = ticketd_core::Workspace::open(dir.path().join("tickets.sqlite3"))?;
        let todo = workspace.create_ticket("Pending")?;
        let other = workspace.create_ticket("Moved")?;
        workspace.change_ticket(
            &other.reference,
            TicketPatch {
                status: Some(Status::Done),
                ..Default::default()
            },
        )?;
        let snapshot = count_snapshot(
            &workspace,
            TicketFilter {
                status: Some(Status::Todo),
                limit: 1,
                offset: 99,
                ..Default::default()
            },
            &[todo.id.clone(), other.id.clone()],
        )?;
        assert_eq!(snapshot.counts.todo, 1);
        assert_eq!(snapshot.counted[&todo.id], Some(Status::Todo));
        assert_eq!(snapshot.counted[&other.id], None);
        let ordinary = count_snapshot(&workspace, TicketFilter::default(), &[])?;
        assert_eq!(ordinary.counts.total(), 2);
        assert!(serde_json::to_value(ordinary)?.get("counted").is_none());
        Ok(())
    }
}
