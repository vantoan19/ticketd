//! Desktop adapter for the shared ticketd core.

#[macro_use]
mod command_dispatch;

mod advice_commands;
mod agent_commands;
mod agent_memory_commands;
mod agent_skills;
mod app_channel;
mod artifact_attempt_commands;
mod artifact_commands;
mod artifact_organize_commands;
mod artifact_view_commands;
mod attachment_commands;
mod attachment_media;
mod automation_commands;
mod automation_runner;
mod background_task_output;
mod browser;
mod browser_commands;
#[cfg(target_os = "linux")]
mod chat_clipboard;
mod chat_commands;
mod chat_drop;
mod chat_git;
mod chat_recording;
mod chat_reports;
mod chat_ticketd;
mod chat_view;
mod chats;
mod cli_status;
mod codex_install_commands;
mod codex_sign_in_commands;
mod connector_ipc;
mod design_ahead;
mod design_commands;
mod design_draft_pictures;
mod design_hand_commands;
mod design_look;
mod design_pictures;
#[cfg(test)]
mod desktop_bindings;
mod diagnostics_commands;
mod discussion_commands;
mod document_commands;
mod drive_commands;
mod extension_requests;
mod folder_probe;
mod github_commands;
mod graph_commands;
mod handover_access;
mod handover_commands;
mod handover_view;
mod html_preview;
mod inbox_commands;
mod instruction_commands;
mod notification_permission;
mod participation_commands;
#[cfg(feature = "perf-lab")]
mod perf_agent;
mod plan_commands;
mod plan_record_commands;
mod plan_review_commands;
mod plugin_connector_commands;
mod plugin_folder_commands;
mod project_commands;
mod project_field_commands;
mod project_status_commands;
mod proposal_commands;
mod publication_ipc;
mod pull_request_refresh;
mod quick_capture;
mod quick_capture_prefs;
mod quick_capture_uploads;
mod restore_points;
mod review_commands;
#[cfg(test)]
mod runtime_trace;
mod s3_commands;
mod s3_storage;
mod screen_capture;
mod source_commands;
mod sync_commands;
mod sync_scheduler;
mod tag_group_organizing_commands;
mod template_commands;
mod template_draft_commands;
mod terminal;
mod ticket_agents;
mod ticket_commands;
mod ticket_credit;
mod ticket_record_commands;
mod today_commands;
mod tray;
mod trusted_navigation;
mod updates;
mod upgrade_progress;
mod usage_scheduler;
mod wake;
mod webview_report;
mod whiteboard_commands;
mod workflow_setup_commands;
mod workspace_commands;
mod workspace_session;
#[cfg(test)]
use ticketd_test_support::workspace::worktree_git;
mod worktree_storage_commands;

use source_commands::{
    Refresher, SourceRegistry, publish_source_refresh_activity, publish_source_shutdown_notices,
    start_periodic_refresh,
};
use ticket_record_commands::OpenWorkspace;
use ticketd_core::{Workspace, source::ExtensionRegistry};

#[cfg_attr(test, derive(ts_rs::TS))]
/// A failure the interface acts on by kind. The message is only for reading, so
/// the interface never has to parse it to decide what to do; it keeps the
/// underlying cause for the interface's "Details".
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct BridgeFailure {
    /// The core's [`ticketd_core::FailureKind`] code (such as `workspace_read_only`,
    /// `not_found` or `cycle`), a source or publication code, `batch_operation`
    /// (see `index` and `cause`), `review_changed`, `review_mode`, or `failed`.
    code: &'static str,
    /// For `batch_operation`, which operation of the batch was rejected.
    index: Option<usize>,
    #[cfg_attr(test, ts(optional))]
    /// For `batch_operation`, the kind of the rejected operation's failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<&'static str>,
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    safety_backup: Option<String>,
    message: String,
}

impl BridgeFailure {
    pub(crate) fn plain(message: &str) -> Self {
        Self::coded("failed", message.into())
    }

    pub(crate) fn unsupported(message: &str) -> Self {
        Self::coded("unsupported", message.into())
    }

    pub(crate) fn rejected(message: impl Into<String>) -> Self {
        Self::coded("rejected", message.into())
    }

    pub(crate) fn not_found(message: &str) -> Self {
        Self::coded("not_found", message.into())
    }

    pub(crate) fn coded(code: &'static str, message: String) -> Self {
        Self {
            code,
            index: None,
            cause: None,
            safety_backup: None,
            message,
        }
    }
}

pub(crate) fn attachment_media_allows_webview(label: &str) -> bool {
    label == "main"
}

/// Identifying owner for per-object desktop features (Terminals and the Chat, ticket, Plan and board owners of Browser tabs).
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MainObjectOwner {
    Chat { id: String },
    Ticket { id: String },
    Plan { id: String },
    Board { id: String },
}

impl MainObjectOwner {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Chat { id } | Self::Ticket { id } | Self::Plan { id } | Self::Board { id } => id,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), BridgeFailure> {
        if self.id().trim().is_empty() {
            return Err(BridgeFailure::rejected(
                "Main object owner id cannot be empty.",
            ));
        }
        Ok(())
    }
}

impl std::fmt::Display for BridgeFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// A message the desktop wrote itself, such as an unexpected result.
impl From<String> for BridgeFailure {
    fn from(message: String) -> Self {
        Self::coded("failed", message)
    }
}

impl From<&str> for BridgeFailure {
    fn from(message: &str) -> Self {
        Self::plain(message)
    }
}

