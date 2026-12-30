//! Device-local preferences for the system tray icon and Quick Capture.
//!
//! Stored in Tauri's `app_config_dir()/quick-capture.json` so each computer keeps
//! its own tray and shortcut choices; never synchronized with Workspace sync.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

const PREFS_FILE: &str = "quick-capture.json";
pub const DEFAULT_SHORTCUT: &str = "Alt+Shift+T";

fn default_true() -> bool {
    true
}

fn default_shortcut() -> Option<String> {
    Some(DEFAULT_SHORTCUT.to_owned())
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickCaptureSettings {
    #[serde(default = "default_true")]
    pub tray_enabled: bool,
    #[serde(default = "default_true")]
    pub keep_in_tray_on_close: bool,
    /// Configured global shortcut accelerator (for example `"Alt+Shift+T"`), or `None` when off.
    #[serde(default = "default_shortcut")]
    pub shortcut: Option<String>,
}

impl Default for QuickCaptureSettings {
    fn default() -> Self {
        Self {
            tray_enabled: true,
            keep_in_tray_on_close: true,
            shortcut: default_shortcut(),
        }
    }
}

pub struct QuickCapturePrefs {
    path: Result<PathBuf, String>,
    current: Mutex<QuickCaptureSettings>,
}

impl QuickCapturePrefs {
    fn read(&self) -> QuickCaptureSettings {
        self.current
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

/// Validates and normalizes a shortcut accelerator string.
/// Empty or whitespace-only values turn into `None` (shortcut disabled).
pub fn normalize_shortcut(shortcut: Option<String>) -> Result<Option<String>, String> {
    let Some(raw) = shortcut else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if parts.iter().any(|part| part.is_empty()) {
        return Err("Shortcut contains an empty key token".to_owned());
    }
    if parts.len() < 2 {
        return Err("Global shortcut must include at least one modifier key".to_owned());
    }
    let normalized = parts.join("+");
    if normalized.len() > 64 {
        return Err("Shortcut is too long".to_owned());
    }
    normalized
        .parse::<tauri_plugin_global_shortcut::Shortcut>()
        .map_err(|error| format!("Shortcut isn't supported: {error}"))?;
    Ok(Some(normalized))
}

pub fn load_from_path(path: &Path) -> QuickCaptureSettings {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return QuickCaptureSettings::default();
        }
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "could not read quick capture preferences"
            );
            return QuickCaptureSettings::default();
        }
    };
    match serde_json::from_slice::<QuickCaptureSettings>(&bytes) {
        Ok(mut settings) => {
            if let Ok(normalized) = normalize_shortcut(settings.shortcut.clone()) {
                settings.shortcut = normalized;
            } else {
                tracing::warn!(
                    path = %ticketd_diagnostics::display_path(path),
                    "stored quick capture shortcut is invalid; falling back to default"
                );
                settings.shortcut = default_shortcut();
            }
            settings
        }
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "quick capture preferences file is corrupt; using defaults"
            );
            QuickCaptureSettings::default()
        }
    }
}

pub fn save_to_path(path: &Path, settings: &QuickCaptureSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Couldn't create preferences folder: {error}"))?;
    }
    let payload = serde_json::to_vec_pretty(settings)
        .map_err(|error| format!("Couldn't encode Quick Capture preferences: {error}"))?;
    let tmp = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    fs::write(&tmp, payload)
        .map_err(|error| format!("Couldn't write Quick Capture preferences: {error}"))?;
    if let Err(error) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Couldn't save Quick Capture preferences: {error}"));
    }
    Ok(())
}

/// Initializes managed device-local Quick Capture preferences at desktop startup.
pub fn start(app: &AppHandle) {
    let path = app
        .path()
        .app_config_dir()
        .map(|dir| dir.join(PREFS_FILE))
        .map_err(|error| error.to_string());
    let loaded = match &path {
        Ok(path) => load_from_path(path),
        Err(error) => {
            tracing::warn!(%error, "could not resolve config directory for quick capture preferences");
            QuickCaptureSettings::default()
        }
    };
    app.manage(QuickCapturePrefs {
        path,
        current: Mutex::new(loaded),
    });
}

