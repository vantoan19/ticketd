//! Device-local preferences for interactive terminals.
//!
//! Stored in Tauri's `app_config_dir()/terminal.json` so each computer keeps
//! its own default terminal folder; never synchronized with Workspace sync.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::BridgeFailure;

use super::registry::canonical_existing_dir;

const PREFS_FILE: &str = "terminal.json";

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TerminalSettings {
    /// Default working folder when an owner has no folder on this computer.
    /// `None` uses the platform home directory.
    #[serde(default)]
    pub default_folder: Option<String>,
}

pub struct TerminalPrefs {
    path: Result<PathBuf, String>,
    current: Mutex<TerminalSettings>,
}

impl TerminalPrefs {
    pub fn read(&self) -> TerminalSettings {
        self.current
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

/// Validates and normalizes the configured default terminal folder.
/// Empty or whitespace-only values clear it back to `None` (platform home).
pub fn normalize_default_folder(folder: Option<String>) -> Result<Option<String>, BridgeFailure> {
    let Some(raw) = folder else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let canonical = canonical_existing_dir(Path::new(trimmed)).ok_or_else(|| {
        BridgeFailure::coded(
            "not_a_folder",
            "Choose an existing folder for the default terminal folder.".into(),
        )
    })?;
    Ok(Some(canonical.to_string_lossy().into_owned()))
}

pub fn load_from_path(path: &Path) -> TerminalSettings {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return TerminalSettings::default();
        }
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "could not read terminal preferences"
            );
            return TerminalSettings::default();
        }
    };
    match serde_json::from_slice::<TerminalSettings>(&bytes) {
        Ok(mut settings) => {
            settings.default_folder = settings
                .default_folder
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty());
            settings
        }
        Err(error) => {
            tracing::warn!(
                path = %ticketd_diagnostics::display_path(path),
                %error,
                "terminal preferences file is corrupt; using defaults"
            );
            TerminalSettings::default()
        }
    }
}

pub fn save_to_path(path: &Path, settings: &TerminalSettings) -> Result<(), BridgeFailure> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            BridgeFailure::plain(&format!("Couldn't create preferences folder: {error}"))
        })?;
    }
    let payload = serde_json::to_vec_pretty(settings).map_err(|error| {
        BridgeFailure::plain(&format!("Couldn't encode terminal preferences: {error}"))
    })?;
    let tmp = path.with_extension(format!("json.tmp.{}", uuid::Uuid::new_v4()));
    fs::write(&tmp, payload).map_err(|error| {
        BridgeFailure::plain(&format!("Couldn't write terminal preferences: {error}"))
    })?;
    if let Err(error) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(BridgeFailure::plain(&format!(
            "Couldn't save terminal preferences: {error}"
        )));
    }
    Ok(())
}

/// Initializes managed device-local terminal preferences at desktop startup.
pub fn start(app: &AppHandle) {
    let path = app
        .path()
        .app_config_dir()
        .map(|dir| dir.join(PREFS_FILE))
        .map_err(|error| error.to_string());
    let loaded = match &path {
        Ok(path) => load_from_path(path),
        Err(error) => {
            tracing::warn!(%error, "could not resolve config directory for terminal preferences");
            TerminalSettings::default()
        }
    };
    app.manage(TerminalPrefs {
        path,
        current: Mutex::new(loaded),
    });
}

/// Returns the current device-local terminal preferences (or defaults before startup finishes).
pub fn current(app: &AppHandle) -> TerminalSettings {
    app.try_state::<TerminalPrefs>()
        .map(|prefs| prefs.read())
        .unwrap_or_default()
}

pub fn update(
    state: &TerminalPrefs,
    mut settings: TerminalSettings,
) -> Result<TerminalSettings, BridgeFailure> {
    settings.default_folder = normalize_default_folder(settings.default_folder)?;
    let path = state.path.as_ref().map_err(|error| {
        BridgeFailure::plain(&format!("Couldn't locate preferences folder: {error}"))
    })?;
    save_to_path(path, &settings)?;
    {
        let mut guard = state
            .current
            .lock()
            .map_err(|_| BridgeFailure::plain("Terminal preferences state was poisoned"))?;
        *guard = settings.clone();
    }
    tracing::info!(
        has_default_folder = settings.default_folder.is_some(),
        "updated terminal preferences"
    );
    Ok(settings)
}
