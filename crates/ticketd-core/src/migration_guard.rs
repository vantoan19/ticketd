use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::Error;

#[cfg(debug_assertions)]
const ALLOW_DEV_MIGRATION_ENV: &str = "TICKETD_ALLOW_DEV_MIGRATION";

fn non_blank_path(value: Option<OsString>) -> Option<PathBuf> {
    value.and_then(|raw| {
        if raw.to_string_lossy().trim().is_empty() {
            None
        } else {
            Some(raw.into())
        }
    })
}

/// Non-blank value of `TICKETD_TEST_WORKSPACE`, if set.
pub fn test_workspace_env() -> Option<PathBuf> {
    non_blank_path(std::env::var_os("TICKETD_TEST_WORKSPACE"))
}

#[cfg(debug_assertions)]
fn parse_allow_dev_migration(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|raw| {
        let text = raw.to_string_lossy();
        let trimmed = text.trim();
        trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
    })
}

#[cfg(debug_assertions)]
fn dev_migration_allowed() -> bool {
    parse_allow_dev_migration(std::env::var_os(ALLOW_DEV_MIGRATION_ENV).as_deref())
}

#[cfg(debug_assertions)]
fn same_existing_file(path: &Path, protected: &Path) -> bool {
    let Ok(target) = std::fs::canonicalize(path) else {
        return false;
    };
    let Ok(default_file) = std::fs::canonicalize(protected) else {
        return false;
    };
    target == default_file
}

/// Stops debug builds from migrating this device's real default Workspace unless
/// `TICKETD_ALLOW_DEV_MIGRATION=1` is set. Release builds compile this away.
pub(crate) struct MigrationGuard {
    #[cfg(debug_assertions)]
    protected_default: Option<PathBuf>,
    #[cfg(debug_assertions)]
    allow_dev_migration: bool,
}

impl MigrationGuard {
    pub(crate) fn from_environment() -> Self {
        #[cfg(debug_assertions)]
        {
            Self {
                protected_default: crate::os_default_workspace_path().ok(),
                allow_dev_migration: dev_migration_allowed(),
            }
        }
        #[cfg(not(debug_assertions))]
        {
            Self {}
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn check(&self, path: &Path, current_version: i64) -> Result<(), Error> {
        if self.allow_dev_migration
            || current_version <= 0
            || current_version >= crate::FORMAT_VERSION
        {
            return Ok(());
        }
        let Some(protected) = self.protected_default.as_deref() else {
            return Ok(());
        };
        if same_existing_file(path, protected) {
            return Err(Error::DevWorkspaceMigrationBlocked {
                workspace: crate::restore::reported_path(path.to_path_buf()),
                current_version,
                target_version: crate::FORMAT_VERSION,
            });
        }
        Ok(())
    }

    #[cfg(not(debug_assertions))]
    pub(crate) fn check(&self, _path: &Path, _current_version: i64) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(all(test, debug_assertions))]
#[allow(clippy::unwrap_used)] // Test fixture setup and assertions fail the test directly.
mod dev_tests {
    use std::{cell::RefCell, ffi::OsStr, path::Path};

    use super::*;
    use crate::{
        FORMAT_VERSION, FailureKind, MIGRATION_WAIT, OPEN_WORKSPACES_WAIT, UPLOAD_LOCK_WAIT,
        Workspace, create_workspace_at_format_version, workspace_file,
    };

    fn read_format_version(path: &Path) -> Option<i64> {
        workspace_file(path).unwrap().format_version
    }

    fn has_pre_migration_backup(directory: &Path) -> bool {
        std::fs::read_dir(directory)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .contains("pre-migration")
            })
    }

    #[test]
    fn debug_build_blocks_migrating_protected_default_workspace_without_leaving_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let older = FORMAT_VERSION - 1;
        create_workspace_at_format_version(&path, older).unwrap();
        let bytes_before = std::fs::read(&path).unwrap();

