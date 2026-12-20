//! Isolated child-webview host and lifecycle management for the embedded Browser.

use std::collections::{HashMap, HashSet};
#[cfg(any(target_os = "windows", test))]
use std::fs;
#[cfg(any(target_os = "windows", test))]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl, WindowEvent,
};
use tauri_plugin_opener::OpenerExt;

use crate::BridgeFailure;
use crate::html_preview::PreviewHost;

use super::policy::{
    BrowserPermissionKind, DownloadDecision, DownloadNoticeState, DownloadNoticeStatus,
    PermissionDecision, PopupDecision, PopupRequest, TabNoticeState, browser_supported,
    classify_permission, classify_popup, decide_download, format_readonly_address,
    is_auth_flow_url, normalize_address_input, release_download_destination, sanitize_url_for_log,
    validate_browser_url,
};

pub(crate) const BROWSER_EVENT: &str = "ticketd://browser-event";
pub(crate) const BROWSER_TAB_LABEL_PREFIX: &str = "browser-tab-";
pub(crate) const BROWSER_SIGNIN_LABEL_PREFIX: &str = "browser-signin-";
pub(crate) const SCRATCH_WINDOW_LABEL_PREFIX: &str = "scratch-browser-";
const MAIN_WINDOW_LABEL: &str = "main";
const SCRATCH_WINDOW_WIDTH: f64 = 960.0;
const SCRATCH_WINDOW_HEIGHT: f64 = 720.0;
const SCRATCH_WINDOW_MIN_WIDTH: f64 = 480.0;
const SCRATCH_WINDOW_MIN_HEIGHT: f64 = 360.0;
pub(crate) const USER_GESTURE_WINDOW: Duration = Duration::from_secs(2);
#[cfg(target_os = "macos")]
const PROVISIONAL_LOAD_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(any(target_os = "macos", target_os = "windows", test))]
const BROWSER_CLEAR_TMP_PREFIX: &str = "browser-clear-tmp-";
#[cfg(any(target_os = "macos", target_os = "windows"))]
const BROWSER_CLEAR_SETTLE_DELAY: std::time::Duration = std::time::Duration::from_millis(250);

/// Fixed non-main WKWebsiteDataStore identifier (UUID v4 bytes) so all Browser tabs and
/// sign-in pop-ups share cookies/sessions across owners while staying isolated from `main`.
#[cfg(any(target_os = "macos", test))]
pub(crate) const BROWSER_DATA_STORE_ID: [u8; 16] = [
    0x9f, 0x3b, 0x7c, 0x12, 0x4e, 0x6a, 0x4d, 0x81, 0x9b, 0x2c, 0x51, 0x7f, 0x0a, 0x4d, 0x83, 0x19,
];

#[cfg(any(target_os = "windows", test))]
pub(crate) const WINDOWS_BROWSER_DATA_DIR_NAME: &str = "browser-webview-data";

/// Who a Browser tab belongs to: a Chat, ticket or Plan in the main window, or one
/// scratch Browser window (`id` is that window's label). Terminals never take this
/// type, so a scratch owner cannot reach them.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserOwner {
    Chat { id: String },
    Ticket { id: String },
    Plan { id: String },
    Scratch { id: String },
}

impl BrowserOwner {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Chat { id } | Self::Ticket { id } | Self::Plan { id } | Self::Scratch { id } => {
                id
            }
        }
    }

    pub(crate) fn kind_str(&self) -> &'static str {
        match self {
            Self::Chat { .. } => "chat",
            Self::Ticket { .. } => "ticket",
            Self::Plan { .. } => "plan",
            Self::Scratch { .. } => "scratch",
        }
    }

    pub(crate) fn key(&self) -> String {
        format!("{}:{}", self.kind_str(), self.id())
    }

    /// The window that shows this owner's tabs and receives their events.
    pub(crate) fn host_window_label(&self) -> &str {
        match self {
            Self::Scratch { id } => id,
            Self::Chat { .. } | Self::Ticket { .. } | Self::Plan { .. } => MAIN_WINDOW_LABEL,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), BridgeFailure> {
        if self.id().trim().is_empty() {
            return Err(BridgeFailure::rejected(
                "Main object owner id cannot be empty.",
            ));
        }
        if matches!(self, Self::Scratch { id } if !is_scratch_window_label(id)) {
            return Err(BridgeFailure::rejected(
                "Scratch owner must be a scratch Browser window.",
            ));
        }
        Ok(())
    }
}

