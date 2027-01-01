//! Floating Quick Capture window, global keyboard shortcut, and offline-first
//! Note / Ticket / Document submission.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, RunEvent, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use tauri_plugin_notification::NotificationExt;

use ticketd_core::{AttachmentUploadDestination, Status, Workspace, WriteRequest, WriteResult};

use crate::BridgeFailure;
use crate::quick_capture_uploads::{PendingDriveUpload, UploadTarget};
use crate::tray::{OPEN_DESTINATION_EVENT, QuickCaptureIntent};

pub const QUICK_CAPTURE_WINDOW_LABEL: &str = "quick-capture";
pub const QUICK_CAPTURE_MODE_EVENT: &str = "ticketd://quick-capture-open";

const WINDOW_WIDTH: f64 = 580.0;
const INITIAL_WINDOW_HEIGHT: f64 = 248.0;
const MIN_WINDOW_HEIGHT: f64 = 200.0;
const MAX_WINDOW_HEIGHT: f64 = 680.0;
/// Room for the web engine's screen picker, which opens inside the window.
const PICKER_WINDOW_HEIGHT: f64 = 560.0;
/// The bar Quick Capture becomes while the screen is recorded.
const RECORDING_BAR: tauri::LogicalSize<f64> = tauri::LogicalSize::new(264.0, 48.0);
const RECORDING_BAR_TOP: f64 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureKind {
    Note,
    Ticket,
    Document,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub configured: Option<String>,
    pub active: bool,
    pub error: Option<String>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCaptureContext {
    pub active_project_id: Option<String>,
    pub upload_limit: u64,
    pub interactive_capture_supported: bool,
    /// The page can take a picture or a recording of a screen or window itself.
    pub display_capture_supported: bool,
    pub platform: &'static str,
}

/// How far the page's own screen capture has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayCaptureStage {
    Idle,
    /// The screen picker is open, or a picture is being taken.
    Picking,
    Recording,
}

