//! The Chat service over the bridge: commands for the Chat screens, the events they
//! listen to, and what closing the window and quitting do while Chats are working.
use crate::command_dispatch::blocking;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
use ticketd_chat_host::{
    ContextSource, HostResources, REGISTRATIONS, SendMode, SettingKey, cli, context,
};
use ticketd_core::ChatListFilter;

use tauri_plugin_opener::OpenerExt;

use crate::chat_reports::SettingChangeView;
use crate::chat_view::{LinkedRecord, Summary};
use crate::chats::{
    Answer, AttachmentInput, AttentionChats, BranchChatInput, ChatFailure, Chats, CloseAction,
    CommentSendGuard, Created, DocumentSelection, FolderFile, HarnessStatus, HistorySelection,
    LinkRef, NewChatInput, Opened, Overview, OverviewCheck, QueueEditSave, QueueEditStatus,
    QueuedDraft, QuitAction, Restored, Retention, UncertainDecision, close_action, quit_action,
};
use crate::quick_capture_prefs::QuickCaptureSettings;
use crate::ticket_agents::TicketAgentView;
use crate::tray::{self, CloseDecision};
use ticketd_chat_host::attention::{Alert, Notifier, Row, badge_text};

/// Fired when a Chat row, count or ticket's agents may have changed.
const OVERVIEW_EVENT: &str = "chat-overview";
/// Fired when Quit was asked for. Payload: `Stopping`.
const QUIT_EVENT: &str = "chat-quit-requested";
/// Fired when the person clicked a Chat's system notification. Payload: `OpenRequest`.
const OPEN_EVENT: &str = "chat-open-requested";
/// Lists refetch on every overview event, so a streaming Chat must not fire one per text update.
const OVERVIEW_INTERVAL: Duration = Duration::from_secs(1);
/// Coalesces bursts of workspace-wide change notifications before refreshing overview state.
const WORKSPACE_WAKE_COALESCE: Duration = Duration::from_millis(150);
/// Quit waits this long for harnesses to stop; each Chat's own cleanup is bounded below it.
const QUIT_TIMEOUT: Duration = Duration::from_secs(20);

type Outcome<T> = Result<T, ChatFailure>;

pub struct ChatBridge {
    chats: Arc<Chats>,
    quit_confirmed: AtomicBool,
    /// The notification id each Chat's notifications use, so a newer one replaces the
    /// older and a click finds its Chat.
    notifications: Mutex<HashMap<String, i32>>,
}

impl ChatBridge {
    pub(crate) fn step_picture_original(&self, chat_id: &str, id: &str) -> Outcome<Vec<u8>> {
        self.chats.read_step_picture(chat_id, id, true)
    }
}

#[derive(Debug, Clone, serde::Serialize)]
struct OpenRequest {
    chat_id: String,
    retention: &'static str,
}

/// The linked-record reference text a new harness session starts with (#266). It is
/// built when the session starts, so it names the CLI and the records as they are then.
fn context_source(app_version: String) -> ContextSource {
    Arc::new(move |chat_id, scratchpad| {
        let context = || {
            let path = crate::workspace_session()?.path().to_path_buf();
            // Blocking: runs the CLI with a deadline, once per new session. The host
            // calls this off the async threads.
            let status = cli::locate(&app_version, Some(&path));
            let workspace = crate::open_workspace()?;
            context::for_chat(&workspace, chat_id, &status, scratchpad)
        };
        context().map(Some).map_err(|error| error.to_string())
    })
}

impl ChatBridge {
    #[cfg(test)]
    pub(crate) fn for_test(chats: Arc<Chats>) -> Self {
        Self {
            chats,
            quit_confirmed: AtomicBool::new(false),
            notifications: Mutex::new(HashMap::new()),
        }
    }

    pub fn new(app_version: String, cache_dir: Option<PathBuf>) -> Self {
        let locator = Arc::new(cli::Locator::with_cache_dir(cache_dir));
        let resources = HostResources {
            executable_directory: std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(std::path::Path::to_owned)),
            locator: Some(Arc::clone(&locator)),
        };
        let mut adapters = Vec::new();
        let mut unavailable = Vec::new();
        for entry in REGISTRATIONS {
            match (entry.make_adapter)(&resources) {
                Ok(adapter) => adapters.push(adapter),
                Err(problem) => unavailable.push((entry.descriptor.key.as_str(), problem.message)),
            }
        }
        #[cfg(feature = "perf-lab")]
        if let Some(scripted) = crate::perf_agent::adapters() {
            adapters = scripted;
            unavailable.clear();
        }
        Self {
            chats: Chats::with_locator(
                Arc::new(crate::open_workspace),
                adapters,
                unavailable,
                Some(context_source(app_version)),
                locator,
            ),
            quit_confirmed: AtomicBool::new(false),
            notifications: Mutex::new(HashMap::new()),
        }
    }

    /// For the Automation runner, which runs its agents on the same host.
    pub fn chats(&self) -> Arc<Chats> {
        self.chats.clone()
    }
}

fn notification_id(bridge: &ChatBridge, chat_id: &str) -> i32 {
    let mut ids = bridge
        .notifications
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let next = i32::try_from(ids.len()).unwrap_or(i32::MAX - 1) + 1;
    *ids.entry(chat_id.to_owned()).or_insert(next)
}

/// Shows or withdraws system notifications as the notifier decided. Withdrawing works
/// where the platform allows it (Linux); elsewhere the system keeps what it showed.
fn alert(app: &AppHandle, alerts: Vec<Alert>) {
    let bridge = app.state::<ChatBridge>();
    for alert in alerts {
        match alert {
            Alert::Show {
                chat_id,
                title,
                body,
            } => {
                let id = notification_id(&bridge, &chat_id);
                let _ = app.notification().remove_active(vec![id]);
                let _ = app
                    .notification()
                    .builder()
                    .id(id)
                    .group(chat_id)
                    .title(title)
                    .body(body)
                    .show();
            }
            Alert::Withdraw { chat_id } => {
                let id = notification_id(&bridge, &chat_id);
                let _ = app.notification().remove_active(vec![id]);
            }
        }
    }
}

/// The app-icon count: Chats waiting for the person, minus muted ones. The window
/// title stays "ticketd".
fn set_badge(app: &AppHandle, count: usize) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let text = badge_text(count);
    #[cfg(target_os = "macos")]
    let _ = window.set_badge_label(text);
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = window.set_badge_count(text.map(|_| i64::try_from(count).unwrap_or(i64::MAX)));
    // Windows has no count; its taskbar button carries a disc while any Chat waits.
    #[cfg(windows)]
    let _ = window.set_overlay_icon(text.map(|_| waiting_disc()));
}

/// A 16px disc for the Windows taskbar overlay, in the light theme's `primary`.
#[cfg(windows)]
fn waiting_disc() -> tauri::image::Image<'static> {
    const SIZE: u32 = 16;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            let inside = dx * dx + dy * dy <= 56.0;
            rgba.extend_from_slice(&[0x17, 0x17, 0x17, if inside { 0xff } else { 0 }]);
        }
    }
    tauri::image::Image::new_owned(rgba, SIZE, SIZE)
}

/// A click on a Chat's notification brings the window back, reopening it if it was
/// closed, and opens that Chat; the Chat is marked seen when its view opens.
pub fn on_notification_click(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |performed| {
        let Some(id) = performed.notification().map(|shown| shown.id()) else {
            return;
        };
        let bridge = handle.state::<ChatBridge>();
        let chat_id = bridge
            .notifications
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(_, shown)| **shown == id)
            .map(|(chat_id, _)| chat_id.clone());
        let Some(chat_id) = chat_id else {
            return;
        };
        show_window(&handle);
        let chats = bridge.chats.clone();
        let emit_handle = handle.clone();
        tauri::async_runtime::spawn(async move {
            let lookup_id = chat_id.clone();
            let retention = blocking(move || chats.chat_retention(&lookup_id))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or("active");
            let _ = emit_handle.emit(OPEN_EVENT, OpenRequest { chat_id, retention });
        });
    });
}

