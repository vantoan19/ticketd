use std::sync::Mutex;

use serde::Serialize;
use tauri::{State, ipc::Channel};
use ticketd_chat_host::{
    CodexAdapter, CodexInstallError, CodexInstallStage, CodexUpdate, Inspection, Installations,
    ManagedCodex,
};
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
    named_fallback: bool,
    update: CodexUpdate,
}

#[tauri::command]
pub async fn codex_installation(
    bridge: State<'_, ChatBridge>,
    installed_version: Option<String>,
) -> Result<CodexInstallation, crate::chats::ChatFailure> {
    let managed = ManagedCodex::local();
    let recommended_version = managed
        .as_ref()
        .and_then(|_| ManagedCodex::recommended_version());
    let managed_executable = managed.and_then(|managed| managed.active());
    let mut named_fallback = false;
    let mut update = ManagedCodex::check_update(installed_version.as_deref());
    if installed_version.is_some()
        && let Some(Installations {
            system: Inspection::Installed { executable, .. },
            named: Inspection::Incompatible { version, .. },
        }) = bridge.chats().codex_installation_info().await
        && managed_executable.as_ref() != Some(&executable)
    {
        named_fallback = true;
        if managed_executable.is_some() {
            update = ManagedCodex::check_update(version.as_deref());
        }
    }
    Ok(CodexInstallation {
        recommended_version,
        managed_executable: managed_executable.map(|path| path.display().to_string()),
        named_fallback,
        update,
    })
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
    Ok(install(&bridge, progress, false).await)
}

#[tauri::command]
pub async fn update_codex(
    bridge: State<'_, ChatBridge>,
    progress: Channel<CodexInstallStage>,
) -> Result<CodexInstallResult, String> {
    Ok(install(&bridge, progress, true).await)
}

async fn install(
    bridge: &ChatBridge,
    progress: Channel<CodexInstallStage>,
    update: bool,
) -> CodexInstallResult {
    let Some((_guard, mut canceled)) = begin() else {
        return CodexInstallResult::failure("A Codex installation or update is already running.");
    };
    let notify = |stage| {
        let _ = progress.send(stage);
        true
    };
    let installed = tokio::select! {
        biased;
        _ = canceled.changed() => Err(CodexInstallError::Canceled),
        result = async {
            if update {
                CodexAdapter::new()
                    .with_locator(bridge.chats().locator())
                    .update_managed(notify)
                    .await
            } else {
                let managed = ManagedCodex::local().ok_or(CodexInstallError::NoLocalFolder)?;
                managed.install_recommended(notify).await
            }
        } => result,
    };
    match installed {
        Ok(()) => {
            bridge.chats().refresh_locator_path().await;
            bridge.chats().invalidate_harness_readiness("codex");
            CodexInstallResult::Installed
        }
        Err(CodexInstallError::Canceled) => CodexInstallResult::Canceled,
        Err(error) => CodexInstallResult::failure(error),
    }
}

#[tauri::command]
pub fn cancel_codex_installation() {
    if let Ok(current) = INSTALL.lock()
        && let Some(cancel) = current.as_ref()
    {
        cancel.send_replace(true);
    }
}

command_family![
    codex_installation,
    install_codex,
    update_codex,
    cancel_codex_installation,
];