/// Where the window was before it made room for the picker and became the recording bar.
type WindowPlace = (PhysicalPosition<i32>, PhysicalSize<u32>);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenModePayload {
    pub seq: u64,
    pub mode: Option<CaptureKind>,
    pub start_screenshot: bool,
    pub active_project_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum OpenRecordDestination {
    Ticket { reference: String },
    Document { id: String },
    Note { id: String },
}

/// Tells the main window which note was captured, so an open Scratchpad shows it.
const NOTE_CAPTURED_EVENT: &str = "ticketd://note-captured";
/// The key a saved note's notification carries its id under.
const NOTE_NOTIFICATION: &str = "note";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedImageInput {
    #[serde(default)]
    pub id: Option<String>,
    pub filename: String,
    pub data_base64: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCaptureSubmitInput {
    pub kind: CaptureKind,
    pub title: String,
    pub body: String,
    pub project_id: Option<String>,
    pub plan_id: Option<String>,
    pub tags: Vec<String>,
    pub images: Vec<StagedImageInput>,
    pub follow: bool,
    pub open_after: bool,
    pub request_id: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCaptureSubmitResult {
    pub kind: CaptureKind,
    pub reference: Option<String>,
    pub document_id: Option<String>,
    pub note_id: Option<String>,
    pub attachment_count: usize,
    pub queued_for_drive: bool,
    pub warning: Option<String>,
}

pub struct QuickCaptureState {
    active_project_id: Mutex<Option<String>>,
    registered_shortcut: Mutex<Option<String>>,
    shortcut_status: Mutex<ShortcutStatus>,
    suppress_blur_hide: AtomicBool,
    display_capture: Mutex<DisplayCaptureStage>,
    place_before_capture: Mutex<Option<WindowPlace>>,
    open_seq: AtomicU64,
    pending_open: Mutex<Option<OpenModePayload>>,
}

impl Default for QuickCaptureState {
    fn default() -> Self {
        Self {
            active_project_id: Mutex::new(None),
            registered_shortcut: Mutex::new(None),
            shortcut_status: Mutex::new(ShortcutStatus {
                configured: None,
                active: false,
                error: None,
            }),
            suppress_blur_hide: AtomicBool::new(false),
            display_capture: Mutex::new(DisplayCaptureStage::Idle),
            place_before_capture: Mutex::new(None),
            open_seq: AtomicU64::new(0),
            pending_open: Mutex::new(None),
        }
    }
}

fn is_recording(filename: &str) -> bool {
    std::path::Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["mp4", "m4v", "mov", "webm", "ogv"]
                .iter()
                .any(|video| extension.eq_ignore_ascii_case(video))
        })
}

/// Appends staged files after any typed body text: an image as an embed, a recording as
/// a link on its own line, since only images show in place.
pub fn compose_markdown_body(body: &str, embeds: &[(String, String)]) -> String {
    let trimmed = body.trim_end();
    if embeds.is_empty() {
        return trimmed.to_owned();
    }
    let lines: Vec<String> = embeds
        .iter()
        .map(|(filename, uri)| {
            let alt = filename
                .replace('[', "\\[")
                .replace(']', "\\]")
                .replace('\n', " ");
            let embed = if is_recording(filename) { "" } else { "!" };
            format!("{embed}[{alt}]({uri})")
        })
        .collect();
    let gallery = lines.join("\n\n");
    if trimmed.is_empty() {
        gallery
    } else {
        format!("{trimmed}\n\n{gallery}")
    }
}

/// Core offline-first submit routine: pre-validates capture inputs before importing
/// images so invalid drafts do not create orphan local snapshots, imports every staged
/// image using a stable per-image request ID, creates the Ticket or Document, and
/// returns any pending Google Drive background upload items.
pub fn persist_capture(
    workspace: &mut Workspace,
    input: &QuickCaptureSubmitInput,
    decoded_images: &[(String, String, Vec<u8>)],
) -> Result<(QuickCaptureSubmitResult, Vec<PendingDriveUpload>), ticketd_core::Error> {
    if input.kind == CaptureKind::Note {
        if input.body.trim().is_empty() && decoded_images.is_empty() {
            return Err(ticketd_core::Error::EmptyNote);
        }
    } else if input.kind == CaptureKind::Ticket {
        let trimmed_title = input.title.trim();
        if trimmed_title.is_empty() {
            return Err(ticketd_core::Error::EmptyTitle);
        }
        if trimmed_title.chars().count() > 1000 {
            return Err(ticketd_core::Error::Attachment(
                "Ticket title must be 1000 characters or fewer".into(),
            ));
        }
    } else if input.title.trim().is_empty()
        && input.body.trim().is_empty()
        && decoded_images.is_empty()
    {
        return Err(ticketd_core::Error::Attachment(
            "Add a title, note, or image to create a Document.".into(),
        ));
    }

    if let Some(plan_id) = input.plan_id.as_deref().filter(|id| !id.trim().is_empty()) {
        let view = workspace.show_plan_overview(plan_id)?;
        if view.plan.archived {
            return Err(ticketd_core::Error::Attachment(
                "The selected Plan is archived. Clear or choose an active Plan and try again."
                    .into(),
            ));
        }
    }

    let limit = workspace.attachment_upload_limit()?;
    for (_, _, bytes) in decoded_images {
        if bytes.len() as u64 > limit {
            return Err(ticketd_core::Error::UploadLimit { limit });
        }
    }

    let workspace_id = workspace.attachment_workspace_id()?;
    let drive_destination = match workspace.attachment_upload_destination()? {
        AttachmentUploadDestination::GoogleDrive { destination, .. } => Some(destination),
        AttachmentUploadDestination::Local => None,
    };

    let mut imported = Vec::with_capacity(decoded_images.len());
    for (image_key, filename, bytes) in decoded_images {
        let img_req_id = format!("qc-img-{image_key}");
        let attachment =
            workspace.import_attachment_bytes(&img_req_id, filename, bytes, |_, _| true)?;
        let uri = format!("ticketd://attachment/{workspace_id}/{}", attachment.id);
        imported.push((image_key.clone(), attachment, filename.clone(), uri));
    }

    let embeds: Vec<(String, String)> = imported
        .iter()
        .map(|(_, _, filename, uri)| (filename.clone(), uri.clone()))
        .collect();
    let final_body = compose_markdown_body(&input.body, &embeds);

    match input.kind {
        // Pictures of a note stay local snapshots: the Drive queue rewrites
        // only Ticket and Document bodies.
        CaptureKind::Note => {
            let note = match workspace.write(
                Some(&input.request_id),
                WriteRequest::CreateNote {
                    body: final_body,
                    tags: input.tags.clone(),
                },
            )? {
                WriteResult::Note(note) => note,
                _ => {
                    return Err(ticketd_core::Error::Attachment(
                        "Unexpected note creation result".into(),
                    ));
                }
            };
            let result = QuickCaptureSubmitResult {
                kind: CaptureKind::Note,
                reference: None,
                document_id: None,
                note_id: Some(note.id),
                attachment_count: imported.len(),
                queued_for_drive: false,
                warning: None,
            };
            Ok((result, Vec::new()))
        }
        CaptureKind::Ticket => {
            let title = input.title.trim().to_owned();
            let ticket = match workspace.write(
                Some(&input.request_id),
                WriteRequest::CreateTicketWithContent {
                    title,
                    body: final_body,
                    status: Status::Todo,
                    project_id: input.project_id.clone().filter(|id| !id.trim().is_empty()),
                    plan_id: input.plan_id.clone().filter(|id| !id.trim().is_empty()),
                    tags: input.tags.clone(),
                    follow: input.follow,
                    blockers: Vec::new(),
                    project_status: None,
                    ticket_type: None,
                    fields: Default::default(),
                },
            )? {
                WriteResult::Ticket(ticket) => ticket,
                _ => {
                    return Err(ticketd_core::Error::Attachment(
                        "Unexpected ticket creation result".into(),
                    ));
                }
            };
            for (image_key, attachment, _, _) in &imported {
                let link_req = format!("qc-link-{}-{image_key}", input.request_id);
                let _ = workspace.write(
                    Some(&link_req),
                    WriteRequest::SetTicketAttachment {
                        reference: ticket.reference.clone(),
                        attachment_id: attachment.id.clone(),
                        present: true,
                    },
                )?;
            }
            let queued: Vec<PendingDriveUpload> = match drive_destination {
                Some(destination) => imported
                    .iter()
                    .map(|(image_key, attachment, filename, _)| PendingDriveUpload {
                        id: uuid::Uuid::new_v4().to_string(),
                        request_id: format!("qc-drive-{image_key}"),
                        local_attachment_id: attachment.id.clone(),
                        workspace_id: workspace_id.clone(),
                        filename: filename.clone(),
                        target: UploadTarget::Ticket {
                            reference: ticket.reference.clone(),
                        },
                        destination: destination.clone(),
                        uploaded_attachment_id: None,
                        attempts: 0,
                    })
                    .collect(),
                None => Vec::new(),
            };
            let result = QuickCaptureSubmitResult {
                kind: CaptureKind::Ticket,
                reference: Some(ticket.reference),
                document_id: None,
                note_id: None,
                attachment_count: imported.len(),
                queued_for_drive: false,
                warning: None,
            };
            Ok((result, queued))
        }
        CaptureKind::Document => {
            let title = (!input.title.trim().is_empty()).then(|| input.title.trim().to_owned());
            let document = match workspace.write(
                Some(&input.request_id),
                WriteRequest::CreateDocument {
                    title,
                    summary: None,
                    body: final_body,
                },
            )? {
                WriteResult::Document(doc) => doc,
                _ => {
                    return Err(ticketd_core::Error::Attachment(
                        "Unexpected document creation result".into(),
                    ));
                }
            };
            for tag in &input.tags {
                if !tag.trim().is_empty() {
                    let _ = workspace.set_document_tag(&document.id, tag.trim(), true);
                }
            }
            let mut warning = None;
            if let Some(plan_id) = input.plan_id.as_deref().filter(|id| !id.trim().is_empty()) {
                let plan_req = format!("{}-plan", input.request_id);
                if let Err(error) = workspace.write(
                    Some(&plan_req),
                    WriteRequest::SetPlanDocument {
                        plan_id: plan_id.to_owned(),
                        document_id: document.id.clone(),
                        present: true,
                    },
                ) {
                    tracing::warn!(
                        error_kind = error.diagnostic_name(),
                        "created document in quick capture but could not link it to the selected plan"
                    );
                    warning = Some(
                        "Document was created, but it could not be linked to the selected Plan."
                            .to_owned(),
                    );
                }
            }
            let queued: Vec<PendingDriveUpload> = match drive_destination {
                Some(destination) => imported
                    .iter()
                    .map(|(image_key, attachment, filename, _)| PendingDriveUpload {
                        id: uuid::Uuid::new_v4().to_string(),
                        request_id: format!("qc-drive-{image_key}"),
                        local_attachment_id: attachment.id.clone(),
                        workspace_id: workspace_id.clone(),
                        filename: filename.clone(),
                        target: UploadTarget::Document {
                            id: document.id.clone(),
                        },
                        destination: destination.clone(),
                        uploaded_attachment_id: None,
                        attempts: 0,
                    })
                    .collect(),
                None => Vec::new(),
            };
            let result = QuickCaptureSubmitResult {
                kind: CaptureKind::Document,
                reference: None,
                document_id: Some(document.id),
                note_id: None,
                attachment_count: imported.len(),
                queued_for_drive: false,
                warning,
            };
            Ok((result, queued))
        }
    }
}

fn display_capture_stage(app: &AppHandle) -> DisplayCaptureStage {
    app.try_state::<QuickCaptureState>()
        .and_then(|state| state.display_capture.lock().ok().map(|stage| *stage))
        .unwrap_or(DisplayCaptureStage::Idle)
}

fn ensure_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    if let Some(existing) = app.get_webview_window(QUICK_CAPTURE_WINDOW_LABEL) {
        return Ok(existing);
    }
    let builder = WebviewWindowBuilder::new(
        app,
        QUICK_CAPTURE_WINDOW_LABEL,
        WebviewUrl::App("index.html".into()),
    )
    .title("Quick Capture")
    .inner_size(WINDOW_WIDTH, INITIAL_WINDOW_HEIGHT)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(true)
    .disable_drag_drop_handler()
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    // A page that starts over has let go of its capture, and cannot say so.
    .on_page_load(|window, payload| {
        let app = window.app_handle();
        if payload.event() == tauri::webview::PageLoadEvent::Started
            && display_capture_stage(app) != DisplayCaptureStage::Idle
        {
            end_display_capture(app, &window);
        }
    });
    crate::with_main_browser_args(app, builder).build()
}