/// Tells the interface when Chat summaries change, from the host's own signal rather
/// than the workspace poll.
pub fn watch_overview(app: &AppHandle) {
    let chats = app.state::<ChatBridge>().chats();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut workspace_changed = crate::wake::CHANGED.subscribe();
        let mut changed = loop {
            let started = {
                let chats = chats.clone();
                blocking(move || chats.changed()).await
            };
            if let Ok(Ok(changed)) = started {
                break changed;
            }
            // The Workspace may still be opening or being replaced.
            let _ = tokio::time::timeout(crate::wake::IDLE, workspace_changed.changed()).await;
        };
        let (mut seen, mut shown) = (None, None);
        // The ticket labels and sub-agent links as last announced: a change appears and goes
        // with the overview event, which lists, labels, and linked Chats fetch again on.
        let mut labels = LabelWatch::new(None);
        let mut sub_agent_links = SubAgentLinkWatch::new(None);
        let mut notifier = Notifier::default();
        let mut native_overview = None;
        let mut next_attention_read = Instant::now() + Duration::from_secs(60);
        // Run startup Project refresh, initial overview bundle, and settled answer recovery
        // under one blocking closure sharing a single Workspace handle.
        let startup = {
            let chats = chats.clone();
            blocking(move || chats.watch_overview_startup()).await.ok()
        };
        let (projects_result, initial_bundle) = match startup {
            Some((projects_result, initial_bundle)) => {
                (Some(projects_result), Some(initial_bundle))
            }
            None => (None, None),
        };
        let mut project_retry = projects_result
            .and_then(Result::err)
            .map(|_| Instant::now() + OVERVIEW_INTERVAL);
        // The first reading sets what is already there; nothing in it is announced.
        let (sent, current, current_sub_links) = match initial_bundle {
            Some(Ok(bundle)) => {
                let rows = Arc::new(bundle.rows);
                notify(&app, &chats, &mut notifier, &rows);
                shown = Some((rows, bundle.trashed));
                publish_native_attention(&app, &mut native_overview, &bundle.overview);
                let sent = Some(emit_overview(
                    &app,
                    bundle.overview,
                    bundle.ticket_agents.as_ref(),
                ));
                (sent, bundle.ticket_agents, bundle.sub_agent_links)
            }
            _ => (None, None, None),
        };
        labels.after_overview(current, sent);
        let mut label_retry = labels
            .retry_due()
            .then(|| Instant::now() + OVERVIEW_INTERVAL);
        sub_agent_links.after_overview(current_sub_links, sent);
        let mut sub_link_retry = sub_agent_links
            .retry_due()
            .then(|| Instant::now() + OVERVIEW_INTERVAL);
        let mut workspace_wake_deadline: Option<Instant> = None;
        loop {
            // A quiet window that ends is a reason to read again, like a change.
            let quiet = notifier.deadline();
            enum Wake {
                Chat,
                Workspace,
            }
            let wake = tokio::select! {
                changed = changed.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    Wake::Chat
                }
                Ok(()) = workspace_changed.changed(), if workspace_wake_deadline.is_none() => {
                    workspace_changed.borrow_and_update();
                    workspace_wake_deadline = Some(Instant::now() + WORKSPACE_WAKE_COALESCE);
                    continue;
                }
                () = sleep_until(workspace_wake_deadline) => {
                    workspace_wake_deadline = None;
                    workspace_changed.borrow_and_update();
                    Wake::Workspace
                }
                () = sleep_until(project_retry) => {
                    workspace_wake_deadline = None;
                    workspace_changed.borrow_and_update();
                    Wake::Workspace
                }
                () = sleep_until(label_retry) => {
                    workspace_wake_deadline = None;
                    workspace_changed.borrow_and_update();
                    Wake::Workspace
                }
                () = sleep_until(sub_link_retry) => {
                    workspace_wake_deadline = None;
                    workspace_changed.borrow_and_update();
                    Wake::Workspace
                }
                () = sleep_until(quiet) => Wake::Chat,
                () = sleep_until(Some(next_attention_read)) => {
                    // Only time-based badge eligibility can change without a write.
                    next_attention_read = Instant::now() + Duration::from_secs(60);
                    if let Some((rows, _)) = &shown {
                        let chats = chats.clone();
                        let rows = Arc::clone(rows);
                        if let Ok(Ok(overview)) =
                            blocking(move || chats.inbox_overview(&rows)).await
                        {
                            publish_native_attention(&app, &mut native_overview, &overview);
                        }
                    }
                    continue;
                }
            };
            let projects_changed = match wake {
                Wake::Workspace => {
                    // Combine answer publishing, Project refresh, ticket agent labels,
                    // sub-agent links, native inbox attention, and conditional overview
                    // calculation into one blocking closure sharing a single Workspace handle.
                    let chats = chats.clone();
                    let shown_rows = shown.as_ref().map(|(rows, _)| Arc::clone(rows));
                    let refresh = blocking(move || {
                        let step = chats.watch_workspace_refresh(
                            shown_rows.as_deref().map(Vec::as_slice),
                            |current, current_sub_links| {
                                labels.changed(current)
                                    || sub_agent_links.changed(current_sub_links)
                            },
                        );
                        (labels, sub_agent_links, step)
                    })
                    .await;
                    let Ok((returned_labels, returned_sub_links, step)) = refresh else {
                        break;
                    };
                    labels = returned_labels;
                    sub_agent_links = returned_sub_links;
                    let projects_changed = match step.projects_result {
                        Ok(changed) => {
                            project_retry = None;
                            changed
                        }
                        Err(_) => {
                            project_retry = Some(Instant::now() + OVERVIEW_INTERVAL);
                            false
                        }
                    };
                    if !projects_changed {
                        if let Some(native) = &step.native_overview {
                            publish_native_attention(&app, &mut native_overview, native);
                        }
                        let overview = step.overview;
                        announce_refresh(
                            &mut labels,
                            &mut sub_agent_links,
                            step.labels,
                            step.sub_agent_links,
                            || overview.clone(),
                            |counts, current_labels| emit_overview(&app, counts, current_labels),
                        );
                        label_retry = labels
                            .retry_due()
                            .then(|| Instant::now() + OVERVIEW_INTERVAL);
                        sub_link_retry = sub_agent_links
                            .retry_due()
                            .then(|| Instant::now() + OVERVIEW_INTERVAL);
                        continue;
                    }
                    true
                }
                Wake::Chat => {
                    let pending_workspace = workspace_wake_deadline.take().is_some();
                    if pending_workspace {
                        workspace_changed.borrow_and_update();
                    }
                    let chats = chats.clone();
                    match blocking(move || {
                        chats.publish_and_maybe_refresh_projects(pending_workspace)
                    })
                    .await
                    {
                        Ok(Some(Ok(changed))) => {
                            project_retry = None;
                            changed
                        }
                        Ok(Some(Err(_))) => {
                            project_retry = Some(Instant::now() + OVERVIEW_INTERVAL);
                            false
                        }
                        Ok(None) | Err(_) => false,
                    }
                }
            };
            if quiet.is_none_or(|at| at > Instant::now()) {
                tokio::time::sleep(OVERVIEW_INTERVAL).await;
            }
            changed.borrow_and_update();
            // Nothing was written and no live state moved: nothing to read, unless a
            // quiet window has ended. Check and build the bundle under one checkout.
            let due = notifier.deadline().is_some_and(|at| at <= Instant::now());
            let force = due || projects_changed;
            let Ok((prev_seen, check)) = ({
                let chats = chats.clone();
                let prev_seen = seen.take();
                blocking(move || {
                    let check = chats.overview_bundle_if_changed(prev_seen.as_ref(), force, true);
                    (prev_seen, check)
                })
                .await
            }) else {
                continue;
            };
            let bundle_result = match check {
                OverviewCheck::Unavailable | OverviewCheck::Unchanged => {
                    seen = prev_seen;
                    continue;
                }
                OverviewCheck::Changed { digest, bundle } => {
                    seen = Some(digest);
                    bundle
                }
            };
            let Ok(bundle) = bundle_result else {
                // A label or sub-agent link change waits for the overview too: try again soon.
                labels.failed();
                label_retry = labels
                    .retry_due()
                    .then(|| Instant::now() + OVERVIEW_INTERVAL);
                sub_agent_links.failed();
                sub_link_retry = sub_agent_links
                    .retry_due()
                    .then(|| Instant::now() + OVERVIEW_INTERVAL);
                continue;
            };
            let (overview, rows, trashed, current, current_sub_links) = (
                bundle.overview,
                Arc::new(bundle.rows),
                bundle.trashed,
                bundle.ticket_agents,
                bundle.sub_agent_links,
            );
            notify(&app, &chats, &mut notifier, &rows);
            let announced = labels.changed(&current) || sub_agent_links.changed(&current_sub_links);
            let digest = (rows, trashed);
            // Lists are fetched again on this event, so it fires only when a row or the
            // counts would read differently; a text checkpoint alone changes neither.
            let mut sent = None;
            publish_native_attention(&app, &mut native_overview, &overview);
            if shown.as_ref() != Some(&digest) || announced {
                shown = Some(digest);
                sent = Some(emit_overview(&app, overview, current.as_ref()));
            }
            labels.after_overview(current, sent);
            label_retry = labels
                .retry_due()
                .then(|| Instant::now() + OVERVIEW_INTERVAL);
            sub_agent_links.after_overview(current_sub_links, sent);
            sub_link_retry = sub_agent_links
                .retry_due()
                .then(|| Instant::now() + OVERVIEW_INTERVAL);
        }
    });
}

type LabelDigest = Vec<(String, Vec<TicketAgentView>)>;
type SubAgentLinkDigest = Vec<(String, String, String)>;
type LabelWatch = DigestWatch<LabelDigest>;
type SubAgentLinkWatch = DigestWatch<SubAgentLinkDigest>;

#[cfg_attr(test, derive(ts_rs::TS))]
/// Counts and the local ticket agents, with one digest shared by the renderer.
#[derive(Clone, Serialize)]
pub struct ChatOverview<T> {
    #[serde(flatten)]
    counts: Overview,
    ticket_agents: Option<T>,
}

fn publish_native_attention(app: &AppHandle, previous: &mut Option<Overview>, overview: &Overview) {
    if previous.as_ref().is_some_and(|saved| {
        saved.app_icon == overview.app_icon
            && saved.tray_attention == overview.tray_attention
            && saved.working == overview.working
    }) {
        return;
    }
    tray::update_chat_overview(app, overview);
    set_badge(app, overview.app_icon);
    *previous = Some(overview.clone());
}