/// Returns the current device-local preferences (or defaults before startup finishes).
pub fn current(app: &AppHandle) -> QuickCaptureSettings {
    app.try_state::<QuickCapturePrefs>()
        .map(|prefs| prefs.read())
        .unwrap_or_default()
}

#[tauri::command]
pub fn quick_capture_settings(state: State<'_, QuickCapturePrefs>) -> QuickCaptureSettings {
    state.read()
}

#[tauri::command]
pub async fn set_quick_capture_settings(
    app: AppHandle,
    state: State<'_, QuickCapturePrefs>,
    mut settings: QuickCaptureSettings,
) -> Result<QuickCaptureSettings, String> {
    settings.shortcut = normalize_shortcut(settings.shortcut)?;
    let path = state
        .path
        .as_ref()
        .map_err(|error| format!("Couldn't locate preferences folder: {error}"))?
        .clone();
    let to_save = settings.clone();
    crate::command_dispatch::blocking(move || save_to_path(&path, &to_save))
        .await
        .map_err(|error| format!("Couldn't save Quick Capture preferences: {error}"))??;
    {
        let mut guard = state
            .current
            .lock()
            .map_err(|_| "Quick Capture preferences state was poisoned".to_owned())?;
        *guard = settings.clone();
    }
    tracing::info!(
        tray_enabled = settings.tray_enabled,
        keep_in_tray_on_close = settings.keep_in_tray_on_close,
        shortcut_set = settings.shortcut.is_some(),
        "updated quick capture preferences"
    );
    let _ = crate::quick_capture::apply_shortcut(&app, settings.shortcut.as_deref());
    crate::tray::apply_preferences(&app);
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_preferences_file_returns_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let settings = load_from_path(&dir.path().join(PREFS_FILE));
        assert_eq!(settings, QuickCaptureSettings::default());
        assert!(settings.tray_enabled);
        assert!(settings.keep_in_tray_on_close);
        assert_eq!(settings.shortcut.as_deref(), Some(DEFAULT_SHORTCUT));
    }

    #[test]
    fn saves_and_reloads_preferences_including_cleared_shortcut() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join(PREFS_FILE);
        let custom = QuickCaptureSettings {
            tray_enabled: false,
            keep_in_tray_on_close: false,
            shortcut: None,
        };
        save_to_path(&path, &custom).unwrap();
        assert_eq!(load_from_path(&path), custom);
    }

    #[test]
    fn omitted_shortcut_field_uses_default_while_explicit_null_stays_off() {
        let dir = tempfile::tempdir().unwrap();
        let omitted = dir.path().join("omitted.json");
        fs::write(&omitted, r#"{"trayEnabled": true}"#).unwrap();
        let loaded = load_from_path(&omitted);
        assert_eq!(loaded.shortcut.as_deref(), Some(DEFAULT_SHORTCUT));
        assert!(loaded.keep_in_tray_on_close);

        let cleared = dir.path().join("cleared.json");
        fs::write(&cleared, r#"{"trayEnabled": true, "shortcut": null}"#).unwrap();
        assert_eq!(load_from_path(&cleared).shortcut, None);
    }

    #[test]
    fn corrupt_preferences_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PREFS_FILE);
        fs::write(&path, "{not valid json").unwrap();
        assert_eq!(load_from_path(&path), QuickCaptureSettings::default());
    }

    #[test]
    fn normalizes_and_validates_shortcuts() {
        assert_eq!(
            normalize_shortcut(Some(" Alt + Shift + T ".to_owned())).unwrap(),
            Some("Alt+Shift+T".to_owned())
        );
        assert_eq!(normalize_shortcut(Some("   ".to_owned())).unwrap(), None);
        assert_eq!(normalize_shortcut(None).unwrap(), None);
        assert!(normalize_shortcut(Some("T".to_owned())).is_err());
        assert!(normalize_shortcut(Some("Alt++T".to_owned())).is_err());
    }
}

command_family![quick_capture_settings, set_quick_capture_settings,];
