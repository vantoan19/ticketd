//! Pure, cross-platform policies for the embedded Browser.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::site_decisions::BrowserSitePermission;

/// Returns whether the embedded Browser child-webview host is supported on this OS.
pub(crate) fn browser_supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

const RESERVED_INTERNAL_HOSTS: &[&str] = &[
    "tauri.localhost",
    "ipc.localhost",
    "attachment-media.localhost",
    "asset.localhost",
];

/// Validates an external or navigated URL for Browser tabs and external handoff.
pub(crate) fn validate_browser_url(raw: &str) -> Result<tauri::Url, UrlValidationError> {
    if raw.trim().is_empty() {
        return Err(UrlValidationError::Empty);
    }
    if raw.contains('\\') || raw.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return Err(UrlValidationError::ControlCharacters);
    }
    let url = tauri::Url::parse(raw).map_err(|_| UrlValidationError::InvalidSyntax)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(UrlValidationError::UnsupportedScheme);
    }
    let Some((_, suffix)) = raw.split_once(':') else {
        return Err(UrlValidationError::InvalidSyntax);
    };
    if !suffix
        .strip_prefix("//")
        .is_some_and(|authority| !authority.starts_with('/'))
    {
        return Err(UrlValidationError::MissingHost);
    }
    let Some(host) = url.host_str() else {
        return Err(UrlValidationError::MissingHost);
    };
    if host.is_empty() {
        return Err(UrlValidationError::MissingHost);
    }
    let lower = host.to_ascii_lowercase();
    if RESERVED_INTERNAL_HOSTS
        .iter()
        .any(|reserved| lower == *reserved || lower.ends_with(&format!(".{reserved}")))
    {
        return Err(UrlValidationError::ReservedInternalHost);
    }
    Ok(url)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UrlValidationError {
    Empty,
    ControlCharacters,
    InvalidSyntax,
    UnsupportedScheme,
    MissingHost,
    ReservedInternalHost,
}

impl fmt::Display for UrlValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "Enter a web address.",
            Self::ControlCharacters => "Web addresses cannot contain spaces or control characters.",
            Self::InvalidSyntax => "That is not a valid web address.",
            Self::UnsupportedScheme => "Only http and https web addresses are supported.",
            Self::MissingHost => "Web addresses must include a host.",
            Self::ReservedInternalHost => "Internal ticketd addresses cannot open in the Browser.",
        })
    }
}

fn is_host_port_prefix(rest: &str) -> bool {
    let port_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let port = &rest[..port_end];
    !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_local_host_input(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    ["localhost", "127.0.0.1", "[::1]"].iter().any(|prefix| {
        lower
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/', '?', '#']))
    })
}

/// Normalizes user-entered address-bar text (e.g. `localhost:3000` or `example.com`)
/// and validates it against the Browser URL rules.
pub(crate) fn normalize_address_input(raw: &str) -> Result<tauri::Url, UrlValidationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(UrlValidationError::Empty);
    }
    if trimmed.contains('\\')
        || trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(UrlValidationError::ControlCharacters);
    }
    if trimmed.contains("://") {
        return validate_browser_url(trimmed);
    }
    if let Some((prefix, rest)) = trimmed.split_once(':')
        && !prefix.is_empty()
        && prefix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        && !is_host_port_prefix(rest)
    {
        return validate_browser_url(trimmed);
    }
    let scheme = if is_local_host_input(trimmed) {
        "http://"
    } else {
        "https://"
    };
    validate_browser_url(&format!("{scheme}{trimmed}"))
}

/// Returns only `scheme://host[:port]` for structured logging (never query strings or userinfo).
pub(crate) fn sanitize_url_for_log(url: &tauri::Url) -> String {
    let scheme = url.scheme();
    let Some(host) = url.host_str() else {
        return format!("{scheme}:");
    };
    match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    }
}

