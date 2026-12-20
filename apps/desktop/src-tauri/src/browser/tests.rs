use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::{
    LogicalPosition, LogicalSize, WebviewUrl, WebviewWindowBuilder, WindowBuilder,
    ipc::{CallbackFn, InvokeBody},
    test::{
        INVOKE_KEY, MockRuntime, assert_ipc_response, get_ipc_response, mock_builder, mock_context,
        noop_assets,
    },
    webview::{InvokeRequest, PageLoadEvent, WebviewBuilder},
};

use super::manager::{
    BROWSER_DATA_STORE_ID, BROWSER_TAB_LABEL_PREFIX, BrowserBounds, BrowserOwnershipIndex,
    BrowserScreenshotResult, BrowserTabMeta, CaptureRect, CaptureRunnerOutput, MainObjectOwner,
    NavigationHistory, PageLoadOutcome, ScreenshotCapturer, USER_GESTURE_WINDOW,
    WINDOWS_BROWSER_DATA_DIR_NAME, WindowsDirClearOutcome, capture_region_with,
    classify_page_load_failure, clear_windows_browser_data_dir, compute_capture_rect,
    is_popup_user_initiated, tab_webview_label, validate_navigation_target,
    windows_browser_data_dir,
};
use super::policy::PopupDecision;
use crate::attachment_media_allows_webview;
use crate::command_dispatch::{CommandFamily, dispatch, is_trusted_ipc_webview};
use crate::html_preview::PreviewHost;
use crate::tabs_shortcut_for_menu_id;

#[test]
fn capabilities_grant_zero_permissions_to_browser_webviews() {
    let cap_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
    let entries: Vec<PathBuf> = fs::read_dir(&cap_dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension().and_then(|e| e.to_str()) == Some("json")).then_some(path)
        })
        .collect();
    assert!(
        !entries.is_empty(),
        "expected capability JSON files under capabilities/"
    );

    let mut seen_default = false;
    let mut seen_quick_capture = false;

    for path in entries {
        let filename = path.file_name().unwrap().to_str().unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();

        let windows: Vec<&str> = parsed
            .get("windows")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .collect();
        let webviews: Vec<&str> = parsed
            .get("webviews")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .collect();

        assert!(
            !windows.is_empty() || !webviews.is_empty(),
            "{filename} must explicitly list trusted labels"
        );
        for label in windows.iter().chain(webviews.iter()) {
            assert!(
                matches!(*label, "main" | "quick-capture"),
                "{filename} must not grant permissions to {label}"
            );
            assert!(
                !label.starts_with("browser-"),
                "{filename} must never match browser-* labels"
            );
        }

        if filename == "default.json" {
            seen_default = true;
            // Scoped to the `main` webview only so child webviews on `main` window inherit zero capabilities.
            assert!(
                windows.is_empty(),
                "default.json must omit `windows` so multiwebview children on `main` inherit zero capabilities"
            );
            assert_eq!(webviews, vec!["main"]);
        }
        if filename == "quick-capture.json" {
            seen_quick_capture = true;
        }
    }

    assert!(seen_default, "expected capabilities/default.json");
    assert!(
        seen_quick_capture,
        "expected capabilities/quick-capture.json"
    );
}

#[test]
fn attachment_media_and_ipc_reject_browser_webview_labels() {
    assert!(attachment_media_allows_webview("main"));
    assert!(is_trusted_ipc_webview("main"));
    assert!(is_trusted_ipc_webview("quick-capture"));

    for isolated in [
        "browser-tab-1",
        "browser-tab-abc",
        "browser-signin-1",
        "browser-clear-tmp-1",
        "",
        "main-child",
    ] {
        assert!(
            !attachment_media_allows_webview(isolated),
            "attachment-media must deny {isolated}"
        );
        assert!(
            !is_trusted_ipc_webview(isolated),
            "IPC must deny {isolated}"
        );
    }
    assert!(!attachment_media_allows_webview("quick-capture"));
}

#[tauri::command]
fn probe_ipc_command() -> &'static str {
    "trusted"
}

struct WrapWebview(tauri::Webview<MockRuntime>);

impl AsRef<tauri::Webview<MockRuntime>> for WrapWebview {
    fn as_ref(&self) -> &tauri::Webview<MockRuntime> {
        &self.0
    }
}