/// Failures from the desktop host itself (windows, IPC, the opener) have no domain kind.
macro_rules! plain_failure {
    ($($error:ty),* $(,)?) => {$(
        impl From<$error> for BridgeFailure {
            fn from(error: $error) -> Self {
                Self::coded("failed", error.to_string())
            }
        }
    )*};
}
plain_failure!(
    tauri::Error,
    tauri_plugin_opener::Error,
    serde_json::Error,
    tauri::http::header::ToStrError,
);

impl<T> From<std::sync::PoisonError<T>> for BridgeFailure {
    fn from(error: std::sync::PoisonError<T>) -> Self {
        Self::coded("failed", error.to_string())
    }
}

impl From<ticketd_core::drive::DriveError> for BridgeFailure {
    fn from(error: ticketd_core::drive::DriveError) -> Self {
        let message = error.message.clone();
        Self::coded(ticketd_core::Error::Drive(error).kind().code(), message)
    }
}

impl From<ticketd_core::Error> for BridgeFailure {
    fn from(error: ticketd_core::Error) -> Self {
        let code = error.bridge_code();
        match error {
            ticketd_core::Error::BatchOperation { index, source } => Self {
                code,
                index: Some(index),
                cause: Some(source.kind().code()),
                safety_backup: None,
                message: source.to_string(),
            },
            ticketd_core::Error::InstalledWorkspaceUnavailable { ref safety, .. } => Self {
                safety_backup: safety.as_ref().map(|path| path.display().to_string()),
                ..Self::coded(code, error.to_string())
            },
            ticketd_core::Error::Source(ref source) => Self::coded(
                code,
                source.message_for(ticketd_core::source::Surface::Desktop),
            ),
            other => Self::coded(code, other.to_string()),
        }
    }
}

static SESSION: workspace_session::Session = workspace_session::Session::new();
static UPGRADE: upgrade_progress::UpgradeStore = upgrade_progress::UpgradeStore::new();