        let guard = MigrationGuard {
            protected_default: Some(path.clone()),
            allow_dev_migration: false,
        };
        let seen = RefCell::new(Vec::new());
        let error = match Workspace::open_within(
            &path,
            OPEN_WORKSPACES_WAIT,
            MIGRATION_WAIT,
            UPLOAD_LOCK_WAIT,
            true,
            Some(&|state| seen.borrow_mut().push(state)),
            &guard,
        ) {
            Ok(_) => unreachable!("debug build must refuse to migrate protected default workspace"),
            Err(error) => error,
        };

        assert_eq!(error.kind(), FailureKind::Failed);
        assert!(matches!(
            error,
            Error::DevWorkspaceMigrationBlocked {
                current_version,
                target_version,
                ..
            } if current_version == older && target_version == FORMAT_VERSION
        ));
        let message = error.to_string();
        assert!(message.contains("TICKETD_TEST_WORKSPACE"), "{message}");
        assert!(
            message.contains("TICKETD_ALLOW_DEV_MIGRATION=1"),
            "{message}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes_before);
        assert_eq!(read_format_version(&path), Some(older));
        assert!(!has_pre_migration_backup(dir.path()));
        assert!(seen.into_inner().is_empty());
    }

    #[test]
    fn open_existing_preserves_dev_workspace_migration_blocked_error_and_kind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        let older = FORMAT_VERSION - 1;
        create_workspace_at_format_version(&path, older).unwrap();
        let bytes_before = std::fs::read(&path).unwrap();

        let guard = MigrationGuard {
            protected_default: Some(path.clone()),
            allow_dev_migration: false,
        };
        let error = match Workspace::open_existing_with_guard(&path, &guard) {
            Ok(_) => {
                unreachable!("open_existing must refuse to migrate protected default workspace")
            }
            Err(error) => error,
        };

        assert_eq!(error.kind(), FailureKind::Failed);
        assert!(matches!(
            error,
            Error::DevWorkspaceMigrationBlocked {
                current_version,
                target_version,
                ..
            } if current_version == older && target_version == FORMAT_VERSION
        ));
        let message = error.to_string();
        assert!(message.contains("TICKETD_TEST_WORKSPACE"), "{message}");
        assert!(
            message.contains("TICKETD_ALLOW_DEV_MIGRATION=1"),
            "{message}"
        );
        assert!(
            !message.contains("Restore the workspace file"),
            "open_existing must not wrap DevWorkspaceMigrationBlocked in WorkspaceUnavailable: {message}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes_before);
        assert_eq!(read_format_version(&path), Some(older));
        assert!(!has_pre_migration_backup(dir.path()));
    }

    #[cfg(unix)]
    #[test]
    fn debug_build_blocks_migrating_symlink_to_protected_default_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let default_path = dir.path().join("workspace.sqlite3");
        let alias = dir.path().join("alias.sqlite3");
        let older = FORMAT_VERSION - 1;
        create_workspace_at_format_version(&default_path, older).unwrap();
        std::os::unix::fs::symlink(&default_path, &alias).unwrap();