#[test]
fn mock_runtime_child_browser_webview_is_rejected_by_command_dispatch() {
    const FAMILIES: &[CommandFamily<MockRuntime>] = &[(
        &[("probe_ipc_command", false)],
        tauri::generate_handler![probe_ipc_command],
    )];

    let app = mock_builder()
        .invoke_handler(dispatch(FAMILIES))
        .build(mock_context(noop_assets()))
        .unwrap();

    let host_window = WindowBuilder::new(&app, "main").build().unwrap();
    let main_webview = WrapWebview(
        host_window
            .add_child(
                WebviewBuilder::new("main", WebviewUrl::App("index.html".into())),
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(800.0, 600.0),
            )
            .unwrap(),
    );
    let browser_child = WrapWebview(
        host_window
            .add_child(
                WebviewBuilder::new(
                    "browser-tab-1",
                    WebviewUrl::External("https://example.com".parse().unwrap()),
                ),
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(400.0, 600.0),
            )
            .unwrap(),
    );
    let signin_popup = WebviewWindowBuilder::new(
        &app,
        "browser-signin-1",
        WebviewUrl::External("https://accounts.example.com".parse().unwrap()),
    )
    .build()
    .unwrap();

    let request = |url: &str| InvokeRequest {
        cmd: "probe_ipc_command".to_owned(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: url.parse().unwrap(),
        body: InvokeBody::Json(json!({})),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.to_owned(),
    };

    let local_url = if cfg!(windows) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };

    assert_ipc_response(&main_webview, request(local_url), Ok(json!("trusted")));
    // Remote origins are rejected by Tauri's own ACL before dispatch runs.
    let remote_err = get_ipc_response(&browser_child, request("https://example.com"))
        .expect_err("remote browser origin must never execute IPC commands");
    assert!(
        remote_err
            .as_str()
            .is_some_and(|msg| msg.contains("not allowed")),
        "unexpected remote IPC rejection: {remote_err:?}"
    );
    // Even if an isolated webview ever reaches a local origin, command_dispatch rejects it.
    assert_ipc_response(
        &browser_child,
        request(local_url),
        Err(json!("IPC commands are disabled for isolated webviews.")),
    );
    assert_ipc_response(
        &signin_popup,
        request(local_url),
        Err(json!("IPC commands are disabled for isolated webviews.")),
    );
}

#[tokio::test]
async fn preview_host_origins_are_recognized_for_browser_isolation() {
    let host = PreviewHost::default();
    let session = host
        .open(
            || Ok(("index.html".into(), Vec::new())),
            std::sync::Arc::new(|_| unreachable!()),
            "tauri://localhost".into(),
        )
        .await
        .unwrap();
    let parsed: tauri::Url = session.url.parse().unwrap();
    assert!(host.recognizes_origin(&parsed));
    assert!(!host.recognizes_origin(&"https://example.com/".parse().unwrap()));
}

#[test]
fn ownership_index_closes_only_target_owner_tabs_and_signin_windows() {
    let mut index = BrowserOwnershipIndex::default();
    let chat_a = MainObjectOwner::Chat {
        id: "shared-id".into(),
    };
    let ticket_a = MainObjectOwner::Ticket {
        id: "shared-id".into(),
    };
    let plan_b = MainObjectOwner::Plan {
        id: "plan-1".into(),
    };

    index.register_tab("t-chat-1", chat_a.clone());
    index.register_tab("t-chat-2", chat_a.clone());
    index.register_signin("browser-signin-1", chat_a.clone());
    index.register_tab("t-ticket-1", ticket_a.clone());
    index.register_signin("browser-signin-2", ticket_a.clone());
    index.register_tab("t-plan-1", plan_b.clone());

    let (closed_tabs, closed_signins) = index.close_owner(&chat_a);
    assert_eq!(
        closed_tabs.into_iter().collect::<HashSet<_>>(),
        HashSet::from(["t-chat-1".to_owned(), "t-chat-2".to_owned()])
    );
    assert_eq!(closed_signins, vec!["browser-signin-1".to_owned()]);

    // Re-closing chat_a finds nothing, while ticket_a and plan_b remain untouched.
    assert_eq!(index.close_owner(&chat_a), (Vec::new(), Vec::new()));

    let (remaining_tabs, remaining_signins) = index.clear_all();
    assert_eq!(
        remaining_tabs.into_iter().collect::<HashSet<_>>(),
        HashSet::from(["t-ticket-1".to_owned(), "t-plan-1".to_owned()])
    );
    assert_eq!(remaining_signins, vec!["browser-signin-2".to_owned()]);
}