pub(crate) fn elapsed_ms(started: std::time::Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Opens the workspace, telling the window how an upgrade goes (see `upgrade_progress`).
fn open_default_observed() -> Result<Workspace, ticketd_core::Error> {
    let opened = Workspace::open_default_observed(&|state| UPGRADE.observe(state));
    UPGRADE.opened(&opened);
    opened
}

/// The workspace for one command, as the person using the desktop: their own changes
/// do not notify them.
fn open_workspace() -> Result<ticketd_core::WorkspaceGuard, ticketd_core::Error> {
    SESSION.open(open_default_observed)
}

/// The desktop's warm session, for work that replaces the workspace file.
fn workspace_session() -> Result<std::sync::Arc<ticketd_core::WorkspaceSession>, ticketd_core::Error>
{
    SESSION.session(open_default_observed)
}

/// Delivers reminders to the Inbox as they come due while the desktop runs. Reads never
/// deliver them, so the change poll stays off the write lock; this is the one writer, and
/// it takes the lock only when a reminder is due. It sleeps until the next reminder is
/// due, or a change (a reminder set or moved) wakes it. A delivery moves the change
/// token, so the views, and the reminder notification, follow at their next poll.
#[cfg(test)]
fn start_reminder_timer(
    open: impl Fn() -> Result<ticketd_core::WorkspaceGuard, ticketd_core::Error> + Send + 'static,
) {
    start_reminder_timer_inner(open, None);
}

fn start_reminder_timer_after(
    open: impl Fn() -> Result<ticketd_core::WorkspaceGuard, ticketd_core::Error> + Send + 'static,
    startup: StartupGate,
    stagger: std::time::Duration,
) {
    start_reminder_timer_inner(open, Some((startup, stagger)));
}

fn start_reminder_timer_inner(
    open: impl Fn() -> Result<ticketd_core::WorkspaceGuard, ticketd_core::Error> + Send + 'static,
    startup: Option<(StartupGate, std::time::Duration)>,
) {
    const WORKSPACE_WAKE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(200);
    let spawned = std::thread::Builder::new()
        .name("reminders".into())
        .spawn(move || {
            if let Some((gate, stagger)) = startup {
                gate.wait_staggered_blocking(stagger);
            }
            let mut reported: Option<String> = None;
            let mut seen = 0;
            loop {
                let next = open().and_then(|mut w| {
                    w.deliver_due_reminders()?;
                    w.next_reminder_due_in()
                });
                let wait = match next {
                    Ok(next) => {
                        reported = None;
                        next.map_or(wake::IDLE, |due| due.min(wake::IDLE))
                    }
                    Err(error) => {
                        let message = error.to_string();
                        if reported.as_deref() != Some(message.as_str()) {
                            tracing::warn!(
                                error_kind = error.diagnostic_name(),
                                %error,
                                "due reminders could not be delivered"
                            );
                            reported = Some(message);
                        }
                        wake::IDLE
                    }
                };
                wake::CHANGED.wait_coalesced(&mut seen, wait, WORKSPACE_WAKE_DEBOUNCE);
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not start the reminder timer");
    }
}

/// The span a command handler runs in: the command's name, and the `request_id` when the
/// interface sent one with it (a write's request ID, which the core also records).
fn command_span(command: &str, payload: &tauri::ipc::InvokeBody) -> tracing::Span {
    let request_id = match payload {
        tauri::ipc::InvokeBody::Json(arguments) => arguments
            .get("requestId")
            .and_then(serde_json::Value::as_str),
        tauri::ipc::InvokeBody::Raw(_) => None,
    };
    tracing::debug_span!("command", command, request_id)
}

/// Runs each command handler inside a span named for the command, so the lines it logs say
/// which command they belong to.
///
/// The span is at `debug`: the interface's change poll is a command and runs every second,
/// so an `info` span would log a line for each one. Debug logging shows them.
///
/// Blocking handlers carry the span to their worker. Tauri runs an `async`
/// command's future on its own runtime, where the handler cannot reach it, so for those the
/// span ends when the future is created: its close time is not the command's duration, and
/// lines the future logs later do not carry it. A command whose duration matters opens its
/// own span around its work.
fn traced<R: tauri::Runtime>(
    handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let span = command_span(invoke.message.command(), invoke.message.payload());
        span.in_scope(|| handler(invoke))
    }
}

const QUIT_MENU_ID: &str = "quit";
pub(crate) const TABS_SHORTCUT_EVENT: &str = "ticketd://tabs-shortcut";

const TABS_SHORTCUT_MENU_ITEMS: &[(&str, &str, &str, &str)] = &[
    (
        "tabs-shortcut-command-palette",
        "Command Palette",
        "CmdOrCtrl+K",
        "command-palette",
    ),
    (
        "tabs-shortcut-open-terminal",
        "Open Terminal",
        "Ctrl+`",
        "open-terminal",
    ),
    (
        "tabs-shortcut-new-terminal",
        "New Terminal",
        "CmdOrCtrl+T",
        "new-terminal",
    ),
    (
        "tabs-shortcut-close-tab",
        "Close Tab",
        "CmdOrCtrl+W",
        "close-tab",
    ),
    (
        "tabs-shortcut-select-tab-1",
        "Tab 1",
        "CmdOrCtrl+1",
        "select-tab-1",
    ),
    (
        "tabs-shortcut-select-tab-2",
        "Tab 2",
        "CmdOrCtrl+2",
        "select-tab-2",
    ),
    (
        "tabs-shortcut-select-tab-3",
        "Tab 3",
        "CmdOrCtrl+3",
        "select-tab-3",
    ),
    (
        "tabs-shortcut-select-tab-4",
        "Tab 4",
        "CmdOrCtrl+4",
        "select-tab-4",
    ),
    (
        "tabs-shortcut-select-tab-5",
        "Tab 5",
        "CmdOrCtrl+5",
        "select-tab-5",
    ),
    (
        "tabs-shortcut-select-tab-6",
        "Tab 6",
        "CmdOrCtrl+6",
        "select-tab-6",
    ),
    (
        "tabs-shortcut-select-tab-7",
        "Tab 7",
        "CmdOrCtrl+7",
        "select-tab-7",
    ),
    (
        "tabs-shortcut-select-tab-8",
        "Tab 8",
        "CmdOrCtrl+8",
        "select-tab-8",
    ),
    (
        "tabs-shortcut-select-tab-9",
        "Tab 9",
        "CmdOrCtrl+9",
        "select-tab-9",
    ),
];

pub(crate) fn tabs_shortcut_for_menu_id(id: &str) -> Option<&'static str> {
    TABS_SHORTCUT_MENU_ITEMS
        .iter()
        .find_map(|(menu_id, _, _, shortcut)| (*menu_id == id).then_some(*shortcut))
}

fn dispatch_tabs_shortcut_menu(app: &tauri::AppHandle, shortcut: &'static str) {
    use tauri::{Emitter, Manager};

    let main_focused = app
        .get_window("main")
        .and_then(|win| win.is_focused().ok())
        .unwrap_or(false);

    if !main_focused {
        // Keep Cmd+W working for secondary windows (Quick Capture, Browser sign-in).
        if shortcut == "close-tab" {
            for (label, win) in app.webview_windows() {
                if label != "main" && win.is_focused().ok() == Some(true) {
                    let _ = win.close();
                    break;
                }
            }
        }
        return;
    }

    // When an isolated Browser child webview is visible and holds OS focus, return
    // keyboard focus to `main` so palette/terminal shortcuts land on ticketd UI without
    // ever granting IPC capabilities to Browser webviews (ADR 0053).
    if app
        .try_state::<browser::BrowserManager>()
        .is_some_and(|manager| manager.has_visible_tab())
        && let Some(main_webview) = app.get_webview("main")
    {
        let _ = main_webview.set_focus();
    }

    if let Err(error) = app.emit_to("main", TABS_SHORTCUT_EVENT, shortcut) {
        tracing::warn!(%error, shortcut, "could not forward tabs shortcut to main webview");
    }
}

/// Whether a request to exit the app must first go through the window's close
/// guard, which finishes uploads and shows what did not upload. With no window
/// left there is nobody to ask, and a restart is never held.
fn holds_exit(code: Option<i32>, window_open: bool) -> bool {
    window_open && code.is_some_and(|code| code != tauri::RESTART_EXIT_CODE)
}

/// Quits the way closing the window does, so every way out is guarded alike.
fn request_quit(app: &tauri::AppHandle) {
    use tauri::Manager;
    if updates::install_in_progress(app) {
        return;
    }
    // Working Chats are asked about first; the answer comes back through here.
    if chat_commands::confirms_quit(app) {
        return;
    }
    chat_commands::mark_quit_confirmed(app);
    match app.get_webview_window("main") {
        Some(window) => {
            if let Err(error) = window.close() {
                tracing::warn!(%error, "could not ask the window to close");
            }
        }
        None => app.exit(0),
    }
}

/// macOS quits from the application menu without asking any window, so its Quit
/// item is replaced by one this app answers itself. Also registers host-level
/// menu accelerators for reserved ticketd shortcuts (`⌘K`, `⌃\``, `⌘T`, `⌘W`,
/// `⌘1–9`) so they remain reachable when an isolated Browser child webview holds
/// OS focus without granting IPC capabilities to Browser webviews.
fn guard_menu_quit(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, MenuItemKind, Submenu};
    let menu = Menu::default(app)?;
    // The default application menu comes first and ends with the native Quit.
    if let Some(MenuItemKind::Submenu(application)) = menu.items()?.first() {
        if let Some(MenuItemKind::Predefined(native_quit)) = application.items()?.last() {
            application.remove(native_quit)?;
        }
        application.append(&MenuItem::with_id(
            app,
            QUIT_MENU_ID,
            format!("Quit {}", app.package_info().name),
            true,
            Some("Cmd+Q"),
        )?)?;
    }
    // Remove default Close Window (Cmd+W) so Close Tab owns Cmd+W cleanly.
    for item in menu.items()? {
        if let MenuItemKind::Submenu(submenu) = item {
            for entry in submenu.items()? {
                if let MenuItemKind::Predefined(predefined) = entry
                    && predefined
                        .text()
                        .ok()
                        .is_some_and(|title| title.eq_ignore_ascii_case("Close Window"))
                {
                    let _ = submenu.remove(&predefined);
                }
            }
        }
    }
    let tabs_menu = Submenu::new(app, "Tabs", true)?;
    for (menu_id, label, accelerator, _) in TABS_SHORTCUT_MENU_ITEMS {
        tabs_menu.append(&MenuItem::with_id(
            app,
            *menu_id,
            *label,
            true,
            Some(*accelerator),
        )?)?;
    }
    menu.append(&tabs_menu)?;
    app.set_menu(menu)?;
    Ok(())
}

