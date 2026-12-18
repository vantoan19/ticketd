//! How the workspace upgrade is going, for the window to show while every read waits on it.
//!
//! The session's mutex is held for the whole open, so this state lives in a lock of its
//! own that is only ever held to copy it: the command that reads it answers while the open
//! runs, and a page that subscribes late still finds the current state.
use std::sync::{Mutex, MutexGuard, OnceLock};

use ticketd_core::{Error, UpgradeState, Workspace, WorkspaceUpgradeCheck};

use crate::BridgeFailure;

pub(crate) const UPGRADE_EVENT: &str = "workspace-upgrade";

#[cfg_attr(test, derive(ts_rs::TS))]
/// The state the interface sees. `Failed` carries the failure the bridge reports for
/// every other command, and for an upgrade failure the backup made before it.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(crate) enum UpgradeProgress {
    /// Nothing to upgrade, or not known yet.
    Idle,
    NeedsUpgrade,
    PreparingBackup,
    BackingUp {
        percent: u8,
    },
    Upgrading,
    Waiting,
    Done,
    Failed {
        failure: BridgeFailure,
        backup_path: Option<String>,
    },
}

#[cfg_attr(test, derive(ts_rs::TS))]
/// A state with its place in the order of changes, so a page that gets an event and the
/// command's answer in either order keeps the later one.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct UpgradeSnapshot {
    revision: u64,
    #[serde(flatten)]
    progress: UpgradeProgress,
}

pub(crate) struct UpgradeStore {
    current: Mutex<UpgradeSnapshot>,
    /// Sends a change to the window. A callback rather than the app handle, so the state
    /// and its tests do not link the webview runtime.
    emit: OnceLock<Box<dyn Fn(UpgradeSnapshot) + Send + Sync>>,
}

impl UpgradeStore {
    pub(crate) const fn new() -> Self {
        Self {
            current: Mutex::new(UpgradeSnapshot {
                revision: 0,
                progress: UpgradeProgress::Idle,
            }),
            emit: OnceLock::new(),
        }
    }

    /// Send each change to `emit` from now on.
    pub(crate) fn attach(&self, emit: impl Fn(UpgradeSnapshot) + Send + Sync + 'static) {
        let _ = self.emit.set(Box::new(emit));
    }

    fn lock(&self) -> MutexGuard<'_, UpgradeSnapshot> {
        self.current
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn snapshot(&self) -> UpgradeSnapshot {
        self.lock().clone()
    }

    fn set(&self, progress: UpgradeProgress) {
        let next = {
            let mut current = self.lock();
            current.revision += 1;
            current.progress = progress;
            current.clone()
        };
        if let Some(emit) = self.emit.get() {
            emit(next);
        }
    }

    /// What the core reports while it opens the workspace.
    pub(crate) fn observe(&self, state: UpgradeState) {
        self.set(match state {
            UpgradeState::NeedsUpgrade => UpgradeProgress::NeedsUpgrade,
            UpgradeState::PreparingBackup => UpgradeProgress::PreparingBackup,
            UpgradeState::BackingUp { percent } => UpgradeProgress::BackingUp { percent },
            UpgradeState::Upgrading => UpgradeProgress::Upgrading,
            UpgradeState::Waiting => UpgradeProgress::Waiting,
            UpgradeState::Done => UpgradeProgress::Done,
        });
    }

    /// How the open ended. Only a failed upgrade or backup is an upgrade failure; any other
    /// error leaves an upgrade that never began, or one that was only waited for, as it was.
    pub(crate) fn opened<T>(&self, result: &Result<T, Error>) {
        match result {
            Err(error @ Error::Migration { backup, .. }) => self.set(UpgradeProgress::Failed {
                failure: BridgeFailure::coded(error.kind().code(), error.to_string()),
                backup_path: Some(backup.display().to_string()),
            }),
            Err(error @ Error::PreMigrationBackup { .. }) => self.set(UpgradeProgress::Failed {
                failure: BridgeFailure::coded(error.kind().code(), error.to_string()),
                backup_path: None,
            }),
            Ok(_)
                if matches!(
                    self.snapshot().progress,
                    UpgradeProgress::NeedsUpgrade | UpgradeProgress::Waiting
                ) =>
            {
                self.set(UpgradeProgress::Idle);
            }
            Err(_) if !matches!(self.snapshot().progress, UpgradeProgress::Idle) => {
                self.set(UpgradeProgress::Idle);
            }
            _ => {}
        }
    }

    /// Retry runs the open again from a clean state.
    pub(crate) fn reset(&self) {
        if !matches!(self.snapshot().progress, UpgradeProgress::Idle) {
            self.set(UpgradeProgress::Idle);
        }
    }