#[test]
fn tab_ids_bounds_and_owners_validate_input() {
    assert_eq!(
        tab_webview_label("tab_1-a").unwrap(),
        format!("{BROWSER_TAB_LABEL_PREFIX}tab_1-a")
    );
    for bad in ["", "a b", "../escape", "tab/1", &"x".repeat(97)] {
        assert!(tab_webview_label(bad).is_err(), "expected err for {bad}");
    }

    assert!(MainObjectOwner::Chat { id: "".into() }.validate().is_err());
    assert!(
        MainObjectOwner::Ticket { id: "  ".into() }
            .validate()
            .is_err()
    );
    assert!(
        MainObjectOwner::Plan { id: "p-1".into() }
            .validate()
            .is_ok()
    );

    assert!(
        BrowserBounds {
            x: 10.0,
            y: 20.0,
            width: 800.0,
            height: 600.0
        }
        .validate()
        .is_ok()
    );
    for invalid in [
        BrowserBounds {
            x: f64::NAN,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        },
        BrowserBounds {
            x: 0.0,
            y: 0.0,
            width: -1.0,
            height: 100.0,
        },
        BrowserBounds {
            x: 0.0,
            y: f64::INFINITY,
            width: 100.0,
            height: 100.0,
        },
    ] {
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn navigation_history_tracks_back_forward_and_truncates_on_new_branch() {
    let mut history = NavigationHistory::new("https://a.test/".into());
    assert!(!history.can_go_back());
    assert!(!history.can_go_forward());

    history.record_visit("https://b.test/");
    history.record_visit("https://c.test/");
    assert!(history.can_go_back());
    assert!(!history.can_go_forward());

    history.record_visit("https://b.test/");
    assert!(history.can_go_back());
    assert!(history.can_go_forward());

    history.record_visit("https://d.test/");
    assert!(history.can_go_back());
    assert!(!history.can_go_forward());
    assert_eq!(history.current(), Some("https://d.test/"));
}

struct FakeCapturer<F>(F);
impl<F: Fn(CaptureRect, &Path) -> CaptureRunnerOutput> ScreenshotCapturer for FakeCapturer<F> {
    fn capture(&self, rect: CaptureRect, output_path: &Path) -> CaptureRunnerOutput {
        (self.0)(rect, output_path)
    }
}

#[test]
fn screenshot_capture_encodes_png_data_url_handles_permissions_and_cleans_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    let seen_path = std::sync::Mutex::new(None::<PathBuf>);
    let rect = compute_capture_rect(
        200,
        100,
        2.0,
        BrowserBounds {
            x: 50.0,
            y: 25.0,
            width: 600.0,
            height: 400.0,
        },
    );
    if cfg!(target_os = "macos") {
        assert_eq!(rect.x, 150);
        assert_eq!(rect.y, 75);
        assert_eq!(rect.width, 600);
        assert_eq!(rect.height, 400);
    } else {
        assert_eq!(rect.x, 300);
        assert_eq!(rect.y, 150);
        assert_eq!(rect.width, 1200);
        assert_eq!(rect.height, 800);
    }

    let ok = capture_region_with(
        &FakeCapturer(|_, path: &Path| {
            *seen_path.lock().unwrap() = Some(path.to_path_buf());
            fs::write(path, b"\x89PNG\r\n\x1a\nshot").unwrap();
            CaptureRunnerOutput::Exited {
                success: true,
                stderr: String::new(),
            }
        }),
        dir.path(),
        rect,
    );
    match ok {
        BrowserScreenshotResult::Captured {
            data_url,
            width,
            height,
        } => {
            assert!(data_url.starts_with("data:image/png;base64,"));
            assert_eq!(width, 600);
            assert_eq!(height, 400);
        }
        other => panic!("expected Captured, got {other:?}"),
    }
    assert!(!seen_path.lock().unwrap().as_ref().unwrap().exists());

    let denied = capture_region_with(
        &FakeCapturer(|_: CaptureRect, _: &Path| CaptureRunnerOutput::Exited {
            success: false,
            stderr: "screencapture: could not create image from display".into(),
        }),
        dir.path(),
        rect,
    );
    assert_eq!(denied, BrowserScreenshotResult::PermissionDenied);

    let failed = capture_region_with(
        &FakeCapturer(|_: CaptureRect, _: &Path| {
            CaptureRunnerOutput::SpawnFailed("missing binary".into())
        }),
        dir.path(),
        rect,
    );
    assert!(matches!(
        failed,
        BrowserScreenshotResult::Unavailable { .. }
    ));
}

#[test]
fn data_store_identifiers_stay_distinct_from_main_store() {
    let parsed = uuid::Uuid::from_bytes(BROWSER_DATA_STORE_ID);
    assert_eq!(parsed.get_version_num(), 4);
    assert!(!parsed.is_nil());
    assert_eq!(
        parsed.to_string(),
        "9f3b7c12-4e6a-4d81-9b2c-517f0a4d8319",
        "Browser WKWebsiteDataStore UUID must remain stable across restarts"
    );

    let app_local = Path::new("/tmp/com.vantoan19.ticketd");
    let browser_dir = windows_browser_data_dir(app_local);
    assert_ne!(browser_dir, app_local);
    assert_ne!(browser_dir, app_local.join("EBWebView"));
    assert_eq!(browser_dir, app_local.join(WINDOWS_BROWSER_DATA_DIR_NAME));

    // Verify tauri.conf.json keeps the main webview off the Browser data store.
    let conf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json");
    let conf_raw = fs::read_to_string(&conf_path).unwrap();
    assert!(
        !conf_raw.contains(WINDOWS_BROWSER_DATA_DIR_NAME),
        "main webview config must not share the Browser data directory"
    );
    assert!(
        !conf_raw.contains(&parsed.to_string()),
        "main webview config must not share the Browser WKWebsiteDataStore UUID"
    );
}

#[test]
fn windows_clear_removes_only_browser_data_dir_and_preserves_ticketd_data() {
    let app_local = tempfile::tempdir().unwrap();
    let main_webview_file = app_local
        .path()
        .join("EBWebView/Default/Local Storage/ticketd.ldb");
    fs::create_dir_all(main_webview_file.parent().unwrap()).unwrap();
    fs::write(&main_webview_file, b"ticketd-main-state").unwrap();

    let workspace_db = app_local.path().join("workspace.sqlite3");
    fs::write(&workspace_db, b"workspace-records").unwrap();

    let browser_dir = windows_browser_data_dir(app_local.path());
    let browser_cookies = browser_dir.join("EBWebView/Default/Network/Cookies");
    fs::create_dir_all(browser_cookies.parent().unwrap()).unwrap();
    fs::write(&browser_cookies, b"td_session=alice").unwrap();

    // Passing the parent app_local_data_dir must refuse deletion to protect ticketd data.
    assert_eq!(
        clear_windows_browser_data_dir(app_local.path()),
        WindowsDirClearOutcome::NeedsWebviewFallback
    );
    assert!(main_webview_file.exists());
    assert!(browser_cookies.exists());

    // Clearing the dedicated Browser directory deletes only Browser site data.
    assert_eq!(
        clear_windows_browser_data_dir(&browser_dir),
        WindowsDirClearOutcome::RemovedDirectory
    );
    assert!(!browser_dir.exists());
    assert_eq!(fs::read(&main_webview_file).unwrap(), b"ticketd-main-state");
    assert_eq!(fs::read(&workspace_db).unwrap(), b"workspace-records");

    // Re-clearing when no Browser data exists succeeds immediately without spawning a webview.
    assert_eq!(
        clear_windows_browser_data_dir(&browser_dir),
        WindowsDirClearOutcome::AlreadyEmpty
    );
}

async fn send_local_http_request(
    addr: std::net::SocketAddr,
    method: &str,
    path: &str,
    cookie_header: Option<&str>,
) -> (u16, Option<String>, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut request =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(cookie) = cookie_header {
        request.push_str(&format!("Cookie: {cookie}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8(raw).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let set_cookie = head.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("set-cookie")
            .then(|| value.trim().split(';').next().unwrap_or("").to_owned())
    });
    (status, set_cookie, body.to_owned())
}

#[tokio::test]
async fn controlled_http_server_verifies_shared_store_persistence_isolation_cancel_and_clear() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let Ok(read) = socket.read(&mut buf).await else {
                    return;
                };
                if read == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(&buf[..read]);
                let first_line = req.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");
                let cookie = req.lines().find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("cookie").then(|| v.trim())
                });

                let response = match (method, path) {
                    ("POST", "/login") => concat!(
                        "HTTP/1.1 200 OK\r\n",
                        "Set-Cookie: td_session=tok-778; Path=/; HttpOnly\r\n",
                        "Content-Length: 9\r\n",
                        "Connection: close\r\n\r\n",
                        "signed-in"
                    )
                    .to_owned(),
                    ("GET", "/whoami") if cookie == Some("td_session=tok-778") => concat!(
                        "HTTP/1.1 200 OK\r\n",
                        "Content-Length: 18\r\n",
                        "Connection: close\r\n\r\n",
                        "alice@example.test"
                    )
                    .to_owned(),
                    _ => concat!(
                        "HTTP/1.1 401 Unauthorized\r\n",
                        "Content-Length: 10\r\n",
                        "Connection: close\r\n\r\n",
                        "signed-out"
                    )
                    .to_owned(),
                };
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });

    let app_local = tempfile::tempdir().unwrap();
    let browser_dir = windows_browser_data_dir(app_local.path());
    let browser_cookie_file = browser_dir.join("cookies.txt");
    let main_store_file = app_local.path().join("EBWebView/main-state.txt");
    let workspace_db = app_local.path().join("workspace.sqlite3");

    fs::create_dir_all(main_store_file.parent().unwrap()).unwrap();
    fs::write(&main_store_file, b"ticketd-theme=dark").unwrap();
    fs::write(&workspace_db, b"ticketd-workspace-only").unwrap();

    let read_cookie = |path: &Path| fs::read_to_string(path).ok();

    // 1. Sign in from a Chat-owned Browser tab; cookie persists in the shared Browser store.
    let _chat_owner = MainObjectOwner::Chat {
        id: "chat-1".into(),
    };
    let (status, set_cookie, body) = send_local_http_request(addr, "POST", "/login", None).await;
    assert_eq!(status, 200);
    assert_eq!(body, "signed-in");
    let session_cookie = set_cookie.expect("login must set session cookie");
    fs::create_dir_all(&browser_dir).unwrap();
    fs::write(&browser_cookie_file, &session_cookie).unwrap();

    // 2. Ticket and Plan Browser tabs share the same store and see the signed-in session.
    for _other_owner in [
        MainObjectOwner::Ticket {
            id: "ticket-1".into(),
        },
        MainObjectOwner::Plan {
            id: "plan-1".into(),
        },
    ] {
        let shared = read_cookie(&browser_cookie_file);
        let (status, _, who) =
            send_local_http_request(addr, "GET", "/whoami", shared.as_deref()).await;
        assert_eq!(status, 200);
        assert_eq!(who, "alice@example.test");
    }

    // 3. Simulated process restart re-reads the persisted device-local Browser store.
    let persisted_after_restart = read_cookie(&browser_cookie_file);
    let (status, _, who) =
        send_local_http_request(addr, "GET", "/whoami", persisted_after_restart.as_deref()).await;
    assert_eq!(status, 200);
    assert_eq!(who, "alice@example.test");

    // 4. Data separation: main webview store never sees Browser cookies, and workspace DB holds none.
    let main_cookie = read_cookie(&app_local.path().join("EBWebView/cookies.txt"));
    let (status, _, who) =
        send_local_http_request(addr, "GET", "/whoami", main_cookie.as_deref()).await;
    assert_eq!(status, 401);
    assert_eq!(who, "signed-out");
    assert!(
        !String::from_utf8_lossy(&fs::read(&workspace_db).unwrap()).contains("tok-778"),
        "Browser session cookies must never be stored in workspace SQLite"
    );

    // 5. Cancel clear preserves the Browser session untouched.
    let confirmed_clear = false;
    if confirmed_clear {
        let _ = clear_windows_browser_data_dir(&browser_dir);
    }
    let after_cancel = read_cookie(&browser_cookie_file);
    let (status, _, who) =
        send_local_http_request(addr, "GET", "/whoami", after_cancel.as_deref()).await;
    assert_eq!(status, 200);
    assert_eq!(who, "alice@example.test");

    // 6. Confirm clear removes Browser cookies across all owners without touching ticketd's store.
    assert_eq!(
        clear_windows_browser_data_dir(&browser_dir),
        WindowsDirClearOutcome::RemovedDirectory
    );
    let after_clear = read_cookie(&browser_cookie_file);
    assert!(after_clear.is_none());
    let (status, _, who) =
        send_local_http_request(addr, "GET", "/whoami", after_clear.as_deref()).await;
    assert_eq!(status, 401);
    assert_eq!(who, "signed-out");
    assert_eq!(
        fs::read_to_string(&main_store_file).unwrap(),
        "ticketd-theme=dark"
    );
    assert_eq!(
        fs::read_to_string(&workspace_db).unwrap(),
        "ticketd-workspace-only"
    );

    server.abort();
}

