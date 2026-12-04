//! Restore points on the desktop: the daily one, saved in the background, and the list the
//! Backups section shows. The rules (what a day is, how many are kept, the check after
//! writing) are the core's; this file only decides when to ask.
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

use ticketd_core::{
    ChatJournalCutoff, DailyRestorePointOutcome, Error, RestorePoint, RestorePointList, Workspace,
    WorkspaceGuard,
};

use crate::BridgeFailure;

/// How long the window and the first screens get before the first copy starts.
const START_AFTER: Duration = Duration::from_secs(20);
/// How often an app left open overnight looks for a new day.
const LOOK_EVERY: Duration = Duration::from_secs(30 * 60);

const DAILY_STATUS_EVENT: &str = "restore-points-daily-status";

#[derive(Clone, Default, serde::Serialize)]
pub(crate) struct DailyRestorePointStatus {
    revision: u64,
    running: bool,
    failure: Option<BridgeFailure>,
}

#[derive(Default)]
pub(crate) struct DailyRestorePoints(Mutex<DailyRestorePointStatus>);

impl DailyRestorePoints {
    fn lock(&self) -> MutexGuard<'_, DailyRestorePointStatus> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

fn publish(app: &AppHandle, running: bool, failure: Option<BridgeFailure>) {
    let state = app.state::<DailyRestorePoints>();
    let next = {
        let mut status = state.lock();
        status.revision += 1;
        status.running = running;
        status.failure = failure;
        status.clone()
    };
    if let Err(error) = app.emit(DAILY_STATUS_EVENT, next) {
        tracing::warn!(%error, "could not publish daily restore point status");
    }
}

#[tauri::command]
pub(crate) fn daily_restore_point_status(
    state: tauri::State<'_, DailyRestorePoints>,
) -> DailyRestorePointStatus {
    state.lock().clone()
}

/// Saves each day's restore point while the desktop runs: once shortly after it opens, then
/// whenever a new day has started. It runs on a thread of its own with a connection of its
/// own, so a large Workspace never holds up the window, and a failure is logged and tried
/// again at the next look.
pub(crate) fn start(
    app: AppHandle,
    open: impl Fn() -> Result<WorkspaceGuard, ticketd_core::Error> + Send + 'static,
) {
    app.manage(DailyRestorePoints::default());
    let spawned = std::thread::Builder::new()
        .name("restore-points".into())
        .spawn(move || {
            std::thread::sleep(START_AFTER);
            let mut reported: Option<String> = None;
            loop {
                let result = ticketd_core::default_workspace_path().and_then(|path| {
                    Workspace::save_daily_restore_point_for(path, &open, || {
                        publish(&app, true, None)
                    })
                });
                match result {
                    Ok(DailyRestorePointOutcome::Saved(point)) => {
                        reported = None;
                        tracing::info!(
                            size_bytes = point.size_bytes,
                            restorable = point.problem.is_none(),
                            "daily restore point saved"
                        );
                        publish(&app, false, point.problem.map(BridgeFailure::from));
                    }
                    Ok(DailyRestorePointOutcome::AlreadyVerified) => {
                        reported = None;
                        let state = app.state::<DailyRestorePoints>();
                        let recovered = {
                            let status = state.lock();
                            status.running || status.failure.is_some()
                        };
                        if recovered {
                            publish(&app, false, None);
                        }
                    }
                    Ok(DailyRestorePointOutcome::AlreadyDamaged) => publish(
                        &app,
                        false,
                        Some(BridgeFailure::from(
                            "Today's daily restore point can't be restored.".to_owned(),
                        )),
                    ),
                    Ok(DailyRestorePointOutcome::Skipped) => {
                        if app.state::<DailyRestorePoints>().lock().running {
                            publish(&app, false, None);
                        }
                    }
                    Err(error) => {
                        let message = error.to_string();
                        if reported.as_deref() != Some(message.as_str()) {
                            tracing::warn!(
                                error_kind = error.kind().code(),
                                %error,
                                "daily restore point could not be saved"
                            );
                            reported = Some(message);
                        }
                        publish(&app, false, Some(BridgeFailure::from(error)));
                    }
                }
                std::thread::sleep(LOOK_EVERY);
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "could not start the daily restore point");
    }
}

/// The restore points, with the safety copies saved before restores and updates.
#[tauri::command(async)]
pub(crate) fn restore_points() -> Result<RestorePointList, BridgeFailure> {
    crate::open_workspace()
        .and_then(|workspace| workspace.restore_points())
        .map_err(BridgeFailure::from)
}

/// Back up now: one more restore point, with no file to choose.
#[tauri::command(async)]
pub(crate) fn save_restore_point() -> Result<RestorePoint, BridgeFailure> {
    ticketd_core::default_workspace_path()
        .and_then(|path| save_manual(&path, crate::open_workspace, || {}))
        .map_err(BridgeFailure::from)
}

pub(crate) fn save_manual(
    path: &Path,
    open: impl FnOnce() -> Result<WorkspaceGuard, Error>,
    waiting: impl FnOnce(),
) -> Result<RestorePoint, Error> {
    let cutoff = ChatJournalCutoff::capture(path)?.wait_for_settlement(waiting)?;
    let workspace = open()?;
    cutoff.verify_workspace(&workspace)?;
    workspace.save_manual_restore_point()
}
