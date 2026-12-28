//! Scratch Browser windows: small standalone windows that show one page.

use tauri::{AppHandle, Manager, WebviewUrl};

use crate::BridgeFailure;
use crate::html_preview::PreviewHost;

use super::super::policy::{format_readonly_address, sanitize_url_for_log};
use super::model::is_scratch_window_label;
use super::navigation::validate_navigation_target;
use super::{BrowserManager, SCRATCH_WINDOW_LABEL_PREFIX, ensure_supported};

const SCRATCH_WINDOW_WIDTH: f64 = 960.0;
const SCRATCH_WINDOW_HEIGHT: f64 = 720.0;
const SCRATCH_WINDOW_MIN_WIDTH: f64 = 480.0;
const SCRATCH_WINDOW_MIN_HEIGHT: f64 = 360.0;

impl BrowserManager {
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
        crate::with_main_browser_args(app, builder)
            .build()
            .map_err(|error| {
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
}