fn emit_overview(app: &AppHandle, counts: Overview, ticket_agents: Option<&LabelDigest>) -> bool {
    app.emit(
        OVERVIEW_EVENT,
        ChatOverview {
            counts,
            ticket_agents,
        },
    )
    .is_ok()
}

/// Announce label and sub-agent link changes on a workspace refresh without double-emitting
/// or advancing `sub_agent_links` unless emission actually succeeded.
fn announce_refresh<O>(
    labels: &mut LabelWatch,
    sub_agent_links: &mut SubAgentLinkWatch,
    current_labels: Option<LabelDigest>,
    current_sub_links: Option<SubAgentLinkDigest>,
    mut overview: impl FnMut() -> Option<O>,
    mut emit: impl FnMut(O, Option<&LabelDigest>) -> bool,
) {
    let mut emitted = false;
    let mut emit_attempted = false;
    let mut overview_failed = false;
    {
        let mut read_overview = || {
            let result = overview();
            if result.is_none() {
                overview_failed = true;
            }
            result
        };
        labels.announce(
            current_labels.clone(),
            &mut read_overview,
            |counts, current| {
                emit_attempted = true;
                emitted = emit(counts, Some(current));
                emitted
            },
        );
    }
    if emitted {
        sub_agent_links.after_overview(current_sub_links, Some(true));
    } else if emit_attempted || overview_failed {
        sub_agent_links.after_overview(current_sub_links, Some(false));
    } else {
        sub_agent_links.announce(current_sub_links, overview, |counts, _| {
            emit(counts, current_labels.as_ref())
        });
    }
}

/// What one look at the ticket labels came to.
#[derive(Debug, PartialEq, Eq)]
enum Announced {
    /// Nothing differs from what was announced.
    Quiet,
    /// The overview event went out with the change.
    Sent,
    /// A change is pending: the labels or the overview could not be read, or the event
    /// could not be sent.
    Retry,
}

/// A digest as last announced. A change counts as announced only once its
/// overview event is out; until then it stays pending, found again on the next wake and
/// retried a bounded number of times after a failure.
struct DigestWatch<T> {
    announced: Option<T>,
    failures: u32,
}

impl<T: PartialEq> DigestWatch<T> {
    /// Tries at one change, the first included.
    const ATTEMPTS: u32 = 5;

    fn new(announced: Option<T>) -> Self {
        Self {
            announced,
            failures: 0,
        }
    }

    /// Whether `current` differs from the last announced; nothing is recorded.
    fn changed(&self, current: &Option<T>) -> bool {
        current.is_some() && *current != self.announced
    }

    /// A failed try is followed by another one soon, up to `ATTEMPTS`.
    fn retry_due(&self) -> bool {
        (1..Self::ATTEMPTS).contains(&self.failures)
    }

    /// The change in `current` went out with an overview event.
    fn sent(&mut self, current: Option<T>) {
        if current.is_some() {
            self.announced = current;
        }
        self.failures = 0;
    }

    /// Nothing is pending any more.
    fn settled(&mut self) {
        self.failures = 0;
    }

    /// What `current` came to after an overview pass: `sent` is whether that
    /// pass's event went out (`None`: it sent none). A read that failed is a failure
    /// whether or not rows changed too.
    fn after_overview(&mut self, current: Option<T>, sent: Option<bool>) {
        match (self.changed(&current), sent) {
            _ if current.is_none() => self.failed(),
            (true, Some(true)) => self.sent(current),
            (true, _) => self.failed(),
            (false, _) => self.settled(),
        }
    }

    fn failed(&mut self) {
        self.failures = self.failures.saturating_add(1);
    }

