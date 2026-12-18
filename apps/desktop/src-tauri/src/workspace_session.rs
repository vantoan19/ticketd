//! The desktop's workspace for the lifetime of the app: the core's warm session on it,
//! found the first time a command needs it (ADR 0016).
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ticketd_core::{Error, Workspace, WorkspaceGuard, WorkspaceSession};

/// A failed upgrade or its backup, kept so callers queued behind it do not repeat the backup.
enum UpgradeFailure {
    Migration {
        backup: PathBuf,
        reason: String,
    },
    Backup {
        workspace: PathBuf,
        source: Arc<Error>,
    },
}

struct State {
    session: Option<Arc<WorkspaceSession>>,
    failed_upgrade: Option<UpgradeFailure>,
}

pub(crate) struct Session {
    state: Mutex<State>,
}

impl Session {
    pub(crate) const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                session: None,
                failed_upgrade: None,
            }),
        }
    }

    /// Forget a failed upgrade so the next caller opens the workspace again.
    pub(crate) fn retry(&self) {
        // A poisoned lock still guards a valid state: the retry must not be ignored, and
        // it is the person's way out, so the next caller may take the lock again.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .failed_upgrade = None;
        self.state.clear_poison();
    }

    /// The core session, initializing the workspace on first use.
    pub(crate) fn session(
        &self,
        initialize: impl FnOnce() -> Result<Workspace, Error>,
    ) -> Result<Arc<WorkspaceSession>, Error> {
        // Hold the lock through first initialization so simultaneous startup commands
        // cannot initialize a second workspace after the first one has disappeared.
        let mut state = self.state.lock().map_err(|_| {
            Error::Path("workspace session is unavailable; restart ticketd and retry".into())
        })?;
        if let Some(session) = state.session.as_ref() {
            return Ok(Arc::clone(session));
        }
        if let Some(failure) = state.failed_upgrade.as_ref() {
            return Err(match failure {
                UpgradeFailure::Migration { backup, reason } => Error::Migration {
                    backup: backup.clone(),
                    source: Box::new(Error::Path(reason.clone())),
                },
                UpgradeFailure::Backup { workspace, source } => Error::PreMigrationBackup {
                    workspace: workspace.clone(),
                    source: Arc::clone(source),
                },
            });
        }
        let init_started = std::time::Instant::now();
        tracing::info!("workspace session first open started");
        let opened = initialize()
            .and_then(|workspace| WorkspaceSession::for_file(workspace.workspace_info()?.path));
        let elapsed_ms = crate::elapsed_ms(init_started);
        let found = match opened {
            Ok(found) => {
                tracing::info!(elapsed_ms, "workspace session first open finished");
                found
            }
            Err(error) => {
                tracing::warn!(
                    elapsed_ms,
                    error_kind = error.kind().code(),
                    "workspace session first open failed"
                );
                // Only a failed upgrade or its backup is kept: the next attempt would write
                // another backup. Other failures, such as a folder that is not there yet,
                // are cheap to try again.
                state.failed_upgrade = match &error {
                    Error::Migration { backup, source } => Some(UpgradeFailure::Migration {
                        backup: backup.clone(),
                        reason: source.to_string(),
                    }),
                    Error::PreMigrationBackup { workspace, source } => {
                        Some(UpgradeFailure::Backup {
                            workspace: workspace.clone(),
                            source: Arc::clone(source),
                        })
                    }
                    _ => None,
                };
                return Err(error);
            }
        };
        state.session = Some(Arc::clone(&found));
        Ok(found)
    }

    pub(crate) fn open(
        &self,
        initialize: impl FnOnce() -> Result<Workspace, Error>,
    ) -> Result<WorkspaceGuard, Error> {
        let mut workspace = self.session(initialize)?.workspace()?;
        workspace.act_as_local_person()?;
        Ok(workspace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_callers_of_a_failed_upgrade_initialize_once_until_retry() {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let failing = || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(Error::Migration {
                backup: "up.db.pre-migration.sqlite3".into(),
                source: Box::new(Error::Path("step failed".into())),
            })
        };
        let session = Session::new();
        let messages: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| session.session(failing).err().unwrap().to_string()))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(messages.iter().all(|m| m == &messages[0]));
        assert!(messages[0].contains("step failed"), "{}", messages[0]);
        assert!(messages[0].contains("up.db.pre-migration.sqlite3"));

        session.retry();
        assert!(session.session(failing).is_err());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn a_failed_backup_is_kept_until_retry() {
        let calls = std::cell::Cell::new(0);
        let failing = || {
            calls.set(calls.get() + 1);
            Err(Error::PreMigrationBackup {
                workspace: "up.db".into(),
                source: Arc::new(Error::Path("disk full".into())),
            })
        };
        let session = Session::new();
        let first = session.session(failing).err().unwrap().to_string();
        let second = session.session(failing).err().unwrap().to_string();
        assert_eq!((calls.get(), first), (1, second));
        session.retry();
        assert!(session.session(failing).is_err());
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn waiting_for_another_process_is_not_kept_as_a_failed_backup() {
        let calls = std::cell::Cell::new(0);
        let timed_out = || {
            calls.set(calls.get() + 1);
            Err(Error::Backup("another ticketd is migrating".into()))
        };
        let session = Session::new();
        assert!(session.session(timed_out).is_err());
        assert!(session.session(timed_out).is_err());
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn retry_after_a_panic_poisoned_the_lock_lets_the_open_run_again() {
        let calls = std::cell::Cell::new(0);
        let failing = || {
            calls.set(calls.get() + 1);
            Err(Error::PreMigrationBackup {
                workspace: "up.db".into(),
                source: Arc::new(Error::Path("disk full".into())),
            })
        };
        let session = Session::new();
        assert!(session.session(failing).is_err());
        let _ = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _held = session.state.lock().unwrap();
                    panic!("poison");
                })
                .join()
        });
        session.retry();
        assert!(session.session(failing).is_err());
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn first_launch_can_retry_initialization() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("new-installation");
        let path = folder.join("workspace.sqlite3");
        let session = Session::new();
        let open = || session.open(|| Workspace::open(&path));
        assert!(open().is_err());
        assert!(!path.exists());
        std::fs::create_dir(&folder).unwrap();
        assert!(open().unwrap().list_tickets().unwrap().is_empty());
        assert!(path.exists());
        assert!(open().unwrap().list_tickets().unwrap().is_empty());
    }

    #[test]
    fn missing_workspace_rejects_refresh_and_writes_then_recovers() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let preserved = directory.path().join("preserved.sqlite3");
        let session = Session::new();
        let open = || session.open(|| Workspace::open(&path));
        let ticket = open()
            .unwrap()
            .create_ticket("Preserve this outcome")
            .unwrap();
        // The session lets go of the file for work that moves it, as a restore does.
        let core = session.session(|| Workspace::open(&path)).unwrap();
        core.exclusive(|path| Ok(std::fs::rename(path, &preserved)?))
            .unwrap();

        let refresh = open().and_then(|workspace| workspace.list_tickets());
        let error = refresh.unwrap_err();
        let message = error.to_string();
        assert!(message.contains("cannot reopen workspace"), "{message}");
        assert!(message.contains(path.to_str().unwrap()), "{message}");
        assert!(
            message.contains("unable to open database file"),
            "{message}"
        );
        assert!(message.contains("then retry"), "{message}");
        assert!(std::error::Error::source(&error).is_some());
        assert!(
            !path.exists(),
            "Refresh must not create a replacement workspace"
        );
        let write = open().and_then(|mut workspace| workspace.create_ticket("Do not create"));
        assert!(write.is_err(), "Writes must report the missing workspace");
        assert!(
            !path.exists(),
            "Writes must not create a replacement workspace"
        );

        std::fs::rename(&preserved, &path).unwrap();
        assert_eq!(open().unwrap().list_tickets().unwrap(), vec![ticket]);
    }

    #[test]
    fn first_session_open_logs_start_and_elapsed_ms_once() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Quarterly-plan-for-jdoe.sqlite3");
        let logs_dir = directory.path().join("logs");
        let logs = ticketd_diagnostics::DesktopLogs::open(&logs_dir, Default::default());
        let session = Session::new();

        logs.with_default(|| {
            assert!(
                session
                    .session(|| Err(Error::Backup("locked elsewhere".into())))
                    .is_err()
            );
            session.open(|| Workspace::open(&path)).unwrap();
            // Second use hits the cached session and does not emit first-open events again.
            session.open(|| Workspace::open(&path)).unwrap();
        });

        let mut lines = Vec::new();
        for entry in std::fs::read_dir(&logs_dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "log") {
                for line in std::fs::read_to_string(path).unwrap().lines() {
                    lines.push(serde_json::from_str::<serde_json::Value>(line).unwrap());
                }
            }
        }
        for line in &lines {
            assert!(!line.to_string().contains("Quarterly-plan-for-jdoe"));
        }

        let failed = lines
            .iter()
            .find(|l| l["message"] == "workspace session first open failed")
            .expect("first open failed");
        assert_eq!(failed["level"], "WARN");
        assert_eq!(failed["error_kind"], "failed");
        assert!(failed["elapsed_ms"].is_u64());

        let started_count = lines
            .iter()
            .filter(|l| l["message"] == "workspace session first open started")
            .count();
        assert_eq!(started_count, 2);

        let finished: Vec<_> = lines
            .iter()
            .filter(|l| l["message"] == "workspace session first open finished")
            .collect();
        assert_eq!(finished.len(), 1);
        assert!(finished[0]["elapsed_ms"].is_u64());
    }
}