/// The display currently holding the pointer, or the primary one when cursor
/// coordinates are unavailable.
fn active_monitor(app: &AppHandle) -> Option<tauri::Monitor> {
    app.cursor_position()
        .ok()
        .and_then(|cursor| {
            app.available_monitors().ok().and_then(|monitors| {
                monitors.into_iter().find(|mon| {
                    let pos = mon.position();
                    let size = mon.size();
                    cursor.x >= pos.x as f64
                        && cursor.x < (pos.x + size.width as i32) as f64
                        && cursor.y >= pos.y as f64
                        && cursor.y < (pos.y + size.height as i32) as f64
                })
            })
        })
        .or_else(|| app.primary_monitor().ok().flatten())
}

fn center_on_active_monitor(app: &AppHandle, window: &WebviewWindow) {
    let Some(monitor) = active_monitor(app) else {
        let _ = window.center();
        return;
    };
    let scale = monitor.scale_factor();
    let win_size = window.outer_size().unwrap_or(PhysicalSize::new(
        (WINDOW_WIDTH * scale) as u32,
        (INITIAL_WINDOW_HEIGHT * scale) as u32,
    ));
    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let x = mon_pos.x + ((mon_size.width as i32 - win_size.width as i32) / 2);
    // Slightly above vertical center (Spotlight / Claude Desktop optical balance).
    let y = mon_pos.y + ((mon_size.height as i32 - win_size.height as i32) * 38 / 100);
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

/// Leaves the window out of what is captured, and makes room for the picker in it.
fn make_room_for_picker(
    app: &AppHandle,
    window: &WebviewWindow,
    state: &QuickCaptureState,
) -> tauri::Result<()> {
    window.set_content_protected(true)?;
    let place = (window.outer_position()?, window.inner_size()?);
    if let Ok(mut before) = state.place_before_capture.lock() {
        *before = Some(place);
    }
    window.set_size(tauri::LogicalSize::new(WINDOW_WIDTH, PICKER_WINDOW_HEIGHT))?;
    center_on_active_monitor(app, window);
    Ok(())
}

/// Puts the window back as it was before the capture, in front and focused.
fn end_display_capture(app: &AppHandle, window: &WebviewWindow) {
    let state = app.state::<QuickCaptureState>();
    if let Ok(mut stage) = state.display_capture.lock() {
        *stage = DisplayCaptureStage::Idle;
    }
    let before = state
        .place_before_capture
        .lock()
        .ok()
        .and_then(|mut place| place.take());
    if let Some((position, size)) = before {
        let _ = window.set_size(size);
        let _ = window.set_position(position);
    }
    let _ = window.set_content_protected(false);
    let _ = window.show();
    let _ = window.set_focus();
    set_blur_guard(app, false);
}

/// Makes the window a small bar at the top of the display while it records.
fn show_recording_bar(app: &AppHandle, window: &WebviewWindow) -> tauri::Result<()> {
    window.set_size(RECORDING_BAR)?;
    if let Some(monitor) = active_monitor(app) {
        let scale = monitor.scale_factor();
        let left = (f64::from(monitor.size().width) - RECORDING_BAR.width * scale) / 2.0;
        window.set_position(PhysicalPosition::new(
            monitor.position().x + left as i32,
            monitor.position().y + (RECORDING_BAR_TOP * scale) as i32,
        ))?;
    }
    Ok(())
}

pub fn show_window(app: &AppHandle, mode: Option<CaptureKind>, start_screenshot: bool) {
    let window = match ensure_window(app) {
        Ok(window) => window,
        Err(error) => {
            tracing::warn!(%error, "could not create quick capture window");
            return;
        }
    };
    center_on_active_monitor(app, &window);
    let _ = window.show();
    let _ = window.set_focus();
    let (seq, active_project_id) = app
        .try_state::<QuickCaptureState>()
        .map(|state| {
            let seq = state.open_seq.fetch_add(1, Ordering::SeqCst) + 1;
            let project_id = state.active_project_id.lock().ok().and_then(|g| g.clone());
            (seq, project_id)
        })
        .unwrap_or((1, None));
    let payload = OpenModePayload {
        seq,
        mode,
        start_screenshot,
        active_project_id,
    };
    if let Some(state) = app.try_state::<QuickCaptureState>()
        && let Ok(mut pending) = state.pending_open.lock()
    {
        *pending = Some(payload.clone());
    }
    let _ = app.emit_to(
        QUICK_CAPTURE_WINDOW_LABEL,
        QUICK_CAPTURE_MODE_EVENT,
        payload,
    );
}

pub fn hide_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(QUICK_CAPTURE_WINDOW_LABEL) {
        let _ = window.hide();
    }
}

