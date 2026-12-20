//! Sign-in pop-up windows opened by a tab's opener flow.

use tauri::{AppHandle, WebviewUrl};

use crate::BridgeFailure;

use super::super::policy::format_readonly_address;
use super::events::{BrowserEvent, emit_browser_event};
use super::model::BrowserOwner;
#[cfg(target_os = "macos")]
use super::website_data::BROWSER_DATA_STORE_ID;
#[cfg(target_os = "windows")]
use super::website_data::configure_signin_window_data_dir;
use super::{
    BROWSER_SIGNIN_LABEL_PREFIX, BrowserManager, SignInWindowRecord, is_browser_navigation_allowed,
};

impl BrowserManager {
    pub(super) fn create_signin_window(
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
}
