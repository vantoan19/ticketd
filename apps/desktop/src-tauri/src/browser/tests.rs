use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::json;
use tauri::{
    LogicalPosition, LogicalSize, WebviewUrl, WebviewWindowBuilder, WindowBuilder,
    ipc::{CallbackFn, InvokeBody},
    test::{
        INVOKE_KEY, MockRuntime, assert_ipc_response, get_ipc_response, mock_builder, mock_context,
        noop_assets,
    },
    webview::{InvokeRequest, WebviewBuilder},
};

use super::manager::{
    BROWSER_DATA_STORE_ID, BROWSER_TAB_LABEL_PREFIX, BrowserBounds, BrowserOwnershipIndex,
    BrowserScreenshotResult, CaptureRect, CaptureRunnerOutput, MainObjectOwner, NavigationHistory,
    ScreenshotCapturer, WINDOWS_BROWSER_DATA_DIR_NAME, capture_region_with, compute_capture_rect,
    tab_webview_label, windows_browser_data_dir,
};
use crate::attachment_media_allows_webview;
use crate::command_dispatch::{CommandFamily, dispatch, is_trusted_ipc_webview};
use crate::html_preview::PreviewHost;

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

    let app_local = Path::new("/tmp/com.vantoan19.ticketd");
    let browser_dir = windows_browser_data_dir(app_local);
    assert_ne!(browser_dir, app_local);
    assert_eq!(browser_dir, app_local.join(WINDOWS_BROWSER_DATA_DIR_NAME));
}