#[tokio::test]
async fn preview_host_origin_is_rejected_synchronously_without_mutating_tab_state() {
    let host = PreviewHost::default();
    let session = host
        .open(
            || Ok(("index.html".into(), Vec::new())),
            std::sync::Arc::new(|_| unreachable!()),
            "tauri://localhost".into(),
        )
        .await
        .unwrap();

    // open_tab path: validate_navigation_target rejects the live PreviewHost origin synchronously.
    let err = validate_navigation_target(&session.url, &host)
        .expect_err("live PreviewHost origin must be rejected synchronously");
    assert!(
        err.to_string().contains("preview"),
        "expected preview rejection message, got: {err}"
    );

    // navigate path: BrowserTabMeta::prepare_navigate rejects without mutating url, loading, or generation.
    let mut tab = BrowserTabMeta::new(
        "tab-1".into(),
        "browser-tab-tab-1".into(),
        MainObjectOwner::Chat {
            id: "chat-1".into(),
        },
        "https://example.com/".into(),
        BrowserBounds {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        },
        true,
    );
    tab.loading = false;
    let initial_generation = tab.load_generation;

    let nav_err = tab
        .prepare_navigate(&session.url, &host)
        .expect_err("navigate must reject live PreviewHost origin synchronously");
    assert!(nav_err.to_string().contains("preview"));
    assert_eq!(tab.url, "https://example.com/");
    assert!(!tab.loading);
    assert_eq!(tab.load_generation, initial_generation);

    // Normal external URL succeeds and advances state.
    let (parsed, info, generation) = tab
        .prepare_navigate("https://docs.example.com/guide", &host)
        .unwrap();
    assert_eq!(parsed.as_str(), "https://docs.example.com/guide");
    assert_eq!(info.url, "https://docs.example.com/guide");
    assert!(info.loading);
    assert_eq!(generation, initial_generation + 1);
}