    /// Seeds the initial startup upgrade state before `SESSION.open` observes the workspace
    /// so `workspace_upgrade_state` does not transiently report `Idle` on first mount.
    pub(crate) fn prime_startup(&self, mode: StartupUpgradeMode) {
        let progress = match mode {
            StartupUpgradeMode::None => return,
            StartupUpgradeMode::Upgrade => UpgradeProgress::NeedsUpgrade,
            StartupUpgradeMode::Waiting => UpgradeProgress::Waiting,
        };
        let next = {
            let mut current = self.lock();
            if current.revision != 0 || !matches!(current.progress, UpgradeProgress::Idle) {
                return;
            }
            current.revision += 1;
            current.progress = progress;
            current.clone()
        };
        if let Some(emit) = self.emit.get() {
            emit(next);
        }
    }
}

/// First-frame mode chosen synchronously from disk and active upgrade state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartupUpgradeMode {
    None,
    Upgrade,
    Waiting,
}

/// Combines the in-memory upgrade store with a read-only workspace check for startup routing.
pub(crate) fn startup_upgrade_mode(
    snapshot: &UpgradeSnapshot,
    check: impl FnOnce() -> WorkspaceUpgradeCheck,
) -> StartupUpgradeMode {
    match snapshot.progress {
        UpgradeProgress::Waiting => StartupUpgradeMode::Waiting,
        UpgradeProgress::NeedsUpgrade
        | UpgradeProgress::PreparingBackup
        | UpgradeProgress::BackingUp { .. }
        | UpgradeProgress::Upgrading => StartupUpgradeMode::Upgrade,
        UpgradeProgress::Done | UpgradeProgress::Failed { .. } => StartupUpgradeMode::None,
        UpgradeProgress::Idle => match check() {
            WorkspaceUpgradeCheck::None => StartupUpgradeMode::None,
            WorkspaceUpgradeCheck::NeedsUpgrade => StartupUpgradeMode::Upgrade,
            WorkspaceUpgradeCheck::Waiting => StartupUpgradeMode::Waiting,
        },
    }
}

#[tauri::command]
pub(crate) fn workspace_upgrade_state() -> UpgradeSnapshot {
    crate::UPGRADE.snapshot()
}