    /// Announces the change in `current` (the digest as just read; `None` when it could
    /// not be read) by sending `overview` through `emit`, and records it as announced only
    /// when that went out.
    fn announce<O>(
        &mut self,
        current: Option<T>,
        overview: impl FnOnce() -> Option<O>,
        emit: impl FnOnce(O, &T) -> bool,
    ) -> Announced {
        let Some(current_value) = current.as_ref() else {
            self.failed();
            return Announced::Retry;
        };
        if !self.changed(&current) {
            self.settled();
            return Announced::Quiet;
        }
        if overview().is_some_and(|overview| emit(overview, current_value)) {
            self.sent(current);
            Announced::Sent
        } else {
            self.failed();
            Announced::Retry
        }
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

fn notify(app: &AppHandle, chats: &Chats, notifier: &mut Notifier, rows: &[Summary]) {
    let rows: Vec<Row<'_>> = rows
        .iter()
        .map(|row| Row {
            id: &row.id,
            title: &row.title,
            status: &row.status,
            muted: row.muted,
        })
        .collect();
    let alerts = notifier.update(&rows, &chats.in_view(), chats.notifies(), Instant::now());
    alert(app, alerts);
}

/// The interface reports the "Chat notifications" preference at startup and on change.
#[tauri::command]
pub fn chat_set_notify(bridge: State<'_, ChatBridge>, enabled: bool) {
    bridge.chats.set_notify(enabled);
}

#[tauri::command]
pub async fn chat_mark_read(bridge: State<'_, ChatBridge>, chat_id: String) -> Outcome<()> {
    bridge.chats.mark_read(&chat_id).await
}

#[tauri::command]
pub async fn chat_dismiss_turn_attention(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    turn_id: String,
    undo: Option<bool>,
) -> Outcome<()> {
    match undo {
        Some(undo) => {
            bridge
                .chats
                .change_turn_attention(&chat_id, turn_id, Some(undo))
                .await
        }
        None => bridge.chats.dismiss_turn_attention(&chat_id, turn_id).await,
    }
}

#[tauri::command]
pub async fn chat_continue_interrupted(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    turn_id: String,
) -> Outcome<()> {
    bridge.chats.continue_interrupted(&chat_id, &turn_id).await
}

/// The person read the transcript through `item_id`; the New marker goes after it.
#[tauri::command]
pub fn chat_read_through(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    item_id: String,
) -> Outcome<()> {
    bridge.chats.read_through(&chat_id, &item_id)
}

#[tauri::command]
pub async fn chat_mark_unread(bridge: State<'_, ChatBridge>, chat_id: String) -> Outcome<()> {
    bridge.chats.mark_unread(&chat_id).await
}

#[tauri::command]
pub async fn chat_set_muted(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    muted: bool,
) -> Outcome<()> {
    bridge.chats.set_muted(&chat_id, muted).await
}

#[tauri::command]
pub async fn chat_set_pinned(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    pinned: bool,
) -> Outcome<()> {
    bridge.chats.set_pinned(&chat_id, pinned).await
}

#[tauri::command]
pub fn chat_overview(bridge: State<'_, ChatBridge>) -> Outcome<ChatOverview<LabelDigest>> {
    overview_for_window(&bridge.chats)
}

fn overview_for_window(chats: &Chats) -> Outcome<ChatOverview<LabelDigest>> {
    let bundle = chats.overview_bundle(false)?;
    Ok(ChatOverview {
        counts: bundle.overview,
        ticket_agents: bundle.ticket_agents,
    })
}

#[tauri::command]
pub fn chat_list(bridge: State<'_, ChatBridge>, scope: ChatListFilter) -> Outcome<Vec<Summary>> {
    bridge.chats.list(scope)
}

#[tauri::command]
pub fn chat_list_attention(bridge: State<'_, ChatBridge>) -> Outcome<AttentionChats> {
    bridge.chats.list_attention()
}

#[tauri::command]
pub async fn chat_harnesses(
    bridge: State<'_, ChatBridge>,
    force: Option<bool>,
    readiness_only: Option<bool>,
) -> Outcome<Vec<HarnessStatus>> {
    if force.unwrap_or(false) {
        bridge.chats.force_refresh_harnesses().await
    } else if readiness_only.unwrap_or(false) {
        bridge.chats.recheck_signed_out_harnesses().await
    } else {
        bridge.chats.harnesses().await
    }
}

#[tauri::command]
pub fn chat_harness_snapshots(
    bridge: State<'_, ChatBridge>,
) -> Outcome<Vec<crate::chats::HarnessSnapshotView>> {
    bridge.chats.harness_snapshots()
}

#[tauri::command]
pub async fn chat_refresh_harness_target(
    bridge: State<'_, ChatBridge>,
    harness_id: String,
    account_id: Option<uuid::Uuid>,
    force: Option<bool>,
    with_usage: Option<bool>,
) -> Outcome<crate::chats::HarnessSnapshotView> {
    bridge
        .chats
        .refresh_harness_target(
            &harness_id,
            account_id,
            force.unwrap_or(false),
            with_usage.unwrap_or(false),
        )
        .await
}

#[tauri::command]
pub async fn chat_harness_usage(
    bridge: State<'_, ChatBridge>,
    harness_id: String,
    account_id: Option<uuid::Uuid>,
    force: Option<bool>,
) -> Outcome<ticketd_chat_host::HarnessUsage> {
    bridge
        .chats
        .read_usage(&harness_id, account_id, force.unwrap_or(false))
        .await
}

/// Currently cached device-local harness usage readings without spawning probes.
#[tauri::command]
pub fn chat_harness_usage_cached(
    bridge: State<'_, ChatBridge>,
) -> Vec<ticketd_chat_host::HarnessUsageUpdate> {
    bridge.chats.cached_usages()
}

/// The compiled-in harnesses and their declared policies, without probing installations.
#[tauri::command]
pub fn chat_harness_catalog(bridge: State<'_, ChatBridge>) -> Vec<crate::chats::HarnessInfo> {
    bridge.chats.harness_catalog()
}

/// What one harness offers before a session: models, efforts and permission modes.
#[tauri::command]
pub async fn chat_harness_options(
    bridge: State<'_, ChatBridge>,
    harness_id: String,
    codex_account_id: Option<uuid::Uuid>,
    force: Option<bool>,
) -> Outcome<crate::chat_reports::HarnessOptionsView> {
    bridge
        .chats
        .chat_options_with(&harness_id, codex_account_id, force.unwrap_or(false))
        .await
}

#[tauri::command]
pub async fn chat_harness_skills(
    bridge: State<'_, ChatBridge>,
    harness_id: String,
    folder: Option<String>,
    codex_account_id: Option<uuid::Uuid>,
    force: Option<bool>,
) -> Outcome<Vec<ticketd_chat_host::HarnessSkill>> {
    bridge
        .chats
        .skills_with(
            &harness_id,
            folder.as_deref(),
            codex_account_id,
            force.unwrap_or(false),
        )
        .await
}

#[tauri::command]
pub fn chat_folder_use(bridge: State<'_, ChatBridge>, path: String) -> Outcome<usize> {
    bridge.chats.folder_use(&path)
}

/// The Project whose checkout holds a folder New Chat may use.
#[tauri::command]
pub fn chat_folder_project(
    bridge: State<'_, ChatBridge>,
    path: String,
) -> Outcome<Option<crate::chat_view::ProjectRef>> {
    bridge.chats.folder_project(&path)
}

#[tauri::command]
pub fn chat_worktree_branch_choices(
    bridge: State<'_, ChatBridge>,
    path: String,
) -> Outcome<Option<ticketd_core::WorktreeBranchChoices>> {
    bridge.chats.worktree_branch_choices(&path)
}

#[tauri::command]
pub fn chat_worktree_folders(
    bridge: State<'_, ChatBridge>,
) -> Outcome<Vec<ticketd_core::ManagedWorktree>> {
    bridge.chats.worktree_folders()
}

#[tauri::command]
pub async fn chat_create(bridge: State<'_, ChatBridge>, input: NewChatInput) -> Outcome<Created> {
    bridge.chats.create(input).await
}

#[tauri::command]
pub async fn chat_branch_from_message(
    bridge: State<'_, ChatBridge>,
    input: BranchChatInput,
) -> Outcome<Created> {
    bridge.chats.branch_from_message(input).await
}

/// Attaches a view. Changes after the snapshot arrive on `changes` in order, numbered
/// one apart from the snapshot's cursor, each update's as one array; a `resync` entry is
/// the last one.
#[tauri::command]
pub async fn chat_open(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    history_start: Option<i64>,
    changes: Channel<Value>,
) -> Outcome<Opened> {
    let sink = Arc::new(move |change| changes.send(change).is_ok());
    bridge
        .chats
        .open(&chat_id, history_start, false, sink)
        .await
}

#[tauri::command]
pub async fn chat_earlier(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    subscription: u64,
    before: i64,
) -> Outcome<()> {
    bridge.chats.earlier(&chat_id, subscription, before).await
}

#[tauri::command]
pub fn chat_close(bridge: State<'_, ChatBridge>, subscription: u64) {
    bridge.chats.close(subscription);
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Named IPC fields and the injected state handle.
pub async fn chat_send(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    text: String,
    queue: bool,
    links: Option<Vec<LinkRef>>,
    attachments: Option<Vec<AttachmentInput>>,
    queue_edit: Option<QueueEditSave>,
    recipient: Option<String>,
    excluded: Option<Vec<String>>,
    notes: Option<Vec<String>>,
    comment_guard: Option<CommentSendGuard>,
) -> Outcome<()> {
    let mode = if queue {
        SendMode::Queue
    } else {
        SendMode::Auto
    };
    let links = links.unwrap_or_default();
    bridge
        .chats
        .send_sharing(
            &chat_id,
            &text,
            mode,
            &links,
            attachments.unwrap_or_default(),
            queue_edit,
            recipient.as_deref(),
            &excluded.unwrap_or_default(),
            &notes.unwrap_or_default(),
            comment_guard,
        )
        .await
}

#[tauri::command]
pub async fn chat_retry_message(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    turn_id: String,
    message_id: String,
    attachment_ids: Vec<String>,
) -> Outcome<()> {
    bridge
        .chats
        .retry_message(&chat_id, &turn_id, &message_id, &attachment_ids)
        .await
}

#[tauri::command]
pub fn chat_capture_attachment(
    bridge: State<'_, ChatBridge>,
    attachment: AttachmentInput,
) -> Outcome<String> {
    bridge.chats.capture_attachment(attachment)
}

#[tauri::command]
pub fn chat_attachment_preview(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    attachment_id: String,
) -> Outcome<ticketd_core::ChatAttachmentPreview> {
    bridge.chats.attachment_preview(&chat_id, &attachment_id)
}

#[tauri::command]
pub fn chat_attachment_zip_entry(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    attachment_id: String,
    path: String,
) -> Outcome<ticketd_core::ChatLocalFilePreview> {
    bridge
        .chats
        .attachment_zip_entry(&chat_id, &attachment_id, &path)
}

#[tauri::command]
pub async fn chat_attachment_pdf(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    attachment_id: String,
) -> Outcome<tauri::ipc::Response> {
    let chats = Arc::clone(&bridge.chats);
    blocking(move || {
        chats
            .attachment_pdf(&chat_id, &attachment_id)
            .map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|error| ChatFailure {
        code: "failed",
        message: error.to_string(),
        prepared_worktree: None,
        restart_at: None,
    })?
}

#[tauri::command]
pub fn chat_export_attachment(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    id: String,
    destination: PathBuf,
) -> Outcome<()> {
    bridge.chats.export_attachment(&chat_id, &id, &destination)
}

/// Files and folders for the composer's `@` menu.
#[tauri::command]
pub fn chat_files(
    bridge: State<'_, ChatBridge>,
    path: String,
    query: String,
) -> Outcome<Vec<FolderFile>> {
    bridge.chats.files(&path, &query)
}

/// The Chats linked to one record, for its page; refetched when the overview changes.
#[tauri::command]
pub fn chat_linked_to(bridge: State<'_, ChatBridge>, link: LinkRef) -> Outcome<Vec<Summary>> {
    bridge.chats.linked_to(&link)
}

/// The agents at work on one ticket, for its label; refetched when the overview changes.
#[tauri::command]
pub fn chat_ticket_agents(
    bridge: State<'_, ChatBridge>,
    ticket_id: String,
) -> Outcome<Vec<TicketAgentView>> {
    bridge.chats.ticket_agents(&ticket_id)
}

#[tauri::command]
pub fn chat_dismiss_ticket_work(bridge: State<'_, ChatBridge>, id: String) -> Outcome<()> {
    bridge.chats.dismiss_ticket_work(&id)
}

/// The whole output of one step, which views carry only the last lines of until its
/// row opens.
#[tauri::command]
pub fn chat_step_output(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    tool_id: String,
) -> Outcome<Option<String>> {
    bridge.chats.step_output(&chat_id, &tool_id)
}

#[tauri::command]
pub async fn chat_remove_queued(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    queued_id: String,
    edit: Option<bool>,
) -> Outcome<Option<QueuedDraft>> {
    if edit == Some(true) {
        bridge
            .chats
            .edit_queued(&chat_id, &queued_id)
            .await
            .map(Some)
    } else {
        bridge.chats.remove_queued(&chat_id, &queued_id).await?;
        Ok(None)
    }
}

#[tauri::command]
pub async fn chat_reorder_queued(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    expected_order: Vec<String>,
    order: Vec<String>,
) -> Outcome<()> {
    bridge
        .chats
        .reorder_queued(&chat_id, expected_order, order)
        .await
}

#[tauri::command]
pub fn chat_check_queue_edits(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    saves: Vec<String>,
    removals: Vec<String>,
) -> Outcome<QueueEditStatus> {
    bridge.chats.check_queue_edits(&chat_id, saves, removals)
}

#[tauri::command]
pub async fn chat_confirm_queue_edit(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    queued_id: String,
    transfer_id: String,
) -> Outcome<bool> {
    bridge
        .chats
        .confirm_queue_edit(&chat_id, &queued_id, &transfer_id)
        .await
}

#[tauri::command]
pub async fn chat_resume_queue(bridge: State<'_, ChatBridge>, chat_id: String) -> Outcome<()> {
    bridge.chats.resume_queue(&chat_id).await
}

#[tauri::command]
pub async fn chat_send_queued_now(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    queued_id: String,
) -> Outcome<()> {
    bridge.chats.send_queued_now(&chat_id, &queued_id).await
}

/// Changes the live session's model, effort or permission from its next turn.
#[tauri::command]
pub async fn chat_change_setting(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    setting: SettingKey,
    value: String,
) -> Outcome<SettingChangeView> {
    bridge.chats.change_setting(&chat_id, setting, &value).await
}

#[tauri::command]
pub fn chat_file_diff(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
    tool_id: Option<String>,
) -> Outcome<ticketd_core::ChatFileDiff> {
    bridge.chats.file_diff(&chat_id, &path, tool_id.as_deref())
}

#[tauri::command]
pub fn chat_validate_line_comments(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    comments: Vec<ticketd_core::chat_line_comments::LineComment>,
    recipient: Option<String>,
) -> Outcome<Option<String>> {
    bridge
        .chats
        .validate_line_comments(&chat_id, &comments, recipient)
}

#[tauri::command]
pub fn chat_check_file_comment_revision(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
    revision: String,
) -> Outcome<()> {
    bridge
        .chats
        .check_file_comment_revision(&chat_id, &path, &revision)
}

#[tauri::command]
pub fn chat_list_step_pictures(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
) -> Outcome<Vec<ticketd_chat_host::StepPictureAvailability>> {
    bridge.chats.list_step_pictures(&chat_id)
}

#[tauri::command]
pub fn chat_read_step_picture(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    id: String,
    original: bool,
) -> Outcome<tauri::ipc::Response> {
    bridge
        .chats
        .read_step_picture(&chat_id, &id, original)
        .map(tauri::ipc::Response::new)
}

#[tauri::command]
pub fn chat_turn_screenshots(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    step_id: String,
) -> Outcome<Option<ticketd_chat_host::TurnScreenshotView>> {
    bridge.chats.turn_screenshots(&chat_id, &step_id)
}

#[tauri::command]
pub fn chat_compare_step_pictures(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    step_id: String,
    before: String,
    after: String,
) -> Outcome<Option<ticketd_chat_host::PictureComparison>> {
    bridge
        .chats
        .compare_step_pictures(&chat_id, &step_id, &before, &after)
}

#[tauri::command]
pub fn chat_turn_changes(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    tool_id: Option<String>,
    scope: Option<String>,
) -> Outcome<crate::chat_reports::TurnChangesView> {
    bridge
        .chats
        .turn_changes(&chat_id, tool_id.as_deref(), scope.as_deref())
}

#[tauri::command]
pub fn ticket_commit_changes(
    bridge: State<'_, ChatBridge>,
    ticket_id: String,
    evidence_id: String,
) -> Outcome<crate::chat_reports::TurnChangesView> {
    bridge.chats.ticket_commit_changes(&ticket_id, &evidence_id)
}

#[tauri::command]
pub fn chat_read_local_image(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
) -> Outcome<String> {
    bridge.chats.read_local_image(&chat_id, &path)
}

#[tauri::command]
pub fn chat_has_local_file(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
) -> Outcome<Value> {
    bridge.chats.has_local_file(&chat_id, &path)
}

#[tauri::command]
pub fn chat_preview_local_file(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
) -> Outcome<crate::chats::ChatFilePreview> {
    bridge.chats.preview_local_file(&chat_id, &path)
}

#[tauri::command]
pub fn chat_preview_clicked_file(
    window: tauri::WebviewWindow,
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
) -> Outcome<Option<crate::chats::ChatFilePreview>> {
    bridge
        .chats
        .preview_clicked_file(&chat_id, &path, |request| confirm_preview(&window, request))
}

#[tauri::command]
pub fn pick_file_preview(
    window: tauri::WebviewWindow,
    bridge: State<'_, ChatBridge>,
) -> Outcome<Option<crate::chats::PickedFilePreview>> {
    let origin = crate::html_preview::parent_origin(&window)
        .map_err(|_| crate::chats::failed("Could not locate the file preview."))?;
    bridge.chats.pick_file_preview(
        window.label(),
        origin,
        || {
            window
                .dialog()
                .file()
                .set_parent(&window)
                .blocking_pick_file()
                .and_then(|path| path.into_path().ok())
        },
        |request| confirm_preview(&window, request),
    )
}

fn confirm_preview(
    window: &tauri::WebviewWindow,
    request: ticketd_core::ClickedChatFileConsent<'_>,
) -> bool {
    use ticketd_core::ClickedChatFileConsent;
    let (title, message, allow) = match request {
        ClickedChatFileConsent::Network(path) => (
            "Open a network file?",
            format!(
                "Opening this file contacts another computer and may sign in with your system account.\n\n{}",
                path.display()
            ),
            "Connect",
        ),
        ClickedChatFileConsent::Download(path) => (
            "Download this file?",
            format!(
                "This file is only online. Download it to preview its contents.\n\n{}",
                path.display()
            ),
            "Download",
        ),
    };
    window
        .dialog()
        .message(message)
        .title(title)
        .parent(window)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            allow.into(),
            "Cancel".into(),
        ))
        .blocking_show()
}

#[tauri::command]
pub fn chat_refresh_file(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    refresh_id: String,
    before: Option<u64>,
    viewed_version: Option<u64>,
) -> Outcome<Option<crate::chats::ChatFilePreview>> {
    bridge
        .chats
        .reread_file(&chat_id, &refresh_id, before, viewed_version)
}

#[tauri::command]
pub fn chat_close_file_preview(bridge: State<'_, ChatBridge>, chat_id: String, refresh_id: String) {
    bridge.chats.close_file_preview(&chat_id, &refresh_id);
}

#[tauri::command]
pub fn chat_preview_archive_entry(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    archive_id: String,
    path: String,
) -> Outcome<ticketd_core::ChatLocalFilePreview> {
    bridge
        .chats
        .preview_archive_entry(&chat_id, &archive_id, &path)
}

#[tauri::command]
pub fn chat_open_recording(
    window: tauri::WebviewWindow,
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    recording_id: String,
) -> Outcome<String> {
    let origin = crate::html_preview::parent_origin(&window)
        .map_err(|_| crate::chats::failed("Could not locate the recording player."))?;
    bridge.chats.open_recording(&chat_id, &recording_id, origin)
}

#[tauri::command]
pub fn chat_close_recording(bridge: State<'_, ChatBridge>, recording_id: String) {
    bridge.chats.close_recording(&recording_id);
}

/// Opens a file in the Chat's folder (a step's file, or one a turn changed) in the
/// system's default app for its type, as attachments open. A program or script is
/// shown in the file manager instead of being run. Fails as `gone` when the
/// file is no longer there.
#[tauri::command]
pub fn chat_open_file(
    window: tauri::WebviewWindow,
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
    reveal: Option<bool>,
    recording_id: Option<String>,
    refresh_id: Option<String>,
) -> Outcome<()> {
    let file = match (recording_id, refresh_id) {
        (Some(id), _) => bridge.chats.recording_original(&chat_id, &id)?,
        (_, Some(id)) if chat_id.is_empty() => {
            std::sync::Arc::new(bridge.chats.picked_file_original(
                window.label(),
                &id,
                |request| confirm_preview(&window, request),
            )?)
        }
        (_, Some(id)) => std::sync::Arc::new(bridge.chats.file_preview_original(&chat_id, &id)?),
        (None, None) => std::sync::Arc::new(bridge.chats.file_in_folder(&chat_id, &path)?),
    };
    let path = file.path();
    let reveal = reveal == Some(true)
        || crate::chats::runs_when_opened(&file)
            .map_err(|error| open_failure(path, &error.to_string()))?;
    file.revalidate()?;
    let app = window.app_handle();
    if reveal {
        return app
            .opener()
            .reveal_item_in_dir(path)
            .map_err(|error| open_failure(path, &error.to_string()));
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|error| open_failure(path, &error.to_string()))
}

/// Opens the Chat's own folder in the file manager (Finder, File Explorer, Files).
#[tauri::command]
pub fn chat_open_folder(
    app: AppHandle,
    bridge: State<'_, ChatBridge>,
    chat_id: String,
) -> Outcome<()> {
    let path = bridge.chats.folder(&chat_id)?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|error| ChatFailure {
            code: "failed",
            message: format!("Couldn't open the folder: {error}"),
            prepared_worktree: None,
            restart_at: None,
        })
}

#[tauri::command]
pub fn chat_git_status(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
) -> Outcome<crate::chat_git::ChatGitStatus> {
    let folder = bridge.chats.folder(&chat_id)?;
    crate::chat_git::git_status_in_dir(&folder)
}

#[tauri::command]
pub fn chat_git_commit(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    message: String,
) -> Outcome<crate::chat_git::ChatGitCommitResult> {
    let folder = bridge.chats.folder(&chat_id)?;
    crate::chat_git::git_commit_in_dir(&folder, &message)
}

#[tauri::command]
pub fn chat_git_open_pr(
    app: AppHandle,
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    branch: Option<String>,
) -> Outcome<String> {
    let folder = bridge.chats.folder(&chat_id)?;
    let url = crate::chat_git::resolve_pr_url_in_dir(&folder, branch.as_deref())?;
    let parsed: tauri::Url = url
        .parse()
        .map_err(|_| crate::chat_git::git_failure("The derived pull request URL is invalid."))?;
    if parsed.scheme() != "https"
        || !parsed.has_host()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(crate::chat_git::git_failure(
            "Only HTTPS pull request URLs can be opened.",
        ));
    }
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|error| {
            crate::chat_git::git_failure(format!(
                "Could not open the pull request in your browser: {error}"
            ))
        })?;
    Ok(url)
}