/// Formats a read-only address for sign-in windows without credentials or query tokens.
pub(crate) fn format_readonly_address(url: &tauri::Url) -> String {
    if url.as_str() == "about:blank" {
        return "about:blank".to_owned();
    }
    format!("{}{}", sanitize_url_for_log(url), url.path())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopupRequest<'a> {
    pub url: &'a str,
    pub user_initiated: bool,
    pub has_window_features: bool,
    pub has_opener: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PopupDecision {
    NewTab { url: tauri::Url },
    OpenerSignInWindow { url: tauri::Url },
    BlockedOnce { url: tauri::Url },
    DenyInvalid,
}

pub(crate) fn is_auth_flow_url(url: &tauri::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    let path = url.path();
    (host == "accounts.google.com" && (path.starts_with("/o/oauth2/") || path.starts_with("/gsi/")))
        || path.contains("/oauth/authorize")
        || path.contains("/oauth2/authorize")
}

/// Classifies a new-window / pop-up request according to Browser pop-up policy.
pub(crate) fn classify_popup(request: &PopupRequest<'_>) -> PopupDecision {
    if request.url.eq_ignore_ascii_case("about:blank") {
        if request.user_initiated
            && request.has_opener
            && request.has_window_features
            && let Ok(url) = tauri::Url::parse("about:blank")
        {
            return PopupDecision::OpenerSignInWindow { url };
        }
        return PopupDecision::DenyInvalid;
    }

    let Ok(url) = validate_browser_url(request.url) else {
        return PopupDecision::DenyInvalid;
    };

    if !request.user_initiated {
        return PopupDecision::BlockedOnce { url };
    }

    if request.has_opener && (request.has_window_features || is_auth_flow_url(&url)) {
        return PopupDecision::OpenerSignInWindow { url };
    }

    PopupDecision::NewTab { url }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DownloadDecision {
    Allow {
        destination: PathBuf,
        filename: String,
    },
    DenyInvalidUrl,
    DenyNoDownloadsDir,
}

fn sanitize_download_filename(raw: &str) -> String {
    let segment = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let cleaned: String = segment
        .chars()
        .filter(|ch| !ch.is_control())
        .map(|ch| match ch {
            ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other => other,
        })
        .collect();
    // Windows drops trailing dots and spaces from file names, which would make the
    // saved name differ from the one shown; a leading dot (".env") is kept.
    let trimmed = cleaned.trim_end_matches([' ', '.']).trim_start();
    if matches!(segment, "" | "." | "..") || trimmed.trim_matches('.').is_empty() {
        return "download".to_owned();
    }
    if is_windows_reserved_name(trimmed) {
        return format!("_{trimmed}");
    }
    trimmed.to_owned()
}

/// `CON`, `NUL`, `COM1`… name devices on Windows, with or without an extension.
fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit()
            && upper.as_bytes()[3] != b'0')
}

/// Destinations handed to a download that hasn't finished yet. Two downloads that
/// start together with the same name would otherwise both pick the free name.
static DOWNLOADS_IN_FLIGHT: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<PathBuf>>,
> = std::sync::LazyLock::new(Default::default);

/// Frees a destination picked by `decide_download` once its download ends.
pub(crate) fn release_download_destination(path: &Path) {
    DOWNLOADS_IN_FLIGHT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(path);
}

fn split_filename(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < name.len() => (&name[..idx], &name[idx..]),
        _ => (name, ""),
    }
}

/// Picks a collision-safe destination path inside `downloads_dir` using `exists` to check collisions.
pub(crate) fn unique_download_path_with(
    downloads_dir: &Path,
    suggested_filename: &str,
    exists: impl Fn(&Path) -> bool,
) -> (PathBuf, String) {
    let sanitized = sanitize_download_filename(suggested_filename);
    let (stem, ext) = split_filename(&sanitized);
    for index in 0..10_000usize {
        let candidate_name = if index == 0 {
            sanitized.clone()
        } else {
            format!("{stem} ({index}){ext}")
        };
        let candidate_path = downloads_dir.join(&candidate_name);
        if !exists(&candidate_path) {
            return (candidate_path, candidate_name);
        }
    }
    let fallback_name = format!("{stem}-{}", uuid::Uuid::new_v4()) + ext;
    (downloads_dir.join(&fallback_name), fallback_name)
}

fn is_allowed_download_url(raw: &str) -> bool {
    let Ok(parsed) = tauri::Url::parse(raw) else {
        return false;
    };
    match parsed.scheme() {
        "http" | "https" => validate_browser_url(raw).is_ok(),
        "blob" => raw
            .split_once(':')
            .is_some_and(|(_, inner)| validate_browser_url(inner).is_ok()),
        "data" => true,
        _ => false,
    }
}