pub fn set_blur_guard(app: &AppHandle, suppressed: bool) {
    if let Some(state) = app.try_state::<QuickCaptureState>() {
        state.suppress_blur_hide.store(suppressed, Ordering::SeqCst);
    }
}

/// What a saved note's notification says under its title: the note's text.
fn note_notification_body(body: &str, only_recordings: bool) -> &str {
    match body.trim() {
        "" if only_recordings => "Recording",
        "" => "Picture",
        text => text,
    }
}

/// Says a note was saved. Shown from here, so a click can bring the note into
/// view: the capture window is already hidden.
fn notify_note_saved(app: &AppHandle, id: &str, body: &str, only_recordings: bool) {
    let shown = app
        .notification()
        .builder()
        .title("Saved to Scratchpad")
        .body(note_notification_body(body, only_recordings))
        .extra(NOTE_NOTIFICATION, id)
        .show();
    if let Err(error) = shown {
        tracing::warn!(%error, "could not show the saved note notification");
    }
}

/// Shows the main window with the note in view.
fn open_note(app: &AppHandle, id: String) {
    crate::tray::show_main_window(app);
    let _ = app.emit_to(
        "main",
        OPEN_DESTINATION_EVENT,
        OpenRecordDestination::Note { id },
    );
}

/// A click on a saved note's notification opens the note.
fn open_note_on_click(app: &AppHandle) {
    let handle = app.clone();
    // Registering cannot fail on desktop; the signature is the mobile one.
    let _ = app.notification().on_action(move |performed| {
        let note = performed
            .notification()
            .and_then(|shown| shown.extra().get(NOTE_NOTIFICATION))
            .and_then(|id| id.as_str());
        if let Some(id) = note
            && performed.action_id() == "tap"
        {
            open_note(&handle, id.to_owned());
        }
    });
}

