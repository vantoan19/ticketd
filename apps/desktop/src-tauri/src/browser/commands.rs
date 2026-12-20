//! Command handlers for the embedded Browser.

use tauri::{AppHandle, State};

use crate::BridgeFailure;

use super::manager::{
    BrowserBounds, BrowserManager, BrowserOwner, BrowserScreenshotResult, BrowserTabInfo,
};
use super::policy::browser_supported;

pub(crate) fn is_supported() -> bool {
    browser_supported()
}

/// A page may only open tabs in the window that hosts them.
pub(crate) fn require_host_window(
    owner: &BrowserOwner,
    calling_window: &str,
) -> Result<(), BridgeFailure> {
    if owner.host_window_label() == calling_window {
        return Ok(());
    }
    Err(BridgeFailure::rejected(
        "A Browser tab can only be opened from the window that shows it.",
    ))
}

pub(crate) fn open_tab(
    app: &AppHandle,
    manager: &BrowserManager,
    owner: BrowserOwner,
    tab_id: String,
    url: String,
    bounds: BrowserBounds,
    visible: bool,
) -> Result<BrowserTabInfo, BridgeFailure> {
    manager.open_tab(app, owner, tab_id, url, bounds, visible)
}

pub(crate) fn navigate(
    app: &AppHandle,
    manager: &BrowserManager,
    tab_id: &str,
    url: &str,
) -> Result<BrowserTabInfo, BridgeFailure> {
    manager.navigate(app, tab_id, url)
}

pub(crate) fn go_back(manager: &BrowserManager, tab_id: &str) -> Result<(), BridgeFailure> {
    manager.go_back(tab_id)
}

pub(crate) fn go_forward(manager: &BrowserManager, tab_id: &str) -> Result<(), BridgeFailure> {
    manager.go_forward(tab_id)
}

pub(crate) fn reload(manager: &BrowserManager, tab_id: &str) -> Result<(), BridgeFailure> {
    manager.reload(tab_id)
}

pub(crate) fn stop(manager: &BrowserManager, tab_id: &str) -> Result<(), BridgeFailure> {
    manager.stop(tab_id)
}

pub(crate) fn set_bounds(
    manager: &BrowserManager,
    tab_id: &str,
    bounds: BrowserBounds,
) -> Result<(), BridgeFailure> {
    manager.set_bounds(tab_id, bounds)
}

pub(crate) fn set_visible(
    manager: &BrowserManager,
    tab_id: &str,
    visible: bool,
) -> Result<(), BridgeFailure> {
    manager.set_visible(tab_id, visible)
}

pub(crate) async fn capture_screenshot(
    manager: &BrowserManager,
    tab_id: &str,
) -> Result<BrowserScreenshotResult, BridgeFailure> {
    manager.capture_screenshot(tab_id).await
}

pub(crate) fn close_tab(manager: &BrowserManager, tab_id: &str) -> Result<(), BridgeFailure> {
    manager.close_tab(tab_id)
}

pub(crate) fn close_owner_tabs(
    app: &AppHandle,
    manager: &BrowserManager,
    owner: &BrowserOwner,
) -> Result<usize, BridgeFailure> {
    manager.close_owner_tabs(app, owner)
}

pub(crate) fn open_unsolicited_popup(
    app: &AppHandle,
    manager: &BrowserManager,
    tab_id: &str,
) -> Result<Option<String>, BridgeFailure> {
    manager.open_unsolicited_popup(app, tab_id)
}

pub(crate) async fn clear_browsing_data(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
) -> Result<(), BridgeFailure> {
    let owned = manager.inner().clone();
    owned.clear_browsing_data(&app).await
}

pub(crate) fn open_external_url(
    app: &AppHandle,
    manager: &BrowserManager,
    url: &str,
) -> Result<(), BridgeFailure> {
    manager.open_external_url(app, url)
}

pub(crate) fn open_scratch_window(
    app: &AppHandle,
    manager: &BrowserManager,
    url: &str,
) -> Result<(), BridgeFailure> {
    manager.open_scratch_window(app, url)
}

pub(crate) fn close_scratch_window(
    app: &AppHandle,
    manager: &BrowserManager,
    label: &str,
) -> Result<(), BridgeFailure> {
    manager.close_scratch_window(app, label)
}