/// Decides whether and where a download should be saved.
pub(crate) fn decide_download(
    url: &str,
    suggested_filename: &str,
    downloads_dir: Option<&Path>,
) -> DownloadDecision {
    if !is_allowed_download_url(url) {
        return DownloadDecision::DenyInvalidUrl;
    }
    let Some(dir) = downloads_dir else {
        return DownloadDecision::DenyNoDownloadsDir;
    };
    let (destination, filename) = {
        let mut in_flight = DOWNLOADS_IN_FLIGHT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let picked = unique_download_path_with(dir, suggested_filename, |path| {
            in_flight.contains(path) || path.exists()
        });
        in_flight.insert(picked.0.clone());
        picked
    };
    DownloadDecision::Allow {
        destination,
        filename,
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserPermissionKind {
    Camera,
    Microphone,
    Geolocation,
    Notifications,
    ClipboardRead,
    DisplayCapture,
    Midi,
    Sensors,
    MediaKeySystemAccess,
    LocalFonts,
    WindowManagement,
    PointerLock,
    AutomaticDownloads,
    FileSystemAccess,
    Autoplay,
    Other,
}

impl From<tauri::webview::PermissionKind> for BrowserPermissionKind {
    fn from(kind: tauri::webview::PermissionKind) -> Self {
        match kind {
            tauri::webview::PermissionKind::Microphone => Self::Microphone,
            tauri::webview::PermissionKind::Camera => Self::Camera,
            tauri::webview::PermissionKind::Geolocation => Self::Geolocation,
            tauri::webview::PermissionKind::Notifications => Self::Notifications,
            tauri::webview::PermissionKind::ClipboardRead => Self::ClipboardRead,
            tauri::webview::PermissionKind::DisplayCapture => Self::DisplayCapture,
            tauri::webview::PermissionKind::Midi => Self::Midi,
            tauri::webview::PermissionKind::Sensors => Self::Sensors,
            tauri::webview::PermissionKind::MediaKeySystemAccess => Self::MediaKeySystemAccess,
            tauri::webview::PermissionKind::LocalFonts => Self::LocalFonts,
            tauri::webview::PermissionKind::WindowManagement => Self::WindowManagement,
            tauri::webview::PermissionKind::PointerLock => Self::PointerLock,
            tauri::webview::PermissionKind::AutomaticDownloads => Self::AutomaticDownloads,
            tauri::webview::PermissionKind::FileSystemAccess => Self::FileSystemAccess,
            tauri::webview::PermissionKind::Autoplay => Self::Autoplay,
            tauri::webview::PermissionKind::Other => Self::Other,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PermissionDecision {
    /// Waits for a person's answer, remembered per site.
    Ask(BrowserSitePermission),
    /// Granted without asking: it carries no risk a person could weigh.
    AllowQuietly,
    /// Refused, with an offer to open the page in the system browser.
    DenyWithExternalOffer,
    DenySilently,
}

/// Classifies a Browser permission request.
pub(crate) fn classify_permission(kind: BrowserPermissionKind) -> PermissionDecision {
    match kind {
        BrowserPermissionKind::Camera => PermissionDecision::Ask(BrowserSitePermission::Camera),
        BrowserPermissionKind::Microphone => {
            PermissionDecision::Ask(BrowserSitePermission::Microphone)
        }
        BrowserPermissionKind::Geolocation => {
            PermissionDecision::Ask(BrowserSitePermission::Location)
        }
        BrowserPermissionKind::ClipboardRead => {
            PermissionDecision::Ask(BrowserSitePermission::ClipboardRead)
        }
        BrowserPermissionKind::PointerLock => PermissionDecision::AllowQuietly,
        BrowserPermissionKind::DisplayCapture => PermissionDecision::DenyWithExternalOffer,
        BrowserPermissionKind::Notifications
        | BrowserPermissionKind::Midi
        | BrowserPermissionKind::Sensors
        | BrowserPermissionKind::MediaKeySystemAccess
        | BrowserPermissionKind::LocalFonts
        | BrowserPermissionKind::WindowManagement
        | BrowserPermissionKind::AutomaticDownloads
        | BrowserPermissionKind::FileSystemAccess
        | BrowserPermissionKind::Autoplay
        | BrowserPermissionKind::Other => PermissionDecision::DenySilently,
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DownloadNoticeStatus {
    InProgress,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DownloadNoticeState {
    pub filename: String,
    pub path: PathBuf,
    pub status: DownloadNoticeStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TabNoticeState {
    pub blocked_popup_url: Option<tauri::Url>,
    pub download: Option<DownloadNoticeState>,
    pub permission_offer_url: Option<(BrowserPermissionKind, tauri::Url)>,
}

impl TabNoticeState {
    pub(crate) fn record_blocked_popup(&mut self, url: tauri::Url) {
        self.blocked_popup_url = Some(url);
    }

    pub(crate) fn take_blocked_popup(&mut self) -> Option<tauri::Url> {
        self.blocked_popup_url.take()
    }

    pub(crate) fn record_download(&mut self, notice: DownloadNoticeState) {
        self.download = Some(notice);
    }

    pub(crate) fn record_permission_offer(&mut self, kind: BrowserPermissionKind, url: tauri::Url) {
        self.permission_offer_url = Some((kind, url));
    }

    pub(crate) fn clear_on_navigation(&mut self) {
        self.blocked_popup_url = None;
        self.download = None;
        self.permission_offer_url = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_support_matches_target_os() {
        let expected = cfg!(any(target_os = "macos", target_os = "windows"));
        assert_eq!(browser_supported(), expected);
    }

    #[test]
    fn validate_browser_url_allows_only_http_and_https_and_rejects_internal_schemes() {
        for valid in [
            "https://example.com/docs?tab=1#top",
            "http://localhost:3000/app",
            "http://127.0.0.1:5173/",
        ] {
            let parsed = validate_browser_url(valid);
            assert!(parsed.is_ok(), "expected valid URL for {valid}: {parsed:?}");
        }

        for rejected in [
            "",
            "   ",
            "ticketd://ticket/T-UB767",
            "attachment-media://localhost/ws/att",
            "http://attachment-media.localhost/ws/att",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/",
            "http://ipc.localhost/command",
            "http://asset.localhost/file",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<h1>hi</h1>",
            "tauri://localhost",
            "asset://localhost/path",
            "about:blank",
            "mailto:user@example.com",
            "https:///missing-host",
            "https://example.com/\nnewline",
        ] {
            assert!(
                validate_browser_url(rejected).is_err(),
                "expected rejection for {rejected}"
            );
        }
    }

    #[test]
    fn normalize_address_input_defaults_local_to_http_and_remote_to_https() {
        assert_eq!(
            normalize_address_input("example.com/docs")
                .unwrap()
                .as_str(),
            "https://example.com/docs"
        );
        assert_eq!(
            normalize_address_input("localhost:3000/app")
                .unwrap()
                .as_str(),
            "http://localhost:3000/app"
        );
        assert_eq!(
            normalize_address_input("127.0.0.1:5173").unwrap().as_str(),
            "http://127.0.0.1:5173/"
        );
        assert_eq!(
            normalize_address_input("[::1]:8080").unwrap().as_str(),
            "http://[::1]:8080/"
        );
        assert_eq!(
            normalize_address_input("  https://example.com/a?x=1  ")
                .unwrap()
                .as_str(),
            "https://example.com/a?x=1"
        );

        for rejected in [
            "",
            "hello world",
            "ticketd://ticket/T-1",
            "javascript:alert(1)",
            "file:///etc/hosts",
            "data:text/html,hi",
            "tauri://localhost",
            "attachment-media://localhost/ws/id",
            "asset://localhost/a",
        ] {
            assert!(
                normalize_address_input(rejected).is_err(),
                "expected rejection for {rejected}"
            );
        }
    }

    #[test]
    fn url_sanitizers_strip_credentials_queries_and_fragments() {
        let url = tauri::Url::parse(
            "https://alice:secret@accounts.example.com:8443/oauth/authorize?client_id=123&code=xyz#state",
        )
        .unwrap();
        assert_eq!(
            sanitize_url_for_log(&url),
            "https://accounts.example.com:8443"
        );
        assert_eq!(
            format_readonly_address(&url),
            "https://accounts.example.com:8443/oauth/authorize"
        );
    }

    #[test]
    fn popup_classification_routes_clicked_opener_unsolicited_and_invalid_requests() {
        assert_eq!(
            classify_popup(&PopupRequest {
                url: "https://docs.example.com/guide",
                user_initiated: true,
                has_window_features: false,
                has_opener: false,
            }),
            PopupDecision::NewTab {
                url: tauri::Url::parse("https://docs.example.com/guide").unwrap()
            }
        );

        assert_eq!(
            classify_popup(&PopupRequest {
                url: "https://example.com/plain-window-open",
                user_initiated: true,
                has_window_features: false,
                has_opener: true,
            }),
            PopupDecision::NewTab {
                url: tauri::Url::parse("https://example.com/plain-window-open").unwrap()
            }
        );

        assert_eq!(
            classify_popup(&PopupRequest {
                url: "https://accounts.google.com/o/oauth2/v2/auth?client_id=1",
                user_initiated: true,
                has_window_features: true,
                has_opener: true,
            }),
            PopupDecision::OpenerSignInWindow {
                url: tauri::Url::parse("https://accounts.google.com/o/oauth2/v2/auth?client_id=1")
                    .unwrap()
            }
        );

        assert_eq!(
            classify_popup(&PopupRequest {
                url: "about:blank",
                user_initiated: true,
                has_window_features: true,
                has_opener: true,
            }),
            PopupDecision::OpenerSignInWindow {
                url: tauri::Url::parse("about:blank").unwrap()
            }
        );

        assert_eq!(
            classify_popup(&PopupRequest {
                url: "https://ads.example.com/offer",
                user_initiated: false,
                has_window_features: true,
                has_opener: true,
            }),
            PopupDecision::BlockedOnce {
                url: tauri::Url::parse("https://ads.example.com/offer").unwrap()
            }
        );

        for invalid in [
            "javascript:alert(1)",
            "ticketd://ticket/T-1",
            "file:///etc/passwd",
            "tauri://localhost",
        ] {
            assert_eq!(
                classify_popup(&PopupRequest {
                    url: invalid,
                    user_initiated: true,
                    has_window_features: false,
                    has_opener: false,
                }),
                PopupDecision::DenyInvalid,
                "expected DenyInvalid for {invalid}"
            );
        }
    }

    #[test]
    fn download_names_survive_windows_rules() {
        // Windows drops trailing dots/spaces and reserves device names.
        assert_eq!(sanitize_download_filename("report.pdf. . "), "report.pdf");
        assert_eq!(sanitize_download_filename("notes..."), "notes");
        assert_eq!(sanitize_download_filename(".env"), ".env");
        assert_eq!(sanitize_download_filename("CON"), "_CON");
        assert_eq!(sanitize_download_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_download_filename("com1.log"), "_com1.log");
        assert_eq!(sanitize_download_filename("com10.log"), "com10.log");
        assert_eq!(sanitize_download_filename("console.txt"), "console.txt");
        assert_eq!(sanitize_download_filename(" . "), "download");
    }

    #[test]
    fn two_downloads_starting_together_get_different_names() {
        let temp = tempfile::tempdir().unwrap();
        let url = "https://example.com/same.csv";
        let first = decide_download(url, "same.csv", Some(temp.path()));
        let second = decide_download(url, "same.csv", Some(temp.path()));
        let (
            DownloadDecision::Allow { destination: a, .. },
            DownloadDecision::Allow { destination: b, .. },
        ) = (first, second)
        else {
            panic!("both downloads should be allowed");
        };
        assert_ne!(a, b);
        release_download_destination(&a);
        let third = decide_download(url, "same.csv", Some(temp.path()));
        let DownloadDecision::Allow { destination: c, .. } = third else {
            panic!("download should be allowed");
        };
        assert_eq!(c, a, "a finished download frees its name");
        release_download_destination(&b);
        release_download_destination(&c);
    }

    #[test]
    fn download_policy_generates_collision_safe_names_and_rejects_internal_schemes() {
        let dir = Path::new("/Users/tester/Downloads");
        let existing = std::collections::HashSet::from([
            dir.join("report.csv"),
            dir.join("report (1).csv"),
            dir.join("my.report.csv"),
            dir.join("README"),
            dir.join(".env"),
        ]);
        let (path, name) =
            unique_download_path_with(dir, "report.csv", |candidate| existing.contains(candidate));
        assert_eq!(path, dir.join("report (2).csv"));
        assert_eq!(name, "report (2).csv");

        let (dot_path, dot_name) =
            unique_download_path_with(dir, "my.report.csv", |c| existing.contains(c));
        assert_eq!(dot_path, dir.join("my.report (1).csv"));
        assert_eq!(dot_name, "my.report (1).csv");

        let (no_ext_path, no_ext_name) =
            unique_download_path_with(dir, "README", |c| existing.contains(c));
        assert_eq!(no_ext_path, dir.join("README (1)"));
        assert_eq!(no_ext_name, "README (1)");

        let (dotfile_path, dotfile_name) =
            unique_download_path_with(dir, ".env", |c| existing.contains(c));
        assert_eq!(dotfile_path, dir.join(".env (1)"));
        assert_eq!(dotfile_name, ".env (1)");

        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("report.csv"), b"a,b\n").unwrap();
        assert_eq!(
            decide_download(
                "https://example.com/report.csv",
                "../../etc/report.csv",
                Some(temp.path())
            ),
            DownloadDecision::Allow {
                destination: temp.path().join("report (1).csv"),
                filename: "report (1).csv".to_owned(),
            }
        );
        assert!(matches!(
            decide_download(
                "blob:https://app.example.com/id-1",
                "export.json",
                Some(temp.path())
            ),
            DownloadDecision::Allow { .. }
        ));
        assert_eq!(
            decide_download("file:///etc/passwd", "passwd", Some(temp.path())),
            DownloadDecision::DenyInvalidUrl
        );
        assert_eq!(
            decide_download("ticketd://ticket/T-1", "t.json", Some(temp.path())),
            DownloadDecision::DenyInvalidUrl
        );
        assert_eq!(
            decide_download("https://example.com/report.csv", "report.csv", None),
            DownloadDecision::DenyNoDownloadsDir
        );
    }

    #[test]
    fn permission_policy_asks_allows_quietly_or_denies() {
        assert_eq!(
            classify_permission(BrowserPermissionKind::Camera),
            PermissionDecision::Ask(BrowserSitePermission::Camera)
        );
        assert_eq!(
            classify_permission(BrowserPermissionKind::Microphone),
            PermissionDecision::Ask(BrowserSitePermission::Microphone)
        );
        assert_eq!(
            classify_permission(BrowserPermissionKind::Geolocation),
            PermissionDecision::Ask(BrowserSitePermission::Location)
        );
        assert_eq!(
            classify_permission(BrowserPermissionKind::ClipboardRead),
            PermissionDecision::Ask(BrowserSitePermission::ClipboardRead)
        );
        assert_eq!(
            classify_permission(BrowserPermissionKind::PointerLock),
            PermissionDecision::AllowQuietly
        );
        assert_eq!(
            classify_permission(BrowserPermissionKind::DisplayCapture),
            PermissionDecision::DenyWithExternalOffer
        );
        for silent in [
            BrowserPermissionKind::Notifications,
            BrowserPermissionKind::Midi,
            BrowserPermissionKind::Sensors,
            BrowserPermissionKind::MediaKeySystemAccess,
            BrowserPermissionKind::LocalFonts,
            BrowserPermissionKind::WindowManagement,
            BrowserPermissionKind::AutomaticDownloads,
            BrowserPermissionKind::FileSystemAccess,
            BrowserPermissionKind::Autoplay,
            BrowserPermissionKind::Other,
        ] {
            assert_eq!(
                classify_permission(silent),
                PermissionDecision::DenySilently,
                "expected silent deny for {silent:?}"
            );
        }
    }

    #[test]
    fn tab_notices_replace_in_single_slot_and_clear_on_navigation() {
        let mut notices = TabNoticeState::default();
        let blocked = tauri::Url::parse("https://ads.example.com/1").unwrap();
        let offer = tauri::Url::parse("https://meet.example.com/room").unwrap();

        notices.record_blocked_popup(blocked.clone());
        notices.record_download(DownloadNoticeState {
            filename: "first.csv".into(),
            path: PathBuf::from("/tmp/first.csv"),
            status: DownloadNoticeStatus::Completed,
        });
        notices.record_download(DownloadNoticeState {
            filename: "second.csv".into(),
            path: PathBuf::from("/tmp/second.csv"),
            status: DownloadNoticeStatus::Completed,
        });
        notices.record_permission_offer(BrowserPermissionKind::Camera, offer.clone());

        assert_eq!(
            notices.download.as_ref().map(|d| d.filename.as_str()),
            Some("second.csv")
        );
        assert_eq!(notices.take_blocked_popup(), Some(blocked));
        assert_eq!(notices.take_blocked_popup(), None);

        notices.record_blocked_popup(tauri::Url::parse("https://ads.example.com/2").unwrap());
        notices.clear_on_navigation();
        assert_eq!(notices, TabNoticeState::default());
    }
}
