use crate::{BridgeFailure, open_workspace};
use ticketd_core::{
    CurrentWork, Document, DocumentPatch, DocumentSearchResult, DocumentSummary, Ticket,
    WriteRequest, WriteResult,
};

#[tauri::command(async)]
fn recent_documents(
    offset: u32,
    include_support: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSummary>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.recent_documents_filtered(
                50,
                offset,
                include_support,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn pinned_documents(
    offset: u32,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSummary>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.pinned_documents_filtered(50, offset, &tag_filter.unwrap_or_default()))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn search_documents(
    query: String,
    tag: Option<String>,
    offset: u32,
    include_support: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSearchResult>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            let mut filter = tag_filter.unwrap_or_default();
            filter.tags.extend(tag);
            w.search_documents_filtered(&query, 50, offset, include_support, &filter)
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn keep_document(id: String, request_id: String) -> Result<Document, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::KeepDocument { id }))
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Document(document) => Ok(document),
        _ => Err("Unexpected document result".into()),
    }
}

#[tauri::command(async)]
fn set_document_pin(id: String, pinned: bool) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.set_document_pin(&id, pinned))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn document_tags(id: String) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.document_tags(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_document_tag(
    id: String,
    tag: String,
    present: bool,
    ordinary_only: Option<bool>,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            if ordinary_only.unwrap_or_default() {
                workspace.set_document_ordinary_tag(&id, &tag, present)
            } else {
                workspace.set_document_tag(&id, &tag, present)
            }
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_document_tag_group_value(
    id: String,
    group_id: String,
    expected_tag_id: Option<String>,
    next_tag_id: Option<String>,
) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            workspace.set_document_tag_group_value(
                &id,
                &group_id,
                expected_tag_id.as_deref(),
                next_tag_id.as_deref(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn all_documents(
    offset: u32,
    include_support: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSummary>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.all_documents_filtered(50, offset, include_support, &tag_filter.unwrap_or_default())
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn current_work_documents(
    include_support: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<CurrentWork, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.current_work_filtered(include_support, &tag_filter.unwrap_or_default()))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn finished_documents(
    offset: u32,
    include_support: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSummary>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.finished_documents_filtered(
                50,
                offset,
                include_support,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn unlinked_documents(
    offset: u32,
    include_support: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSummary>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.unlinked_documents_filtered(
                50,
                offset,
                include_support,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn documents_by_title(
    offset: u32,
    include_support: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSummary>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.documents_by_title_filtered(
                50,
                offset,
                include_support,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn trashed_documents(
    offset: u32,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<DocumentSummary>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.trashed_documents_filtered(50, offset, &tag_filter.unwrap_or_default()))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_document_trashed(
    id: String,
    trashed: bool,
    request_id: String,
) -> Result<Document, BridgeFailure> {
    let request = if trashed {
        WriteRequest::TrashDocument { id }
    } else {
        WriteRequest::RestoreDocument { id }
    };
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), request))
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Document(document) => Ok(document),
        _ => Err("Unexpected document result".into()),
    }
}

#[tauri::command(async)]
fn show_document(id: String) -> Result<Document, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.show_document(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn document_row(id: String) -> Result<DocumentSummary, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.document_row(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn document_version(id: String) -> Result<(String, bool), BridgeFailure> {
    open_workspace()
        .and_then(|w| w.document_version(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn open_document(id: String) -> Result<Document, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.open_document(&id))
        .map_err(BridgeFailure::from)
}

/// The first save of a new Document keeps the summary typed before it.
fn create_document_request(
    title: Option<String>,
    summary: Option<String>,
    body: Option<String>,
) -> WriteRequest {
    WriteRequest::CreateDocument {
        title,
        summary,
        body: body.unwrap_or_default(),
    }
}

#[tauri::command(async)]
fn save_document(
    id: Option<String>,
    title: Option<String>,
    body: Option<String>,
    title_changed: bool,
    expected_updated_at: Option<String>,
    request_id: String,
    // Absent keeps the stored summary; an empty value clears it.
    summary: Option<String>,
) -> Result<Document, BridgeFailure> {
    // Autosaving an existing Document is last-write-wins and idempotent, so it skips the
    // replay record that would otherwise keep a full copy of every autosaved body forever.
    // Creating still uses the request ID, because a repeated create would duplicate.
    let Some(id) = id else {
        let request = create_document_request(title, summary, body);
        return match open_workspace()
            .and_then(|mut w| w.write(Some(&request_id), request))
            .map_err(BridgeFailure::from)?
        {
            WriteResult::Document(document) => Ok(document),
            _ => Err("Unexpected save result".into()),
        };
    };
    let patch = DocumentPatch {
        title: title_changed.then_some(title),
        body,
        summary: summary.map(Some),
        expected_updated_at,
    };
    open_workspace()
        .and_then(|mut w| w.change_document(&id, patch))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn context_link_markdown(reference: String) -> Result<String, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.context_link_markdown(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn document_context_links(
    id: String,
    offset: Option<u32>,
) -> Result<
    (
        Vec<ticketd_core::ContextLink>,
        Vec<ticketd_core::ContextLink>,
    ),
    BridgeFailure,
> {
    open_workspace()
        .and_then(|w| {
            let offset = offset.unwrap_or(0);
            let mut backlinks = w.context_backlinks(&id, 100, offset)?;
            // A Plan the Document is attached to is a connection even though no Markdown
            // link states it. The designated spec is not `explicit`; a supporting
            // Document is, because a person attached it.
            if offset == 0 {
                for (plan, spec) in w.document_plans(&id)? {
                    backlinks.push(ticketd_core::ContextLink {
                        activity_id: None,
                        source_id: plan.id,
                        target_id: id.clone(),
                        source_kind: "plan".into(),
                        target_kind: "document".into(),
                        passage: String::new(),
                        source_label: plan.name,
                        target_label: String::new(),
                        source_trashed: false,
                        target_trashed: false,
                        explicit: !spec,
                        origin: None,
                        link_origin: None,
                        target_created_at: None,
                    });
                }
            }
            Ok((w.context_links(&id, 100, 0)?, backlinks))
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn ticket_from_document(
    id: String,
    title: String,
    request_id: String,
    follow: Option<bool>,
) -> Result<ticketd_core::Ticket, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::CreateTicketFromDocument {
                    id,
                    title,
                    follow: follow.unwrap_or(false),
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected ticket result".into()),
    }
}

#[tauri::command(async)]
fn set_ticket_document(
    reference: String,
    document_id: String,
    present: bool,
    request_id: String,
) -> Result<Ticket, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetTicketDocument {
                    reference,
                    document_id,
                    present,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected ticket result".into()),
    }
}

command_family![
    context_link_markdown,
    document_context_links,
    ticket_from_document,
    recent_documents,
    keep_document,
    pinned_documents,
    search_documents,
    set_document_pin,
    document_tags,
    set_document_tag,
    set_document_tag_group_value,
    all_documents,
    trashed_documents,
    current_work_documents,
    finished_documents,
    unlinked_documents,
    documents_by_title,
    set_document_trashed,
    show_document,
    document_row,
    document_version,
    open_document,
    save_document,
    set_ticket_document,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_document_keeps_the_summary_typed_before_its_first_save() {
        let request = create_document_request(
            Some("Checkout".into()),
            Some("Why we split it".into()),
            Some("Body".into()),
        );
        let value = serde_json::to_value(&request).expect("serializable");
        assert_eq!(value["summary"], "Why we split it");
        // A caller that omits the summary leaves it unset.
        let without =
            serde_json::to_value(create_document_request(None, None, None)).expect("serializable");
        assert!(without.get("summary").is_none());
    }
}