/// "Couldn't open limiter.ts. No app on this computer opens .ts files."
fn open_failure(path: &std::path::Path, error: &str) -> ChatFailure {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let lower = error.to_lowercase();
    let reason = match path.extension() {
        Some(extension) if lower.contains("no application") || lower.contains("no app") => {
            format!(
                "No app on this computer opens .{} files.",
                extension.to_string_lossy()
            )
        }
        _ => format!("{error}."),
    };
    ChatFailure {
        code: "failed",
        message: format!("Couldn't open {name}. {reason}"),
        prepared_worktree: None,
        restart_at: None,
    }
}

#[tauri::command]
pub async fn chat_stop(bridge: State<'_, ChatBridge>, chat_id: String) -> Outcome<()> {
    bridge.chats.stop(&chat_id).await
}

/// Sends text directly to a sub-agent that accepts input.
#[tauri::command]
pub async fn chat_send_sub_agent(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    sub_agent: String,
    text: String,
    comment_guard: Option<CommentSendGuard>,
) -> Outcome<()> {
    bridge
        .chats
        .send_sub_agent(&chat_id, &sub_agent, &text, comment_guard)
        .await
}

/// Stops one sub-agent of a Chat and nothing else. Stale when it no longer runs.
#[tauri::command]
pub async fn chat_stop_sub_agent(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    sub_agent: String,
) -> Outcome<()> {
    bridge.chats.stop_sub_agent(&chat_id, &sub_agent).await
}