/// Handles a Quick Capture intent triggered from the tray icon, tray menu, or global shortcut.
pub fn handle_intent(app: &AppHandle, intent: QuickCaptureIntent) {
    // The window holds the picker or is the recording bar: leave it as it is, and take
    // the keyboard to Share or Stop.
    if display_capture_stage(app) != DisplayCaptureStage::Idle {
        if let Some(window) = app.get_webview_window(QUICK_CAPTURE_WINDOW_LABEL) {
            let _ = window.show();
            let _ = window.set_focus();
        }
        return;
    }
    match intent {
        QuickCaptureIntent::Toggle => {
            if let Some(window) = app.get_webview_window(QUICK_CAPTURE_WINDOW_LABEL)
                && window.is_visible().unwrap_or(false)
                && window.is_focused().unwrap_or(false)
            {
                let _ = window.hide();
                return;
            }
            show_window(app, None, false);
        }
        QuickCaptureIntent::NewTicket => show_window(app, Some(CaptureKind::Ticket), false),
        QuickCaptureIntent::NewDocument => show_window(app, Some(CaptureKind::Document), false),
        #[cfg(target_os = "macos")]
        QuickCaptureIntent::CaptureScreenshot => show_window(app, None, true),
    }
}

/// Registers (or clears) the global keyboard shortcut for Quick Capture.
/// Never crashes on Wayland restrictions or shortcut conflicts; stores the live status.
pub fn apply_shortcut(app: &AppHandle, shortcut: Option<&str>) -> ShortcutStatus {
    let state = app.try_state::<QuickCaptureState>();
    let previous = state
        .as_ref()
        .and_then(|s| s.registered_shortcut.lock().ok().and_then(|mut g| g.take()));

    if let Some(prev_str) = previous
        && let Ok(parsed) = prev_str.parse::<Shortcut>()
    {
        let _ = app.global_shortcut().unregister(parsed);
    }

    let status = match shortcut.map(str::trim).filter(|s| !s.is_empty()) {
        None => ShortcutStatus {
            configured: None,
            active: false,
            error: None,
        },
        Some(raw) => match raw.parse::<Shortcut>() {
            Err(error) => {
                tracing::warn!(%error, "invalid quick capture global shortcut");
                ShortcutStatus {
                    configured: Some(raw.to_owned()),
                    active: false,
                    error: Some(format!("Couldn't parse shortcut: {error}")),
                }
            }
            Ok(parsed) => match app.global_shortcut().on_shortcut(parsed, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    handle_intent(app, QuickCaptureIntent::Toggle);
                }
            }) {
                Ok(()) => {
                    if let Some(s) = &state
                        && let Ok(mut guard) = s.registered_shortcut.lock()
                    {
                        *guard = Some(raw.to_owned());
                    }
                    tracing::info!("registered quick capture global shortcut");
                    ShortcutStatus {
                        configured: Some(raw.to_owned()),
                        active: true,
                        error: None,
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "could not register quick capture global shortcut");
                    ShortcutStatus {
                        configured: Some(raw.to_owned()),
                        active: false,
                        error: Some(format!(
                            "Shortcut is unavailable or in use by another app ({error})"
                        )),
                    }
                }
            },
        },
    };

    if let Some(s) = &state
        && let Ok(mut guard) = s.shortcut_status.lock()
    {
        *guard = status.clone();
    }
    status
}

/// Initializes managed Quick Capture state, background Drive upload queue, and global shortcut.
pub fn start(app: &AppHandle) {
    app.manage(QuickCaptureState::default());
    crate::quick_capture_uploads::start(app);
    open_note_on_click(app);
    #[cfg(not(feature = "perf-lab"))]
    {
        let prefs = crate::quick_capture_prefs::current(app);
        let _ = apply_shortcut(app, prefs.shortcut.as_deref());
    }
}

