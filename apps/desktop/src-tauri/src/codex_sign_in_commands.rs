use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use tauri::{AppHandle, State, Url, ipc::Channel};
use tauri_plugin_opener::OpenerExt;
use ticketd_chat_host::{CodexAccounts, CodexAdapter, CodexSignIn};
use ticketd_core::CodexAccount;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::chat_commands::ChatBridge;
use crate::chats::ChatFailure;
use crate::chats::{Chats, HarnessReadiness};

type ActiveAttempt = (Uuid, Option<oneshot::Sender<()>>);

#[derive(Default)]
struct SignInGate {
    active: Option<ActiveAttempt>,
    removing: bool,
}

#[derive(Default)]
pub struct CodexSignInState {
    gate: Mutex<SignInGate>,
}

struct SignInLease<'a>(&'a CodexSignInState);

impl Drop for SignInLease<'_> {
    fn drop(&mut self) {
        self.0
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .active
            .take();
    }
}

struct RemovingLease<'a>(&'a CodexSignInState);

impl Drop for RemovingLease<'_> {
    fn drop(&mut self) {
        self.0
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .removing = false;
    }
}

struct LoginCheck {
    chats: Arc<Chats>,
    account_id: Option<Uuid>,
    removed: bool,
}

impl LoginCheck {
    fn pause(chats: Arc<Chats>, account_id: Option<Uuid>) -> Self {
        chats.invalidate_codex_login(account_id, true, false);
        Self {
            chats,
            account_id,
            removed: false,
        }
    }
}

impl Drop for LoginCheck {
    fn drop(&mut self) {
        self.chats
            .invalidate_codex_login(self.account_id, false, self.removed);
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri injects the app handle and two state handles.
pub async fn codex_sign_in(
    app: AppHandle,
    state: State<'_, CodexSignInState>,
    bridge: State<'_, ChatBridge>,
    attempt: Uuid,
    name: Option<String>,
    account_id: Option<Uuid>,
    restore_chat_id: Option<String>,
    progress: Channel<&'static str>,
) -> Result<CodexSignIn, String> {
    if (name.is_some() && account_id.is_some())
        || (restore_chat_id.is_some() && account_id.is_none())
    {
        return Err("Choose one Codex sign-in target.".to_owned());
    }
    let (send, cancel) = oneshot::channel();
    {
        let mut gate = state.gate.lock().unwrap_or_else(PoisonError::into_inner);
        if gate.active.is_some() || gate.removing {
            return Err("A Codex sign-in or account removal is already in progress.".to_owned());
        }
        gate.active = Some((attempt, Some(send)));
    }
    let _lease = SignInLease(&state);
    progress
        .send("started")
        .map_err(|_| "Could not report Codex sign-in progress.")?;
    let open_browser = |auth_url: &str| {
        let Ok(url) = Url::parse(auth_url) else {
            return false;
        };
        if !provider_login_url(&url) {
            return false;
        }
        if app.opener().open_url(url.as_str(), None::<&str>).is_err() {
            return false;
        }
        // The authorization URL stays in the native process and system browser.
        progress.send("browser_opened").is_ok()
    };
    let adapter = CodexAdapter::new().with_locator(bridge.chats().locator());
    if let Some(id) = account_id {
        let accounts = local_accounts()?;
        if let Some(chat_id) = restore_chat_id {
            let chats = bridge.chats();
            let saved = chats
                .saved_codex_account(&chat_id)
                .map_err(|_| "Could not read the original Chat account.")?
                .filter(|account| account.id == id)
                .ok_or("This account does not match the saved Chat.")?;
            chats.invalidate_codex_login(Some(id), true, true);
            let mut check = LoginCheck {
                chats,
                account_id: Some(id),
                removed: true,
            };
            let result = accounts
                .restore(&adapter, &saved, cancel, open_browser)
                .await;
            check.removed = !matches!(result, Ok(CodexSignIn::SignedIn))
                && !matches!(accounts.get(id), Ok(Some(_)));
            if matches!(result, Ok(CodexSignIn::SignedIn)) {
                crate::wake::CHANGED.notify();
            }
            return result.map_err(|_| "Could not restore the original Codex account.".to_owned());
        }
        let _check = LoginCheck::pause(bridge.chats(), Some(id));
        Ok(accounts
            .sign_in_again(adapter, id, cancel, open_browser)
            .await)
    } else if let Some(name) = name {
        let accounts =
            CodexAccounts::local().ok_or("Could not find the local Codex accounts folder.")?;
        let outcome = accounts
            .add(&adapter, &name, cancel, open_browser)
            .await
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::InvalidInput {
                    error.to_string()
                } else {
                    "Could not save the Codex account on this computer.".to_owned()
                }
            })?;
        if outcome == CodexSignIn::SignedIn {
            bridge.chats().notify_codex_account_added();
        }
        Ok(outcome)
    } else {
        let _check = LoginCheck::pause(bridge.chats(), None);
        Ok(adapter.sign_in(cancel, open_browser).await)
    }
}

