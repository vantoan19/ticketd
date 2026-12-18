use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use tokio::{sync::oneshot, time::timeout};

use super::runtime::{AppServer, Options, login_state};
use crate::{LoginState, RuntimeGeneration, json_rpc::CallOutcome, stdio::Io};

const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(3);

/// A browser sign-in outcome without any account or authorization details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexSignIn {
    DifferentAccount,
    CleanupFailed,
    NameInUse,
    SignedIn,
    Canceled,
    Failed,
    BrowserFailed,
    VerificationFailed,
    TimedOut,
    Unavailable,
    UpdateRequired,
}

pub(super) async fn sign_in_over(
    io: Io,
    options: Options,
    cancel: &mut oneshot::Receiver<()>,
    open_browser: impl FnOnce(&str) -> bool,
) -> CodexSignIn {
    let (server, _events) = AppServer::start(io, RuntimeGeneration(0), options);
    let mut completed = server.login_completions();
    let begin = async {
        server.initialize(false).await.ok()?;
        let CallOutcome::Reply(result) = server
            .request("account/login/start", json!({"type": "chatgpt"}))
            .await
        else {
            return None;
        };
        if result["type"].as_str() != Some("chatgpt") {
            return None;
        }
        Some((
            result["loginId"].as_str()?.to_owned(),
            result["authUrl"].as_str()?.to_owned(),
        ))
    };
    let started = tokio::select! {
        biased;
        _ = &mut *cancel => {
            server.close().await;
            return CodexSignIn::Canceled;
        }
        started = timeout(crate::CHECK_TIMEOUT, begin) => started,
    };
    let outcome = if let Ok(Some((id, url))) = started {
        let outcome = if open_browser(&url) {
            let matching_completion = async {
                while let Some((completed_id, success)) = completed.recv().await {
                    if completed_id == id {
                        return success;
                    }
                }
                false
            };
            tokio::select! {
                biased;
                _ = &mut *cancel => CodexSignIn::Canceled,
                outcome = async {
                    match timeout(LOGIN_TIMEOUT, matching_completion).await {
                        Ok(true) => verify(&server).await,
                        Ok(false) => CodexSignIn::Failed,
                        Err(_) => CodexSignIn::TimedOut,
                    }
                } => outcome,
            }
        } else {
            CodexSignIn::BrowserFailed
        };
        if matches!(
            outcome,
            CodexSignIn::Canceled | CodexSignIn::BrowserFailed | CodexSignIn::TimedOut
        ) {
            let _ = timeout(
                CANCEL_TIMEOUT,
                server.request("account/login/cancel", json!({ "loginId": id })),
            )
            .await;
        }
        outcome
    } else {
        CodexSignIn::Failed
    };
    server.close().await;
    outcome
}

async fn verify(server: &AppServer) -> CodexSignIn {
    let read = server.request("account/read", json!({"refreshToken": false}));
    if let Ok(CallOutcome::Reply(account)) = timeout(crate::CHECK_TIMEOUT, read).await
        && login_state(&account) == LoginState::SignedIn
    {
        CodexSignIn::SignedIn
    } else {
        CodexSignIn::VerificationFailed
    }
}