/// The desktop's logs handle, held in managed state for the whole run and dropped on exit.
/// Commands that read or change the logs take it from here.
struct Logs(std::sync::Mutex<Option<ticketd_diagnostics::DesktopLogs>>);

const STARTUP_BOOT_FALLBACK: std::time::Duration = std::time::Duration::from_millis(2_500);
type BlockingGate = std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>;

/// What the startup watchdog has heard from the boot module.
struct StartupProgress {
    /// The window is shown; from then on its visibility belongs to the person.
    revealed: std::sync::atomic::AtomicBool,
    /// The application modules loaded.
    booted: std::sync::atomic::AtomicBool,
    booted_tx: tokio::sync::watch::Sender<bool>,
    booted_blocking: BlockingGate,
}

impl Default for StartupProgress {
    fn default() -> Self {
        Self {
            revealed: std::sync::atomic::AtomicBool::new(false),
            booted: std::sync::atomic::AtomicBool::new(false),
            booted_tx: tokio::sync::watch::channel(false).0,
            booted_blocking: std::sync::Arc::new((
                std::sync::Mutex::new(false),
                std::sync::Condvar::new(),
            )),
        }
    }
}

impl StartupProgress {
    fn mark_booted(&self) {
        self.booted.store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.booted_tx.send(true);
        let (lock, cvar) = &*self.booted_blocking;
        *lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        cvar.notify_all();
    }

    fn finished(&self) -> bool {
        self.revealed.load(std::sync::atomic::Ordering::SeqCst)
            && self.booted.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn gate(&self, started: std::time::Instant) -> StartupGate {
        StartupGate {
            booted: self.booted_tx.subscribe(),
            booted_blocking: std::sync::Arc::clone(&self.booted_blocking),
            fallback_at: started + STARTUP_BOOT_FALLBACK,
        }
    }
}

/// Defers non-first-paint background loops until `ticketd://startup-booted` arrives
/// (or [`STARTUP_BOOT_FALLBACK`] elapses), plus a small per-loop stagger.
#[derive(Clone)]
pub(crate) struct StartupGate {
    booted: tokio::sync::watch::Receiver<bool>,
    booted_blocking: BlockingGate,
    fallback_at: std::time::Instant,
}

impl StartupGate {
    pub(crate) async fn wait_staggered(&mut self, stagger: std::time::Duration) {
        if !*self.booted.borrow() {
            let remaining = self
                .fallback_at
                .saturating_duration_since(std::time::Instant::now());
            if !remaining.is_zero() {
                let _ = tokio::time::timeout(remaining, self.booted.wait_for(|&ready| ready)).await;
            }
        }
        if !stagger.is_zero() {
            tokio::time::sleep(stagger).await;
        }
    }