/// Handles blur-to-hide and close-to-hide events for the `"quick-capture"` window.
pub fn on_run_event(app: &AppHandle, event: &RunEvent) {
    let Some(state) = app.try_state::<QuickCaptureState>() else {
        return;
    };
    match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == QUICK_CAPTURE_WINDOW_LABEL => {
            api.prevent_close();
            // Hiding the recording bar would take away the only Stop.
            if display_capture_stage(app) == DisplayCaptureStage::Idle {
                hide_window(app);
            }
        }
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Focused(false),
            ..
        } if label == QUICK_CAPTURE_WINDOW_LABEL
            && !state.suppress_blur_hide.load(Ordering::SeqCst) =>
        {
            hide_window(app);
        }
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Destroyed,
            ..
        } if label == "main" => {
            if let Some(qc) = app.get_webview_window(QUICK_CAPTURE_WINDOW_LABEL) {
                let _ = qc.destroy();
            }
        }
        _ => {}
    }
}

#[tauri::command]
pub fn quick_capture_take_pending_open(
    state: State<'_, QuickCaptureState>,
) -> Option<OpenModePayload> {
    state.pending_open.lock().ok().and_then(|mut g| g.take())
}

#[tauri::command]
pub fn set_active_project_context(state: State<'_, QuickCaptureState>, project_id: Option<String>) {
    if let Ok(mut guard) = state.active_project_id.lock() {
        *guard = project_id.filter(|id| !id.trim().is_empty());
    }
}

#[tauri::command]
pub fn quick_capture_context(
    state: State<'_, QuickCaptureState>,
) -> Result<QuickCaptureContext, BridgeFailure> {
    let active_project_id = state
        .active_project_id
        .lock()
        .ok()
        .and_then(|guard| guard.clone());
    let upload_limit = crate::open_workspace()
        .and_then(|w| w.attachment_upload_limit())
        .map_err(BridgeFailure::from)?;
    Ok(QuickCaptureContext {
        active_project_id,
        upload_limit,
        interactive_capture_supported: cfg!(target_os = "macos"),
        display_capture_supported: cfg!(windows),
        platform: std::env::consts::OS,
    })
}

#[tauri::command]
pub fn quick_capture_shortcut_status(state: State<'_, QuickCaptureState>) -> ShortcutStatus {
    state
        .shortcut_status
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or(ShortcutStatus {
            configured: None,
            active: false,
            error: None,
        })
}

#[tauri::command]
pub fn quick_capture_hide(app: AppHandle) {
    hide_window(&app);
}

#[tauri::command]
pub fn quick_capture_set_blur_guard(app: AppHandle, suppressed: bool) {
    set_blur_guard(&app, suppressed);
}

/// Prepares the window for the page's own screen capture: it stays open while another
/// window has the focus, is left out of what is captured, has room for the picker, and is a
/// small bar while recording. `Idle` puts it back.
#[tauri::command]
pub fn quick_capture_set_display_capture(
    app: AppHandle,
    state: State<'_, QuickCaptureState>,
    stage: DisplayCaptureStage,
) -> Result<(), BridgeFailure> {
    let failed = |error: tauri::Error| {
        tracing::warn!(%error, "could not prepare quick capture for screen capture");
        BridgeFailure::plain("Couldn't prepare the Quick Capture window for screen capture")
    };
    let Some(window) = app.get_webview_window(QUICK_CAPTURE_WINDOW_LABEL) else {
        return Ok(());
    };
    if let Ok(mut current) = state.display_capture.lock() {
        *current = stage;
    }
    match stage {
        DisplayCaptureStage::Picking => {
            set_blur_guard(&app, true);
            make_room_for_picker(&app, &window, &state).map_err(failed)
        }
        DisplayCaptureStage::Recording => show_recording_bar(&app, &window).map_err(failed),
        DisplayCaptureStage::Idle => {
            end_display_capture(&app, &window);
            Ok(())
        }
    }
}

#[tauri::command]
pub fn quick_capture_resize(app: AppHandle, height: f64) {
    if display_capture_stage(&app) != DisplayCaptureStage::Idle {
        return;
    }
    if let Some(window) = app.get_webview_window(QUICK_CAPTURE_WINDOW_LABEL) {
        let clamped = height.clamp(MIN_WINDOW_HEIGHT, MAX_WINDOW_HEIGHT);
        let _ = window.set_size(tauri::LogicalSize::new(WINDOW_WIDTH, clamped));
    }
}

