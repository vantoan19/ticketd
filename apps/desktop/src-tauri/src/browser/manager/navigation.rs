//! Per-tab navigation state: history, address validation, pop-up and page-load classification.

use std::time::{Duration, Instant};

use crate::BridgeFailure;
use crate::html_preview::PreviewHost;

use super::super::policy::{
    PopupDecision, PopupRequest, TabNoticeState, classify_popup, is_auth_flow_url,
    normalize_address_input, validate_browser_url,
};
use super::model::{BrowserBounds, BrowserOwner, BrowserTabInfo};

pub(crate) const USER_GESTURE_WINDOW: Duration = Duration::from_secs(2);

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
