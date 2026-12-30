//! Interactive screenshot capture and Screen Recording permission handling.
//!
//! On macOS, invokes Apple's built-in `/usr/sbin/screencapture -i -x -t png <temp>`
//! while hiding the Quick Capture window, keeping `ticketd-desktop` free of `unsafe`
//! code while supporting region drag, `Space` window selection, Retina displays,
//! multiple Spaces, and `Esc` cancellation. Temporary files are always deleted via
//! a RAII guard before returning.

#[cfg(any(target_os = "macos", test))]
use std::fs;
#[cfg(any(target_os = "macos", test))]
use std::path::{Path, PathBuf};
use std::sync::Mutex;
#[cfg(target_os = "macos")]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(any(target_os = "macos", test))]
use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
#[cfg(target_os = "macos")]
use tauri_plugin_opener::OpenerExt;

#[cfg(target_os = "macos")]
use crate::command_dispatch::blocking;

#[cfg(target_os = "macos")]
const SCREEN_RECORDING_SETTINGS_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionStatus {
    // Constructed on macOS after an interactive capture attempt succeeds or is denied.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Granted,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Denied,
    Unknown,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenCapturePermission {
    pub supported: bool,
    pub status: PermissionStatus,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum ScreenCaptureResult {
    // Constructed on macOS (and in cross-platform unit tests) for interactive screenshot capture.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Captured {
        filename: String,
        #[serde(rename = "dataBase64")]
        data_base64: String,
        #[serde(rename = "byteSize")]
        byte_size: usize,
    },
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Cancelled,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    PermissionDenied,
    // Constructed on non-macOS targets where native interactive capture is not shipped in v1.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Unsupported,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Failed { message: String },
}

pub struct ScreenCaptureState {
    last_permission: Mutex<PermissionStatus>,
}

impl Default for ScreenCaptureState {
    fn default() -> Self {
        Self {
            last_permission: Mutex::new(PermissionStatus::Unknown),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
pub enum RunnerOutput {
    Exited { success: bool, stderr: String },
    SpawnFailed(String),
}

#[cfg(any(target_os = "macos", test))]
pub trait ScreenCaptureRunner {
    fn capture(&self, output_path: &Path) -> RunnerOutput;
}

#[cfg(target_os = "macos")]
struct MacOsScreenCaptureRunner;

#[cfg(target_os = "macos")]
impl ScreenCaptureRunner for MacOsScreenCaptureRunner {
    fn capture(&self, output_path: &Path) -> RunnerOutput {
        match std::process::Command::new("/usr/sbin/screencapture")
            .args(["-i", "-x", "-t", "png"])
            .arg(output_path)
            .output()
        {
            Ok(output) => RunnerOutput::Exited {
                success: output.status.success(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            Err(error) => RunnerOutput::SpawnFailed(error.to_string()),
        }
    }
}

#[cfg(any(target_os = "macos", test))]
struct TempFileGuard(PathBuf);

#[cfg(any(target_os = "macos", test))]
impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(any(target_os = "macos", test))]
fn is_permission_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("could not create image from display")
        || lower.contains("screen recording")
        || lower.contains("not permitted")
        || lower.contains("permission")
        || lower.contains("denied")
        || lower.contains("cgdisplay")
}

#[cfg(target_os = "macos")]
fn timestamped_filename() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("screenshot-{secs}.png")
}

/// Executes an interactive screenshot through `runner`, validates size against
/// `upload_limit`, encodes PNG bytes as base64, and guarantees temp file removal.
#[cfg(any(target_os = "macos", test))]
pub fn run_interactive_capture(
    runner: &impl ScreenCaptureRunner,
    temp_dir: &Path,
    upload_limit: u64,
    filename: String,
) -> ScreenCaptureResult {
    let temp_path = temp_dir.join(format!("ticketd-shot-{}.png", uuid::Uuid::new_v4()));
    let _cleanup = TempFileGuard(temp_path.clone());

    match runner.capture(&temp_path) {
        RunnerOutput::SpawnFailed(error) => {
            tracing::warn!(%error, "could not start interactive screenshot tool");
            ScreenCaptureResult::Failed {
                message: format!("Couldn't start macOS screenshot capture: {error}"),
            }
        }
        RunnerOutput::Exited { success, stderr } => {
            if is_permission_error(&stderr) {
                tracing::info!("interactive screenshot denied by screen recording permission");
                return ScreenCaptureResult::PermissionDenied;
            }
            if !temp_path.exists() {
                if success || stderr.trim().is_empty() {
                    return ScreenCaptureResult::Cancelled;
                }
                tracing::warn!("interactive screenshot exited with an unexpected error");
                return ScreenCaptureResult::Failed {
                    message: "Screenshot capture did not finish.".to_owned(),
                };
            }
            let bytes = match fs::read(&temp_path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    tracing::warn!(%error, "could not read captured screenshot");
                    return ScreenCaptureResult::Failed {
                        message: format!("Couldn't read captured screenshot: {error}"),
                    };
                }
            };
            if bytes.is_empty() {
                return ScreenCaptureResult::Cancelled;
            }
            if bytes.len() as u64 > upload_limit {
                return ScreenCaptureResult::Failed {
                    message: format!(
                        "Screenshot exceeds the {} MiB Workspace upload limit.",
                        upload_limit / (1024 * 1024)
                    ),
                };
            }
            let byte_size = bytes.len();
            let data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            ScreenCaptureResult::Captured {
                filename,
                data_base64,
                byte_size,
            }
        }
    }
}

pub fn start(app: &AppHandle) {
    app.manage(ScreenCaptureState::default());
}

#[tauri::command]
pub async fn quick_capture_screenshot(app: AppHandle) -> ScreenCaptureResult {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        ScreenCaptureResult::Unsupported
    }

    #[cfg(target_os = "macos")]
    {
        let upload_limit =
            blocking(|| crate::open_workspace().and_then(|w| w.attachment_upload_limit()))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(100 * 1024 * 1024);

        // Keep blur-hide suppressed and hide Quick Capture so it never blocks selection.
        crate::quick_capture::set_blur_guard(&app, true);
        crate::quick_capture::hide_window(&app);
        tokio::time::sleep(Duration::from_millis(120)).await;

        let filename = timestamped_filename();
        let temp_dir = std::env::temp_dir();
        let result = blocking(move || {
            run_interactive_capture(&MacOsScreenCaptureRunner, &temp_dir, upload_limit, filename)
        })
        .await
        .unwrap_or_else(|error| ScreenCaptureResult::Failed {
            message: format!("Screenshot task failed: {error}"),
        });

        if let Some(state) = app.try_state::<ScreenCaptureState>()
            && let Ok(mut guard) = state.last_permission.lock()
        {
            match &result {
                ScreenCaptureResult::Captured { .. } => *guard = PermissionStatus::Granted,
                ScreenCaptureResult::PermissionDenied => *guard = PermissionStatus::Denied,
                _ => {}
            }
        }

        // Restore Quick Capture with its unsent draft and staged images intact.
        if let Some(window) =
            app.get_webview_window(crate::quick_capture::QUICK_CAPTURE_WINDOW_LABEL)
        {
            let _ = window.show();
            let _ = window.set_focus();
        }
        crate::quick_capture::set_blur_guard(&app, false);
        result
    }
}

#[tauri::command]
pub fn quick_capture_screen_permission(
    state: State<'_, ScreenCaptureState>,
) -> ScreenCapturePermission {
    let status = state
        .last_permission
        .lock()
        .map(|guard| *guard)
        .unwrap_or(PermissionStatus::Unknown);
    ScreenCapturePermission {
        supported: cfg!(target_os = "macos"),
        status,
    }
}

#[tauri::command]
pub fn quick_capture_open_screen_settings(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        app.opener()
            .open_url(SCREEN_RECORDING_SETTINGS_URL, None::<&str>)
            .map_err(|error| format!("Couldn't open System Settings: {error}"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("Screen capture settings are only available on macOS.".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeRunner<F>(F);
    impl<F: Fn(&Path) -> RunnerOutput> ScreenCaptureRunner for FakeRunner<F> {
        fn capture(&self, output_path: &Path) -> RunnerOutput {
            (self.0)(output_path)
        }
    }

    #[test]
    fn captures_png_bytes_and_cleans_up_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let captured_path = Mutex::new(None::<PathBuf>);
        let runner = FakeRunner(|path: &Path| {
            *captured_path.lock().unwrap() = Some(path.to_path_buf());
            fs::write(path, b"\x89PNG\r\n\x1a\nhello").unwrap();
            RunnerOutput::Exited {
                success: true,
                stderr: String::new(),
            }
        });

        let result = run_interactive_capture(&runner, dir.path(), 1024, "shot.png".to_owned());
        match result {
            ScreenCaptureResult::Captured {
                filename,
                data_base64,
                byte_size,
            } => {
                assert_eq!(filename, "shot.png");
                assert_eq!(byte_size, 13);
                assert!(!data_base64.is_empty());
            }
            other => panic!("expected Captured, got {other:?}"),
        }
        let temp = captured_path.lock().unwrap().clone().unwrap();
        assert!(!temp.exists(), "temp screenshot file must be deleted");
    }

    #[test]
    fn maps_missing_output_file_to_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner(|_: &Path| RunnerOutput::Exited {
            success: false,
            stderr: String::new(),
        });
        assert_eq!(
            run_interactive_capture(&runner, dir.path(), 1024, "shot.png".to_owned()),
            ScreenCaptureResult::Cancelled
        );
    }

    #[test]
    fn detects_screen_recording_permission_denial() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner(|_: &Path| RunnerOutput::Exited {
            success: false,
            stderr: "screencapture: could not create image from display".to_owned(),
        });
        assert_eq!(
            run_interactive_capture(&runner, dir.path(), 1024, "shot.png".to_owned()),
            ScreenCaptureResult::PermissionDenied
        );
    }

    #[test]
    fn rejects_oversized_screenshot_and_deletes_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let captured_path = Mutex::new(None::<PathBuf>);
        let runner = FakeRunner(|path: &Path| {
            *captured_path.lock().unwrap() = Some(path.to_path_buf());
            fs::write(path, vec![0u8; 4096]).unwrap();
            RunnerOutput::Exited {
                success: true,
                stderr: String::new(),
            }
        });
        let result = run_interactive_capture(&runner, dir.path(), 1024, "big.png".to_owned());
        assert!(matches!(result, ScreenCaptureResult::Failed { .. }));
        let temp = captured_path.lock().unwrap().clone().unwrap();
        assert!(!temp.exists());
    }

    #[test]
    fn maps_spawn_failure_to_failed_result() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FakeRunner(|_: &Path| RunnerOutput::SpawnFailed("not found".into()));
        let result = run_interactive_capture(&runner, dir.path(), 1024, "shot.png".to_owned());
        assert!(matches!(result, ScreenCaptureResult::Failed { .. }));
    }
}

command_family![
    quick_capture_screenshot,
    quick_capture_screen_permission,
    quick_capture_open_screen_settings: blocking,
];