#[tauri::command]
pub async fn quick_capture_submit(
    app: AppHandle,
    input: QuickCaptureSubmitInput,
) -> Result<QuickCaptureSubmitResult, BridgeFailure> {
    let open_after = input.open_after;
    let body_for_notification = input.body.clone();
    let only_recordings = input.images.iter().all(|file| is_recording(&file.filename));
    let (mut result, queued) = crate::command_dispatch::blocking(move || {
        let decoded_images: Vec<(String, String, Vec<u8>)> = input
            .images
            .iter()
            .enumerate()
            .map(|(index, img)| {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(&img.data_base64)
                    .map_err(|_| BridgeFailure::plain("Could not decode image payload"))?;
                let key = img
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("{}-img-{index}", input.request_id));
                Ok((key, img.filename.clone(), bytes))
            })
            .collect::<Result<Vec<_>, BridgeFailure>>()?;
        crate::open_workspace()
            .and_then(|mut workspace| persist_capture(&mut workspace, &input, &decoded_images))
            .map_err(BridgeFailure::from)
    })
    .await
    .map_err(BridgeFailure::from)??;

    if !queued.is_empty() {
        match crate::quick_capture_uploads::enqueue(&app, queued).await {
            Ok(()) => {
                result.queued_for_drive = true;
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    "local quick capture succeeded, but Drive retry queue could not be persisted"
                );
                result.queued_for_drive = false;
                if result.warning.is_none() {
                    result.warning = Some(
                        "Saved locally, but the background Google Drive upload queue could not be persisted on this computer.".to_owned(),
                    );
                }
            }
        }
    }

    tracing::info!(
        record_kind = ?result.kind,
        attachment_count = result.attachment_count,
        queued_for_drive = result.queued_for_drive,
        open_after,
        "quick capture submitted"
    );

    hide_window(&app);
    if let Some(id) = &result.note_id {
        if open_after {
            open_note(&app, id.clone());
        } else {
            notify_note_saved(&app, id, &body_for_notification, only_recordings);
            let _ = app.emit_to("main", NOTE_CAPTURED_EVENT, id);
        }
    } else if open_after {
        crate::tray::show_main_window(&app);
        match (&result.reference, &result.document_id) {
            (Some(reference), _) => {
                let _ = app.emit_to(
                    "main",
                    OPEN_DESTINATION_EVENT,
                    OpenRecordDestination::Ticket {
                        reference: reference.clone(),
                    },
                );
            }
            (_, Some(id)) => {
                let _ = app.emit_to(
                    "main",
                    OPEN_DESTINATION_EVENT,
                    OpenRecordDestination::Document { id: id.clone() },
                );
            }
            _ => {}
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composes_markdown_body_with_escaped_image_embeds() {
        let embeds = vec![
            (
                "screen [1].png".to_owned(),
                "ticketd://attachment/ws/a1".to_owned(),
            ),
            (
                "shot-2.png".to_owned(),
                "ticketd://attachment/ws/a2".to_owned(),
            ),
        ];
        assert_eq!(
            compose_markdown_body("Steps to reproduce", &embeds),
            "Steps to reproduce\n\n![screen \\[1\\].png](ticketd://attachment/ws/a1)\n\n![shot-2.png](ticketd://attachment/ws/a2)"
        );
        assert_eq!(
            compose_markdown_body("   ", &embeds[..1]),
            "![screen \\[1\\].png](ticketd://attachment/ws/a1)"
        );
    }

    #[test]
    fn a_recording_is_a_link_on_its_own_line() {
        let embeds = vec![
            (
                "shot.png".to_owned(),
                "ticketd://attachment/ws/a1".to_owned(),
            ),
            (
                "Recording.MP4".to_owned(),
                "ticketd://attachment/ws/a2".to_owned(),
            ),
            (
                "recording-1.webm".to_owned(),
                "ticketd://attachment/ws/a3".to_owned(),
            ),
        ];
        assert_eq!(
            compose_markdown_body("Steps", &embeds),
            "Steps\n\n![shot.png](ticketd://attachment/ws/a1)\n\n[Recording.MP4](ticketd://attachment/ws/a2)\n\n[recording-1.webm](ticketd://attachment/ws/a3)"
        );
    }

    #[test]
    fn persist_capture_creates_ticket_and_document_with_local_attachments() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite")).unwrap();
        let project = workspace
            .create_project("Ticketd", dir.path().to_str().unwrap())
            .unwrap();
        let plan = workspace.create_plan("Tray Plan").unwrap();

        let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 1, 2, 3];
        let ticket_input = QuickCaptureSubmitInput {
            kind: CaptureKind::Ticket,
            title: "Fix tray spacing".to_owned(),
            body: "Captured on macOS.".to_owned(),
            project_id: Some(project.id.clone()),
            plan_id: Some(plan.id.clone()),
            tags: vec!["bug".to_owned(), "ui".to_owned()],
            images: Vec::new(),
            follow: true,
            open_after: false,
            request_id: "req-ticket-1".to_owned(),
        };
        let (ticket_res, queued) = persist_capture(
            &mut workspace,
            &ticket_input,
            &[("img-1".to_owned(), "shot.png".to_owned(), png_bytes.clone())],
        )
        .unwrap();
        assert_eq!(ticket_res.kind, CaptureKind::Ticket);
        assert_eq!(ticket_res.attachment_count, 1);
        assert!(!ticket_res.queued_for_drive);
        assert!(queued.is_empty());

        let reference = ticket_res.reference.unwrap();
        let created = workspace.show_ticket(&reference).unwrap();
        assert_eq!(created.title, "Fix tray spacing");
        assert!(created.body.contains("![shot.png](ticketd://attachment/"));
        assert_eq!(created.project_id.as_deref(), Some(project.id.as_str()));
        assert_eq!(created.plan_id.as_deref(), Some(plan.id.as_str()));
        assert_eq!(workspace.ticket_attachments(&reference).unwrap().len(), 1);

        workspace
            .add_workspace_status(
                "Drafting",
                ticketd_core::Status::InProgress,
                ticketd_core::TicketTagColor::Teal,
                None,
            )
            .unwrap();
        workspace
            .edit_workspace_status(
                "Todo",
                ticketd_core::ProjectStatusEdit {
                    name: Some("Inbox".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let unlinked = QuickCaptureSubmitInput {
            project_id: None,
            request_id: "req-ticket-2".to_owned(),
            ..ticket_input
        };
        let (captured, _) = persist_capture(&mut workspace, &unlinked, &[]).unwrap();
        let ticket = workspace.show_ticket(&captured.reference.unwrap()).unwrap();
        assert_eq!(ticket.project_status.unwrap().name, "Inbox");

        let doc_input = QuickCaptureSubmitInput {
            kind: CaptureKind::Document,
            title: "Quick notes".to_owned(),
            body: "Summary".to_owned(),
            project_id: None,
            plan_id: Some(plan.id.clone()),
            tags: vec!["research".to_owned()],
            images: Vec::new(),
            follow: false,
            open_after: false,
            request_id: "req-doc-1".to_owned(),
        };
        let (doc_res, doc_queued) = persist_capture(
            &mut workspace,
            &doc_input,
            &[("img-2".to_owned(), "note.png".to_owned(), png_bytes)],
        )
        .unwrap();
        assert_eq!(doc_res.kind, CaptureKind::Document);
        assert!(doc_queued.is_empty());
        let doc = workspace
            .show_document(&doc_res.document_id.unwrap())
            .unwrap();
        assert_eq!(doc.title.as_deref(), Some("Quick notes"));
        assert!(doc.body.contains("![note.png](ticketd://attachment/"));
    }

    #[test]
    fn persist_capture_saves_a_note_with_its_picture_to_scratchpad() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite")).unwrap();
        let mut input = QuickCaptureSubmitInput {
            kind: CaptureKind::Note,
            title: String::new(),
            body: "  ".to_owned(),
            project_id: None,
            plan_id: None,
            tags: Vec::new(),
            images: Vec::new(),
            follow: true,
            open_after: false,
            request_id: "req-note-1".to_owned(),
        };
        assert!(matches!(
            persist_capture(&mut workspace, &input, &[]),
            Err(ticketd_core::Error::EmptyNote)
        ));

        input.body = String::new();
        let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 1];
        let picture = [("img-note".to_owned(), "shot.png".to_owned(), png_bytes)];
        let (saved, queued) = persist_capture(&mut workspace, &input, &picture).unwrap();
        let note = workspace.show_note(&saved.note_id.unwrap()).unwrap();
        assert_eq!(note.board_id, ticketd_core::SCRATCHPAD_BOARD_ID);
        assert!(note.body.starts_with("![shot.png](ticketd://attachment/"));
        assert!(queued.is_empty());
    }

    #[test]
    fn a_note_notification_says_the_text_or_what_was_captured() {
        assert_eq!(
            note_notification_body(" Ask Kozo Mill\n", true),
            "Ask Kozo Mill"
        );
        assert_eq!(note_notification_body("", false), "Picture");
        assert_eq!(note_notification_body("", true), "Recording");
    }

    #[test]
    fn persist_capture_rejects_oversized_image_before_creating_record() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite")).unwrap();
        workspace.set_attachment_upload_limit(10).unwrap();

        let input = QuickCaptureSubmitInput {
            kind: CaptureKind::Ticket,
            title: "Too large".to_owned(),
            body: String::new(),
            project_id: None,
            plan_id: None,
            tags: Vec::new(),
            images: Vec::new(),
            follow: true,
            open_after: false,
            request_id: "req-over-1".to_owned(),
        };
        let err = persist_capture(
            &mut workspace,
            &input,
            &[("img-over".to_owned(), "big.png".to_owned(), vec![0u8; 32])],
        )
        .unwrap_err();
        assert!(matches!(
            err,
            ticketd_core::Error::UploadLimit { limit: 10 }
        ));
        assert_eq!(workspace.workspace_info().unwrap().tickets, 0);
    }

    #[test]
    fn persist_capture_rejects_archived_plan_before_creating_document_or_attachments() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite")).unwrap();
        let plan = workspace.create_plan("Old Plan").unwrap();
        workspace.change_plan(&plan.id, None, Some(true)).unwrap();

        let input = QuickCaptureSubmitInput {
            kind: CaptureKind::Document,
            title: "Should fail cleanly".to_owned(),
            body: "No orphan".to_owned(),
            project_id: None,
            plan_id: Some(plan.id),
            tags: Vec::new(),
            images: Vec::new(),
            follow: false,
            open_after: false,
            request_id: "req-archived-plan".to_owned(),
        };
        let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 1];
        assert!(
            persist_capture(
                &mut workspace,
                &input,
                &[("img-arch".to_owned(), "shot.png".to_owned(), png_bytes)],
            )
            .is_err()
        );
        assert_eq!(workspace.workspace_info().unwrap().documents, 0);
        assert!(workspace.attachments(50, 0).unwrap().is_empty());
    }
}

command_family![
    set_active_project_context,
    quick_capture_context: blocking,
    quick_capture_take_pending_open,
    quick_capture_shortcut_status,
    quick_capture_hide,
    quick_capture_set_blur_guard,
    quick_capture_set_display_capture,
    quick_capture_resize,
    quick_capture_submit,
];