/// Stops one background task of a Chat and nothing else. Stale when it no longer runs.
#[tauri::command]
pub async fn chat_stop_background_task(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    task_id: String,
) -> Outcome<()> {
    bridge.chats.stop_background_task(&chat_id, &task_id).await
}

/// One read of a background task's log, from `offset` (a byte offset into the whole log).
#[tauri::command]
pub async fn chat_background_task_output(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    task_id: String,
    offset: Option<u64>,
) -> Outcome<crate::background_task_output::TaskOutput> {
    bridge
        .chats
        .background_task_output(&chat_id, &task_id, offset)
        .await
}

#[tauri::command]
pub async fn chat_answer(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    request_id: String,
    answer: Answer,
) -> Outcome<()> {
    bridge.chats.answer(&chat_id, &request_id, answer).await
}

#[tauri::command]
pub async fn chat_resolve_uncertain(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    message_id: String,
    decision: UncertainDecision,
) -> Outcome<()> {
    let chats = &bridge.chats;
    chats
        .resolve_uncertain(&chat_id, &message_id, decision)
        .await
}

#[tauri::command]
pub async fn chat_check_again(bridge: State<'_, ChatBridge>, chat_id: String) -> Outcome<()> {
    bridge.chats.check_again(&chat_id).await
}

#[tauri::command]
pub async fn chat_schedule_continue(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    continue_at: String,
) -> Outcome<()> {
    bridge.chats.schedule_continue(&chat_id, &continue_at).await
}

#[tauri::command]
pub async fn chat_cancel_continue(bridge: State<'_, ChatBridge>, chat_id: String) -> Outcome<()> {
    bridge.chats.cancel_continue(&chat_id).await
}

#[tauri::command]
pub async fn chat_set_folder(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    path: String,
) -> Outcome<()> {
    bridge.chats.set_folder(&chat_id, &path).await
}

#[tauri::command]
pub async fn chat_rename(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    title: String,
) -> Outcome<()> {
    bridge.chats.rename(&chat_id, &title).await
}

#[tauri::command]
pub async fn chat_set_retention(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    retention: Retention,
) -> Outcome<()> {
    bridge.chats.set_retention(&chat_id, retention).await
}

#[tauri::command]
pub fn chat_search_records(
    bridge: State<'_, ChatBridge>,
    query: String,
) -> Outcome<Vec<LinkedRecord>> {
    bridge.chats.search_records(&query)
}

#[tauri::command]
pub async fn chat_set_link(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    link: LinkRef,
    present: bool,
) -> Outcome<()> {
    bridge.chats.set_link(&chat_id, link, present).await
}

#[tauri::command]
pub async fn chat_set_sub_agent_ticket_link(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    sub_agent_id: String,
    ticket_id: String,
    present: bool,
) -> Outcome<bool> {
    bridge
        .chats
        .set_sub_agent_ticket_link(&chat_id, &sub_agent_id, &ticket_id, present)
        .await
}

#[tauri::command]
pub async fn chat_resume(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    history: HistorySelection,
) -> Outcome<()> {
    bridge.chats.resume(&chat_id, history).await
}

#[tauri::command]
pub fn chat_save_as_document(
    bridge: State<'_, ChatBridge>,
    chat_id: String,
    item_id: String,
    title: String,
    selection: DocumentSelection,
) -> Outcome<String> {
    bridge
        .chats
        .save_as_document(&chat_id, &item_id, &title, selection)
}

#[tauri::command]
pub fn chat_suggestions(
    bridge: State<'_, ChatBridge>,
    folder: Option<String>,
    linked: Vec<String>,
) -> Outcome<Vec<crate::chat_view::Suggestion>> {
    bridge.chats.suggestions(folder.as_deref(), &linked)
}

/// Replaces the workspace with a backup. A backup that cannot be restored stops
/// nothing; otherwise running Chats are stopped first and nothing restored is run: what
/// the backup held as in progress is recorded as lost contact and its queues stay
/// paused until the person acts.
#[tauri::command]
pub async fn restore_workspace(
    app: AppHandle,
    bridge: State<'_, ChatBridge>,
    sync: State<'_, crate::sync_commands::SyncHost>,
    path: String,
) -> Result<Restored, String> {
    let chats = bridge.chats.clone();
    let scheduler = std::sync::Arc::clone(&sync.scheduler);
    let desktop = app.clone();
    let restored = chats
        .restore(PathBuf::from(path), move |backup| {
            // Sync is held off while the Workspace file is replaced, and the desktop's
            // session lets go of it.
            let _no_run = scheduler.hold();
            let path = ticketd_core::default_workspace_path()?;
            replace_workspace(
                &path,
                &backup,
                &desktop.state::<crate::html_preview::PreviewHost>(),
                crate::workspace_session,
            )
        })
        .await;
    // Everything the background loops follow was replaced.
    crate::wake::CHANGED.notify();
    if let Ok(Ok(overview)) = blocking(move || overview_for_window(&chats)).await {
        let _ = app.emit(OVERVIEW_EVENT, overview);
    }
    restored
}

pub(crate) fn replace_workspace(
    workspace: &Path,
    backup: &Path,
    previews: &crate::html_preview::PreviewHost,
    session: impl FnOnce() -> Result<Arc<ticketd_core::WorkspaceSession>, ticketd_core::Error>,
) -> Result<Option<PathBuf>, ticketd_core::Error> {
    let cutoff = ticketd_core::ChatJournalCutoff::capture(workspace)?.wait_for_settlement(|| {})?;
    crate::attachment_commands::without_content_undo(|| {
        session()?.exclusive(|path| {
            previews.retire_for_restore();
            ticketd_core::Workspace::restore_at_cutoff(path, backup, &cutoff)
        })
    })
}

/// The person's answer to the Quit confirmation.
#[tauri::command]
pub fn chat_answer_quit(app: AppHandle, bridge: State<'_, ChatBridge>, quit: bool) {
    if quit {
        bridge.quit_confirmed.store(true, Ordering::SeqCst);
        app.exit(0);
    }
}

// ---------------------------------------------------------------------------
// Window close, reopen and Quit (spec 21.3)
// ---------------------------------------------------------------------------

/// Brings the window back. The page was never unloaded, so its views are still attached
/// to the same host: nothing is started again.
pub fn show_window(app: &AppHandle) {
    tray::show_main_window(app);
    if let Some(bridge) = app.try_state::<ChatBridge>() {
        bridge.chats.notify_usage_activity();
    }
}

/// Checks whether closing the window should keep the app running in the tray (either because
/// Quick Capture's keep-in-tray preference is on or because Chats/Automations are active)
/// instead of quitting, and hides the main window to the tray on the main thread when
/// returning `true`. The page asks before it starts its own way out.
#[tauri::command]
pub fn close_keeps_running(app: AppHandle, bridge: State<'_, ChatBridge>) -> bool {
    let prefs = crate::quick_capture_prefs::current(&app);
    let (keeps, chat_keeps) = page_close_decision(&bridge, &prefs);
    if keeps {
        let overview = bridge.chats.cached_overview().unwrap_or(Overview {
            working: bridge.chats.working(),
            ..Overview::default()
        });
        let chats = bridge.chats.clone();
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = handle.get_webview_window("main")
                && window.is_visible().unwrap_or(false)
            {
                let _ = window.hide();
                chats.notify_usage_activity();
                tray::hide_main_with_overview(&handle, &overview, chat_keeps);
            }
        });
    }
    keeps
}

