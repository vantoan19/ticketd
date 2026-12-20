//! Tauri bridge commands for the embedded Browser.

use tauri::{AppHandle, Manager, State};

use crate::BridgeFailure;
use crate::browser::external_apps::BrowserExternalAppAction;
use crate::browser::manager::{
    BrowserBounds, BrowserManager, BrowserOwner, BrowserScreenshotResult, BrowserTabInfo,
};
use crate::browser::policy::browser_supported;
use crate::browser::site_decisions::{BrowserSiteDecision, BrowserSiteDecisionKind};

#[tauri::command]
fn browser_is_supported() -> bool {
    browser_supported()
}

#[tauri::command]
fn browser_open_tab(
    window: tauri::Window,
    manager: State<'_, BrowserManager>,
    owner: BrowserOwner,
    tab_id: String,
    url: String,
    bounds: BrowserBounds,
    visible: bool,
) -> Result<BrowserTabInfo, BridgeFailure> {
    owner.require_host_window(window.label())?;
    manager.open_tab(window.app_handle(), owner, tab_id, url, bounds, visible)
}

#[tauri::command]
fn browser_open_scratch_window(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    url: String,
) -> Result<(), BridgeFailure> {
    manager.open_scratch_window(&app, &url)
}

#[tauri::command]
fn browser_close_scratch_window(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    window_label: String,
) -> Result<(), BridgeFailure> {
    manager.close_scratch_window(&app, &window_label)
}

#[tauri::command]
fn browser_navigate(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    tab_id: String,
    url: String,
) -> Result<BrowserTabInfo, BridgeFailure> {
    manager.navigate(&app, &tab_id, &url)
}

#[tauri::command]
fn browser_go_back(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<(), BridgeFailure> {
    manager.go_back(&tab_id)
}

#[tauri::command]
fn browser_go_forward(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<(), BridgeFailure> {
    manager.go_forward(&tab_id)
}

#[tauri::command]
fn browser_reload(manager: State<'_, BrowserManager>, tab_id: String) -> Result<(), BridgeFailure> {
    manager.reload(&tab_id)
}

#[tauri::command]
fn browser_stop(manager: State<'_, BrowserManager>, tab_id: String) -> Result<(), BridgeFailure> {
    manager.stop(&tab_id)
}

#[tauri::command]
fn browser_set_bounds(
    manager: State<'_, BrowserManager>,
    tab_id: String,
    bounds: BrowserBounds,
) -> Result<(), BridgeFailure> {
    manager.set_bounds(&tab_id, bounds)
}

#[tauri::command]
fn browser_set_visible(
    manager: State<'_, BrowserManager>,
    tab_id: String,
    visible: bool,
) -> Result<(), BridgeFailure> {
    manager.set_visible(&tab_id, visible)
}

/// Async so the engine's snapshot callback, which runs on the main thread, can finish.
#[tauri::command]
async fn browser_capture_screenshot(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<BrowserScreenshotResult, BridgeFailure> {
    manager.capture_screenshot(&tab_id).await
}

#[tauri::command]
fn browser_close_tab(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<(), BridgeFailure> {
    manager.close_tab(&tab_id)
}

#[tauri::command]
fn browser_close_owner_tabs(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    owner: BrowserOwner,
) -> Result<usize, BridgeFailure> {
    manager.close_owner_tabs(&app, &owner)
}

#[tauri::command]
fn browser_open_unsolicited_popup(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<Option<String>, BridgeFailure> {
    manager.open_unsolicited_popup(&app, &tab_id)
}

#[tauri::command]
async fn browser_clear_browsing_data(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
) -> Result<(), BridgeFailure> {
    let owned = manager.inner().clone();
    owned.clear_browsing_data(&app).await
}

#[tauri::command]
fn browser_open_external_url(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    url: String,
) -> Result<(), BridgeFailure> {
    manager.open_external_url(&app, &url)
}

#[tauri::command]
fn browser_answer_permission(
    window: tauri::Window,
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    request_id: String,
    allow: bool,
) -> Result<(), BridgeFailure> {
    manager.answer_permission(&app, window.label(), &request_id, allow)
}

#[tauri::command]
fn browser_answer_external_app(
    window: tauri::Window,
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    request_id: String,
    action: BrowserExternalAppAction,
) -> Result<(), BridgeFailure> {
    manager.answer_external_app(&app, window.label(), &request_id, action)
}

#[tauri::command]
fn browser_site_decisions_list(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
) -> Vec<BrowserSiteDecision> {
    manager.list_site_decisions(&app)
}

#[tauri::command]
fn browser_site_decision_remove(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    origin: String,
    kind: BrowserSiteDecisionKind,
    scheme: Option<String>,
) {
    manager.remove_site_decision(&app, &origin, kind, scheme.as_deref());
}

command_family![
    browser_is_supported,
    browser_open_tab: blocking,
    browser_open_scratch_window: blocking,
    browser_close_scratch_window: blocking,
    browser_navigate: blocking,
    browser_go_back: blocking,
    browser_go_forward: blocking,
    browser_reload: blocking,
    browser_stop: blocking,
    browser_set_bounds: blocking,
    browser_set_visible: blocking,
    browser_capture_screenshot: blocking,
    browser_close_tab: blocking,
    browser_close_owner_tabs: blocking,
    browser_open_unsolicited_popup,
    browser_clear_browsing_data,
    browser_open_external_url: blocking,
    browser_answer_permission: blocking,
    browser_answer_external_app: blocking,
    browser_site_decisions_list: blocking,
    browser_site_decision_remove: blocking,
];
