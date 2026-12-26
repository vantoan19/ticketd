//! Wire types for the embedded Browser: who owns a tab, where it sits, and what the
//! host reports back.

use serde::{Deserialize, Serialize};

use crate::BridgeFailure;

use super::{BROWSER_TAB_LABEL_PREFIX, MAIN_WINDOW_LABEL, SCRATCH_WINDOW_LABEL_PREFIX};

/// Who a Browser tab belongs to: a Chat, ticket, Plan or board in the main window, or one
/// scratch Browser window (`id` is that window's label). Terminals never take this
/// type, so a scratch owner cannot reach them.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserOwner {
    Chat { id: String },
    Ticket { id: String },
    Plan { id: String },
    Board { id: String },
    Scratch { id: String },
}

impl BrowserOwner {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Chat { id }
            | Self::Ticket { id }
            | Self::Plan { id }
            | Self::Board { id }
            | Self::Scratch { id } => id,
        }
    }

    pub(crate) fn kind_str(&self) -> &'static str {
        match self {
            Self::Chat { .. } => "chat",
            Self::Ticket { .. } => "ticket",
            Self::Plan { .. } => "plan",
            Self::Board { .. } => "board",
            Self::Scratch { .. } => "scratch",
        }
    }

    pub(crate) fn key(&self) -> String {
        format!("{}:{}", self.kind_str(), self.id())
    }

    /// The window that shows this owner's tabs and receives their events.
    pub(crate) fn host_window_label(&self) -> &str {
        match self {
            Self::Scratch { id } => id,
            Self::Chat { .. }
            | Self::Ticket { .. }
            | Self::Plan { .. }
            | Self::Board { .. } => MAIN_WINDOW_LABEL,
        }
    }

    /// A page may only open tabs in the window that hosts them.
    pub(crate) fn require_host_window(&self, calling_window: &str) -> Result<(), BridgeFailure> {
        if self.host_window_label() == calling_window {
            return Ok(());
        }
        Err(BridgeFailure::rejected(
            "A Browser tab can only be opened from the window that shows it.",
        ))
    }

    pub(crate) fn validate(&self) -> Result<(), BridgeFailure> {
        if self.id().trim().is_empty() {
            return Err(BridgeFailure::rejected(
                "Main object owner id cannot be empty.",
            ));
        }
        if matches!(self, Self::Scratch { id } if !is_scratch_window_label(id)) {
            return Err(BridgeFailure::rejected(
                "Scratch owner must be a scratch Browser window.",
            ));
        }
        Ok(())
    }
}

pub(crate) fn is_scratch_window_label(label: &str) -> bool {
    label.starts_with(SCRATCH_WINDOW_LABEL_PREFIX)
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl BrowserBounds {
    pub(crate) fn validate(self) -> Result<Self, BridgeFailure> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width < 0.0
            || self.height < 0.0
        {
            return Err(BridgeFailure::rejected(
                "Browser bounds must be finite and non-negative.",
            ));
        }
        Ok(self)
    }

    pub(super) fn effective_size(self) -> (f64, f64) {
        (self.width.max(1.0), self.height.max(1.0))
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabInfo {
    pub tab_id: String,
    pub webview_label: String,
    pub owner: BrowserOwner,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub visible: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum BrowserScreenshotResult {
    #[serde(rename_all = "camelCase")]
    Captured {
        data_url: String,
        width: u32,
        height: u32,
    },
    Unsupported,
    Unavailable {
        message: String,
    },
}

pub(crate) fn tab_webview_label(tab_id: &str) -> Result<String, BridgeFailure> {
    if tab_id.is_empty()
        || tab_id.len() > 96
        || !tab_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(BridgeFailure::rejected(
            "Browser tab ID must use 1 to 96 ASCII letters, digits, '-' or '_'.",
        ));
    }
    Ok(format!("{BROWSER_TAB_LABEL_PREFIX}{tab_id}"))
}