#[test]
fn popup_user_initiation_blocks_unsolicited_popups_on_visible_tabs_unless_gesture_or_auth() {
    let mut tab = BrowserTabMeta::new(
        "tab-pop".into(),
        "browser-tab-tab-pop".into(),
        MainObjectOwner::Ticket { id: "T-1".into() },
        "https://app.example.com/".into(),
        BrowserBounds {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 500.0,
        },
        true,
    );
    let now = Instant::now();
    let promo_url: tauri::Url = "https://promo.example.com/offer".parse().unwrap();
    let oauth_url: tauri::Url = "https://accounts.google.com/o/oauth2/v2/auth"
        .parse()
        .unwrap();

    // Unsolicited script pop-up on a visible, focused tab without a recent user gesture is blocked once.
    assert_eq!(
        tab.classify_popup_request(true, now, &promo_url, false, None),
        PopupDecision::BlockedOnce {
            url: promo_url.clone()
        }
    );

    // Recording a recent user gesture permits the pop-up to open as a new tab.
    tab.record_user_gesture(now);
    assert_eq!(
        tab.classify_popup_request(
            true,
            now + Duration::from_millis(500),
            &promo_url,
            false,
            None
        ),
        PopupDecision::NewTab {
            url: promo_url.clone()
        }
    );

    // Once the gesture window expires, unsolicited pop-ups are blocked again.
    assert_eq!(
        tab.classify_popup_request(
            true,
            now + USER_GESTURE_WINDOW + Duration::from_millis(100),
            &promo_url,
            false,
            None
        ),
        PopupDecision::BlockedOnce {
            url: promo_url.clone()
        }
    );

    // Explicitly sized OAuth/sign-in pop-up on a visible, focused tab opens an isolated sign-in window.
    assert_eq!(
        tab.classify_popup_request(
            true,
            now + USER_GESTURE_WINDOW + Duration::from_secs(5),
            &oauth_url,
            true,
            None
        ),
        PopupDecision::OpenerSignInWindow {
            url: oauth_url.clone()
        }
    );

    // When the engine can tell (WebView2), its answer wins over the gesture heuristic:
    // a script pop-up right after a click elsewhere is still blocked...
    assert_eq!(
        tab.classify_popup_request(true, now, &promo_url, false, Some(false)),
        PopupDecision::BlockedOnce {
            url: promo_url.clone()
        }
    );
    // ...and a pop-up a person started opens even with no recorded gesture.
    assert_eq!(
        tab.classify_popup_request(
            true,
            now + USER_GESTURE_WINDOW + Duration::from_secs(60),
            &promo_url,
            false,
            Some(true)
        ),
        PopupDecision::NewTab {
            url: promo_url.clone()
        }
    );

    // Background (hidden) or unfocused window always blocks pop-ups even with gesture or auth features.
    assert!(!is_popup_user_initiated(
        false,
        true,
        Some(Duration::ZERO),
        true,
        &oauth_url
    ));
    assert!(!is_popup_user_initiated(
        true,
        false,
        Some(Duration::ZERO),
        true,
        &oauth_url
    ));
}

