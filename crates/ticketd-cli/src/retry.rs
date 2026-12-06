use std::time::{Duration, Instant};

use ticketd_core::{Error, FailureKind, Workspace, WriteRequest, WriteResult};

const RETRY_WINDOW: Duration = Duration::from_secs(60);
const RETRY_INTERVAL: Duration = Duration::from_millis(250);

pub(crate) fn on_workspace_lock<T>(
    request_id: Option<&str>,
    operation: &'static str,
    mut attempt: impl FnMut() -> Result<T, Error>,
) -> Result<T, Error> {
    if request_id.is_none_or(|id| id.trim().is_empty()) {
        return attempt();
    }
    let span = tracing::info_span!("workspace request", operation);
    let _span = span.enter();
    let started = Instant::now();
    let mut attempts = 1;
    loop {
        let result = attempt();
        let error_kind = result.as_ref().err().map(Error::kind);
        let elapsed = started.elapsed();
        if error_kind != Some(FailureKind::WorkspaceLocked)
            || elapsed + RETRY_INTERVAL >= RETRY_WINDOW
        {
            if attempts > 1 {
                tracing::info!(
                    attempts,
                    elapsed_ms = elapsed.as_millis(),
                    error_kind = error_kind.map(FailureKind::code),
                    "workspace request retry settled"
                );
            }
            return result;
        }
        if attempts == 1 {
            tracing::info!(
                error_kind = FailureKind::WorkspaceLocked.code(),
                elapsed_ms = elapsed.as_millis(),
                "workspace request waiting for write access"
            );
        }
        std::thread::sleep(RETRY_INTERVAL);
        attempts += 1;
    }
}

pub(crate) fn write(
    workspace: &mut Workspace,
    request_id: Option<&str>,
    request: WriteRequest,
) -> Result<WriteResult, Error> {
    if request_id.is_none() {
        return workspace.write_from_cli(request_id, request);
    }
    // The core commits the outcome with the mutation. A retry uses the same
    // connection, attribution and parsed input, even if the result was lost.
    on_workspace_lock(request_id, "write", || {
        workspace.write_from_cli(request_id, request.clone())
    })
}