#[tauri::command]
pub fn codex_accounts() -> Result<Vec<CodexAccount>, &'static str> {
    local_accounts()?
        .list()
        .map_err(|_| "Could not read the Codex accounts on this computer.")
}

fn local_accounts() -> Result<CodexAccounts, &'static str> {
    CodexAccounts::local().ok_or("Could not find the local Codex accounts folder.")
}

#[tauri::command]
pub fn codex_default_account() -> Result<Option<Uuid>, &'static str> {
    local_accounts()?
        .default_account()
        .map_err(|_| "Could not read the default Codex account.")
}

#[tauri::command]
pub fn codex_set_default_account(
    bridge: State<'_, ChatBridge>,
    account_id: Option<Uuid>,
) -> Result<(), &'static str> {
    local_accounts()?
        .set_default(account_id)
        .map_err(|_| "Could not set the default Codex account.")?;
    bridge.chats().notify_usage_activity();
    Ok(())
}

#[tauri::command]
pub fn codex_pending_cleanup() -> Result<Vec<Uuid>, &'static str> {
    local_accounts()?
        .pending_cleanup()
        .map_err(|_| "Could not check for leftover Codex account files.")
}

#[tauri::command]
pub fn codex_retry_cleanup(account_id: Uuid) -> Result<(), &'static str> {
    local_accounts()?
        .retry_cleanup(account_id)
        .map_err(|_| "Could not clean up leftover Codex account files.")
}

#[tauri::command]
pub async fn codex_remove_account(
    bridge: State<'_, ChatBridge>,
    state: State<'_, CodexSignInState>,
    account_id: Uuid,
) -> Result<(), &'static str> {
    {
        let mut gate = state.gate.lock().unwrap_or_else(PoisonError::into_inner);
        if gate.active.is_some() {
            return Err("Finish or cancel Codex sign-in before removing an account.");
        }
        if gate.removing {
            return Err("Another Codex account removal is already in progress.");
        }
        gate.removing = true;
    }
    let _removing = RemovingLease(&state);
    let accounts = local_accounts()?;
    let chats = bridge.chats();
    let mut check = LoginCheck::pause(chats.clone(), Some(account_id));
    chats
        .evict_target(ticketd_chat_host::HarnessTarget::profile(
            "codex", account_id,
        ))
        .await;
    let (result, removed) = tokio::task::spawn_blocking(move || {
        let result = accounts.remove(account_id);
        let removed = result.is_ok()
            || accounts
                .get(account_id)
                .is_ok_and(|account| account.is_none());
        (result, removed)
    })
    .await
    .map_err(|_| "Could not remove the Codex account. Wait for any account checks or sends to finish and try again.")?;
    check.removed = removed;
    drop(check);
    result.map_err(|_| {
        if removed {
            "The Codex account was removed. Some local files remain. Close other Codex sessions using this profile and retry cleanup."
        } else {
            "Could not remove the Codex account. Wait for any account checks or sends to finish and try again."
        }
    })
}

#[tauri::command]
pub(crate) fn codex_track_accounts(
    bridge: State<'_, ChatBridge>,
    account_ids: HashSet<Uuid>,
) -> Result<Vec<HarnessReadiness>, ChatFailure> {
    bridge.chats().track_codex_accounts(account_ids)
}

#[tauri::command]
pub async fn codex_account_ready(
    bridge: State<'_, ChatBridge>,
    account_id: Uuid,
) -> Result<Option<bool>, String> {
    Ok(CodexAdapter::new()
        .with_locator(bridge.chats().locator())
        .account_ready(account_id)
        .await)
}

#[tauri::command]
pub fn codex_cancel_sign_in(state: State<'_, CodexSignInState>, attempt: Uuid) {
    let mut gate = state.gate.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((id, send)) = gate.active.as_mut()
        && *id == attempt
        && let Some(send) = send.take()
    {
        let _ = send.send(());
    }
}

fn provider_login_url(url: &Url) -> bool {
    url.scheme() == "https"
        && matches!(url.host_str(), Some("auth.openai.com" | "chatgpt.com"))
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
}

command_family![
    codex_accounts: blocking,
    codex_default_account: blocking,
    codex_set_default_account: blocking,
    codex_remove_account,
    codex_pending_cleanup: blocking,
    codex_retry_cleanup: blocking,
    codex_account_ready,
    codex_track_accounts: blocking,
    codex_sign_in,
    codex_cancel_sign_in,
];
