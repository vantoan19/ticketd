//! The Browser's own website data store, and clearing it.

#[cfg(any(target_os = "windows", test))]
use std::fs;
#[cfg(any(target_os = "windows", test))]
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Webview};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use tauri::{LogicalPosition, LogicalSize, WebviewUrl};

use crate::BridgeFailure;

use super::events::{BrowserEvent, emit_browser_event};
use super::{BrowserManager, SignInWindowRecord, ensure_supported};

#[cfg(any(target_os = "macos", target_os = "windows"))]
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

pub(super) fn configure_browser_data_store(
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
pub(super) fn configure_signin_window_data_dir<'a>(
    app: &AppHandle,
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> Result<tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>, BridgeFailure> {
    let dir = resolve_browser_data_dir(app)?;
    Ok(builder.data_directory(dir))
}

impl BrowserManager {
    pub(crate) async fn clear_browsing_data(&self, app: &AppHandle) -> Result<(), BridgeFailure> {
        ensure_supported()?;
        // Remembered permissions and app links are website data too.
        {
            let manager = self.clone();
            let app_for_decisions = app.clone();
            let _ = crate::command_dispatch::blocking(move || {
                manager.clear_site_decisions(&app_for_decisions);
            })
            .await;
        }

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
            let outcome =
                crate::command_dispatch::blocking(move || clear_windows_browser_data_dir(&dir))
                    .await
                    .unwrap_or(WindowsDirClearOutcome::NeedsWebviewFallback);
            match outcome {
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
}