/// Returns whether launching the desktop window should paint an immediate Upgrade screen,
/// priming the in-memory store so early React polls stay synchronized until `SESSION.open` runs.
#[tauri::command(async)]
pub(crate) async fn workspace_needs_upgrade() -> StartupUpgradeMode {
    let snapshot = crate::UPGRADE.snapshot();
    let mode = tokio::task::spawn_blocking(move || {
        startup_upgrade_mode(&snapshot, Workspace::check_default_upgrade_needed)
    })
    .await
    .unwrap_or(StartupUpgradeMode::None);
    crate::UPGRADE.prime_startup(mode);
    mode
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(store: &UpgradeStore) -> serde_json::Value {
        serde_json::to_value(store.snapshot()).unwrap()
    }

    #[test]
    fn a_failed_upgrade_keeps_the_backup_path_and_a_backup_failure_has_none() {
        let store = UpgradeStore::new();
        store.observe(UpgradeState::Upgrading);
        store.opened::<()>(&Err(Error::Migration {
            backup: "up.db.pre-migration.sqlite3".into(),
            source: Box::new(Error::Path("step failed".into())),
        }));
        let failed = shown(&store);
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["backup_path"], "up.db.pre-migration.sqlite3");
        assert!(
            failed["failure"]["message"]
                .as_str()
                .unwrap()
                .contains("step failed")
        );

        store.reset();
        store.opened::<()>(&Err(Error::PreMigrationBackup {
            workspace: "up.db".into(),
            source: std::sync::Arc::new(Error::Directory(std::io::ErrorKind::StorageFull.into())),
        }));
        let failed = shown(&store);
        assert_eq!(failed["state"], "failed");
        assert!(failed["backup_path"].is_null());
        assert_eq!(failed["failure"]["code"], "disk_full");
        assert_eq!(failed["revision"], 4);
    }

    #[test]
    fn waiting_for_another_process_is_not_a_failed_backup() {
        let store = UpgradeStore::new();
        store.observe(UpgradeState::Waiting);
        store.opened::<()>(&Err(Error::Backup("another ticketd is migrating".into())));
        assert_eq!(shown(&store)["state"], "idle");
    }

    #[test]
    fn a_normal_open_stays_idle_and_any_state_seen_ends_idle_or_done() {
        let store = UpgradeStore::new();
        store.opened(&Ok(()));
        store.opened::<()>(&Err(Error::Path("missing folder".into())));
        assert_eq!(shown(&store)["state"], "idle");
        assert_eq!(shown(&store)["revision"], 0);

        store.observe(UpgradeState::Waiting);
        store.opened::<()>(&Err(Error::Path("missing folder".into())));
        assert_eq!(shown(&store)["state"], "idle");

        store.observe(UpgradeState::BackingUp { percent: 42 });
        let backing_up = shown(&store);
        assert_eq!(backing_up["state"], "backing_up");
        assert_eq!(backing_up["percent"], 42);
    }

    #[test]
    fn preparing_backup_serializes_and_upload_lock_failure_maps_to_workspace_locked() {
        let store = UpgradeStore::new();
        store.observe(UpgradeState::PreparingBackup);
        let preparing = shown(&store);
        assert_eq!(preparing["state"], "preparing_backup");

        store.opened::<()>(&Err(Error::PreMigrationBackup {
            workspace: "up.db".into(),
            source: std::sync::Arc::new(Error::UploadLock {
                source: std::io::ErrorKind::WouldBlock.into(),
            }),
        }));
        let failed = shown(&store);
        assert_eq!(failed["state"], "failed");
        assert!(failed["backup_path"].is_null());
        assert_eq!(failed["failure"]["code"], "workspace_locked");
        assert!(
            failed["failure"]["message"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("upload"),
            "{failed}"
        );
    }

    #[test]
    fn startup_upgrade_mode_covers_every_progress_and_check_branch() {
        let snap = |progress| UpgradeSnapshot {
            revision: 1,
            progress,
        };
        assert_eq!(
            startup_upgrade_mode(&snap(UpgradeProgress::Waiting), || {
                unreachable!("should not inspect disk when Waiting")
            }),
            StartupUpgradeMode::Waiting
        );
        for progress in [
            UpgradeProgress::NeedsUpgrade,
            UpgradeProgress::PreparingBackup,
            UpgradeProgress::BackingUp { percent: 50 },
            UpgradeProgress::Upgrading,
        ] {
            assert_eq!(
                startup_upgrade_mode(&snap(progress), || {
                    unreachable!("should not inspect disk during active upgrade")
                }),
                StartupUpgradeMode::Upgrade
            );
        }
        assert_eq!(
            startup_upgrade_mode(&snap(UpgradeProgress::Done), || {
                WorkspaceUpgradeCheck::NeedsUpgrade
            }),
            StartupUpgradeMode::None
        );
        assert_eq!(
            startup_upgrade_mode(
                &snap(UpgradeProgress::Failed {
                    failure: BridgeFailure::coded("failed", "err".to_string()),
                    backup_path: None,
                }),
                || WorkspaceUpgradeCheck::NeedsUpgrade,
            ),
            StartupUpgradeMode::None
        );
        assert_eq!(
            startup_upgrade_mode(&snap(UpgradeProgress::Idle), || {
                WorkspaceUpgradeCheck::None
            }),
            StartupUpgradeMode::None
        );
        assert_eq!(
            startup_upgrade_mode(&snap(UpgradeProgress::Idle), || {
                WorkspaceUpgradeCheck::NeedsUpgrade
            }),
            StartupUpgradeMode::Upgrade
        );
        assert_eq!(
            startup_upgrade_mode(&snap(UpgradeProgress::Idle), || {
                WorkspaceUpgradeCheck::Waiting
            }),
            StartupUpgradeMode::Waiting
        );
    }

    #[test]
    fn prime_startup_prevents_idle_gap_and_clears_only_when_no_upgrade_ran() {
        let store = UpgradeStore::new();
        store.prime_startup(StartupUpgradeMode::Upgrade);
        assert_eq!(shown(&store)["state"], "needs_upgrade");
        assert_eq!(shown(&store)["revision"], 1);

        // Once revision > 0, prime_startup is a no-op.
        store.prime_startup(StartupUpgradeMode::Waiting);
        assert_eq!(shown(&store)["state"], "needs_upgrade");
        assert_eq!(shown(&store)["revision"], 1);

        // If another process upgraded first, Ok(()) clears primed state to Idle.
        store.opened(&Ok(()));
        assert_eq!(shown(&store)["state"], "idle");
        assert_eq!(shown(&store)["revision"], 2);

        // If an upgrade ran in this process, Ok(()) keeps Done intact.
        let upgraded = UpgradeStore::new();
        upgraded.prime_startup(StartupUpgradeMode::Upgrade);
        upgraded.observe(UpgradeState::Done);
        upgraded.opened(&Ok(()));
        assert_eq!(shown(&upgraded)["state"], "done");
    }
}

command_family![workspace_upgrade_state, workspace_needs_upgrade,];
