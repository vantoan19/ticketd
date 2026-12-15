use tauri::Manager;
use tauri_plugin_opener::OpenerExt;
use ticketd_core::{
    Attachment, AttachmentContentUndo, AttachmentContentUpdate, AttachmentRevision, Ticket,
    WriteRequest, WriteResult,
};

use super::{BridgeFailure, open_workspace};

#[tauri::command(async)]
fn attachment_tags(id: String) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.attachment_tags(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_attachment_tag(
    id: String,
    tag: String,
    present: bool,
    ordinary_only: Option<bool>,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            if ordinary_only.unwrap_or_default() {
                workspace.set_attachment_ordinary_tag(&id, &tag, present)
            } else {
                workspace.set_attachment_tag(&id, &tag, present)
            }
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
fn set_attachment_tag_group_value(
    id: String,
    group_id: String,
    expected_tag_id: Option<String>,
    next_tag_id: Option<String>,
) -> Result<Vec<String>, BridgeFailure> {
    open_workspace()
        .and_then(|mut workspace| {
            workspace.set_attachment_tag_group_value(
                &id,
                &group_id,
                expected_tag_id.as_deref(),
                next_tag_id.as_deref(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[derive(serde::Serialize)]
pub struct ContentChange {
    #[serde(flatten)]
    update: AttachmentContentUpdate,
    undo_token: Option<String>,
}

static CONTENT_UNDO: std::sync::Mutex<Option<(String, AttachmentContentUndo)>> =
    std::sync::Mutex::new(None);

/// Release the Undo receipt's open payload before the Workspace directory moves.
/// Attachment changes also take this lock before opening the Workspace session.
pub(crate) fn without_content_undo<T>(replace_workspace: impl FnOnce() -> T) -> T {
    let mut slot = CONTENT_UNDO.lock().unwrap_or_else(|lock| lock.into_inner());
    *slot = None;
    replace_workspace()
}

fn content_change(
    update: AttachmentContentUpdate,
    undo: Option<AttachmentContentUndo>,
    slot: &mut Option<(String, AttachmentContentUndo)>,
) -> ContentChange {
    let undo_token = undo.map(|undo| {
        let token = uuid::Uuid::new_v4().to_string();
        *slot = Some((token.clone(), undo));
        token
    });
    ContentChange { update, undo_token }
}

#[tauri::command(async)]
pub fn attachment_history(
    id: String,
) -> Result<Vec<ticketd_core::AttachmentRevision>, BridgeFailure> {
    Ok(open_workspace()?.attachment_history(&id)?)
}

#[tauri::command(async)]
pub fn update_attachment_content(
    id: String,
    path: std::path::PathBuf,
) -> Result<ContentChange, BridgeFailure> {
    let mut slot = CONTENT_UNDO.lock().unwrap_or_else(|lock| lock.into_inner());
    let previous = slot.as_ref().map(|(_, undo)| undo);
    let (updated, undo) =
        open_workspace()?.update_attachment_content_with_undo(&id, &path, None, previous)?;
    Ok(content_change(updated, undo, &mut slot))
}

#[tauri::command(async)]
pub fn keep_attachment_version(
    id: String,
    revision: Option<String>,
    label: String,
    expected_locator: String,
) -> Result<AttachmentRevision, BridgeFailure> {
    Ok(open_workspace()?.keep_attachment_version(
        &id,
        revision.as_deref(),
        &label,
        Some(&expected_locator),
        None,
    )?)
}

#[tauri::command(async)]
pub fn restore_attachment_version(
    id: String,
    revision: String,
    expected_locator: String,
) -> Result<ContentChange, BridgeFailure> {
    let mut slot = CONTENT_UNDO.lock().unwrap_or_else(|lock| lock.into_inner());
    let (updated, undo) = open_workspace()?.restore_attachment_version(
        &id,
        &revision,
        Some(&expected_locator),
        None,
    )?;
    Ok(content_change(updated, Some(undo), &mut slot))
}

#[tauri::command(async)]
pub fn undo_attachment_content(token: String) -> Result<Attachment, BridgeFailure> {
    let mut slot = CONTENT_UNDO.lock().unwrap_or_else(|lock| lock.into_inner());
    let Some((_, undo)) = slot.as_ref().filter(|(saved, _)| saved == &token) else {
        return Err(
            ticketd_core::Error::Attachment("This change can no longer be undone.".into()).into(),
        );
    };
    let restored = open_workspace()?.undo_attachment_content(undo)?;
    *slot = None;
    Ok(restored)
}

#[tauri::command(async)]
pub fn remove_remote_attachment(
    id: String,
    request_id: String,
) -> Result<ticketd_core::RemoteAttachmentRemoval, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::RemoveRemoteAttachment { id },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::RemoteAttachmentRemoved(result) => Ok(result),
        _ => Err("Unexpected remote removal result".into()),
    }
}

#[tauri::command(async)]
pub fn merge_attachment(
    source: String,
    target: String,
    request_id: String,
) -> Result<ticketd_core::AttachmentMerge, BridgeFailure> {
    Ok(open_workspace()?.merge_attachment_with_request(&source, &target, &request_id, None)?)
}

#[tauri::command(async)]
pub fn duplicate_attachment_groups()
-> Result<Vec<ticketd_core::DuplicateAttachmentGroup>, BridgeFailure> {
    Ok(open_workspace()?.duplicate_attachment_groups()?)
}

#[tauri::command(async)]
pub fn merge_duplicate_attachment_group(
    snapshot: String,
    target: String,
    request_id: String,
) -> Result<Vec<ticketd_core::AttachmentMerge>, BridgeFailure> {
    Ok(open_workspace()?.merge_duplicate_attachment_group(&snapshot, &target, &request_id)?)
}

#[tauri::command(async)]
pub fn undo_attachment_merge(merge: ticketd_core::AttachmentMerge) -> Result<(), BridgeFailure> {
    Ok(open_workspace()?.undo_attachment_merge(&merge)?)
}

#[tauri::command]
pub fn open_removed_drive_file(app: tauri::AppHandle, url: String) -> Result<(), BridgeFailure> {
    if !ticketd_core::drive::safe_web_url(&url) {
        return Err("Only a checked Drive file link can be opened".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| "Could not open the retained file in Drive".into())
}

#[tauri::command(async)]
pub fn attachment_cleanup_review(
    id: String,
) -> Result<ticketd_core::AttachmentCleanupReview, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_cleanup_review(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn purge_attachment(id: String) -> Result<Attachment, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.purge_attachment(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn attachment_cleanup_reviews(
    limit: u32,
    offset: u32,
) -> Result<Vec<ticketd_core::AttachmentCleanupReview>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_cleanup_reviews(limit, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn quarantine_attachment(id: String, request_id: String) -> Result<Attachment, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::QuarantineAttachment { id }))
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Attachment(file) => Ok(file),
        _ => Err("unexpected quarantine result".into()),
    }
}

#[tauri::command(async)]
pub fn restore_attachment(id: String, request_id: String) -> Result<Attachment, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| w.write(Some(&request_id), WriteRequest::RestoreAttachment { id }))
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Attachment(file) => Ok(file),
        _ => Err("unexpected restore result".into()),
    }
}

/// The markup for a static file-card still.
#[tauri::command]
pub async fn attachment_html(workspace: String, id: String) -> Result<String, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        open_workspace()
            .and_then(|w| w.attachment_html(&workspace, &id))
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

/// The display text of a stored plain-text file (the whole file, or its end when it is very
/// long), for the viewer's log stage. It crosses as one raw binary response of UTF-8, not a
/// JSON string, because it can be 20 MiB.
#[tauri::command]
pub async fn attachment_text(
    workspace: String,
    id: String,
) -> Result<tauri::ipc::Response, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        open_workspace()
            .and_then(|w| w.attachment_text(&workspace, &id))
            .map(|text| tauri::ipc::Response::new(text.into_bytes()))
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

/// The number of the first line `attachment_text` returns, so a log's end keeps the file's
/// own line numbers.
#[tauri::command]
pub async fn attachment_text_first_line(
    workspace: String,
    id: String,
) -> Result<u64, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        open_workspace()
            .and_then(|w| w.attachment_text_first_line(&workspace, &id))
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

/// The bytes of a stored PDF, for the viewer to render page by page. They cross as one
/// raw binary response (not JSON), read through the checked snapshot and capped by core.
#[tauri::command]
pub async fn attachment_pdf(
    workspace: String,
    id: String,
) -> Result<tauri::ipc::Response, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        open_workspace()
            .and_then(|w| w.attachment_pdf(&workspace, &id))
            .map(tauri::ipc::Response::new)
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command]
pub async fn attachment_preview(
    workspace: String,
    id: String,
    static_only: Option<bool>,
) -> Result<ticketd_core::AttachmentPreview, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        open_workspace()
            .and_then(|w| {
                if static_only.unwrap_or(false) {
                    w.attachment_card_preview(&workspace, &id)
                } else {
                    w.attachment_preview(&workspace, &id)
                }
            })
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

type Uploads = Mutex<HashMap<String, Arc<AtomicBool>>>;
#[tauri::command(async)]
pub fn export_markdown_with_files(
    source: ticketd_core::MarkdownExportSource,
    output: String,
) -> Result<ticketd_core::MarkdownExport, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.export_markdown_with_files(source, output))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn ticket_export_markdown(reference: String) -> Result<String, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.ticket_export_markdown(&reference))
        .map_err(BridgeFailure::from)
}

