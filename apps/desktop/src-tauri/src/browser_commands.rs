//! Tauri bridge commands for the embedded Browser.

use tauri::{AppHandle, State};

use crate::BridgeFailure;
use crate::browser::commands;
use crate::browser::manager::{
    BrowserBounds, BrowserManager, BrowserScreenshotResult, BrowserTabInfo, MainObjectOwner,
};

#[tauri::command]
fn browser_is_supported() -> bool {
    commands::is_supported()
}

#[tauri::command]
fn browser_open_tab(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    owner: MainObjectOwner,
    tab_id: String,
    url: String,
    bounds: BrowserBounds,
    visible: bool,
) -> Result<BrowserTabInfo, BridgeFailure> {
    commands::open_tab(&app, &manager, owner, tab_id, url, bounds, visible)
}

#[tauri::command]
fn browser_navigate(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    tab_id: String,
    url: String,
) -> Result<BrowserTabInfo, BridgeFailure> {
    commands::navigate(&app, &manager, &tab_id, &url)
}

#[tauri::command]
fn browser_go_back(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<(), BridgeFailure> {
    commands::go_back(&manager, &tab_id)
}

#[tauri::command]
fn browser_go_forward(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<(), BridgeFailure> {
    commands::go_forward(&manager, &tab_id)
}

#[tauri::command]
fn browser_reload(manager: State<'_, BrowserManager>, tab_id: String) -> Result<(), BridgeFailure> {
    commands::reload(&manager, &tab_id)
}

#[tauri::command]
fn browser_stop(manager: State<'_, BrowserManager>, tab_id: String) -> Result<(), BridgeFailure> {
    commands::stop(&manager, &tab_id)
}

#[tauri::command]
fn browser_set_bounds(
    manager: State<'_, BrowserManager>,
    tab_id: String,
    bounds: BrowserBounds,
) -> Result<(), BridgeFailure> {
    commands::set_bounds(&manager, &tab_id, bounds)
}

#[tauri::command]
fn browser_set_visible(
    manager: State<'_, BrowserManager>,
    tab_id: String,
    visible: bool,
) -> Result<(), BridgeFailure> {
    commands::set_visible(&manager, &tab_id, visible)
}

/// Async so the engine's snapshot callback, which runs on the main thread, can finish.
#[tauri::command]
async fn browser_capture_screenshot(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<BrowserScreenshotResult, BridgeFailure> {
    commands::capture_screenshot(&manager, &tab_id).await
}

#[tauri::command]
fn browser_close_tab(
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<(), BridgeFailure> {
    commands::close_tab(&manager, &tab_id)
}

#[tauri::command]
fn browser_close_owner_tabs(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    owner: MainObjectOwner,
) -> Result<usize, BridgeFailure> {
    commands::close_owner_tabs(&app, &manager, &owner)
}

#[tauri::command]
fn browser_open_unsolicited_popup(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    tab_id: String,
) -> Result<Option<String>, BridgeFailure> {
    commands::open_unsolicited_popup(&app, &manager, &tab_id)
}

#[tauri::command]
async fn browser_clear_browsing_data(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
) -> Result<(), BridgeFailure> {
    commands::clear_browsing_data(app, manager).await
}

#[tauri::command]
fn browser_open_external_url(
    app: AppHandle,
    manager: State<'_, BrowserManager>,
    url: String,
) -> Result<(), BridgeFailure> {
    commands::open_external_url(&app, &manager, &url)
}

command_family![
    browser_is_supported,
    browser_open_tab: blocking,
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
];
