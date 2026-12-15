use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, State, Url, ipc::Channel};
use tauri_plugin_opener::OpenerExt;
use ticketd_chat_host::{CodexAdapter, CodexSignIn};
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
    progress: Channel<&'static str>,
) -> Result<CodexSignIn, &'static str> {
    let (send, cancel) = oneshot::channel();
    {
        let mut active = state.active.lock().unwrap_or_else(PoisonError::into_inner);
        if active.is_some() {
            return Err("A Codex sign-in is already in progress.");
        }
        *active = Some((attempt, Some(send)));
    }
    let _lease = SignInLease(&state);
    progress
        .send("started")
        .map_err(|_| "Could not report Codex sign-in progress.")?;
    let outcome = CodexAdapter::new()
        .sign_in(cancel, |auth_url| {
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
        })
        .await;
    bridge.chats().invalidate_harness_readiness("codex");
    Ok(outcome)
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
