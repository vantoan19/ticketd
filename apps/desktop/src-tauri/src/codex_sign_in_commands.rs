use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, State, Url, ipc::Channel};
use tauri_plugin_opener::OpenerExt;
use ticketd_chat_host::{CodexAccounts, CodexAdapter, CodexSignIn};
use ticketd_core::CodexAccount;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::chat_commands::ChatBridge;

type ActiveAttempt = (Uuid, Option<oneshot::Sender<()>>);

#[derive(Default)]
pub struct CodexSignInState {
    active: Mutex<Option<ActiveAttempt>>,
}

struct SignInLease<'a>(&'a CodexSignInState);

impl Drop for SignInLease<'_> {
    fn drop(&mut self) {
        self.0
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }
}

#[tauri::command]
pub async fn codex_sign_in(
    app: AppHandle,
    state: State<'_, CodexSignInState>,
    bridge: State<'_, ChatBridge>,
    attempt: Uuid,
    name: Option<String>,
    account_id: Option<Uuid>,
    progress: Channel<&'static str>,
) -> Result<CodexSignIn, String> {
    if name.is_some() && account_id.is_some() {
        return Err("Choose one Codex sign-in target.".to_owned());
    }
    let (send, cancel) = oneshot::channel();
    {
        let mut active = state.active.lock().unwrap_or_else(PoisonError::into_inner);
        if active.is_some() {
            return Err("A Codex sign-in is already in progress.".to_owned());
        }
        *active = Some((attempt, Some(send)));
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
    let adapter = CodexAdapter::new();
    if let Some(id) = account_id {
        let accounts = local_accounts()?;
        Ok(accounts
            .sign_in_again(adapter, id, cancel, open_browser)
            .await)
    } else if let Some(name) = name {
        let accounts =
            CodexAccounts::local().ok_or("Could not find the local Codex accounts folder.")?;
        accounts
            .add(&adapter, &name, cancel, open_browser)
            .await
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::InvalidInput {
                    error.to_string()
                } else {
                    "Could not save the Codex account on this computer.".to_owned()
                }
            })
    } else {
        let outcome = adapter.sign_in(cancel, open_browser).await;
        bridge.chats().invalidate_harness_readiness("codex");
        Ok(outcome)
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
pub fn codex_set_default_account(account_id: Option<Uuid>) -> Result<(), &'static str> {
    local_accounts()?
        .set_default(account_id)
        .map_err(|_| "Could not set the default Codex account.")
}

#[tauri::command]
pub fn codex_remove_account(
    state: State<'_, CodexSignInState>,
    account_id: Uuid,
) -> Result<(), &'static str> {
    let active = state.active.lock().unwrap_or_else(PoisonError::into_inner);
    if active.is_some() {
        return Err("Finish or cancel Codex sign-in before removing an account.");
    }
    local_accounts()?
        .remove(account_id)
        .map_err(|_| "Could not remove the Codex account.")
}

#[tauri::command]
pub async fn codex_account_ready(account_id: Uuid) -> Option<bool> {
    CodexAdapter::new().account_ready(account_id).await
}

#[tauri::command]
pub fn codex_cancel_sign_in(state: State<'_, CodexSignInState>, attempt: Uuid) {
    let mut active = state.active.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((id, send)) = active.as_mut()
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