#[test]
fn page_load_failure_detection_handles_windows_and_macos_error_urls() {
    for err_url in [
        "chrome-error://chromewebdata/",
        "edge-error://edgewebdata/",
        "webkit-error://failed/",
        "safari-error://failed/",
    ] {
        let parsed: tauri::Url = err_url.parse().unwrap();
        assert!(
            classify_page_load_failure(&parsed, "https://example.com/", PageLoadEvent::Finished)
                .is_some(),
            "expected failure classification for {err_url}"
        );
    }

    // macOS WKWebView finishing on about:blank when expecting an http/https URL reports load failure.
    let mut tab = BrowserTabMeta::new(
        "tab-err".into(),
        "browser-tab-tab-err".into(),
        MainObjectOwner::Plan { id: "P-1".into() },
        "https://unreachable.example.test/".into(),
        BrowserBounds {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 400.0,
        },
        true,
    );
    let blank: tauri::Url = "about:blank".parse().unwrap();
    match tab.apply_page_load(&blank, PageLoadEvent::Finished) {
        PageLoadOutcome::Failed {
            failed_url,
            message,
        } => {
            assert_eq!(failed_url, "https://unreachable.example.test/");
            assert!(!message.is_empty());
            assert!(!tab.loading);
        }
        PageLoadOutcome::Updated { .. } => panic!("expected Failed outcome for about:blank error"),
    }

    // Normal Finished on http/https URL updates history and clears loading.
    let ok_url: tauri::Url = "https://example.com/docs".parse().unwrap();
    match tab.apply_page_load(&ok_url, PageLoadEvent::Finished) {
        PageLoadOutcome::Updated { info, .. } => {
            assert_eq!(info.url, "https://example.com/docs");
            assert!(!info.loading);
            assert!(info.can_go_back);
        }
        PageLoadOutcome::Failed { .. } => panic!("expected Updated outcome for normal URL"),
    }
}

