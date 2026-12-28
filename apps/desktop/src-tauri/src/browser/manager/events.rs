//! Browser events and how they reach the window that shows the tab they are about.

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use super::super::policy::{BrowserPermissionKind, DownloadNoticeStatus};
use super::super::site_decisions::BrowserSitePermission;
use super::model::{BrowserOwner, is_scratch_window_label};
use super::{BROWSER_EVENT, MAIN_WINDOW_LABEL};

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
    /// A site asks to use `permissions`; the request waits for `browser_answer_permission`.
    #[serde(rename_all = "camelCase")]
    PermissionRequested {
        tab_id: String,
        owner: BrowserOwner,
        request_id: String,
        origin: String,
        permissions: Vec<BrowserSitePermission>,
    },
    /// The request was answered, or the tab navigated or closed and it was refused.
    #[serde(rename_all = "camelCase")]
    PermissionRequestEnded {
        tab_id: String,
        owner: BrowserOwner,
        request_id: String,
    },
    /// A link wants another app; waits for `browser_answer_external_app`. One per tab.
    #[serde(rename_all = "camelCase")]
    ExternalAppRequested {
        tab_id: String,
        owner: BrowserOwner,
        request_id: String,
        origin: String,
        scheme: String,
        url: String,
    },
    #[serde(rename_all = "camelCase")]
    ExternalAppRequestEnded {
        tab_id: String,
        owner: BrowserOwner,
        request_id: String,
    },
    #[serde(rename_all = "camelCase")]
    NoticesCleared {
        tab_id: String,
        owner: BrowserOwner,
    },
    BrowsingDataCleared,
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
            | Self::PermissionRequested { owner, .. }
            | Self::PermissionRequestEnded { owner, .. }
            | Self::ExternalAppRequested { owner, .. }
            | Self::ExternalAppRequestEnded { owner, .. }
            | Self::NoticesCleared { owner, .. } => Some(owner),
            Self::BrowsingDataCleared => None,
        }
    }
}

/// Sends an event to the window that shows the tab it is about; browsing data
/// clearing goes to every window that shows Browser tabs.
pub(super) fn emit_browser_event(app: &AppHandle, event: BrowserEvent) {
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
