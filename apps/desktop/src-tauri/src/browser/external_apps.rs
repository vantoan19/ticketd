//! Which links a Browser tab may hand to another app, and which it must never.

use serde::Deserialize;

/// Longest link a tab may ask to open elsewhere.
const MAX_EXTERNAL_URL_LENGTH: usize = 8192;

/// What a person chose when a tab asked to open another app.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserExternalAppAction {
    Open,
    Always,
    Cancel,
}

/// Schemes that never go to another app: pages and scripts the engine runs itself,
/// ticketd's and Tauri's own schemes, and operating-system handlers that run commands
/// or reach file shares. The first group follows Chrome's denied list.
const NEVER_EXTERNAL_SCHEMES: &[&str] = &[
    // Web and engine-internal.
    "http",
    "https",
    "ws",
    "wss",
    "about",
    "blob",
    "data",
    "file",
    "filesystem",
    "javascript",
    "vbscript",
    "view-source",
    "chrome",
    "chrome-extension",
    "chrome-untrusted",
    "devtools",
    "edge",
    "webkit-fake-url",
    "x-webkit-app-launch",
    // ticketd and Tauri.
    "tauri",
    "asset",
    "ipc",
    "attachment-media",
    "ticketd",
    "ticketd-preview",
    // Chrome's denied schemes.
    "afp",
    "disk",
    "disks",
    "hcp",
    "ie.http",
    "ms-help",
    "nntp",
    "res",
    "shell",
    "vnd.ms.radio",
    // File shares that leak a Windows sign-in, and old help and script handlers.
    "smb",
    "cifs",
    "its",
    "ms-its",
    "mk",
    "mhtml",
    "jar",
    // Windows handlers that run commands or open documents with command forms.
    "ms-msdt",
    "ms-search",
    "search",
    "search-ms",
    "ms-officecmd",
    "ms-word",
    "ms-excel",
    "ms-powerpoint",
    "ms-access",
    "ms-visio",
    "ms-project",
    "ms-publisher",
    "ms-spd",
    "ms-infopath",
    "ms-appinstaller",
    "ms-cxh",
    "ms-cxh-full",
    "ms-windows-store",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExternalSchemeClass {
    /// `http` and `https`: not an app link at all.
    Web,
    /// Never handed to another app.
    Blocked,
    /// Another app may open it, once a person agrees.
    Ask,
}

pub(crate) fn classify_external_scheme(scheme: &str) -> ExternalSchemeClass {
    let scheme = scheme.to_ascii_lowercase();
    if matches!(scheme.as_str(), "http" | "https") {
        return ExternalSchemeClass::Web;
    }
    let well_formed = scheme.starts_with(|ch: char| ch.is_ascii_lowercase())
        && scheme
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || "+-.".contains(ch));
    if !well_formed || NEVER_EXTERNAL_SCHEMES.contains(&scheme.as_str()) {
        return ExternalSchemeClass::Blocked;
    }
    ExternalSchemeClass::Ask
}

/// The link to show and, once agreed, open: parsed, an `Ask` scheme, no control
/// characters, and a sensible length. `None` for anything else.
pub(crate) fn external_app_url(url: &tauri::Url) -> Option<tauri::Url> {
    let text = url.as_str();
    if text.len() > MAX_EXTERNAL_URL_LENGTH || text.chars().any(char::is_control) {
        return None;
    }
    (classify_external_scheme(url.scheme()) == ExternalSchemeClass::Ask).then(|| url.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_links_ask() {
        for scheme in [
            "zoommtg",
            "slack",
            "vscode",
            "mailto",
            "tel",
            "sms",
            "spotify",
            "steam",
            "ZoomUS",
            "x-apple.systempreferences",
            "itms-apps",
            "ms-settings",
            "microsoft-edge",
        ] {
            assert_eq!(
                classify_external_scheme(scheme),
                ExternalSchemeClass::Ask,
                "{scheme}"
            );
        }
    }

    #[test]
    fn web_links_are_not_app_links() {
        assert_eq!(classify_external_scheme("http"), ExternalSchemeClass::Web);
        assert_eq!(classify_external_scheme("HTTPS"), ExternalSchemeClass::Web);
    }

    #[test]
    fn dangerous_and_internal_schemes_stay_blocked() {
        for scheme in [
            "file",
            "javascript",
            "data",
            "blob",
            "about",
            "view-source",
            "filesystem",
            "tauri",
            "asset",
            "ipc",
            "attachment-media",
            "ticketd",
            "chrome",
            "vbscript",
            "ms-msdt",
            "search-ms",
            "ms-officecmd",
            "ms-word",
            "MS-EXCEL",
            "ms-powerpoint",
            "smb",
            "shell",
            "ws",
        ] {
            assert_eq!(
                classify_external_scheme(scheme),
                ExternalSchemeClass::Blocked,
                "{scheme}"
            );
        }
        assert_eq!(classify_external_scheme(""), ExternalSchemeClass::Blocked);
        assert_eq!(
            classify_external_scheme("1abc"),
            ExternalSchemeClass::Blocked
        );
    }

    #[test]
    fn only_clean_app_links_are_handed_over() {
        let parse = |text: &str| tauri::Url::parse(text).unwrap();
        assert!(external_app_url(&parse("zoommtg://zoom.us/join?confno=123")).is_some());
        assert!(external_app_url(&parse("mailto:someone@example.com")).is_some());
        assert!(external_app_url(&parse("file:///etc/passwd")).is_none());
        assert!(external_app_url(&parse("https://example.com")).is_none());
        let long = format!("slack://open?x={}", "a".repeat(MAX_EXTERNAL_URL_LENGTH));
        assert!(external_app_url(&parse(&long)).is_none());
    }
}