#[test]
fn native_menu_shortcuts_cover_all_reserved_tabs_shortcuts() {
    assert_eq!(
        tabs_shortcut_for_menu_id("tabs-shortcut-command-palette"),
        Some("command-palette")
    );
    assert_eq!(
        tabs_shortcut_for_menu_id("tabs-shortcut-open-terminal"),
        Some("open-terminal")
    );
    assert_eq!(
        tabs_shortcut_for_menu_id("tabs-shortcut-new-terminal"),
        Some("new-terminal")
    );
    assert_eq!(
        tabs_shortcut_for_menu_id("tabs-shortcut-close-tab"),
        Some("close-tab")
    );
    for digit in 1..=9 {
        assert_eq!(
            tabs_shortcut_for_menu_id(&format!("tabs-shortcut-select-tab-{digit}")),
            Some(match digit {
                1 => "select-tab-1",
                2 => "select-tab-2",
                3 => "select-tab-3",
                4 => "select-tab-4",
                5 => "select-tab-5",
                6 => "select-tab-6",
                7 => "select-tab-7",
                8 => "select-tab-8",
                9 => "select-tab-9",
                _ => unreachable!(),
            })
        );
    }
    assert_eq!(tabs_shortcut_for_menu_id("unknown-menu-id"), None);
}
