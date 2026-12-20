//! Which pages a trusted window may show.
//!
//! IPC is trusted by webview label (`command_dispatch::is_trusted_ipc_webview`), so a trusted
//! window that ever showed an outside page would hand that page every command. Trusted windows
//! therefore only navigate to ticketd's own pages. On Windows, where only main-frame navigations
//! are reported, a refused web link goes to the system browser; elsewhere it is only refused.

use tauri::{Manager, Runtime, Url, Webview};
use tauri_plugin_opener::OpenerExt;

/// What to do with a navigation in a trusted window.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NavigationDecision {
    Allow,
    /// Refuse it (on Windows, an ordinary web link then opens in the system browser).
    Refuse,
}

/// Pure decision. `dev_url` is the configured dev server in debug builds, `None` otherwise;
/// `preview_origin` says whether the URL is one of the HTML preview servers.
pub(crate) fn decide(
    url: &Url,
    dev_url: Option<&Url>,
    preview_origin: bool,
    windows: bool,
) -> NavigationDecision {
    use NavigationDecision::{Allow, Refuse};
    if url.scheme() == "attachment-media" || url.host_str() == Some("attachment-media.localhost") {
        return Refuse;
    }
    if preview_origin {
        // WebView2 reports main-frame navigations only, so a preview origin there is a page
        // leaving the app. Elsewhere the callback also sees the preview iframes' own loads.
        return if windows { Refuse } else { Allow };
    }
    if url.as_str() == "about:blank" {
        return Allow;
    }
    if is_app_origin(url) {
        return Allow;
    }
    if dev_url.is_some_and(|dev| same_origin(url, dev)) {
        return Allow;
    }
    Refuse
}

fn is_app_origin(url: &Url) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("tauri.localhost") && url.port().is_none(),
        _ => false,
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// The `on_navigation` hook for every webview. Only trusted labels are restricted; Browser tab
/// and sign-in webviews have their own policy in `browser::manager`.
pub(crate) fn on_navigation<R: Runtime>(webview: &Webview<R>, url: &Url) -> bool {
    let app = webview.app_handle();
    let preview_origin = {
        app.try_state::<crate::html_preview::PreviewHost>()
            .is_some_and(|host| host.recognizes_origin(url))
    };
    if !crate::command_dispatch::is_trusted_ipc_webview(webview.label()) {
        // Attachment media is never a document; a preview origin is never a Windows main frame.
        return !(url.scheme() == "attachment-media"
            || url.host_str() == Some("attachment-media.localhost")
            || (cfg!(target_os = "windows") && preview_origin));
    }
    let dev_url = if tauri::is_dev() {
        app.config().build.dev_url.as_ref()
    } else {
        None
    };
    match decide(url, dev_url, preview_origin, cfg!(target_os = "windows")) {
        NavigationDecision::Allow => true,
        NavigationDecision::Refuse => {
            // Only WebView2 reports main-frame navigations alone. Elsewhere this callback also
            // sees iframe loads, including HTML previews of untrusted attachments, which must
            // not be able to open the system browser without a click.
            if cfg!(target_os = "windows")
                && matches!(url.scheme(), "http" | "https")
                && crate::browser::policy::validate_browser_url(url.as_str()).is_ok()
            {
                let _ = app.opener().open_url(url.as_str(), None::<&str>);
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{NavigationDecision::*, decide};
    use tauri::Url;

    fn url(raw: &str) -> Url {
        Url::parse(raw).expect("test url")
    }

    #[test]
    fn allows_the_apps_own_origins() {
        for raw in [
            "tauri://localhost/index.html",
            "http://tauri.localhost/",
            "https://tauri.localhost/index.html?url=x",
            "about:blank",
        ] {
            assert_eq!(decide(&url(raw), None, false, false), Allow, "{raw}");
        }
    }

    #[test]
    fn dev_origin_only_when_configured() {
        let dev = url("http://localhost:1421");
        assert_eq!(
            decide(&url("http://localhost:1421/x"), Some(&dev), false, false),
            Allow
        );
        assert_eq!(
            decide(&url("http://localhost:1421/x"), None, false, false),
            Refuse
        );
        assert_eq!(
            decide(&url("http://localhost:1422/x"), Some(&dev), false, false),
            Refuse
        );
    }

    #[test]
    fn preview_origins_are_iframes_except_on_windows() {
        let preview = url("http://127.0.0.1:5555/p");
        assert_eq!(decide(&preview, None, true, false), Allow);
        assert_eq!(decide(&preview, None, true, true), Refuse);
        assert_eq!(decide(&preview, None, false, false), Refuse);
    }

    #[test]
    fn refuses_everything_else() {
        for raw in [
            "https://example.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "http://tauri.localhost.evil.com/",
            "https://tauri.localhost:8443/",
            "tauri://localhost.evil.com/",
            "attachment-media://x/y",
            "http://attachment-media.localhost/x",
        ] {
            assert_eq!(decide(&url(raw), None, false, false), Refuse, "{raw}");
        }
    }
}