/// The page asks this once per close, after the shell's own close handling. A confirmed
/// Quit is spent here: from now the page's way out decides, and when it keeps the
/// window open (sync's "Keep open") later closes and Quits behave as before it.
fn page_close_decision(bridge: &ChatBridge, prefs: &QuickCaptureSettings) -> (bool, bool) {
    let quit_confirmed = bridge.quit_confirmed.swap(false, Ordering::SeqCst);
    let chat_action = if quit_confirmed {
        CloseAction::Exit
    } else {
        chat_close_action(bridge)
    };
    let keeps =
        tray::close_decision(prefs, chat_action, quit_confirmed) == CloseDecision::HideToTray;
    (keeps, chat_action == CloseAction::KeepRunning)
}

fn chat_close_action(bridge: &ChatBridge) -> CloseAction {
    let (stopping, keeps_running_flags) = bridge.chats.close_check();
    close_action(stopping, keeps_running_flags)
}

fn cached_chat_close_action(bridge: &ChatBridge) -> CloseAction {
    let (stopping, keeps_running_flags) = bridge.chats.cached_close_check();
    close_action(stopping, keeps_running_flags)
}

/// Fires scheduled usage-limit continuations once they come due (including overdue ones
/// on startup), following the same wakeable timer pattern as reminders.
pub(crate) fn start_continue_timer(app: &AppHandle, startup: crate::StartupGate) {
    const WORKSPACE_WAKE_DEBOUNCE: Duration = Duration::from_millis(200);
    const RETRY: Duration = Duration::from_secs(1);
    let chats = app.state::<ChatBridge>().chats();
    let spawned = std::thread::Builder::new()
        .name("chat-continue".into())
        .spawn(move || {
            startup.wait_staggered_blocking(Duration::from_millis(400));
            let mut reported: Option<String> = None;
            let mut seen = 0;
            loop {
                let next = chats.next_continue_due_in().and_then(|due| {
                    if due == Some(Duration::ZERO) {
                        let running = Arc::clone(&chats);
                        let _ = tauri::async_runtime::block_on(running.continue_due())?;
                        // What is still due could not be taken yet, as while its
                        // Chat is held.
                        Ok(chats.next_continue_due_in()?.map(|due| due.max(RETRY)))
                    } else {
                        Ok(due)
                    }
                });
                let wait = match next {
                    Ok(next) => {
                        reported = None;
                        next.map_or(crate::wake::IDLE, |due| due.min(crate::wake::IDLE))
                    }
                    Err(error) => {
                        let message = error.message;
                        if reported.as_deref() != Some(message.as_str()) {
                            tracing::warn!(
                                error_code = error.code,
                                "scheduled Chat continuations could not be checked"
                            );
                            reported = Some(message);
                        }
                        crate::wake::IDLE
                    }
                };
                crate::wake::CHANGED.wait_coalesced(&mut seen, wait, WORKSPACE_WAKE_DEBOUNCE);
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not start the Chat continue timer");
    }
}

/// Marks an explicit Quit request so the main window's `CloseRequested` handler
/// proceeds through the page's exit/upload guards instead of hiding to the tray.
pub fn mark_quit_confirmed(app: &AppHandle) {
    if let Some(bridge) = app.try_state::<ChatBridge>() {
        bridge.quit_confirmed.store(true, Ordering::SeqCst);
    }
}

/// Quit was asked for while Chats are working or runs going and the person has not
/// confirmed: shows the window and asks there. `false` when the quit may go ahead.
pub fn confirms_quit(app: &AppHandle) -> bool {
    let bridge = app.state::<ChatBridge>();
    let confirmed = bridge.quit_confirmed.load(Ordering::SeqCst);
    match quit_action(bridge.chats.stopping(), confirmed) {
        QuitAction::Confirm(stopping) => {
            show_window(app);
            let _ = app.emit(QUIT_EVENT, stopping);
            true
        }
        QuitAction::Quit => false,
    }
}

/// Stop app-owned execution before exit or an installer handoff.
/// Unconfirmed work is reconciled at the next start.
pub fn shutdown(app: &AppHandle) {
    if let Some(bridge) = app.try_state::<ChatBridge>() {
        shutdown_chats_within(&bridge.chats, QUIT_TIMEOUT);
    }
}

fn shutdown_chats_within(chats: &Chats, timeout: Duration) {
    shutdown_future_within(chats.quit(), timeout);
}

fn shutdown_future_within<T>(quit: impl std::future::Future<Output = Vec<T>>, timeout: Duration) {
    let started = Instant::now();
    tracing::info!("Chat shutdown started");
    let outcome =
        tauri::async_runtime::block_on(async move { tokio::time::timeout(timeout, quit).await });
    let elapsed_ms = crate::elapsed_ms(started);
    match outcome {
        Ok(unconfirmed) => tracing::info!(
            elapsed_ms,
            unconfirmed_count = unconfirmed.len(),
            timed_out = false,
            "Chat shutdown finished"
        ),
        Err(_) => tracing::warn!(elapsed_ms, timed_out = true, "Chat shutdown timed out"),
    }
}

pub fn cancel_shutdown(app: &AppHandle) {
    if let Some(bridge) = app.try_state::<ChatBridge>() {
        bridge.chats.cancel_quit();
    }
    crate::wake::CHANGED.notify();
    // The updater can hide the window just before the installer fails to launch.
    show_window(app);
}

/// Handles the application events that decide whether Chats or the tray keep running.
pub fn on_run_event(app: &AppHandle, event: &RunEvent) {
    // On Linux the event loop delivers events before `setup` manages the bridge.
    // No Chat can exist yet, so there is nothing to decide.
    let Some(bridge) = app.try_state::<ChatBridge>() else {
        return;
    };
    match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            let prefs = crate::quick_capture_prefs::current(app);
            let quit_confirmed = bridge.quit_confirmed.load(Ordering::SeqCst);
            let chat_close = if quit_confirmed {
                CloseAction::Exit
            } else {
                cached_chat_close_action(&bridge)
            };
            if tray::close_decision(&prefs, chat_close, quit_confirmed) == CloseDecision::HideToTray
            {
                api.prevent_close();
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
                bridge.chats.notify_usage_activity();
                let chat_keeps = chat_close == CloseAction::KeepRunning;
                let overview = bridge.chats.cached_overview().unwrap_or(Overview {
                    working: bridge.chats.working(),
                    ..Overview::default()
                });
                tray::hide_main_with_overview(app, &overview, chat_keeps);
                let chats = bridge.chats.clone();
                let handle = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Ok(Ok(fresh)) = blocking(move || chats.overview()).await {
                        tray::update_chat_overview(&handle, &fresh);
                    }
                });
            }
        }
        // Coming back to ticketd, perhaps after moving a Chat's folder back into place.
        // The open Chat is in view again, so it is seen.
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::Focused(focused),
            ..
        } if label == "main" => {
            let (chats, focused) = (bridge.chats.clone(), *focused);
            tauri::async_runtime::spawn(async move {
                chats.set_focused(focused).await;
                if focused {
                    crate::chats::log_failure(
                        None,
                        "check the Chats' folders",
                        chats.recheck_folders().await,
                    );
                }
            });
        }
        // The system's own Quit (for example Cmd+Q) rather than ticketd's confirmed exit.
        // With the window already gone there is nowhere to ask, so the exit goes ahead.
        RunEvent::ExitRequested {
            code: None, api, ..
        } if app.get_webview_window("main").is_some() && confirms_quit(app) => {
            api.prevent_exit();
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_window(app),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chats::Stopping;

    fn labels(ticket: &str) -> LabelDigest {
        vec![(ticket.to_owned(), Vec::new())]
    }

    #[test]
    fn a_label_change_stays_pending_until_its_overview_event_is_sent() {
        let mut watch = LabelWatch::new(Some(labels("T-1")));

        // The overview cannot be read: nothing is announced and the change is kept.
        assert_eq!(
            watch.announce(Some(labels("T-2")), || None::<u8>, |_, _| true),
            Announced::Retry
        );
        assert!(watch.changed(&Some(labels("T-2"))));

        // The event cannot be sent: kept too.
        assert_eq!(
            watch.announce(Some(labels("T-2")), || Some(1), |_, _| false),
            Announced::Retry
        );
        assert!(watch.changed(&Some(labels("T-2"))));

        // Sent: the change is announced once.
        assert_eq!(
            watch.announce(Some(labels("T-2")), || Some(1), |_, _| true),
            Announced::Sent
        );
        assert!(!watch.changed(&Some(labels("T-2"))));
        assert_eq!(
            watch.announce(Some(labels("T-2")), || Some(1), |_, _| true),
            Announced::Quiet
        );
    }

    #[test]
    fn a_label_change_that_cannot_be_sent_is_retried_a_bounded_number_of_times() {
        let mut watch = LabelWatch::new(Some(labels("T-1")));
        assert!(!watch.retry_due(), "nothing failed yet");
        let mut attempts = 1;
        assert_eq!(
            watch.announce(Some(labels("T-2")), || None::<u8>, |_, _| true),
            Announced::Retry
        );
        while watch.retry_due() {
            attempts += 1;
            assert_eq!(
                watch.announce(Some(labels("T-2")), || None::<u8>, |_, _| true),
                Announced::Retry
            );
            assert!(attempts <= 100, "the retry never ends");
        }
        assert_eq!(attempts, LabelWatch::ATTEMPTS);

        // The next ordinary wake still finds the change, and a send settles the watch.
        assert_eq!(
            watch.announce(Some(labels("T-2")), || Some(1), |_, _| true),
            Announced::Sent
        );
        assert!(!watch.retry_due());
    }

    #[test]
    fn a_failed_label_read_is_a_failure_even_when_rows_changed_in_the_same_pass() {
        let mut watch = LabelWatch::new(Some(labels("T-1")));

        // The rows changed and their event went out, but the labels could not be read.
        watch.after_overview(None, Some(true));
        assert!(watch.retry_due());

        // A pass that sends nothing and reads fine settles it; a label change whose
        // event went out is announced.
        let mut watch = LabelWatch::new(Some(labels("T-1")));
        watch.after_overview(Some(labels("T-1")), None);
        assert!(!watch.retry_due());
        watch.after_overview(Some(labels("T-2")), Some(true));
        assert!(!watch.changed(&Some(labels("T-2"))));
        watch.after_overview(Some(labels("T-3")), Some(false));
        assert!(watch.changed(&Some(labels("T-3"))));
        assert!(watch.retry_due());
    }

    fn sub_links(ticket: &str) -> SubAgentLinkDigest {
        vec![("chat-1".to_owned(), "sa-1".to_owned(), ticket.to_owned())]
    }

    #[test]
    fn link_only_refresh_failures_schedule_retry_and_failed_emits_keep_previous_digest() {
        // 1. Quiet labels + link change + failing overview schedules sub-agent link retry,
        //    then clears once announcement succeeds.
        let mut label_watch = LabelWatch::new(Some(labels("T-1")));
        let mut links = SubAgentLinkWatch::new(Some(sub_links("t-1")));
        announce_refresh(
            &mut label_watch,
            &mut links,
            Some(labels("T-1")),
            Some(sub_links("t-2")),
            || None::<u8>,
            |_, _| true,
        );
        assert!(!label_watch.retry_due());
        assert!(links.retry_due());
        assert!(links.changed(&Some(sub_links("t-2"))));

        // Succeed on retry -> settles retry and advances digest.
        announce_refresh(
            &mut label_watch,
            &mut links,
            Some(labels("T-1")),
            Some(sub_links("t-2")),
            || Some(1u8),
            |_, _| true,
        );
        assert!(!links.retry_due());
        assert!(!links.changed(&Some(sub_links("t-2"))));

        // 2. Concurrent label + link change when emit fails returns false once, keeps both
        //    digests unadvanced, and schedules retries for both watches.
        announce_refresh(
            &mut label_watch,
            &mut links,
            Some(labels("T-2")),
            Some(sub_links("t-3")),
            || Some(1u8),
            |_, _| false,
        );
        assert!(label_watch.retry_due());
        assert!(links.retry_due());
        assert!(label_watch.changed(&Some(labels("T-2"))));
        assert!(links.changed(&Some(sub_links("t-3"))));

        // 3. Full-overview path keeps previous sub-agent link digest when emit fails.
        let mut overview_links = SubAgentLinkWatch::new(Some(sub_links("t-1")));
        overview_links.after_overview(Some(sub_links("t-2")), Some(false));
        assert!(overview_links.retry_due());
        assert!(overview_links.changed(&Some(sub_links("t-2"))));
        overview_links.after_overview(Some(sub_links("t-2")), Some(true));
        assert!(!overview_links.retry_due());
        assert!(!overview_links.changed(&Some(sub_links("t-2"))));
    }

    #[test]
    fn a_confirmed_quit_that_the_page_does_not_complete_is_asked_again() {
        let bridge = ChatBridge {
            chats: Chats::new(
                Arc::new(|| Err(ticketd_core::Error::Backup("not opened".to_owned()))),
                Vec::new(),
                Vec::new(),
                None,
            ),
            quit_confirmed: AtomicBool::new(true),
            notifications: Mutex::new(HashMap::new()),
        };

        // The confirmed quit's own close goes on to the page's way out even when
        // Quick Capture keeps the window in the tray by default.
        assert!(!page_close_decision(&bridge, &QuickCaptureSettings::default()).0);

        // The page kept the window open (sync's "Keep open"): the next Quit asks again
        // and the next close hides the window while Chats work.
        let confirmed = bridge.quit_confirmed.load(Ordering::SeqCst);
        let working = Stopping { chats: 2, runs: 0 };
        assert_eq!(
            quit_action(working, confirmed),
            QuitAction::Confirm(working)
        );
    }

    #[test]
    fn chat_shutdown_logs_elapsed_ms_on_completion_and_timeout() {
        let chats = Chats::new(
            Arc::new(|| Err(ticketd_core::Error::Backup("not opened".to_owned()))),
            Vec::new(),
            Vec::new(),
            None,
        );
        let logs_dir = tempfile::tempdir().unwrap();
        let logs = ticketd_diagnostics::DesktopLogs::open(logs_dir.path(), Default::default());

        logs.with_default(|| {
            shutdown_chats_within(&chats, Duration::from_secs(1));
            shutdown_future_within(std::future::pending::<Vec<()>>(), Duration::from_millis(25));
        });

        let mut lines = Vec::new();
        for entry in std::fs::read_dir(logs_dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "log") {
                for line in std::fs::read_to_string(path).unwrap().lines() {
                    lines.push(serde_json::from_str::<serde_json::Value>(line).unwrap());
                }
            }
        }

        assert!(
            lines
                .iter()
                .any(|l| l["message"] == "Chat shutdown started")
        );
        let finished = lines
            .iter()
            .find(|l| l["message"] == "Chat shutdown finished")
            .expect("shutdown finished event");
        assert_eq!(finished["level"], "INFO");
        assert_eq!(finished["timed_out"], false);
        assert_eq!(finished["unconfirmed_count"], 0);
        assert!(finished["elapsed_ms"].is_u64());

        let timed_out = lines
            .iter()
            .find(|l| l["message"] == "Chat shutdown timed out")
            .expect("shutdown timed out event");
        assert_eq!(timed_out["level"], "WARN");
        assert_eq!(timed_out["timed_out"], true);
        assert!(timed_out["elapsed_ms"].as_u64().unwrap() >= 20);
    }
}

