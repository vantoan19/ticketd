use crate::command_dispatch::blocking;
use std::{sync::Mutex, time::Duration};

use tauri::{AppHandle, Emitter, Manager, State};
use ticketd_core::{
    GithubPullRequest, GithubPullRequestRead, GithubPullRequestWatch, PullRequestChanges,
    PullRequestChangesSource,
};

use crate::{BridgeFailure, open_workspace, wake};

#[tauri::command]
fn ticket_pull_request_attention(
    references: Vec<String>,
) -> Result<Vec<ticketd_core::GithubPullRequestAttention>, BridgeFailure> {
    open_workspace()
        .and_then(|workspace| workspace.ticket_pull_request_attention(&references))
        .map_err(BridgeFailure::from)
}

const CACHE_CHANGED: &str = "pull-request-observations-changed";
const POLL: Duration = Duration::from_secs(5);
const WORKSPACE_WAKE_DEBOUNCE: Duration = Duration::from_millis(200);

pub(crate) struct ForegroundTicket {
    reference: Mutex<Option<String>>,
    changed: wake::Signal,
}

impl Default for ForegroundTicket {
    fn default() -> Self {
        Self {
            reference: Mutex::new(None),
            changed: wake::Signal::new(),
        }
    }
}

pub(crate) fn start(app: AppHandle, mut startup: crate::StartupGate) {
    tauri::async_runtime::spawn(async move {
        let mut foreground_changed = app.state::<ForegroundTicket>().changed.subscribe();
        let mut workspace_changed = wake::CHANGED.subscribe();
        let has_foreground = app
            .state::<ForegroundTicket>()
            .reference
            .lock()
            .ok()
            .is_some_and(|current| current.is_some());
        if !has_foreground {
            tokio::select! {
                () = startup.wait_staggered(Duration::from_secs(1)) => {}
                Ok(()) = foreground_changed.changed() => {}
            }
        }
        let mut last_error = None;
        loop {
            foreground_changed.borrow_and_update();
            workspace_changed.borrow_and_update();
            let reference = app
                .state::<ForegroundTicket>()
                .reference
                .lock()
                .ok()
                .and_then(|current| current.clone());
            let progress_app = app.clone();
            let result = blocking(move || {
                ticketd_core::Workspace::refresh_linked_pull_requests_detached(
                    open_workspace,
                    reference.as_deref(),
                    || notify(&progress_app),
                )
            })
            .await;
            let wait = match result {
                Ok(Ok(changed)) => {
                    last_error = None;
                    if changed {
                        notify(&app);
                        POLL
                    } else {
                        wake::IDLE
                    }
                }
                Ok(Err(error)) => {
                    let kind = error.kind().code();
                    if last_error != Some(kind) {
                        tracing::debug!(error_kind = kind, "pull request refresh could not run");
                    }
                    last_error = Some(kind);
                    wake::IDLE
                }
                Err(error) => {
                    tracing::warn!(%error, "pull request refresh task stopped unexpectedly");
                    wake::IDLE
                }
            };
            let mut debounced_workspace = false;
            let wait_sleep = tokio::time::sleep(wait);
            tokio::pin!(wait_sleep);
            loop {
                tokio::select! {
                    Ok(()) = foreground_changed.changed() => break,
                    Ok(()) = workspace_changed.changed(), if !debounced_workspace => {
                        workspace_changed.borrow_and_update();
                        debounced_workspace = true;
                        let debounce_deadline =
                            tokio::time::Instant::now() + WORKSPACE_WAKE_DEBOUNCE;
                        if wait_sleep.deadline() > debounce_deadline {
                            wait_sleep.as_mut().reset(debounce_deadline);
                        }
                    }
                    () = &mut wait_sleep => break,
                }
            }
        }
    });
}

fn notify(app: &AppHandle) {
    let _ = app.emit(CACHE_CHANGED, ());
}

pub(crate) fn clear_foreground(app: &AppHandle) {
    let state = app.state::<ForegroundTicket>();
    if let Ok(mut current) = state.reference.lock()
        && current.take().is_some()
    {
        state.changed.notify();
    }
}

#[tauri::command]
pub(crate) fn set_foreground_pull_request_ticket(
    reference: String,
    foreground: bool,
    state: State<'_, ForegroundTicket>,
) {
    if let Ok(mut current) = state.reference.lock() {
        if foreground && current.as_deref() != Some(reference.as_str()) {
            *current = Some(reference);
        } else if !foreground && current.as_deref() == Some(reference.as_str()) {
            *current = None;
        } else {
            return;
        }
        state.changed.notify();
    }
}

#[tauri::command]
pub(crate) fn classify_github_pull_request(value: String) -> Option<GithubPullRequest> {
    GithubPullRequest::from_url(&value)
}

#[tauri::command]
pub(crate) async fn ticket_pull_requests(
    reference: String,
    mode: GithubPullRequestRead,
    app: AppHandle,
) -> Result<Vec<GithubPullRequestWatch>, BridgeFailure> {
    let progress = app.clone();
    let watches = blocking(move || {
        ticketd_core::Workspace::linked_pull_requests_detached(
            open_workspace,
            &reference,
            mode,
            || notify(&progress),
        )
    })
    .await
    .map_err(|_| BridgeFailure::plain("The pull request check stopped unexpectedly."))??;
    if !matches!(mode, GithubPullRequestRead::Cached) {
        notify(&app);
    }
    Ok(watches)
}

#[tauri::command]
fn pull_request_changes(
    source: PullRequestChangesSource,
    request: GithubPullRequest,
    commit: Option<String>,
) -> Result<PullRequestChanges, BridgeFailure> {
    let review = open_workspace()?.prepare_pull_request_changes(source, request)?;
    Ok(review.read(commit.as_deref())?)
}

command_family![
    ticket_pull_request_attention: blocking,
    classify_github_pull_request,
    ticket_pull_requests,
    pull_request_changes: blocking,
    set_foreground_pull_request_ticket,
];