static UPLOADS: OnceLock<Uploads> = OnceLock::new();

struct UploadGuard(String);
impl Drop for UploadGuard {
    fn drop(&mut self) {
        if let Ok(mut uploads) = UPLOADS.get_or_init(Uploads::default).lock() {
            uploads.remove(&self.0);
        }
    }
}
fn start_upload(request_id: &str) -> Result<(UploadGuard, Arc<AtomicBool>), BridgeFailure> {
    let mut uploads = UPLOADS
        .get_or_init(Uploads::default)
        .lock()
        .map_err(BridgeFailure::from)?;
    if uploads.contains_key(request_id) {
        return Err("This upload is still running; wait before retrying the same operation".into());
    }
    let canceled = Arc::new(AtomicBool::new(false));
    uploads.insert(request_id.into(), canceled.clone());
    Ok((UploadGuard(request_id.into()), canceled))
}
#[derive(Clone, serde::Serialize)]
pub struct UploadProgress {
    copied: u64,
    total: u64,
}

fn report_progress(
    progress: &Option<tauri::ipc::Channel<UploadProgress>>,
    canceled: &AtomicBool,
    copied: u64,
    total: u64,
) -> bool {
    if let Some(channel) = progress {
        let _ = channel.send(UploadProgress { copied, total });
    }
    !canceled.load(Ordering::Relaxed)
}