pub(crate) fn is_scratch_window_label(label: &str) -> bool {
    label.starts_with(SCRATCH_WINDOW_LABEL_PREFIX)
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl BrowserBounds {
    pub(crate) fn validate(self) -> Result<Self, BridgeFailure> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width < 0.0
            || self.height < 0.0
        {
            return Err(BridgeFailure::rejected(
                "Browser bounds must be finite and non-negative.",
            ));
        }
        Ok(self)
    }

    fn effective_size(self) -> (f64, f64) {
        (self.width.max(1.0), self.height.max(1.0))
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabInfo {
    pub tab_id: String,
    pub webview_label: String,
    pub owner: BrowserOwner,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub visible: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum BrowserScreenshotResult {
    #[serde(rename_all = "camelCase")]
    Captured {
        data_url: String,
        width: u32,
        height: u32,
    },
    Unsupported,
    Unavailable {
        message: String,
    },
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum BrowserEvent {
    #[serde(rename_all = "camelCase")]
    NavigationState {
        tab_id: String,
        owner: BrowserOwner,
        url: String,
        loading: bool,
        can_go_back: bool,
        can_go_forward: bool,
    },
    #[serde(rename_all = "camelCase")]
    TitleChanged {
        tab_id: String,
        owner: BrowserOwner,
        title: String,
    },
    #[serde(rename_all = "camelCase")]
    LoadFailed {
        tab_id: String,
        owner: BrowserOwner,
        url: String,
        message: String,
    },
    #[serde(rename_all = "camelCase")]
    PopupTabRequested {
        source_tab_id: String,
        owner: BrowserOwner,
        url: String,
    },
    #[serde(rename_all = "camelCase")]
    PopupBlocked {
        tab_id: String,
        owner: BrowserOwner,
        url: String,
    },
    #[serde(rename_all = "camelCase")]
    SignInWindowOpened {
        window_label: String,
        source_tab_id: String,
        owner: BrowserOwner,
        url: String,
    },
    #[serde(rename_all = "camelCase")]
    SignInWindowClosed {
        window_label: String,
        source_tab_id: String,
        owner: BrowserOwner,
    },
    #[serde(rename_all = "camelCase")]
    DownloadNotice {
        tab_id: String,
        owner: BrowserOwner,
        filename: String,
        path: String,
        status: DownloadNoticeStatus,
    },
    #[serde(rename_all = "camelCase")]
    PermissionDenied {
        tab_id: String,
        owner: BrowserOwner,
        permission: BrowserPermissionKind,
        offer_external: bool,
        url: String,
    },
    #[serde(rename_all = "camelCase")]
    NoticesCleared {
        tab_id: String,
        owner: BrowserOwner,
    },
    BrowsingDataCleared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NavigationHistory {
    entries: Vec<String>,
    index: usize,
}

impl NavigationHistory {
    pub(crate) fn new(initial_url: String) -> Self {
        Self {
            entries: vec![initial_url],
            index: 0,
        }
    }

    pub(crate) fn current(&self) -> Option<&str> {
        self.entries.get(self.index).map(String::as_str)
    }

    pub(crate) fn record_visit(&mut self, url: &str) {
        if self.current() == Some(url) {
            return;
        }
        if self.index > 0 && self.entries.get(self.index - 1).map(String::as_str) == Some(url) {
            self.index -= 1;
            return;
        }
        if self
            .entries
            .get(self.index + 1)
            .is_some_and(|next| next == url)
        {
            self.index += 1;
            return;
        }
        self.entries.truncate(self.index + 1);
        self.entries.push(url.to_owned());
        self.index = self.entries.len().saturating_sub(1);
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.index > 0
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.index + 1 < self.entries.len()
    }
}

/// Validates an address-bar or tab-open URL synchronously against Browser URL
/// rules AND active local `PreviewHost` origins before mutating any tab state.
pub(crate) fn validate_navigation_target(
    raw_url: &str,
    preview_host: &PreviewHost,
) -> Result<tauri::Url, BridgeFailure> {
    let parsed =
        normalize_address_input(raw_url).map_err(|err| BridgeFailure::rejected(err.to_string()))?;
    if preview_host.recognizes_origin(&parsed) {
        return Err(BridgeFailure::rejected(
            "Internal ticketd preview addresses cannot open in the Browser.",
        ));
    }
    Ok(parsed)
}

/// Conservatively classifies whether a pop-up / new-window request is user-initiated.
/// Unsolicited script pop-ups on a visible, focused tab are blocked with the one-time
/// "Open in a tab" offer unless a recent user gesture was recorded or an explicitly
/// sized OAuth/sign-in flow window is opened from the active tab.
pub(crate) fn is_popup_user_initiated(
    tab_visible: bool,
    window_focused: bool,
    last_gesture_age: Option<Duration>,
    has_window_features: bool,
    url: &tauri::Url,
) -> bool {
    if !tab_visible || !window_focused {
        return false;
    }
    if last_gesture_age.is_some_and(|age| age <= USER_GESTURE_WINDOW) {
        return true;
    }
    has_window_features && is_auth_flow_url(url)
}

/// Detects WebView error-page loads on Windows WebView2 (`chrome-error` / `edge-error`)
/// and macOS WKWebView (`webkit-error` / `safari-error`, or `Finished` on `about:blank`
/// while loading an expected http/https page).
pub(crate) fn classify_page_load_failure(
    loaded_url: &tauri::Url,
    expected_url: &str,
    event: tauri::webview::PageLoadEvent,
) -> Option<String> {
    if matches!(
        loaded_url.scheme(),
        "chrome-error" | "edge-error" | "webkit-error" | "safari-error"
    ) {
        return Some("This page could not be loaded.".to_owned());
    }
    if matches!(event, tauri::webview::PageLoadEvent::Finished)
        && loaded_url.as_str() == "about:blank"
        && validate_browser_url(expected_url).is_ok()
    {
        return Some("This page could not be loaded.".to_owned());
    }
    None
}

#[derive(Clone, Debug)]
pub(crate) struct BrowserTabMeta {
    pub(crate) tab_id: String,
    pub(crate) webview_label: String,
    pub(crate) owner: BrowserOwner,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) loading: bool,
    pub(crate) visible: bool,
    pub(crate) bounds: BrowserBounds,
    pub(crate) history: NavigationHistory,
    pub(crate) notices: TabNoticeState,
    pub(crate) last_user_gesture: Option<Instant>,
    pub(crate) load_generation: u64,
    pub(crate) committed: bool,
}

pub(crate) enum PageLoadOutcome {
    Failed {
        failed_url: String,
        message: String,
    },
    Updated {
        info: BrowserTabInfo,
        cleared_notices: bool,
    },
}

impl BrowserTabMeta {
    pub(crate) fn new(
        tab_id: String,
        webview_label: String,
        owner: BrowserOwner,
        url: String,
        bounds: BrowserBounds,
        visible: bool,
    ) -> Self {
        Self {
            tab_id,
            webview_label,
            owner,
            url: url.clone(),
            title: String::new(),
            loading: true,
            visible,
            bounds,
            history: NavigationHistory::new(url),
            notices: TabNoticeState::default(),
            last_user_gesture: None,
            load_generation: 1,
            committed: false,
        }
    }

    pub(crate) fn info(&self) -> BrowserTabInfo {
        BrowserTabInfo {
            tab_id: self.tab_id.clone(),
            webview_label: self.webview_label.clone(),
            owner: self.owner.clone(),
            url: self.url.clone(),
            title: self.title.clone(),
            loading: self.loading,
            visible: self.visible,
            can_go_back: self.history.can_go_back(),
            can_go_forward: self.history.can_go_forward(),
        }
    }

    pub(crate) fn prepare_navigate(
        &mut self,
        raw_url: &str,
        preview_host: &PreviewHost,
    ) -> Result<(tauri::Url, BrowserTabInfo, u64), BridgeFailure> {
        let parsed = validate_navigation_target(raw_url, preview_host)?;
        self.notices.clear_on_navigation();
        self.loading = true;
        self.committed = false;
        self.load_generation = self.load_generation.saturating_add(1);
        self.url = parsed.to_string();
        Ok((parsed, self.info(), self.load_generation))
    }

    #[cfg(test)]
    pub(crate) fn record_user_gesture(&mut self, at: Instant) {
        self.last_user_gesture = Some(at);
    }

    pub(crate) fn classify_popup_request(
        &self,
        window_focused: bool,
        now: Instant,
        url: &tauri::Url,
        has_window_features: bool,
        engine_user_initiated: Option<bool>,
    ) -> PopupDecision {
        let gesture_age = self
            .last_user_gesture
            .and_then(|at| now.checked_duration_since(at));
        // WebView2 reports whether a person started the pop-up; trust it when it can
        // tell, and fall back to the gesture/focus heuristic otherwise.
        let user_initiated = engine_user_initiated.unwrap_or_else(|| {
            is_popup_user_initiated(
                self.visible,
                window_focused,
                gesture_age,
                has_window_features,
                url,
            )
        });
        classify_popup(&PopupRequest {
            url: url.as_str(),
            user_initiated,
            has_window_features,
            has_opener: true,
        })
    }

    pub(crate) fn apply_page_load(
        &mut self,
        loaded_url: &tauri::Url,
        event: tauri::webview::PageLoadEvent,
    ) -> PageLoadOutcome {
        if let Some(message) = classify_page_load_failure(loaded_url, &self.url, event) {
            self.loading = false;
            self.committed = true;
            return PageLoadOutcome::Failed {
                failed_url: self.url.clone(),
                message,
            };
        }

        let url_str = loaded_url.as_str().to_owned();
        let mut cleared_notices = false;
        match event {
            tauri::webview::PageLoadEvent::Started => {
                self.loading = true;
                self.committed = true;
                if self.url != url_str {
                    self.notices.clear_on_navigation();
                    cleared_notices = true;
                }
                if validate_browser_url(&url_str).is_ok() {
                    self.url = url_str;
                }
            }
            tauri::webview::PageLoadEvent::Finished => {
                self.loading = false;
                self.committed = true;
                if validate_browser_url(&url_str).is_ok() {
                    self.url = url_str.clone();
                    self.history.record_visit(&url_str);
                }
            }
        }
        PageLoadOutcome::Updated {
            info: self.info(),
            cleared_notices,
        }
    }
}

#[derive(Clone)]
struct BrowserTabRecord {
    meta: BrowserTabMeta,
    webview: Webview,
}

#[derive(Clone)]
struct SignInWindowRecord {
    window_label: String,
    source_tab_id: String,
    owner: BrowserOwner,
}

#[derive(Default)]
struct BrowserState {
    tabs: HashMap<String, BrowserTabRecord>,
    signin_windows: HashMap<String, SignInWindowRecord>,
    ownership: BrowserOwnershipIndex,
    /// Per-owner monotonic generation bumped on `close_owner_tabs` so an in-flight
    /// `open_tab` or `create_signin_window` whose owner closed mid-creation
    /// closes its webview immediately instead of leaking it.
    owner_close_epoch: HashMap<String, u64>,
    /// Tab IDs currently being created to prevent duplicate concurrent `open_tab`.
    pending_tabs: HashSet<String>,
    closed: bool,
}

/// Pure in-memory ownership index used by manager state and unit tests without OS webviews.
#[derive(Default)]
pub(crate) struct BrowserOwnershipIndex {
    tabs: HashMap<String, BrowserOwner>,
    signin_windows: HashMap<String, BrowserOwner>,
}

impl BrowserOwnershipIndex {
    pub(crate) fn register_tab(&mut self, tab_id: &str, owner: BrowserOwner) {
        self.tabs.insert(tab_id.to_owned(), owner);
    }

    pub(crate) fn register_signin(&mut self, label: &str, owner: BrowserOwner) {
        self.signin_windows.insert(label.to_owned(), owner);
    }

    pub(crate) fn remove_tab(&mut self, tab_id: &str) -> bool {
        self.tabs.remove(tab_id).is_some()
    }

    pub(crate) fn remove_signin(&mut self, label: &str) -> bool {
        self.signin_windows.remove(label).is_some()
    }

    pub(crate) fn close_owner(&mut self, owner: &BrowserOwner) -> (Vec<String>, Vec<String>) {
        let owner_key = owner.key();
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .filter(|(_, entry_owner)| entry_owner.key() == owner_key)
            .map(|(tab_id, _)| tab_id.clone())
            .collect();
        for tab_id in &tabs {
            self.tabs.remove(tab_id);
        }

        let signins: Vec<String> = self
            .signin_windows
            .iter()
            .filter(|(_, entry_owner)| entry_owner.key() == owner_key)
            .map(|(label, _)| label.clone())
            .collect();
        for label in &signins {
            self.signin_windows.remove(label);
        }

        (tabs, signins)
    }

    pub(crate) fn clear_all(&mut self) -> (Vec<String>, Vec<String>) {
        let tabs = self.tabs.keys().cloned().collect();
        let signins = self.signin_windows.keys().cloned().collect();
        self.tabs.clear();
        self.signin_windows.clear();
        (tabs, signins)
    }
}

#[derive(Clone, Default)]
pub(crate) struct BrowserManager {
    inner: Arc<BrowserManagerInner>,
}

struct BrowserManagerInner {
    state: Mutex<BrowserState>,
    next_id: AtomicU64,
}

impl Default for BrowserManagerInner {
    fn default() -> Self {
        Self {
            state: Mutex::new(BrowserState::default()),
            next_id: AtomicU64::new(1),
        }
    }
}

pub(crate) fn tab_webview_label(tab_id: &str) -> Result<String, BridgeFailure> {
    if tab_id.is_empty()
        || tab_id.len() > 96
        || !tab_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(BridgeFailure::rejected(
            "Browser tab ID must use 1 to 96 ASCII letters, digits, '-' or '_'.",
        ));
    }
    Ok(format!("{BROWSER_TAB_LABEL_PREFIX}{tab_id}"))
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_browser_data_dir(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join(WINDOWS_BROWSER_DATA_DIR_NAME)
}

#[cfg(any(target_os = "windows", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowsDirClearOutcome {
    AlreadyEmpty,
    RemovedDirectory,
    NeedsWebviewFallback,
}

/// Removes only the dedicated Windows Browser WebView2 data directory when no
/// Browser webview holds it open, never touching sibling ticketd app data.
#[cfg(any(target_os = "windows", test))]
pub(crate) fn clear_windows_browser_data_dir(dir: &Path) -> WindowsDirClearOutcome {
    if dir.file_name() != Some(std::ffi::OsStr::new(WINDOWS_BROWSER_DATA_DIR_NAME)) {
        return WindowsDirClearOutcome::NeedsWebviewFallback;
    }
    if !dir.exists() {
        return WindowsDirClearOutcome::AlreadyEmpty;
    }
    match fs::remove_dir_all(dir) {
        Ok(()) => WindowsDirClearOutcome::RemovedDirectory,
        Err(_) => WindowsDirClearOutcome::NeedsWebviewFallback,
    }
}

#[cfg(target_os = "windows")]
fn resolve_browser_data_dir(app: &AppHandle) -> Result<PathBuf, BridgeFailure> {
    let base = app
        .path()
        .app_local_data_dir()
        .map_err(|_| BridgeFailure::plain("Could not resolve local app data folder."))?;
    Ok(windows_browser_data_dir(&base))
}

impl BrowserEvent {
    /// The tab owner an event is about; `None` for events about all Browser data.
    fn owner(&self) -> Option<&BrowserOwner> {
        match self {
            Self::NavigationState { owner, .. }
            | Self::TitleChanged { owner, .. }
            | Self::LoadFailed { owner, .. }
            | Self::PopupTabRequested { owner, .. }
            | Self::PopupBlocked { owner, .. }
            | Self::SignInWindowOpened { owner, .. }
            | Self::SignInWindowClosed { owner, .. }
            | Self::DownloadNotice { owner, .. }
            | Self::PermissionDenied { owner, .. }
            | Self::NoticesCleared { owner, .. } => Some(owner),
            Self::BrowsingDataCleared => None,
        }
    }
}

/// Sends an event to the window that shows the tab it is about; browsing data
/// clearing goes to every window that shows Browser tabs.
fn emit_browser_event(app: &AppHandle, event: BrowserEvent) {
    let labels: Vec<String> = match event.owner() {
        Some(owner) => vec![owner.host_window_label().to_owned()],
        None => app
            .webview_windows()
            .into_keys()
            .filter(|label| label == MAIN_WINDOW_LABEL || is_scratch_window_label(label))
            .collect(),
    };
    for label in labels {
        if let Err(error) = app.emit_to(label.as_str(), BROWSER_EVENT, &event) {
            tracing::warn!(%error, "could not emit browser event");
        }
    }
}

fn ensure_supported() -> Result<(), BridgeFailure> {
    if !browser_supported() {
        return Err(BridgeFailure::unsupported(
            "Embedded Browser tabs are available on macOS and Windows.",
        ));
    }
    Ok(())
}

fn is_browser_navigation_allowed(
    app: &AppHandle,
    url: &tauri::Url,
    allow_about_blank: bool,
) -> bool {
    if allow_about_blank && url.as_str() == "about:blank" {
        return true;
    }
    if validate_browser_url(url.as_str()).is_err() {
        return false;
    }
    !app.state::<PreviewHost>().recognizes_origin(url)
}

fn configure_browser_data_store(
    app: &AppHandle,
    builder: tauri::webview::WebviewBuilder<tauri::Wry>,
) -> Result<tauri::webview::WebviewBuilder<tauri::Wry>, BridgeFailure> {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        Ok(builder.data_store_identifier(BROWSER_DATA_STORE_ID))
    }
    #[cfg(target_os = "windows")]
    {
        let dir = resolve_browser_data_dir(app)?;
        Ok(builder.data_directory(dir))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = app;
        Ok(builder)
    }
}

#[cfg(target_os = "windows")]
fn configure_signin_window_data_dir(
    app: &AppHandle,
    builder: tauri::WebviewWindowBuilder<'_, tauri::Wry, AppHandle>,
) -> Result<tauri::WebviewWindowBuilder<'_, tauri::Wry, AppHandle>, BridgeFailure> {
    let dir = resolve_browser_data_dir(app)?;
    Ok(builder.data_directory(dir))
}

struct PendingTabGuard<'a> {
    manager: &'a BrowserManager,
    tab_id: String,
    active: bool,
}

