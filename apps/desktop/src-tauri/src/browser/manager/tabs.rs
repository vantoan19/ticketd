//! Tab lifecycle: open, navigate, resize, show or hide, snapshot and close.

use std::time::Instant;

use base64::Engine;
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl};

use crate::BridgeFailure;
use crate::html_preview::PreviewHost;

use super::super::external_apps::external_app_url;
use super::super::policy::{
    BrowserPermissionKind, DownloadDecision, DownloadNoticeState, DownloadNoticeStatus,
    PermissionDecision, PopupDecision, browser_supported, classify_permission, decide_download,
    release_download_destination, sanitize_url_for_log, validate_browser_url,
};
use super::super::site_decisions::site_origin;
use super::events::{BrowserEvent, emit_browser_event};
use super::model::{
    BrowserBounds, BrowserOwner, BrowserScreenshotResult, BrowserTabInfo, tab_webview_label,
};
use super::navigation::{BrowserTabMeta, PageLoadOutcome, validate_navigation_target};
use super::requests::{PermissionContext, note_permission_context};
use super::website_data::configure_browser_data_store;
use super::{BrowserManager, BrowserTabRecord, ensure_supported, is_browser_navigation_allowed};

#[cfg(target_os = "macos")]
const PROVISIONAL_LOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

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
        self.inner.app.get_or_init(|| {
            // Before the first tab exists, so no permission request can miss the hook.
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            super::permission_hook::install(app);
            app.clone()
        });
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
                    // A link another app should open asks the person instead of failing.
                    if external_app_url(url).is_some() {
                        nav_app.state::<BrowserManager>().request_external_app(
                            &nav_app,
                            &nav_tab_id,
                            url,
                        );
                        return false;
                    }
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
                if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                    // Questions asked by the old page are refused.
                    manager.end_tab_requests(std::slice::from_ref(&load_tab_id));
                }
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
                if external_app_url(&url).is_some() {
                    manager.request_external_app(&popup_app, &popup_tab_id, &url);
                    return tauri::webview::NewWindowResponse::Deny;
                }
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
                let current_url = webview.url().ok();
                match classify_permission(kind) {
                    PermissionDecision::Ask(_) => {
                        // Left undecided: the engine keeps the request open and its
                        // deferral hook, on this thread right after, finds this note.
                        if !browser_supported() {
                            return tauri::webview::PermissionResponse::Deny;
                        }
                        note_permission_context(PermissionContext {
                            tab_id: perm_tab_id.clone(),
                            page_origin: current_url.as_ref().and_then(|u| site_origin(u.as_str())),
                        });
                        tauri::webview::PermissionResponse::Default
                    }
                    PermissionDecision::AllowQuietly => tauri::webview::PermissionResponse::Allow,
                    PermissionDecision::DenySilently => tauri::webview::PermissionResponse::Deny,
                    PermissionDecision::DenyWithExternalOffer => {
                        let current_url =
                            current_url.and_then(|u| validate_browser_url(u.as_str()).ok());
                        if let Some(url) = current_url {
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
                    }
                }
            })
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
        self.end_tab_requests(&[tab_id.to_owned()]);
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

        let closed_ids: Vec<String> = tab_records
            .iter()
            .map(|tab| tab.meta.tab_id.clone())
            .collect();
        self.end_tab_requests(&closed_ids);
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
