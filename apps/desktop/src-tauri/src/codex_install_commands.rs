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
    let (recommended_version, managed_executable) = crate::command_dispatch::blocking(|| {
        let managed = ManagedCodex::local();
        let recommended_version = managed
            .as_ref()
            .and_then(|_| ManagedCodex::recommended_version());
        let managed_executable = managed.and_then(|managed| managed.active());
        (recommended_version, managed_executable)
    })
    .await
    .map_err(|error| crate::chats::ChatFailure {
        code: "failed",
        message: error.to_string(),
        prepared_worktree: None,
        restart_at: None,
    })?;
    let installations = bridge.chats().codex_installation_info().await;
    Ok(resolve_codex_installation(
        recommended_version,
        managed_executable.as_ref(),
        installed_version.as_deref(),
        installations.as_ref(),
        ManagedCodex::check_update,
    ))
}

fn resolve_codex_installation(
    recommended_version: Option<&'static str>,
    managed_executable: Option<&std::path::PathBuf>,
    installed_version: Option<&str>,
    installations: Option<&Installations>,
    check_update: impl Fn(Option<&str>) -> CodexUpdate,
) -> CodexInstallation {
    let mut named_fallback = false;
    let system_version = installations.and_then(|checks| match &checks.system {
        Inspection::Installed { version, .. } | Inspection::Incompatible { version, .. } => {
            version.as_deref()
        }
        _ => None,
    });
    let mut update = check_update(installed_version.or(system_version));
    if let Some(Installations {
        system: Inspection::Installed { executable, .. },
        named,
    }) = installations
        && managed_executable != Some(executable)
    {
        match named {
            Inspection::Incompatible { version, .. } => {
                named_fallback = true;
                if managed_executable.is_some() {
                    update = check_update(version.as_deref());
                }
            }
            Inspection::Installed {
                executable: named_exe,
                version,
                ..
            } if managed_executable == Some(named_exe) => {
                let managed_update = check_update(version.as_deref());
                if matches!(managed_update, CodexUpdate::Available { .. }) {
                    named_fallback = true;
                    update = managed_update;
                }
            }
            _ => {}
        }
    }
    CodexInstallation {
        recommended_version,
        managed_executable: managed_executable.map(|path| path.display().to_string()),
        named_fallback,
        update,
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
                bridge.chats().prepare_harness_update("codex").await;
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ticketd_chat_host::{Capabilities, Capability, LoginState};

    use super::*;

    fn installed(path: &str, version: &str) -> Inspection {
        Inspection::Installed {
            executable: PathBuf::from(path),
            version: Some(version.to_owned()),
            login: LoginState::SignedIn,
            capabilities: Capabilities {
                steering: Capability::Unsupported {
                    reason: "test".to_owned(),
                },
            },
        }
    }

    fn fake_check(version: Option<&str>) -> CodexUpdate {
        match version {
            Some("0.168.0") | Some("0.168.5") => CodexUpdate::Available { version: "0.169.0" },
            Some("0.169.0") | Some("0.170.0") => CodexUpdate::Current,
            _ => CodexUpdate::Unavailable,
        }
    }

    #[test]
    fn compatible_older_system_keeps_managed_update_visible_for_installed_and_incompatible_named() {
        let managed = PathBuf::from("/managed/codex");
        let checks_incompatible = Installations {
            system: installed("/system/codex", "0.168.0"),
            named: Inspection::Incompatible {
                executable: managed.clone(),
                version: Some("0.168.0".to_owned()),
                requirement: "Codex 0.169.0 or newer".to_owned(),
            },
        };
        let r1 = resolve_codex_installation(
            Some("0.169.0"),
            Some(&managed),
            Some("0.168.0"),
            Some(&checks_incompatible),
            fake_check,
        );
        assert!(r1.named_fallback);
        assert_eq!(r1.update, CodexUpdate::Available { version: "0.169.0" });

        let checks_installed_outdated = Installations {
            system: installed("/system/codex", "0.168.0"),
            named: installed("/managed/codex", "0.168.5"),
        };
        let r2 = resolve_codex_installation(
            Some("0.169.0"),
            Some(&managed),
            None,
            Some(&checks_installed_outdated),
            fake_check,
        );
        assert!(r2.named_fallback);
        assert_eq!(r2.update, CodexUpdate::Available { version: "0.169.0" });
    }

    #[test]
    fn compatible_older_system_with_current_managed_copy_clears_named_fallback() {
        let managed = PathBuf::from("/managed/codex");
        let checks = Installations {
            system: installed("/system/codex", "0.168.0"),
            named: installed("/managed/codex", "0.169.0"),
        };
        let result = resolve_codex_installation(
            Some("0.169.0"),
            Some(&managed),
            None,
            Some(&checks),
            fake_check,
        );
        assert!(!result.named_fallback);
        assert_eq!(result.update, CodexUpdate::Available { version: "0.169.0" });
    }
}