impl Drop for PendingTabGuard<'_> {
    fn drop(&mut self) {
        if self.active {
            self.manager.lock_state().pending_tabs.remove(&self.tab_id);
        }
    }
}

impl BrowserManager {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, BrowserState> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn next_sequence(&self) -> u64 {
        self.inner.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub(crate) fn has_visible_tab(&self) -> bool {
        self.lock_state()
            .tabs
            .values()
            .any(|record| record.meta.visible)
    }

    #[cfg(target_os = "macos")]
    fn schedule_provisional_load_watchdog(
        &self,
        app: &AppHandle,
        tab_id: String,
        owner: BrowserOwner,
        expected_generation: u64,
    ) {
        let manager = self.clone();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(PROVISIONAL_LOAD_TIMEOUT).await;
            let failed_url = {
                let mut state = manager.lock_state();
                state.tabs.get_mut(&tab_id).and_then(|record| {
                    if record.meta.load_generation == expected_generation
                        && record.meta.loading
                        && !record.meta.committed
                    {
                        record.meta.loading = false;
                        Some(record.meta.url.clone())
                    } else {
                        None
                    }
                })
            };
            if let Some(url) = failed_url {
                emit_browser_event(
                    &app,
                    BrowserEvent::LoadFailed {
                        tab_id,
                        owner,
                        url,
                        message: "This page could not be loaded.".to_owned(),
                    },
                );
            }
        });
    }

    /// Opens a small standalone window that shows one page; closing it discards the page.
    pub(crate) fn open_scratch_window(
        &self,
        app: &AppHandle,
        raw_url: &str,
    ) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        let parsed_url = validate_navigation_target(raw_url, app.state::<PreviewHost>().inner())?;
        if self.lock_state().closed {
            return Err(BridgeFailure::plain("Browser host is shutting down."));
        }
        let label = format!("{SCRATCH_WINDOW_LABEL_PREFIX}{}", self.next_sequence());
        let mut query = tauri::Url::parse("http://localhost/")
            .map_err(|_| BridgeFailure::plain("Could not open the Browser window."))?;
        query
            .query_pairs_mut()
            .append_pair("url", parsed_url.as_str());
        let page = format!("index.html?{}", query.query().unwrap_or_default());
        let builder = tauri::WebviewWindowBuilder::new(
            app,
            &label,
            WebviewUrl::App(std::path::PathBuf::from(page)),
        )
        .title(format_readonly_address(&parsed_url))
        .inner_size(SCRATCH_WINDOW_WIDTH, SCRATCH_WINDOW_HEIGHT)
        .min_inner_size(SCRATCH_WINDOW_MIN_WIDTH, SCRATCH_WINDOW_MIN_HEIGHT)
        .resizable(true)
        .zoom_hotkeys_enabled(false)
        .center()
        // The page reveals the window once its theme is painted.
        .visible(false);
        #[cfg(target_os = "macos")]
        let builder = builder.title_bar_style(tauri::TitleBarStyle::Transparent);
        builder.build().map_err(|error| {
            BridgeFailure::plain(&format!("Could not open the Browser window: {error}"))
        })?;
        tracing::info!(window_label = %label, origin = %sanitize_url_for_log(&parsed_url), "opened scratch browser window");
        Ok(())
    }

    /// Closes a scratch window and everything it owns.
    pub(crate) fn close_scratch_window(
        &self,
        app: &AppHandle,
        label: &str,
    ) -> Result<(), BridgeFailure> {
        if !is_scratch_window_label(label) {
            return Err(BridgeFailure::rejected(
                "That is not a scratch Browser window.",
            ));
        }
        let Some(window) = app.get_webview_window(label) else {
            return Ok(());
        };
        window.destroy().map_err(|error| {
            BridgeFailure::plain(&format!("Could not close the Browser window: {error}"))
        })
    }

    pub(crate) fn open_tab(
        &self,
        app: &AppHandle,
        owner: BrowserOwner,
        tab_id: String,
        raw_url: String,
        bounds: BrowserBounds,
        visible: bool,
    ) -> Result<BrowserTabInfo, BridgeFailure> {
        ensure_supported()?;
        owner.validate()?;
        let bounds = bounds.validate()?;
        let label = tab_webview_label(&tab_id)?;
        let parsed_url = validate_navigation_target(&raw_url, app.state::<PreviewHost>().inner())?;
        let owner_key = owner.key();

        let owner_epoch = {
            let mut state = self.lock_state();
            if state.closed {
                return Err(BridgeFailure::plain("Browser host is shutting down."));
            }
            if state.tabs.contains_key(&tab_id) || state.pending_tabs.contains(&tab_id) {
                return Err(BridgeFailure::coded(
                    "conflict",
                    "A Browser tab with that ID already exists.".to_owned(),
                ));
            }
            state.pending_tabs.insert(tab_id.clone());
            state
                .owner_close_epoch
                .get(&owner_key)
                .copied()
                .unwrap_or(0)
        };
        let mut pending_guard = PendingTabGuard {
            manager: self,
            tab_id: tab_id.clone(),
            active: true,
        };

        let host_window = app
            .get_window(owner.host_window_label())
            .ok_or_else(|| BridgeFailure::not_found("Browser window is unavailable."))?;

        let (eff_width, eff_height) = bounds.effective_size();
        let builder =
            tauri::webview::WebviewBuilder::new(&label, WebviewUrl::External(parsed_url.clone()))
                .focused(false)
                .zoom_hotkeys_enabled(true);
        let builder = configure_browser_data_store(app, builder)?;
        let builder = self.attach_tab_handlers(app.clone(), owner.clone(), tab_id.clone(), builder);

        let webview = host_window
            .add_child(
                builder,
                LogicalPosition::new(bounds.x, bounds.y),
                LogicalSize::new(eff_width, eff_height),
            )
            .map_err(|error| {
                BridgeFailure::plain(&format!("Could not create Browser view: {error}"))
            })?;

        if !visible && let Err(error) = webview.hide() {
            tracing::warn!(%tab_id, %error, "could not hide newly created browser tab");
        }

        let url_string = parsed_url.to_string();
        let meta = BrowserTabMeta::new(
            tab_id.clone(),
            label,
            owner.clone(),
            url_string,
            bounds,
            visible,
        );
        let generation = meta.load_generation;
        let info = meta.info();
        let record = BrowserTabRecord { meta, webview };

        {
            let mut state = self.lock_state();
            state.pending_tabs.remove(&tab_id);
            pending_guard.active = false;
            let current_epoch = state
                .owner_close_epoch
                .get(&owner_key)
                .copied()
                .unwrap_or(0);
            if state.closed || current_epoch != owner_epoch {
                let _ = record.webview.close();
                return Err(BridgeFailure::plain("Browser tab owner was closed."));
            }
            state.tabs.insert(tab_id.clone(), record);
            state.ownership.register_tab(&tab_id, owner.clone());
        }

        #[cfg(target_os = "macos")]
        self.schedule_provisional_load_watchdog(app, tab_id.clone(), owner.clone(), generation);
        #[cfg(not(target_os = "macos"))]
        let _ = generation;

        tracing::info!(
            tab_id = %tab_id,
            owner_kind = owner.kind_str(),
            origin = %sanitize_url_for_log(&parsed_url),
            "opened embedded browser tab"
        );
        Ok(info)
    }

    fn attach_tab_handlers(
        &self,
        app: AppHandle,
        owner: BrowserOwner,
        tab_id: String,
        builder: tauri::webview::WebviewBuilder<tauri::Wry>,
    ) -> tauri::webview::WebviewBuilder<tauri::Wry> {
        let nav_app = app.clone();
        let nav_owner = owner.clone();
        let nav_tab_id = tab_id.clone();

        let load_app = app.clone();
        let load_owner = owner.clone();
        let load_tab_id = tab_id.clone();

        let title_app = app.clone();
        let title_owner = owner.clone();
        let title_tab_id = tab_id.clone();

        let popup_app = app.clone();
        let popup_owner = owner.clone();
        let popup_window = owner.host_window_label().to_owned();
        let popup_tab_id = tab_id.clone();

        let download_app = app.clone();
        let download_owner = owner.clone();
        let download_tab_id = tab_id.clone();

        let perm_app = app;
        let perm_owner = owner;
        let perm_tab_id = tab_id;

        builder
            .on_navigation(move |url| {
                let allowed = is_browser_navigation_allowed(&nav_app, url, false);
                if !allowed {
                    {
                        let manager = nav_app.state::<BrowserManager>();
                        let mut state = manager.lock_state();
                        if let Some(tab) = state.tabs.get_mut(&nav_tab_id) {
                            tab.meta.loading = false;
                            tab.meta.committed = true;
                            tab.meta.load_generation = tab.meta.load_generation.saturating_add(1);
                        }
                    }
                    tracing::info!(
                        tab_id = %nav_tab_id,
                        scheme = url.scheme(),
                        "blocked disallowed browser navigation"
                    );
                    emit_browser_event(
                        &nav_app,
                        BrowserEvent::LoadFailed {
                            tab_id: nav_tab_id.clone(),
                            owner: nav_owner.clone(),
                            url: sanitize_url_for_log(url),
                            message: "Only http and https websites can open in Browser tabs."
                                .to_owned(),
                        },
                    );
                }
                allowed
            })
            .on_page_load(move |_webview, payload| {
                let manager = load_app.state::<BrowserManager>();
                let outcome = {
                    let mut state = manager.lock_state();
                    let Some(tab) = state.tabs.get_mut(&load_tab_id) else {
                        return;
                    };
                    tab.meta.apply_page_load(payload.url(), payload.event())
                };
                match outcome {
                    PageLoadOutcome::Failed {
                        failed_url,
                        message,
                    } => {
                        emit_browser_event(
                            &load_app,
                            BrowserEvent::LoadFailed {
                                tab_id: load_tab_id.clone(),
                                owner: load_owner.clone(),
                                url: failed_url,
                                message,
                            },
                        );
                    }
                    PageLoadOutcome::Updated {
                        info,
                        cleared_notices,
                    } => {
                        if cleared_notices {
                            emit_browser_event(
                                &load_app,
                                BrowserEvent::NoticesCleared {
                                    tab_id: load_tab_id.clone(),
                                    owner: load_owner.clone(),
                                },
                            );
                        }
                        emit_browser_event(
                            &load_app,
                            BrowserEvent::NavigationState {
                                tab_id: info.tab_id,
                                owner: info.owner,
                                url: info.url,
                                loading: info.loading,
                                can_go_back: info.can_go_back,
                                can_go_forward: info.can_go_forward,
                            },
                        );
                    }
                }
            })
            .on_document_title_changed(move |_webview, title| {
                let manager = title_app.state::<BrowserManager>();
                {
                    let mut state = manager.lock_state();
                    if let Some(tab) = state.tabs.get_mut(&title_tab_id) {
                        tab.meta.title = title.clone();
                    }
                }
                emit_browser_event(
                    &title_app,
                    BrowserEvent::TitleChanged {
                        tab_id: title_tab_id.clone(),
                        owner: title_owner.clone(),
                        title,
                    },
                );
            })
            .on_new_window(move |url, features| {
                let manager = popup_app.state::<BrowserManager>();
                let window_focused = popup_app
                    .get_window(&popup_window)
                    .and_then(|win| win.is_focused().ok())
                    .unwrap_or(false);
                let has_window_features =
                    features.size().is_some() || features.position().is_some();
                #[cfg(windows)]
                let engine_user_initiated = wry::new_window_request_user_initiated();
                #[cfg(not(windows))]
                let engine_user_initiated = None;
                let decision = {
                    let state = manager.lock_state();
                    match state.tabs.get(&popup_tab_id) {
                        Some(tab) => tab.meta.classify_popup_request(
                            window_focused,
                            Instant::now(),
                            &url,
                            has_window_features,
                            engine_user_initiated,
                        ),
                        None => PopupDecision::DenyInvalid,
                    }
                };

                match decision {
                    PopupDecision::NewTab { url } => {
                        emit_browser_event(
                            &popup_app,
                            BrowserEvent::PopupTabRequested {
                                source_tab_id: popup_tab_id.clone(),
                                owner: popup_owner.clone(),
                                url: url.to_string(),
                            },
                        );
                        tauri::webview::NewWindowResponse::Deny
                    }
                    PopupDecision::BlockedOnce { url } => {
                        {
                            let mut state = manager.lock_state();
                            if let Some(tab) = state.tabs.get_mut(&popup_tab_id) {
                                tab.meta.notices.record_blocked_popup(url.clone());
                            }
                        }
                        emit_browser_event(
                            &popup_app,
                            BrowserEvent::PopupBlocked {
                                tab_id: popup_tab_id.clone(),
                                owner: popup_owner.clone(),
                                url: url.to_string(),
                            },
                        );
                        tauri::webview::NewWindowResponse::Deny
                    }
                    PopupDecision::OpenerSignInWindow { url } => {
                        match manager.create_signin_window(
                            &popup_app,
                            popup_owner.clone(),
                            popup_tab_id.clone(),
                            url,
                            features,
                        ) {
                            Ok(window) => tauri::webview::NewWindowResponse::Create { window },
                            Err(error) => {
                                tracing::warn!(
                                    tab_id = %popup_tab_id,
                                    error = %error,
                                    "could not open isolated sign-in window"
                                );
                                tauri::webview::NewWindowResponse::Deny
                            }
                        }
                    }
                    PopupDecision::DenyInvalid => tauri::webview::NewWindowResponse::Deny,
                }
            })
            .on_download(move |_webview, event| {
                let manager = download_app.state::<BrowserManager>();
                match event {
                    tauri::webview::DownloadEvent::Requested { url, destination } => {
                        let suggested = destination
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("download");
                        let downloads_dir = download_app.path().download_dir().ok();
                        match decide_download(url.as_str(), suggested, downloads_dir.as_deref()) {
                            DownloadDecision::Allow {
                                destination: target,
                                filename,
                            } => {
                                *destination = target.clone();
                                let notice = DownloadNoticeState {
                                    filename: filename.clone(),
                                    path: target.clone(),
                                    status: DownloadNoticeStatus::InProgress,
                                };
                                {
                                    let mut state = manager.lock_state();
                                    if let Some(tab) = state.tabs.get_mut(&download_tab_id) {
                                        tab.meta.notices.record_download(notice);
                                    }
                                }
                                emit_browser_event(
                                    &download_app,
                                    BrowserEvent::DownloadNotice {
                                        tab_id: download_tab_id.clone(),
                                        owner: download_owner.clone(),
                                        filename,
                                        path: target.display().to_string(),
                                        status: DownloadNoticeStatus::InProgress,
                                    },
                                );
                                true
                            }
                            DownloadDecision::DenyInvalidUrl
                            | DownloadDecision::DenyNoDownloadsDir => false,
                        }
                    }
                    tauri::webview::DownloadEvent::Finished { path, success, .. } => {
                        let status = if success {
                            DownloadNoticeStatus::Completed
                        } else {
                            DownloadNoticeStatus::Failed
                        };
                        let payload = {
                            let mut state = manager.lock_state();
                            state.tabs.get_mut(&download_tab_id).and_then(|tab| {
                                let existing = tab.meta.notices.download.as_mut()?;
                                release_download_destination(&existing.path);
                                if let Some(actual_path) = path
                                    && !actual_path.as_os_str().is_empty()
                                {
                                    existing.path = actual_path;
                                    if let Some(name) =
                                        existing.path.file_name().and_then(|n| n.to_str())
                                    {
                                        existing.filename = name.to_owned();
                                    }
                                }
                                existing.status = status;
                                Some((existing.filename.clone(), existing.path.clone()))
                            })
                        };
                        if let Some((filename, final_path)) = payload {
                            emit_browser_event(
                                &download_app,
                                BrowserEvent::DownloadNotice {
                                    tab_id: download_tab_id.clone(),
                                    owner: download_owner.clone(),
                                    filename,
                                    path: final_path.display().to_string(),
                                    status,
                                },
                            );
                        }
                        true
                    }
                    _ => true,
                }
            })
            .on_permission_request(move |webview, kind| {
                let kind = BrowserPermissionKind::from(kind);
                let decision = classify_permission(kind);
                let current_url = webview
                    .url()
                    .ok()
                    .and_then(|u| validate_browser_url(u.as_str()).ok());
                if decision == PermissionDecision::DenyWithExternalOffer
                    && let Some(url) = current_url
                {
                    let manager = perm_app.state::<BrowserManager>();
                    {
                        let mut state = manager.lock_state();
                        if let Some(tab) = state.tabs.get_mut(&perm_tab_id) {
                            tab.meta.notices.record_permission_offer(kind, url.clone());
                        }
                    }
                    emit_browser_event(
                        &perm_app,
                        BrowserEvent::PermissionDenied {
                            tab_id: perm_tab_id.clone(),
                            owner: perm_owner.clone(),
                            permission: kind,
                            offer_external: true,
                            url: url.to_string(),
                        },
                    );
                }
                tauri::webview::PermissionResponse::Deny
            })
    }

    fn create_signin_window(
        &self,
        app: &AppHandle,
        owner: BrowserOwner,
        source_tab_id: String,
        initial_url: tauri::Url,
        features: tauri::webview::NewWindowFeatures,
    ) -> Result<tauri::WebviewWindow, BridgeFailure> {
        let owner_key = owner.key();
        let owner_epoch = {
            let state = self.lock_state();
            if state.closed {
                return Err(BridgeFailure::plain("Browser host is shutting down."));
            }
            state
                .owner_close_epoch
                .get(&owner_key)
                .copied()
                .unwrap_or(0)
        };
        let seq = self.next_sequence();
        let label = format!("{BROWSER_SIGNIN_LABEL_PREFIX}{seq}");
        let readonly_title = format_readonly_address(&initial_url);

        let nav_app = app.clone();

        let builder = tauri::WebviewWindowBuilder::new(
            app,
            &label,
            WebviewUrl::External(
                tauri::Url::parse("about:blank")
                    .map_err(|_| BridgeFailure::plain("Could not initialize sign-in window."))?,
            ),
        )
        .title(&readonly_title)
        .inner_size(520.0, 680.0)
        .resizable(true)
        .minimizable(false)
        .maximizable(false)
        .window_features(features);

        #[cfg(target_os = "macos")]
        let builder = builder.data_store_identifier(BROWSER_DATA_STORE_ID);

        #[cfg(target_os = "windows")]
        let builder = configure_signin_window_data_dir(app, builder)?;

        let window = builder
            .on_navigation(move |url| is_browser_navigation_allowed(&nav_app, url, true))
            .on_page_load(move |win, payload| {
                let addr = format_readonly_address(payload.url());
                let _ = win.set_title(&addr);
            })
            .on_new_window(|_url, _features| tauri::webview::NewWindowResponse::Deny)
            .on_download(|_webview, _event| false)
            .on_permission_request(|_webview, _kind| tauri::webview::PermissionResponse::Deny)
            .build()
            .map_err(|error| {
                BridgeFailure::plain(&format!("Could not create sign-in window: {error}"))
            })?;

        let record = SignInWindowRecord {
            window_label: label.clone(),
            source_tab_id: source_tab_id.clone(),
            owner: owner.clone(),
        };
        {
            let mut state = self.lock_state();
            let current_epoch = state
                .owner_close_epoch
                .get(&owner_key)
                .copied()
                .unwrap_or(0);
            if state.closed || current_epoch != owner_epoch {
                let _ = window.close();
                return Err(BridgeFailure::plain("Browser tab owner was closed."));
            }
            state.signin_windows.insert(label.clone(), record);
            state.ownership.register_signin(&label, owner.clone());
        }

        emit_browser_event(
            app,
            BrowserEvent::SignInWindowOpened {
                window_label: label,
                source_tab_id,
                owner,
                url: initial_url.to_string(),
            },
        );
        Ok(window)
    }

    pub(crate) fn on_window_event(&self, app: &AppHandle, label: &str, event: &WindowEvent) {
        if matches!(event, WindowEvent::Destroyed) {
            if is_scratch_window_label(label) {
                let owner = BrowserOwner::Scratch {
                    id: label.to_owned(),
                };
                if let Err(error) = self.close_owner_tabs(app, &owner) {
                    tracing::warn!(window_label = %label, %error, "could not close scratch window tabs");
                }
            } else if label == MAIN_WINDOW_LABEL {
                for (scratch_label, window) in app.webview_windows() {
                    if is_scratch_window_label(&scratch_label)
                        && let Err(error) = window.destroy()
                    {
                        tracing::warn!(window_label = %scratch_label, %error, "could not close scratch window");
                    }
                }
            }
        }
        if matches!(event, WindowEvent::Destroyed) && label.starts_with(BROWSER_SIGNIN_LABEL_PREFIX)
        {
            let removed = {
                let mut state = self.lock_state();
                state.ownership.remove_signin(label);
                state.signin_windows.remove(label)
            };
            if let Some(record) = removed {
                emit_browser_event(
                    app,
                    BrowserEvent::SignInWindowClosed {
                        window_label: record.window_label,
                        source_tab_id: record.source_tab_id,
                        owner: record.owner,
                    },
                );
            }
        }
    }

    fn get_tab_webview(&self, tab_id: &str) -> Result<Webview, BridgeFailure> {
        self.lock_state()
            .tabs
            .get(tab_id)
            .map(|record| record.webview.clone())
            .ok_or_else(|| BridgeFailure::not_found("Browser tab was not found."))
    }

    pub(crate) fn navigate(
        &self,
        app: &AppHandle,
        tab_id: &str,
        raw_url: &str,
    ) -> Result<BrowserTabInfo, BridgeFailure> {
        ensure_supported()?;
        let preview_host = app.state::<PreviewHost>();
        let (webview, parsed, info, generation) = {
            let mut state = self.lock_state();
            let tab = state
                .tabs
                .get_mut(tab_id)
                .ok_or_else(|| BridgeFailure::not_found("Browser tab was not found."))?;
            let (parsed, info, generation) =
                tab.meta.prepare_navigate(raw_url, preview_host.inner())?;
            (tab.webview.clone(), parsed, info, generation)
        };
        webview
            .navigate(parsed)
            .map_err(|error| BridgeFailure::plain(&format!("Could not navigate: {error}")))?;
        #[cfg(target_os = "macos")]
        self.schedule_provisional_load_watchdog(
            app,
            tab_id.to_owned(),
            info.owner.clone(),
            generation,
        );
        #[cfg(not(target_os = "macos"))]
        let _ = generation;
        Ok(info)
    }

    pub(crate) fn go_back(&self, tab_id: &str) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        let webview = self.get_tab_webview(tab_id)?;
        webview
            .eval("window.history.back()")
            .map_err(|error| BridgeFailure::plain(&format!("Could not go back: {error}")))
    }

    pub(crate) fn go_forward(&self, tab_id: &str) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        let webview = self.get_tab_webview(tab_id)?;
        webview
            .eval("window.history.forward()")
            .map_err(|error| BridgeFailure::plain(&format!("Could not go forward: {error}")))
    }

    pub(crate) fn reload(&self, tab_id: &str) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        let webview = self.get_tab_webview(tab_id)?;
        webview
            .reload()
            .map_err(|error| BridgeFailure::plain(&format!("Could not reload: {error}")))
    }

    pub(crate) fn stop(&self, tab_id: &str) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        let webview = {
            let mut state = self.lock_state();
            let tab = state
                .tabs
                .get_mut(tab_id)
                .ok_or_else(|| BridgeFailure::not_found("Browser tab was not found."))?;
            tab.meta.loading = false;
            tab.meta.committed = true;
            tab.meta.load_generation = tab.meta.load_generation.saturating_add(1);
            tab.webview.clone()
        };
        webview
            .eval("window.stop()")
            .map_err(|error| BridgeFailure::plain(&format!("Could not stop loading: {error}")))
    }

    pub(crate) fn set_bounds(
        &self,
        tab_id: &str,
        bounds: BrowserBounds,
    ) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        let bounds = bounds.validate()?;
        let (eff_width, eff_height) = bounds.effective_size();
        let webview = {
            let mut state = self.lock_state();
            let tab = state
                .tabs
                .get_mut(tab_id)
                .ok_or_else(|| BridgeFailure::not_found("Browser tab was not found."))?;
            tab.meta.bounds = bounds;
            tab.webview.clone()
        };
        webview
            .set_bounds(tauri::Rect {
                position: LogicalPosition::new(bounds.x, bounds.y).into(),
                size: LogicalSize::new(eff_width, eff_height).into(),
            })
            .map_err(|error| {
                BridgeFailure::plain(&format!("Could not resize Browser view: {error}"))
            })
    }

    pub(crate) fn set_visible(&self, tab_id: &str, visible: bool) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        let webview = {
            let mut state = self.lock_state();
            let tab = state
                .tabs
                .get_mut(tab_id)
                .ok_or_else(|| BridgeFailure::not_found("Browser tab was not found."))?;
            tab.meta.visible = visible;
            tab.webview.clone()
        };
        if visible {
            webview.show()
        } else {
            webview.hide()
        }
        .map_err(|error| {
            BridgeFailure::plain(&format!("Could not update Browser visibility: {error}"))
        })
    }

    pub(crate) async fn capture_screenshot(
        &self,
        tab_id: &str,
    ) -> Result<BrowserScreenshotResult, BridgeFailure> {
        if !browser_supported() {
            return Ok(BrowserScreenshotResult::Unsupported);
        }
        let (visible, bounds, webview) = {
            let state = self.lock_state();
            let tab = state
                .tabs
                .get(tab_id)
                .ok_or_else(|| BridgeFailure::not_found("Browser tab was not found."))?;
            (tab.meta.visible, tab.meta.bounds, tab.webview.clone())
        };
        if !visible || bounds.width < 1.0 || bounds.height < 1.0 {
            return Ok(BrowserScreenshotResult::Unavailable {
                message: "Browser view is hidden or has zero size.".to_owned(),
            });
        }
        let png = ticketd_webview_snapshot::page_png(&webview).await;
        Ok(screenshot_from_png(png, bounds))
    }

    pub(crate) fn close_tab(&self, tab_id: &str) -> Result<(), BridgeFailure> {
        let removed = {
            let mut state = self.lock_state();
            state.ownership.remove_tab(tab_id);
            state.tabs.remove(tab_id)
        };
        let Some(tab) = removed else {
            return Ok(());
        };
        if let Err(error) = tab.webview.close() {
            tracing::warn!(tab_id = %tab_id, %error, "could not close browser tab webview");
        }
        Ok(())
    }

    pub(crate) fn close_owner_tabs(
        &self,
        app: &AppHandle,
        owner: &BrowserOwner,
    ) -> Result<usize, BridgeFailure> {
        owner.validate()?;
        let owner_key = owner.key();
        let (closed_count, tab_records, signin_labels) = {
            let mut state = self.lock_state();
            let entry = state.owner_close_epoch.entry(owner_key).or_insert(0);
            *entry = entry.saturating_add(1);
            let (tabs, signins) = state.ownership.close_owner(owner);
            let mut tab_records = Vec::with_capacity(tabs.len());
            for tab_id in tabs {
                if let Some(tab) = state.tabs.remove(&tab_id) {
                    tab_records.push(tab);
                }
            }
            let mut signin_labels = Vec::with_capacity(signins.len());
            for label in signins {
                if state.signin_windows.remove(&label).is_some() {
                    signin_labels.push(label);
                }
            }
            let closed_count = tab_records.len() + signin_labels.len();
            (closed_count, tab_records, signin_labels)
        };

        for tab in tab_records {
            if let Err(error) = tab.webview.close() {
                tracing::warn!(tab_id = %tab.meta.tab_id, %error, "could not close owner browser tab");
            }
        }
        for label in signin_labels {
            if let Some(win) = app.get_webview_window(&label)
                && let Err(error) = win.close()
            {
                tracing::warn!(window_label = %label, %error, "could not close owner sign-in window");
            }
        }
        Ok(closed_count)
    }

    pub(crate) fn open_unsolicited_popup(
        &self,
        app: &AppHandle,
        tab_id: &str,
    ) -> Result<Option<String>, BridgeFailure> {
        ensure_supported()?;
        let (owner, url) = {
            let mut state = self.lock_state();
            let tab = state
                .tabs
                .get_mut(tab_id)
                .ok_or_else(|| BridgeFailure::not_found("Browser tab was not found."))?;
            (
                tab.meta.owner.clone(),
                tab.meta.notices.take_blocked_popup(),
            )
        };
        let Some(url) = url else {
            return Ok(None);
        };
        let url_string = url.to_string();
        emit_browser_event(
            app,
            BrowserEvent::NoticesCleared {
                tab_id: tab_id.to_owned(),
                owner: owner.clone(),
            },
        );
        emit_browser_event(
            app,
            BrowserEvent::PopupTabRequested {
                source_tab_id: tab_id.to_owned(),
                owner,
                url: url_string.clone(),
            },
        );
        Ok(Some(url_string))
    }

    pub(crate) async fn clear_browsing_data(&self, app: &AppHandle) -> Result<(), BridgeFailure> {
        ensure_supported()?;

        let (live_tabs, open_signins) = {
            let mut state = self.lock_state();
            if state.closed {
                return Err(BridgeFailure::plain("Browser host is shutting down."));
            }
            let tabs: Vec<(String, Webview)> = state
                .tabs
                .iter()
                .map(|(id, tab)| (id.clone(), tab.webview.clone()))
                .collect();
            let signins: Vec<SignInWindowRecord> =
                state.signin_windows.drain().map(|(_, rec)| rec).collect();
            for record in &signins {
                state.ownership.remove_signin(&record.window_label);
            }
            (tabs, signins)
        };

        // Close any active sign-in pop-up windows first so no OAuth flow can
        // re-write cookies during clear or hold Windows WebView2 file locks.
        for record in open_signins {
            if let Some(win) = app.get_webview_window(&record.window_label)
                && let Err(error) = win.close()
            {
                tracing::warn!(
                    window_label = %record.window_label,
                    %error,
                    "could not close sign-in window during clear"
                );
            }
            emit_browser_event(
                app,
                BrowserEvent::SignInWindowClosed {
                    window_label: record.window_label,
                    source_tab_id: record.source_tab_id,
                    owner: record.owner,
                },
            );
        }

        if let Some((_, first_webview)) = live_tabs.first() {
            first_webview.clear_all_browsing_data().map_err(|error| {
                BridgeFailure::plain(&format!("Could not clear browsing data: {error}"))
            })?;
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            tokio::time::sleep(BROWSER_CLEAR_SETTLE_DELAY).await;
            for (tab_id, webview) in live_tabs {
                if let Err(error) = webview.reload() {
                    tracing::warn!(
                        tab_id = %tab_id,
                        %error,
                        "could not reload browser tab after clearing browsing data"
                    );
                }
            }
            tracing::info!("cleared embedded browser browsing data");
            emit_browser_event(app, BrowserEvent::BrowsingDataCleared);
            return Ok(());
        }

        #[cfg(target_os = "windows")]
        {
            let dir = resolve_browser_data_dir(app)?;
            match clear_windows_browser_data_dir(&dir) {
                WindowsDirClearOutcome::AlreadyEmpty | WindowsDirClearOutcome::RemovedDirectory => {
                    tracing::info!("cleared embedded browser browsing data");
                    emit_browser_event(app, BrowserEvent::BrowsingDataCleared);
                    return Ok(());
                }
                WindowsDirClearOutcome::NeedsWebviewFallback => {
                    self.clear_via_ephemeral_webview(app).await?;
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            self.clear_via_ephemeral_webview(app).await?;
        }

        tracing::info!("cleared embedded browser browsing data");
        emit_browser_event(app, BrowserEvent::BrowsingDataCleared);
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    async fn clear_via_ephemeral_webview(&self, app: &AppHandle) -> Result<(), BridgeFailure> {
        let main_window = app
            .get_window("main")
            .ok_or_else(|| BridgeFailure::not_found("Main window is unavailable."))?;
        let label = format!("{BROWSER_CLEAR_TMP_PREFIX}{}", self.next_sequence());
        let blank = tauri::Url::parse("about:blank")
            .map_err(|_| BridgeFailure::plain("Could not clear browsing data."))?;
        let builder = tauri::webview::WebviewBuilder::new(&label, WebviewUrl::External(blank))
            .focused(false)
            .on_navigation(|url| url.as_str() == "about:blank");
        let builder = configure_browser_data_store(app, builder)?;
        let temp_webview = main_window
            .add_child(
                builder,
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(1.0, 1.0),
            )
            .map_err(|error| {
                BridgeFailure::plain(&format!("Could not access Browser data store: {error}"))
            })?;
        let _ = temp_webview.hide();
        let clear_res = temp_webview.clear_all_browsing_data();
        tokio::time::sleep(BROWSER_CLEAR_SETTLE_DELAY).await;
        let _ = temp_webview.close();
        clear_res.map_err(|error| {
            BridgeFailure::plain(&format!("Could not clear browsing data: {error}"))
        })
    }

    pub(crate) fn open_external_url(
        &self,
        app: &AppHandle,
        raw_url: &str,
    ) -> Result<(), BridgeFailure> {
        let url = validate_browser_url(raw_url)
            .map_err(|err| BridgeFailure::rejected(err.to_string()))?;
        app.opener()
            .open_url(url.as_str(), None::<&str>)
            .map_err(|error| {
                BridgeFailure::plain(&format!("Could not open link in default browser: {error}"))
            })
    }

    pub(crate) fn shutdown(&self, app: &AppHandle) {
        let (tab_records, signin_labels) = {
            let mut state = self.lock_state();
            state.closed = true;
            let (tabs, signins) = state.ownership.clear_all();
            let mut records = Vec::with_capacity(tabs.len());
            for tab_id in tabs {
                if let Some(tab) = state.tabs.remove(&tab_id) {
                    records.push(tab);
                }
            }
            for (_, tab) in state.tabs.drain() {
                records.push(tab);
            }
            let mut labels = signins;
            for label in state.signin_windows.keys() {
                if !labels.contains(label) {
                    labels.push(label.clone());
                }
            }
            state.signin_windows.clear();
            (records, labels)
        };
        for tab in tab_records {
            let _ = tab.webview.close();
        }
        for label in signin_labels {
            if let Some(win) = app.get_webview_window(&label) {
                let _ = win.close();
            }
        }
    }
}

/// Encodes the engine's PNG of a tab's page for the overlay that stands in for it.
pub(crate) fn screenshot_from_png(
    png: Result<Vec<u8>, String>,
    bounds: BrowserBounds,
) -> BrowserScreenshotResult {
    match png {
        Ok(bytes) if !bytes.is_empty() => BrowserScreenshotResult::Captured {
            data_url: format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ),
            width: bounds.width.round().max(1.0) as u32,
            height: bounds.height.round().max(1.0) as u32,
        },
        Ok(_) => BrowserScreenshotResult::Unavailable {
            message: "Captured browser screenshot was empty.".to_owned(),
        },
        Err(error) => {
            tracing::warn!(%error, "could not snapshot browser page");
            BrowserScreenshotResult::Unavailable {
                message: "Browser screenshot capture did not complete.".to_owned(),
            }
        }
    }
}