    pub(crate) fn wait_staggered_blocking(self, stagger: std::time::Duration) {
        let (lock, cvar) = &*self.booted_blocking;
        let mut ready = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !*ready {
            let remaining = self
                .fallback_at
                .saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (guard, timeout) = cvar
                .wait_timeout(ready, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            ready = guard;
            if timeout.timed_out() {
                break;
            }
        }
        drop(ready);
        if !stagger.is_zero() {
            std::thread::sleep(stagger);
        }
    }
}

static BUNDLED_SOURCES_READY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static BUNDLED_SOURCES_GATE: std::sync::OnceLock<BlockingGate> = std::sync::OnceLock::new();

fn start_bundled_sources_install(registry: SourceRegistry) {
    struct SignalDone(BlockingGate);
    impl Drop for SignalDone {
        fn drop(&mut self) {
            let (lock, cvar) = &*self.0;
            *lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            BUNDLED_SOURCES_READY.store(true, std::sync::atomic::Ordering::Release);
            cvar.notify_all();
        }
    }

    let gate = std::sync::Arc::clone(BUNDLED_SOURCES_GATE.get_or_init(|| {
        std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()))
    }));
    let worker_gate = std::sync::Arc::clone(&gate);
    let worker_registry = registry.clone();
    let spawned = std::thread::Builder::new()
        .name("bundled-sources".into())
        .spawn(move || {
            let _done = SignalDone(worker_gate);
            install_bundled_sources(&worker_registry);
        });
    if let Err(error) = spawned {
        tracing::warn!(
            %error,
            "could not spawn bundled source installer; installing inline"
        );
        let _done = SignalDone(gate);
        install_bundled_sources(&registry);
    }
}

