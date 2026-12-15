use std::sync::Mutex;

use serde::Serialize;
use tauri::{State, ipc::Channel};
use ticketd_chat_host::{CodexInstallError, CodexInstallStage, ManagedCodex};
use tokio::sync::watch;

use crate::chat_commands::ChatBridge;

static INSTALL: Mutex<Option<watch::Sender<bool>>> = Mutex::new(None);

struct InstallGuard;

impl Drop for InstallGuard {
    fn drop(&mut self) {
        if let Ok(mut current) = INSTALL.lock() {
            *current = None;
        }
    }
}

#[derive(Serialize)]
pub struct CodexInstallation {
    recommended_version: Option<&'static str>,
    managed_executable: Option<String>,
}

#[tauri::command]
pub fn codex_installation() -> CodexInstallation {
    let managed = ManagedCodex::local();
    CodexInstallation {
        recommended_version: managed
            .as_ref()
            .and_then(|_| ManagedCodex::recommended_version()),
        managed_executable: managed
            .and_then(|managed| managed.active())
            .map(|path| path.display().to_string()),
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CodexInstallResult {
    Installed,
    Canceled,
    Failed { message: String },
}

impl CodexInstallResult {
    fn failure(message: impl ToString) -> Self {
        Self::Failed {
            message: message.to_string(),
        }
    }
}

fn begin() -> Option<(InstallGuard, watch::Receiver<bool>)> {
    let mut current = INSTALL.lock().ok()?;
    if current.is_some() {
        return None;
    }
    let (cancel, canceled) = watch::channel(false);
    *current = Some(cancel);
    Some((InstallGuard, canceled))
}

#[tauri::command]
pub async fn install_codex(
    bridge: State<'_, ChatBridge>,
    progress: Channel<CodexInstallStage>,
) -> Result<CodexInstallResult, String> {
    let Some((_guard, mut canceled)) = begin() else {
        return Ok(CodexInstallResult::failure(
            "A Codex installation is already running.",
        ));
    };
    let Some(managed) = ManagedCodex::local() else {
        return Ok(CodexInstallResult::failure(
            CodexInstallError::NoLocalFolder,
        ));
    };
    let installed = tokio::select! {
        biased;
        _ = canceled.changed() => Err(CodexInstallError::Canceled),
        result = managed.install_recommended(|stage| {
            let _ = progress.send(stage);
            true
        }) => result,
    };
    Ok(match installed {
        Ok(()) => {
            bridge.chats().invalidate_harness_readiness("codex");
            CodexInstallResult::Installed
        }
        Err(CodexInstallError::Canceled) => CodexInstallResult::Canceled,
        Err(error) => CodexInstallResult::failure(error),
    })
}

#[tauri::command]
pub fn cancel_codex_installation() {
    if let Ok(current) = INSTALL.lock()
        && let Some(cancel) = current.as_ref()
    {
        cancel.send_replace(true);
    }
}
