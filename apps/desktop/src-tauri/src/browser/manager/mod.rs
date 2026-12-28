//! Isolated child-webview host and lifecycle management for the embedded Browser.
//!
//! `BrowserManager` owns the shared state; each submodule adds one concern to it.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tauri::{AppHandle, Manager, Webview, WindowEvent};
use tauri_plugin_opener::OpenerExt;

use crate::BridgeFailure;
use crate::html_preview::PreviewHost;

use super::policy::{browser_supported, validate_browser_url};

pub(crate) mod events;
pub(crate) mod model;
pub(crate) mod navigation;
pub(crate) mod ownership;
pub(crate) mod requests;
mod scratch;
mod signin;
pub(crate) mod tabs;
pub(crate) mod website_data;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod permission_hook;

use super::site_decisions::SiteDecisionStore;
pub(crate) use events::BrowserEvent;
use events::emit_browser_event;
pub(crate) use model::{
    BrowserBounds, BrowserOwner, BrowserScreenshotResult, BrowserTabInfo, is_scratch_window_label,
};
use navigation::BrowserTabMeta;
use ownership::BrowserOwnershipIndex;
use requests::PendingRequests;

pub(crate) const BROWSER_EVENT: &str = "ticketd://browser-event";
pub(crate) const BROWSER_TAB_LABEL_PREFIX: &str = "browser-tab-";
pub(crate) const BROWSER_SIGNIN_LABEL_PREFIX: &str = "browser-signin-";
pub(crate) const SCRATCH_WINDOW_LABEL_PREFIX: &str = "scratch-browser-";
const MAIN_WINDOW_LABEL: &str = "main";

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
    /// Questions waiting for a person: permission requests and links to other apps.
    pending: PendingRequests,
    closed: bool,
}

#[derive(Clone, Default)]
pub(crate) struct BrowserManager {
    inner: Arc<BrowserManagerInner>,
}

struct BrowserManagerInner {
    state: Mutex<BrowserState>,
    /// Remembered site answers, loaded from the local data folder on first use.
    site_decisions: Mutex<Option<SiteDecisionStore>>,
    /// Set when the first tab opens; closing tabs announce ended questions through it.
    app: OnceLock<AppHandle>,
    next_id: AtomicU64,
}

impl Default for BrowserManagerInner {
    fn default() -> Self {
        Self {
            state: Mutex::new(BrowserState::default()),
            site_decisions: Mutex::new(None),
            app: OnceLock::new(),
            next_id: AtomicU64::new(1),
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
        let closed_ids: Vec<String> = tab_records
            .iter()
            .map(|tab| tab.meta.tab_id.clone())
            .collect();
        self.end_tab_requests(&closed_ids);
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