/// Ensures background bundled-source installation has finished before reading the
/// extension registry. Returns immediately once done (or in unit tests where startup
/// did not schedule background installation).
pub(crate) fn ensure_bundled_sources_installed() {
    if BUNDLED_SOURCES_READY.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    if let Some(gate) = BUNDLED_SOURCES_GATE.get() {
        let (lock, cvar) = &**gate;
        let mut done = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !*done {
            done = cvar
                .wait(done)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

/// The app owns the metadata for the sidecars it distributes.
fn install_bundled_sources(registry: &ExtensionRegistry) {
    const SOURCES: &[(&str, &str)] = &[(
        "ticketd-source-linear",
        include_str!("../../../../crates/ticketd-source-linear/description.json"),
    )];
    let Ok(application) = std::env::current_exe() else {
        tracing::warn!("could not locate bundled source extensions");
        return;
    };
    for (name, metadata) in SOURCES {
        let Ok(description) = serde_json::from_str(metadata) else {
            tracing::warn!(name, "could not load bundled source description");
            continue;
        };
        let sidecar = application.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        if let Err(error) =
            registry.install_bundled(&sidecar, env!("CARGO_PKG_VERSION"), description)
        {
            tracing::warn!(
                name,
                error_kind = error.code(),
                "could not install bundled source extension"
            );
        }
    }
}

/// Gives another ticketd window the main window's browser options. WebView2 refuses a window
/// whose options differ from those already running on the same profile.
///
/// `tauri.windows.conf.json` repeats Wry's default options, since setting any replaces them,
/// and keeps one spare browser process ready: a report runs in a process of its own, and
/// starting it was most of the wait for the first page.
pub(crate) fn with_main_browser_args<'a>(
    app: &tauri::AppHandle,
    window: tauri::WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle>,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, tauri::AppHandle> {
    let main = app.config().app.windows.first();
    match main.and_then(|main| main.additional_browser_args.as_deref()) {
        Some(args) => window.additional_browser_args(args),
        None => window,
    }
}

pub fn run() -> Result<(), tauri::Error> {
    let started = std::time::Instant::now();
    let sync = std::sync::Arc::new(sync_scheduler::Scheduler::new(
        Box::new(open_workspace),
        Box::new(sync_commands::binding),
        Box::new(sync_commands::upkeep),
    ));
    let coordinator = std::sync::Arc::new(ticketd_core::source::RefreshCoordinator::new(
        std::sync::Arc::new(ticketd_core::source::SystemClock),
        ticketd_core::source::RefreshPolicy::default(),
    ));
    let sources = std::sync::Arc::new(ExtensionRegistry::device().map_err(|error| {
        tauri::Error::Setup((Box::new(error) as Box<dyn std::error::Error>).into())
    })?);
    let bundled_sources = sources.clone();
    let setup_sources = sources.clone();
    let context = tauri::generate_context!();
    #[cfg(feature = "perf-lab")]
    if context.config().identifier == "com.vantoan19.ticketd" {
        let error = std::io::Error::other(
            "perf-lab builds must override the Tauri identifier (pass TAURI_CONFIG with com.vantoan19.ticketd.perflab)",
        );
        return Err(tauri::Error::Setup(
            (Box::new(error) as Box<dyn std::error::Error>).into(),
        ));
    }
    #[cfg(target_os = "linux")]
    let clipboard_dev_url = if tauri::is_dev() {
        context.config().build.dev_url.clone()
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    let clipboard_key = uuid::Uuid::new_v4();
    let builder = tauri::Builder::default()
        // Must be the first plugin. One process owns Chat execution: starting ticketd
        // again shows the running app's window instead of starting a second host.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            let paths = plugin_folder_commands::bundle_arguments(args, cwd.as_ref());
            plugin_folder_commands::open_bundles(app, paths);
            chat_commands::show_window(app);
        }));
    #[cfg(target_os = "linux")]
    let builder = builder.append_invoke_initialization_script(
        chat_clipboard::initialization_script(clipboard_key, clipboard_dev_url.as_ref()),
    );
    let app = builder
        .register_asynchronous_uri_scheme_protocol(
            "attachment-media",
            |context, request, responder| {
                if !attachment_media_allows_webview(context.webview_label()) {
                    responder.respond(attachment_media::denied(tauri::http::StatusCode::FORBIDDEN));
                    return;
                }
                attachment_media::handle(request, responder);
            },
        )
        .manage(browser::BrowserManager::default())
        .manage(html_preview::PreviewHost::default())
        .manage(design_pictures::Pictures::default())
        .manage::<OpenWorkspace>(Box::new(open_workspace))
        .manage(drive_commands::DrivePickerOperations::default())
        .manage(std::sync::Arc::new(
            ticketd_core::source::PendingExtensions::default(),
        ))
        .manage(Refresher::new(std::sync::Arc::clone(&coordinator)))
        .manage(sources.clone())
        .manage(pull_request_refresh::ForegroundTicket::default())
        .manage(github_commands::GithubSignIns::default())
        .manage(plugin_connector_commands::BrowserConnectorOperations::default())
        .manage(plugin_folder_commands::PluginFolderOperations::at_launch())
        .manage(github_commands::GithubReadinessChecks::default())
        .manage(sync_commands::SyncHost {
            scheduler: std::sync::Arc::clone(&sync),
            started,
        })
        .setup(move |app| {
            start_bundled_sources_install(bundled_sources);
            #[cfg(target_os = "linux")]
            if let Some(window) = tauri::Manager::get_webview_window(app, "main") {
                let app = app.handle().clone();
                window.with_webview(move |webview| {
                    let webview = webview.inner();
                    html_preview::install_navigation_guard(&webview, app);
                    chat_clipboard::install(&webview, clipboard_dev_url, clipboard_key);
                })?;
            }
            #[cfg(all(debug_assertions, unix))]
            ticketd_chat_host::prepare_harness_recording(|| {
                open_workspace()?
                    .workspace_info()
                    .map(|info| info.path.into())
            })?;
            // The boot module shows the window first (revealed), then loads the
            // application modules (booted). A broken module or stalled painting
            // IPC must never leave the process invisible or blank.
            let startup = std::sync::Arc::new(StartupProgress::default());
            let startup_gate = startup.gate(started);
            let (progressed, mut progress) = tokio::sync::mpsc::unbounded_channel();
            let reveal_event = {
                let (startup, progressed) = (startup.clone(), progressed.clone());
                tauri::Listener::once(app, "ticketd://startup-revealed", move |_| {
                    tracing::info!(elapsed_ms = elapsed_ms(started), "startup window revealed");
                    startup
                        .revealed
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    let _ = progressed.send(());
                })
            };
            let boot_event = {
                let startup = startup.clone();
                tauri::Listener::once(app, "ticketd://startup-booted", move |_| {
                    tracing::info!(elapsed_ms = elapsed_ms(started), "startup webview booted");
                    startup.mark_booted();
                    let _ = progressed.send(());
                })
            };
            let startup_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    while !startup.finished() && progress.recv().await.is_some() {}
                })
                .await;
                if startup.finished() {
                    return;
                }
                tauri::Listener::unlisten(&startup_app, reveal_event);
                tauri::Listener::unlisten(&startup_app, boot_event);
                if let Some(window) = tauri::Manager::get_webview_window(&startup_app, "main") {
                    if !startup.booted.load(std::sync::atomic::Ordering::SeqCst)
                        && let Err(error) =
                            window.eval(include_str!("../../public/startup-fallback.js"))
                    {
                        tracing::warn!(%error, "could not display startup guidance");
                    }
                    // Once shown, visibility belongs to the person. In
                    // particular, Cmd+H during these five seconds must stay hidden.
                    if startup.revealed.load(std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    match window.is_visible() {
                        Ok(true) => return,
                        Ok(false) => {}
                        Err(error) => {
                            tracing::warn!(%error, "could not check startup window visibility");
                        }
                    }
                    if let Err(error) = window.show() {
                        tracing::warn!(%error, "could not reveal ticketd after startup");
                    }
                }
            });
            let version = app.package_info().version.to_string();
            let cache_dir = tauri::Manager::path(app).app_cache_dir().ok();
            let chat = chat_commands::ChatBridge::new(version, cache_dir);
            let runner = automation_runner::AutomationRunner::new(
                chat.chats(),
                std::sync::Arc::new(open_workspace),
                automation_runner::notifier(app.handle().clone()),
            );
            tauri::Manager::manage(app, chat_drop::DroppedFiles::default());
            terminal::settings::start(app.handle());
            let terminal_app = app.handle().clone();
            let terminal_registry = std::sync::Arc::new(terminal::TerminalRegistry::new(
                std::sync::Arc::new(open_workspace),
                std::sync::Arc::new(move || {
                    terminal::settings::current(&terminal_app)
                        .default_folder
                        .map(std::path::PathBuf::from)
                }),
            ));
            chat.chats().set_handover_terminals(&terminal_registry);
            let connector_recovery = terminal_registry.open_workspace_fn()()
                .and_then(|mut workspace| workspace.recover_connector_changes());
            let connectors = connector_ipc::broker(
                terminal_registry.open_workspace_fn(),
                connector_recovery.is_ok(),
            )?;
            tauri::Manager::manage(
                app,
                plugin_folder_commands::FolderChanges(connector_recovery.is_ok()),
            );
            if plugin_folder_commands::register_approved(
                app.handle(),
                &connectors,
                &setup_sources.plugins(),
                connector_recovery.is_ok(),
            )
            .is_err()
            {
                tracing::warn!("could not register approved plugin connectors");
            }
            if let Err(error) = connector_recovery {
                tracing::warn!(
                    error_kind = error.kind().code(),
                    "could not recover unfinished connector changes"
                );
            }
            match ticketd_core::default_workspace_path() {
                Ok(workspace_path) => {
                    let tauri::async_runtime::RuntimeHandle::Tokio(runtime_handle) =
                        tauri::async_runtime::handle();
                    let chats = chat.chats();
                    match app_channel::AppChannelServer::start(
                        &runtime_handle,
                        &workspace_path,
                        terminal_registry.open_workspace_fn(),
                        extension_requests::ExtensionDialogs::new(app.handle()),
                        std::sync::Arc::new(move |proof, claims| {
                            if proof.is_none() {
                                return Err(ticketd_chat_host::CallerError::MissingProof);
                            }
                            chats
                                .started_host()
                                .ok_or(ticketd_chat_host::CallerError::Inactive)?
                                .admit_caller(proof, claims)
                        }),
                        vec![
                            terminal::ipc::part(terminal_registry.clone()),
                            connector_ipc::part(connectors.clone(), chat.chats()),
                            connector_ipc::plugin_check_part(
                                connectors.clone(),
                                setup_sources.plugins(),
                            ),
                            publication_ipc::part(
                                terminal_registry.open_workspace_fn(),
                                connectors.clone(),
                                setup_sources.clone(),
                                chat.chats(),
                            ),
                            advice_commands::part(terminal_registry.open_workspace_fn()),
                            design_commands::part(
                                terminal_registry.open_workspace_fn(),
                                design_look::Looker::new(design_pictures::camera(app.handle())),
                            ),
                        ],
                    ) {
                        Ok(server) => {
                            tauri::Manager::manage(app, server);
                        }
                        Err(error) => {
                            tracing::warn!(%error, "could not start app channel");
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "could not resolve workspace path for app channel");
                }
            }
            tauri::Manager::manage(app, connectors);
            tauri::Manager::manage(app, terminal_registry);
            automation_runner::start(runner.clone(), app.handle().clone());
            tauri::async_runtime::spawn(chats::tend_advice(chat.chats()));
            tauri::async_runtime::spawn(chats::tend_planning(chat.chats()));
            tauri::Manager::manage(app, runner);
            tauri::Manager::manage(app, chat);
            quick_capture_prefs::start(app.handle());
            screen_capture::start(app.handle());
            quick_capture::start(app.handle());
            tray::start(app.handle());
            chat_commands::on_notification_click(app.handle());
            chat_commands::watch_overview(app.handle());
            chat_commands::start_continue_timer(app.handle(), startup_gate.clone());
            usage_scheduler::start(app.handle());
            updates::start(app.handle());
            agent_skills::refresh_at_launch(startup_gate.clone());
            publish_source_refresh_activity(app.handle().clone(), coordinator.activity());
            publish_source_shutdown_notices(app.handle().clone(), setup_sources.clone());
            start_periodic_refresh(coordinator, setup_sources, startup_gate.clone());
            pull_request_refresh::start(app.handle().clone(), startup_gate.clone());
            design_ahead::start(app.handle().clone(), startup_gate.clone());
            start_reminder_timer_after(
                open_workspace,
                startup_gate.clone(),
                std::time::Duration::from_millis(200),
            );
            let handle = app.handle().clone();
            UPGRADE.attach(move |snapshot| {
                if let Err(error) =
                    tauri::Emitter::emit(&handle, upgrade_progress::UPGRADE_EVENT, snapshot)
                {
                    tracing::warn!(%error, "could not publish workspace upgrade state");
                }
            });
            restore_points::start(app.handle().clone(), open_workspace);
            sync_commands::publish_status(app.handle().clone(), std::sync::Arc::clone(&sync));
            sync.start(started, move || {
                startup_gate.wait_staggered_blocking(std::time::Duration::from_millis(600));
                sync_commands::at_launch();
            });
            if cfg!(target_os = "macos") {
                guard_menu_quit(app.handle())?;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            use tauri::Manager;

            browser::on_window_event(window.app_handle(), window.label(), event);
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<design_pictures::Pictures>().close();
            }
            chat_drop::notify(window, event);
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Focused(false)) {
                pull_request_refresh::clear_foreground(window.app_handle());
            }
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            if id == QUIT_MENU_ID {
                request_quit(app);
            } else if let Some(shortcut) = tabs_shortcut_for_menu_id(id) {
                dispatch_tabs_shortcut_menu(app, shortcut);
            }
        })
        .plugin(tauri_plugin_opener::init())
        .manage(codex_sign_in_commands::CodexSignInState::default())
        // Tauri classifies registered schemes as local IPC origins. Media is never a document.
        .plugin(
            tauri::plugin::Builder::<_, ()>::new("attachment-media-navigation")
                .on_navigation(trusted_navigation::on_navigation)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Registered for the Rust API only: no capability grants the page its commands.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(traced(command_dispatch::invoke_handler()))
        .build(context)?;
    // The log folder is named for the app's identifier, which only a built app knows. The
    // setup hook and the event loop have not started yet, so nothing before this is lost
    // but the app's own construction. A path the platform cannot give is an empty one,
    // which makes logging fall back to stderr like any other unusable folder.
    {
        use tauri::Manager;
        let log_dir = app.path().app_log_dir().unwrap_or_default();
        sources.set_log_dir(&log_dir);
        app.manage(Logs(std::sync::Mutex::new(Some(
            ticketd_diagnostics::init_desktop(log_dir),
        ))));
        tracing::info!(version = %app.package_info().version, "ticketd started");
    }
    app.run(|app, event| {
        use tauri::Manager;
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Opened { urls } = &event {
            let paths = urls.iter().filter_map(plugin_folder_commands::bundle_url);
            plugin_folder_commands::open_bundles(app, paths);
        }
        if let tauri::RunEvent::Exit = event {
            // Tauri ends the process with `std::process::exit`, so the handle is dropped
            // here, where it still runs.
            let logs = app
                .try_state::<Logs>()
                .and_then(|logs| logs.0.lock().ok()?.take());
            app.state::<html_preview::PreviewHost>().shutdown();
            let channel = app.try_state::<app_channel::AppChannelServer>();
            let connectors =
                app.try_state::<std::sync::Arc<ticketd_connectors::reads::ReadBroker>>();
            let sources = app.try_state::<SourceRegistry>();
            if let Err(error) = connector_ipc::shutdown(
                channel.as_deref(),
                connectors.as_deref().map(std::sync::Arc::as_ref),
                sources.as_deref().map(std::sync::Arc::as_ref),
            ) {
                tracing::warn!(
                    error_kind = error.kind().code(),
                    "could not settle connector changes at shutdown"
                );
            }
            terminal::shutdown(app);
            browser::shutdown(app);
            chat_commands::shutdown(app);
            updates::install_on_quit(app);
            drop(logs);
            return;
        }
        if let tauri::RunEvent::ExitRequested { code, api, .. } = &event {
            if *code != Some(tauri::RESTART_EXIT_CODE) && updates::install_in_progress(app) {
                api.prevent_exit();
                return;
            }
            if holds_exit(*code, app.get_webview_window("main").is_some()) {
                api.prevent_exit();
                request_quit(app);
                return;
            }
        }
        quick_capture::on_run_event(app, &event);
        chat_commands::on_run_event(app, &event);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::holds_exit;

    #[test]
    fn an_exit_request_goes_through_the_window_while_one_is_open() {
        assert!(holds_exit(Some(0), true));
        // The last window is gone, or the app restarts itself.
        assert!(!holds_exit(Some(0), false));
        assert!(!holds_exit(None, false));
        assert!(!holds_exit(Some(tauri::RESTART_EXIT_CODE), true));
    }

    #[test]
    fn the_windows_browser_options_keep_wrys_defaults_and_a_spare_process() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.windows.conf.json")).unwrap();
        let args = config["app"]["windows"][0]["additionalBrowserArgs"]
            .as_str()
            .unwrap();
        let (added, defaults): (Vec<_>, Vec<_>) = args
            .split(' ')
            .partition(|arg| arg.starts_with("--enable-features="));
        assert_eq!(added, ["--enable-features=SpareRendererForSitePerProcess"]);
        assert_eq!(defaults.len(), 2);
        let wry = include_str!("../../../../vendor/wry-0.57.1/src/webview2/mod.rs");
        for default in defaults {
            assert!(wry.contains(&format!("{default}\"")), "{default}");
        }
    }

    #[test]
    fn a_command_span_carries_the_command_and_the_request_id_when_it_has_one() {
        let dir = tempfile::tempdir().expect("log folder");
        let logs = ticketd_diagnostics::DesktopLogs::open(dir.path(), Default::default());
        logs.set_debug(true);
        let with =
            tauri::ipc::InvokeBody::Json(serde_json::json!({"id": "T-1", "requestId": "req-7"}));
        let without = tauri::ipc::InvokeBody::Json(serde_json::json!({"id": "T-1"}));
        let raw = tauri::ipc::InvokeBody::Raw(vec![1, 2, 3]);
        logs.with_default(|| {
            for (command, payload) in [("one", &with), ("two", &without), ("three", &raw)] {
                super::command_span(command, payload).in_scope(|| tracing::warn!("inside"));
            }
        });

        let mut seen = Vec::new();
        for entry in std::fs::read_dir(dir.path()).expect("folder") {
            let path = entry.expect("entry").path();
            if path.extension().is_some_and(|extension| extension == "log") {
                for line in std::fs::read_to_string(path).expect("file").lines() {
                    let line: serde_json::Value = serde_json::from_str(line).expect("json line");
                    if line["message"] == "inside" {
                        seen.push((
                            line["spans"][0]["command"].as_str().map(str::to_owned),
                            line["spans"][0]["request_id"].as_str().map(str::to_owned),
                        ));
                    }
                }
            }
        }
        assert_eq!(
            seen,
            [
                (Some("one".to_owned()), Some("req-7".to_owned())),
                (Some("two".to_owned()), None),
                (Some("three".to_owned()), None),
            ]
        );
    }

    #[test]
    fn a_failure_crosses_the_bridge_with_its_kind_and_cause() {
        let read_only = || {
            ticketd_core::Error::Directory(std::io::Error::new(
                std::io::ErrorKind::ReadOnlyFilesystem,
                "read-only file system",
            ))
        };
        let failure =
            serde_json::to_value(super::BridgeFailure::from(read_only())).expect("serializable");
        assert_eq!(failure["code"], "workspace_read_only");
        // The raw cause stays readable for Details.
        assert!(
            failure["message"]
                .as_str()
                .is_some_and(|message| message.contains("read-only file system"))
        );
        let batch = serde_json::to_value(super::BridgeFailure::from(
            ticketd_core::Error::BatchOperation {
                index: 1,
                source: Box::new(read_only()),
            },
        ))
        .expect("serializable");
        assert_eq!(batch["code"], "batch_operation");
        assert_eq!(batch["index"], 1);
        assert_eq!(batch["cause"], "workspace_read_only");
    }
}