command_family![
    restore_workspace,
    chat_overview: blocking,
    chat_set_notify,
    chat_mark_read,
    chat_dismiss_turn_attention,
    chat_continue_interrupted,
    chat_read_through: blocking,
    chat_folder_project: blocking,
    chat_worktree_branch_choices: blocking,
    chat_worktree_folders: blocking,
    chat_mark_unread,
    chat_set_muted,
    chat_set_pinned,
    chat_list: blocking,
    chat_list_attention: blocking,
    chat_harnesses,
    chat_harness_snapshots: blocking,
    chat_refresh_harness_target,
    chat_harness_usage,
    chat_harness_usage_cached: blocking,
    chat_harness_catalog,
    chat_harness_options,
    chat_harness_skills,
    chat_folder_use: blocking,
    chat_create,
    chat_branch_from_message,
    chat_open,
    chat_earlier,
    chat_close,
    chat_send,
    chat_retry_message,
    chat_capture_attachment: blocking,
    chat_export_attachment: blocking,
    chat_attachment_preview: blocking,
    chat_attachment_zip_entry: blocking,
    chat_attachment_pdf,
    chat_linked_to: blocking,
    chat_ticket_agents: blocking,
    chat_dismiss_ticket_work: blocking,
    chat_files: blocking,
    chat_step_output: blocking,
    chat_remove_queued,
    chat_reorder_queued,
    chat_confirm_queue_edit,
    chat_check_queue_edits: blocking,
    chat_resume_queue,
    chat_send_queued_now,
    chat_stop,
    chat_stop_sub_agent,
    chat_background_task_output,
    chat_stop_background_task,
    chat_send_sub_agent,
    chat_answer,
    chat_resolve_uncertain,
    chat_check_again,
    chat_schedule_continue,
    chat_cancel_continue,
    chat_set_folder,
    chat_rename,
    chat_set_retention,
    chat_search_records: blocking,
    chat_set_link,
    chat_set_sub_agent_ticket_link,
    chat_resume,
    chat_save_as_document: blocking,
    chat_change_setting,
    chat_suggestions: blocking,
    chat_open_file: blocking,
    chat_read_local_image: blocking,
    chat_read_step_picture: blocking,
    chat_turn_screenshots: blocking,
    chat_compare_step_pictures: blocking,
    chat_list_step_pictures: blocking,
    chat_has_local_file: blocking,
    chat_preview_local_file: blocking,
    chat_validate_line_comments: blocking,
    chat_check_file_comment_revision: blocking,
    chat_preview_clicked_file: blocking,
    pick_file_preview: blocking,
    chat_refresh_file: blocking,
    chat_close_file_preview,
    chat_preview_archive_entry: blocking,
    chat_open_recording: blocking,
    chat_close_recording,
    chat_file_diff: blocking,
    chat_turn_changes: blocking,
    ticket_commit_changes: blocking,
    chat_open_folder: blocking,
    chat_git_status: blocking,
    chat_git_commit: blocking,
    chat_git_open_pr: blocking,
    chat_answer_quit,
    close_keeps_running: blocking,
];