#[tauri::command(async)]
pub fn draft_retentions() -> Result<Vec<ticketd_core::DraftRetention>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.draft_retentions())
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn complete_draft_cutover() -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.complete_draft_cutover())
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn draft_cutover_pending() -> Result<bool, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.draft_cutover_pending())
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn retain_draft(
    draft: ticketd_core::DraftRetention,
) -> Result<ticketd_core::DraftRetention, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.retain_draft(&draft))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn attachment_usage(id: String) -> Result<ticketd_core::AttachmentUsage, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_usage(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub fn cancel_attachment_upload(request_id: String) -> Result<(), BridgeFailure> {
    let uploads = UPLOADS
        .get_or_init(Uploads::default)
        .lock()
        .map_err(BridgeFailure::from)?;
    if let Some(canceled) = uploads.get(&request_id) {
        canceled.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command(async)]
pub fn attachment_upload_limit() -> Result<u64, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_upload_limit())
        .map_err(BridgeFailure::from)
}
#[tauri::command(async)]
pub fn attachment_workspace_id() -> Result<String, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_workspace_id())
        .map_err(BridgeFailure::from)
}
#[tauri::command(async)]
pub fn set_attachment_upload_limit(bytes: u64) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.set_attachment_upload_limit(bytes))
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub async fn capture_attachment(
    webview: tauri::Webview,
    request: tauri::ipc::Request<'_>,
) -> Result<Attachment, BridgeFailure> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Metadata {
        filename: String,
        request_id: String,
        progress: tauri::ipc::JavaScriptChannelId,
        destination: Option<ticketd_core::drive::DriveUploadDestination>,
    }
    let metadata: Metadata = serde_json::from_str(
        request
            .headers()
            .get("x-ticketd-upload")
            .ok_or("Missing screenshot metadata")?
            .to_str()
            .map_err(BridgeFailure::from)?,
    )
    .map_err(BridgeFailure::from)?;
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Screenshot capture requires a binary payload".into());
    };
    let bytes = bytes.clone();
    let Metadata {
        filename,
        request_id,
        progress,
        destination,
    } = metadata;
    let progress = Some(progress.channel_on(webview));
    let (guard, canceled) = start_upload(&request_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        open_workspace()
            .and_then(|mut w| {
                if let Some(destination) = destination {
                    let transport = ticketd_core::drive::GoogleTransport::default();
                    let provider = ticketd_core::drive::GoogleDrive::new(
                        &destination.connection_id,
                        &ticketd_core::drive::PlatformCredentialStore,
                        &transport,
                    );
                    return w.upload_drive_bytes(
                        &request_id,
                        &filename,
                        &bytes,
                        &destination,
                        &provider,
                        |copied, total| report_progress(&progress, &canceled, copied, total),
                    );
                }
                w.import_attachment_bytes(&request_id, &filename, &bytes, |copied, total| {
                    report_progress(&progress, &canceled, copied, total)
                })
            })
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command]
pub async fn upload_drive_file(
    webview: tauri::Webview,
    source: String,
    request_id: String,
    destination: ticketd_core::drive::DriveUploadDestination,
    progress: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<Attachment, BridgeFailure> {
    let progress = progress.map(|channel| channel.channel_on(webview));
    let (guard, canceled) = start_upload(&request_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        let transport = ticketd_core::drive::GoogleTransport::default();
        let provider = ticketd_core::drive::GoogleDrive::new(
            &destination.connection_id,
            &ticketd_core::drive::PlatformCredentialStore,
            &transport,
        );
        open_workspace()
            .and_then(|mut w| {
                w.upload_drive_file(
                    &request_id,
                    source,
                    &destination,
                    &provider,
                    |copied, total| report_progress(&progress, &canceled, copied, total),
                )
            })
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command]
pub async fn import_attachment(
    webview: tauri::Webview,
    source: String,
    request_id: String,
    progress: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<Attachment, BridgeFailure> {
    let progress = progress.map(|channel| channel.channel_on(webview));
    let (guard, canceled) = start_upload(&request_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        open_workspace()
            .and_then(|mut w| {
                w.import_attachment_with_progress(&request_id, source, None, |copied, total| {
                    report_progress(&progress, &canceled, copied, total)
                })
            })
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command(async)]
pub fn list_attachments(limit: u32, offset: u32) -> Result<Vec<Attachment>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachments(limit, offset))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn record_attachment_open(workspace: String, id: String) -> Result<String, BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.record_attachment_open(&workspace, &id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn record_attachment_pdf_pages(
    workspace: String,
    id: String,
    pages: u32,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| w.record_attachment_pdf_pages(&workspace, &id, pages))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn current_work_attachments(
    file_type: Option<ticketd_core::AttachmentBrowseType>,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<ticketd_core::AttachmentCurrentWork, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.current_work_attachments_filtered(
                file_type.unwrap_or_default(),
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn search_files(
    search: String,
    state: ticketd_core::AttachmentState,
    limit: u32,
    file_type: Option<ticketd_core::AttachmentBrowseType>,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<ticketd_core::AttachmentFilesSearch, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.search_files_filtered(
                &search,
                state,
                limit,
                file_type.unwrap_or_default(),
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn attachment_home_set(
    id: String,
) -> Result<Vec<ticketd_core::AttachmentBrowseRow>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_home_set(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn attachment_contact_sheet(
    source: ticketd_core::AttachmentContactSheetSource,
    members: Option<Vec<String>>,
) -> Result<Vec<ticketd_core::AttachmentBrowseRow>, BridgeFailure> {
    open_workspace()
        .and_then(|w| match members {
            Some(members) => w.attachment_contact_sheet_for_members(&source, &members),
            None => w.attachment_contact_sheet(&source),
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn browse_attachments(
    file_type: ticketd_core::AttachmentBrowseType,
    sort: ticketd_core::AttachmentBrowseSort,
    quarantined: bool,
    limit: u32,
    offset: u32,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<ticketd_core::AttachmentBrowseRow>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.browse_attachments_filtered(
                file_type,
                sort,
                quarantined,
                limit,
                offset,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn attachment_stack_page(
    scope: ticketd_core::AttachmentStackScope,
    file_type: ticketd_core::AttachmentBrowseType,
    limit: u32,
    offset: u32,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<ticketd_core::AttachmentStackPage, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.attachment_stack_page(
                scope,
                file_type,
                limit,
                offset,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn attachment_browse_counts(
    quarantined: bool,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<ticketd_core::AttachmentBrowseCounts, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.attachment_browse_counts_filtered(quarantined, &tag_filter.unwrap_or_default())
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn finished_attachments(
    limit: u32,
    offset: u32,
    file_type: Option<ticketd_core::AttachmentBrowseType>,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<ticketd_core::AttachmentBrowseRow>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.finished_attachments_filtered(
                file_type.unwrap_or_default(),
                limit,
                offset,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn unused_attachments(
    limit: u32,
    offset: u32,
    file_type: Option<ticketd_core::AttachmentBrowseType>,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
) -> Result<Vec<ticketd_core::AttachmentBrowseRow>, BridgeFailure> {
    open_workspace()
        .and_then(|w| {
            w.unused_attachments_filtered(
                file_type.unwrap_or_default(),
                limit,
                offset,
                &tag_filter.unwrap_or_default(),
            )
        })
        .map_err(BridgeFailure::from)
}

#[derive(serde::Serialize)]
pub struct AttachmentSearchRow {
    #[serde(flatten)]
    result: ticketd_core::AttachmentSearchResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_label: Option<String>,
}

#[tauri::command]
pub async fn search_attachments(
    query: ticketd_core::AttachmentQuery,
    file_type: Option<ticketd_core::AttachmentBrowseType>,
    tag_filter: Option<ticketd_core::LibraryTagFilter>,
    include_owner: Option<bool>,
) -> Result<Vec<AttachmentSearchRow>, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        open_workspace()
            .and_then(|w| {
                let rows = w.search_attachments_filtered(
                    &query,
                    file_type.unwrap_or_default(),
                    &tag_filter.unwrap_or_default(),
                )?;
                let mut labels = if include_owner == Some(true) {
                    let ids: Vec<_> = rows.iter().map(|row| row.attachment.id.as_str()).collect();
                    w.attachment_owner_labels(&ids)?
                } else {
                    Default::default()
                };
                Ok(rows
                    .into_iter()
                    .map(|result| AttachmentSearchRow {
                        owner_label: labels.remove(&result.attachment.id),
                        result,
                    })
                    .collect())
            })
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command]
pub async fn rename_attachment(
    id: String,
    display_name: String,
    request_id: String,
) -> Result<Attachment, BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        match open_workspace()
            .and_then(|mut w| {
                w.write(
                    Some(&request_id),
                    WriteRequest::RenameAttachment { id, display_name },
                )
            })
            .map_err(BridgeFailure::from)?
        {
            WriteResult::Attachment(file) => Ok(file),
            _ => Err("Unexpected attachment rename result".into()),
        }
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command(async)]
pub fn inspect_attachment(id: String) -> Result<Attachment, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn ticket_attachments(
    reference: String,
) -> Result<Vec<ticketd_core::TicketFile>, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.ticket_files(&reference))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn set_ticket_attachment(
    reference: String,
    attachment_id: String,
    present: bool,
    request_id: String,
) -> Result<Ticket, BridgeFailure> {
    match open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::SetTicketAttachment {
                    reference,
                    attachment_id,
                    present,
                },
            )
        })
        .map_err(BridgeFailure::from)?
    {
        WriteResult::Ticket(ticket) => Ok(ticket),
        _ => Err("Unexpected attachment association result".into()),
    }
}

#[tauri::command(async)]
pub fn replace_ticket_attachment(
    reference: String,
    previous_id: String,
    replacement_id: String,
    request_id: String,
) -> Result<(), BridgeFailure> {
    open_workspace()
        .and_then(|mut w| {
            w.write(
                Some(&request_id),
                WriteRequest::ReplaceTicketAttachment {
                    reference,
                    previous_id,
                    replacement_id,
                },
            )
        })
        .map(|_| ())
        .map_err(BridgeFailure::from)
}

#[tauri::command]
pub async fn export_attachment(id: String, destination: String) -> Result<(), BridgeFailure> {
    tauri::async_runtime::spawn_blocking(move || {
        open_workspace()
            .and_then(|w| w.export_attachment(&id, destination))
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)?
}

#[tauri::command(async)]
pub fn open_attachment(app: tauri::AppHandle, id: String) -> Result<(), BridgeFailure> {
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(BridgeFailure::from)?
        .join("opened-files");
    let target = open_workspace()
        .and_then(|workspace| workspace.prepare_attachment_open(&id, &cache))
        .map_err(BridgeFailure::from)?;
    match target {
        ticketd_core::AttachmentOpenTarget::LocalPath(path) => app
            .opener()
            .open_path(path.to_string_lossy(), None::<&str>)
            .map_err(BridgeFailure::from),
        ticketd_core::AttachmentOpenTarget::ExternalUrl(url) => app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|_| "could not open this file in Drive".into()),
    }
}

#[tauri::command(async)]
pub fn attachment_uri(id: String) -> Result<String, BridgeFailure> {
    open_workspace()
        .and_then(|w| w.attachment_uri(&id))
        .map_err(BridgeFailure::from)
}

#[tauri::command(async)]
pub fn attachment_version_uri(id: String, revision: String) -> Result<String, BridgeFailure> {
    Ok(open_workspace()?.attachment_version_uri(&id, &revision)?)
}

#[derive(serde::Serialize)]
pub struct ResolvedAttachment {
    #[serde(flatten)]
    attachment: Attachment,
    #[serde(skip_serializing_if = "Option::is_none")]
    kept_version: Option<AttachmentRevision>,
}

#[tauri::command(async)]
pub fn resolve_attachment_uri(uri: String) -> Result<ResolvedAttachment, BridgeFailure> {
    let (attachment, kept_version) = open_workspace()?.resolve_attachment_reference(&uri)?;
    Ok(ResolvedAttachment {
        attachment,
        kept_version,
    })
}

command_family![
    upload_drive_file,
    import_attachment,
    capture_attachment,
    cancel_attachment_upload,
    attachment_upload_limit,
    attachment_workspace_id,
    set_attachment_upload_limit,
    list_attachments,
    record_attachment_open,
    record_attachment_pdf_pages,
    current_work_attachments,
    search_files,
    attachment_home_set,
    attachment_contact_sheet,
    browse_attachments,
    attachment_stack_page,
    attachment_browse_counts,
    finished_attachments,
    unused_attachments,
    search_attachments,
    attachment_cleanup_reviews,
    attachment_cleanup_review,
    purge_attachment,
    remove_remote_attachment,
    open_removed_drive_file,
    quarantine_attachment,
    restore_attachment,
    rename_attachment,
    inspect_attachment,
    ticket_attachments,
    set_ticket_attachment,
    replace_ticket_attachment,
    export_attachment,
    export_markdown_with_files,
    ticket_export_markdown,
    open_attachment,
    attachment_uri,
    resolve_attachment_uri,
    attachment_preview,
    attachment_history,
    merge_attachment,
    undo_attachment_merge,
    duplicate_attachment_groups,
    merge_duplicate_attachment_group,
    update_attachment_content,
    keep_attachment_version,
    restore_attachment_version,
    undo_attachment_content,
    attachment_version_uri,
    attachment_html,
    attachment_text_first_line,
    attachment_pdf,
    attachment_text,
    draft_retentions,
    complete_draft_cutover,
    draft_cutover_pending,
    retain_draft,
    attachment_usage,
    attachment_tags,
    set_attachment_tag,
    set_attachment_tag_group_value,
];