        let guard = MigrationGuard {
            protected_default: Some(default_path.clone()),
            allow_dev_migration: false,
        };
        let result = Workspace::open_within(
            &alias,
            OPEN_WORKSPACES_WAIT,
            MIGRATION_WAIT,
            UPLOAD_LOCK_WAIT,
            true,
            None,
            &guard,
        );
        assert!(matches!(
            result,
            Err(Error::DevWorkspaceMigrationBlocked { .. })
        ));
        assert_eq!(read_format_version(&default_path), Some(older));
    }

    #[test]
    fn debug_build_allows_migrating_protected_default_workspace_with_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        create_workspace_at_format_version(&path, FORMAT_VERSION - 1).unwrap();

        let guard = MigrationGuard {
            protected_default: Some(path.clone()),
            allow_dev_migration: true,
        };
        let workspace = Workspace::open_within(
            &path,
            OPEN_WORKSPACES_WAIT,
            MIGRATION_WAIT,
            UPLOAD_LOCK_WAIT,
            true,
            None,
            &guard,
        )
        .unwrap();
        drop(workspace);
        assert_eq!(read_format_version(&path), Some(FORMAT_VERSION));
    }

    #[test]
    fn debug_build_allows_migrating_disposable_workspace_without_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let default_path = dir.path().join("default.sqlite3");
        let disposable = dir.path().join("disposable.sqlite3");
        create_workspace_at_format_version(&default_path, FORMAT_VERSION - 1).unwrap();
        create_workspace_at_format_version(&disposable, FORMAT_VERSION - 1).unwrap();

        let guard = MigrationGuard {
            protected_default: Some(default_path.clone()),
            allow_dev_migration: false,
        };
        let workspace = Workspace::open_within(
            &disposable,
            OPEN_WORKSPACES_WAIT,
            MIGRATION_WAIT,
            UPLOAD_LOCK_WAIT,
            true,
            None,
            &guard,
        )
        .unwrap();
        drop(workspace);
        assert_eq!(read_format_version(&disposable), Some(FORMAT_VERSION));
        assert_eq!(read_format_version(&default_path), Some(FORMAT_VERSION - 1));
    }

    #[test]
    fn debug_build_allows_opening_current_format_default_workspace_without_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        create_workspace_at_format_version(&path, FORMAT_VERSION).unwrap();

        let guard = MigrationGuard {
            protected_default: Some(path.clone()),
            allow_dev_migration: false,
        };
        let workspace = Workspace::open_within(
            &path,
            OPEN_WORKSPACES_WAIT,
            MIGRATION_WAIT,
            UPLOAD_LOCK_WAIT,
            true,
            None,
            &guard,
        )
        .unwrap();
        drop(workspace);
        assert_eq!(read_format_version(&path), Some(FORMAT_VERSION));
    }

    #[test]
    fn debug_build_allows_creating_new_default_workspace_without_opt_in() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");

        let guard = MigrationGuard {
            protected_default: Some(path.clone()),
            allow_dev_migration: false,
        };
        let workspace = Workspace::open_within(
            &path,
            OPEN_WORKSPACES_WAIT,
            MIGRATION_WAIT,
            UPLOAD_LOCK_WAIT,
            true,
            None,
            &guard,
        )
        .unwrap();
        drop(workspace);
        assert_eq!(read_format_version(&path), Some(FORMAT_VERSION));
    }

    #[test]
    fn allow_dev_migration_parses_explicit_truthy_values_only() {
        for truthy in ["1", " 1 ", "true", "TRUE", " True "] {
            assert!(
                parse_allow_dev_migration(Some(OsStr::new(truthy))),
                "{truthy:?} should opt in"
            );
        }
        assert!(!parse_allow_dev_migration(None));
        for falsy in ["", "   ", "0", "false", "FALSE", "yes", "on", "2"] {
            assert!(
                !parse_allow_dev_migration(Some(OsStr::new(falsy))),
                "{falsy:?} must stay guarded"
            );
        }
    }

    #[test]
    fn non_blank_path_treats_blank_values_as_unset() {
        assert_eq!(non_blank_path(None), None);
        assert_eq!(non_blank_path(Some(OsString::from(""))), None);
        assert_eq!(non_blank_path(Some(OsString::from("  \t\n "))), None);
        assert_eq!(
            non_blank_path(Some(OsString::from("/tmp/dev.sqlite3"))),
            Some(PathBuf::from("/tmp/dev.sqlite3"))
        );
    }
}

#[cfg(all(test, not(debug_assertions)))]
#[allow(clippy::unwrap_used)] // Test fixture setup and assertions fail the test directly.
mod release_tests {
    use super::*;
    use crate::{
        FORMAT_VERSION, MIGRATION_WAIT, OPEN_WORKSPACES_WAIT, Workspace,
        create_workspace_at_format_version, workspace_file,
    };

    #[test]
    fn release_build_guard_never_blocks_migration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        create_workspace_at_format_version(&path, FORMAT_VERSION - 1).unwrap();
        let guard = MigrationGuard::from_environment();
        assert!(guard.check(&path, FORMAT_VERSION - 1).is_ok());
        let workspace = Workspace::open_within(
            &path,
            OPEN_WORKSPACES_WAIT,
            MIGRATION_WAIT,
            UPLOAD_LOCK_WAIT,
            true,
            None,
            &guard,
        )
        .unwrap();
        drop(workspace);
        assert_eq!(
            workspace_file(&path).unwrap().format_version,
            Some(FORMAT_VERSION)
        );
    }
}
