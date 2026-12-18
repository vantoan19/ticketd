#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! What `Workspace::open_observed` tells its caller while an old workspace is upgraded.

use std::{cell::RefCell, path::Path, time::Duration};

use ticketd_core::{Error, FailureKind, UpgradeState, Workspace, WorkspaceUpgradeCheck};

fn fixture(version: i64) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/format")
        .join(format!("v{version}.sqlite3"))
}

/// The fixture is a backup: put its attachment files where a Workspace keeps them and drop
/// the container, so it opens as a Workspace.
fn unpack_fixture(path: &Path) {
    let connection = rusqlite::Connection::open(path).unwrap();
    let root = path.with_extension("sqlite3.attachments");
    let mut files = connection
        .prepare("SELECT path, data FROM ticketd_backup_files")
        .unwrap();
    for row in files
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .unwrap()
    {
        let (name, data) = row.unwrap();
        std::fs::create_dir_all(root.join(&name).parent().unwrap()).unwrap();
        std::fs::write(root.join(name), data).unwrap();
    }
    drop(files);
    connection
        .execute_batch("DROP TABLE ticketd_backup_files; DROP TABLE ticketd_backup_container;")
        .unwrap();
}

fn observed_open(path: &Path) -> Vec<UpgradeState> {
    let seen = RefCell::new(Vec::new());
    Workspace::open_observed(path, &|state| seen.borrow_mut().push(state)).unwrap();
    seen.into_inner()
}

#[test]
fn an_old_workspace_reports_backup_progress_then_upgrading_then_done() {
    for version in [55, 65, 72, 89] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.sqlite3");
        std::fs::copy(fixture(version), &path).unwrap();
        unpack_fixture(&path);
        // Retained attachment files are part of the backup's work.
        let files = dir.path().join("workspace.sqlite3.attachments/one");
        std::fs::create_dir_all(&files).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(files.join(name), vec![name.as_bytes()[0]; 4 << 20]).unwrap();
        }

        let seen = observed_open(&path);

        assert_eq!(
            seen.first(),
            Some(&UpgradeState::NeedsUpgrade),
            "v{version}"
        );
        assert_eq!(
            seen.get(1),
            Some(&UpgradeState::PreparingBackup),
            "v{version}: {seen:?}"
        );
        assert_eq!(seen.last(), Some(&UpgradeState::Done), "v{version}");
        let percents: Vec<u8> = seen
            .iter()
            .filter_map(|state| match state {
                UpgradeState::BackingUp { percent } => Some(*percent),
                _ => None,
            })
            .collect();
        assert_eq!(percents.first(), Some(&0), "v{version}");
        assert_eq!(percents.last(), Some(&100), "v{version}");
        assert!(
            percents.windows(2).all(|pair| pair[0] < pair[1]),
            "v{version}: whole-percent changes only, rising: {percents:?}"
        );
        assert!(percents.len() > 3, "v{version}: {percents:?}");
        // PreparingBackup comes before BackingUp, which comes before Upgrading and Done.
        let preparing = seen
            .iter()
            .position(|s| *s == UpgradeState::PreparingBackup)
            .unwrap();
        let first_backup = seen
            .iter()
            .position(|s| matches!(s, UpgradeState::BackingUp { .. }))
            .unwrap();
        let upgrading = seen
            .iter()
            .position(|s| *s == UpgradeState::Upgrading)
            .unwrap();
        let last_backup = seen
            .iter()
            .rposition(|s| matches!(s, UpgradeState::BackingUp { .. }))
            .unwrap();
        assert!(preparing < first_backup, "v{version}");
        assert!(last_backup < upgrading, "v{version}");
        assert_eq!(seen.len(), percents.len() + 4, "v{version}: {seen:?}");
    }
}

#[test]
fn a_current_workspace_reports_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    Workspace::open(&path).unwrap();
    assert_eq!(observed_open(&path), Vec::new());
}

#[test]
fn a_new_workspace_reports_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(observed_open(&dir.path().join("new.sqlite3")), Vec::new());
}

#[test]
fn an_open_held_off_by_another_process_reports_waiting_before_its_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    std::fs::copy(fixture(55), &path).unwrap();
    unpack_fixture(&path);
    // What another process holds while it migrates or restores this Workspace.
    let mut lock_name = path.canonicalize().unwrap().into_os_string();
    lock_name.push(".lock");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_name)
        .unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();

    let (tx, rx) = std::sync::mpsc::channel();
    let opener = std::thread::spawn({
        let path = path.clone();
        move || Workspace::open_observed(&path, &|state| tx.send(state).unwrap()).map(|_| ())
    });
    let timeout = std::time::Duration::from_secs(60);
    assert_eq!(rx.recv_timeout(timeout).unwrap(), UpgradeState::Waiting);
    drop(lock);
    opener.join().unwrap().unwrap();

    let after: Vec<_> = rx.try_iter().collect();
    assert_eq!(after.first(), Some(&UpgradeState::NeedsUpgrade));
    assert_eq!(after.get(1), Some(&UpgradeState::PreparingBackup));
    assert_eq!(after.last(), Some(&UpgradeState::Done));
    assert!(!after.contains(&UpgradeState::Waiting));
}

fn lock_uploads_exclusively(workspace: &Path) -> std::fs::File {
    let root = workspace.with_extension("sqlite3.attachments");
    std::fs::create_dir_all(&root).unwrap();
    let upload_lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".uploads.lock"))
        .unwrap();
    fs2::FileExt::lock_exclusive(&upload_lock).unwrap();
    upload_lock
}

#[test]
fn an_open_emits_preparing_backup_before_acquiring_the_upload_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    std::fs::copy(fixture(55), &path).unwrap();
    unpack_fixture(&path);
    let upload_lock = lock_uploads_exclusively(&path);

    let (tx, rx) = std::sync::mpsc::channel();
    let opener = std::thread::spawn({
        let path = path.clone();
        move || {
            Workspace::open_observed_with_lock_waits(
                &path,
                Duration::from_secs(10),
                Duration::from_secs(10),
                Duration::from_secs(10),
                &|state| tx.send(state).unwrap(),
            )
            .map(|_| ())
        }
    });
    let timeout = Duration::from_secs(10);
    assert_eq!(
        rx.recv_timeout(timeout).unwrap(),
        UpgradeState::NeedsUpgrade
    );
    assert_eq!(
        rx.recv_timeout(timeout).unwrap(),
        UpgradeState::PreparingBackup
    );
    // Give the opener a moment on the contended lock; it must not advance past PreparingBackup.
    std::thread::sleep(Duration::from_millis(75));
    assert!(rx.try_recv().is_err());

    drop(upload_lock);
    opener.join().unwrap().unwrap();

    let after: Vec<_> = rx.try_iter().collect();
    assert_eq!(after.first(), Some(&UpgradeState::BackingUp { percent: 0 }));
    assert!(after.contains(&UpgradeState::Upgrading));
    assert_eq!(after.last(), Some(&UpgradeState::Done));
}

#[test]
fn an_upload_lock_contended_past_the_wait_fails_the_pre_migration_backup_as_workspace_locked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.sqlite3");
    std::fs::copy(fixture(55), &path).unwrap();
    unpack_fixture(&path);
    let upload_lock = lock_uploads_exclusively(&path);

    let seen = RefCell::new(Vec::new());
    let result = Workspace::open_observed_with_lock_waits(
        &path,
        Duration::from_secs(10),
        Duration::from_secs(10),
        Duration::from_millis(40),
        &|state| seen.borrow_mut().push(state),
    );
    assert_eq!(
        seen.into_inner(),
        vec![UpgradeState::NeedsUpgrade, UpgradeState::PreparingBackup]
    );
    let error = result.err().unwrap();
    assert!(
        matches!(error, Error::PreMigrationBackup { .. }),
        "expected PreMigrationBackup, got {error:?}"
    );
    assert_eq!(error.kind(), FailureKind::WorkspaceLocked);
    assert_eq!(error.kind().code(), "workspace_locked");
    let message = error.to_string().to_lowercase();
    assert!(message.contains("upload"), "{error}");

    // Nothing was migrated, so once the upload finishes, opening upgrades cleanly.
    drop(upload_lock);
    let version: i64 = rusqlite::Connection::open(&path)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 55);
    Workspace::open(&path).unwrap();
}

#[test]
fn fast_startup_upgrade_check_handles_missing_current_old_wal_locked_legacy_and_backup_dbs() {
    // 1. Missing workspace: returns None without creating files or parent directories.
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-parent/workspace.sqlite3");
    assert_eq!(
        Workspace::check_upgrade_needed(&missing),
        WorkspaceUpgradeCheck::None
    );
    assert!(!missing.parent().unwrap().exists());

    // 2. Current-format workspace -> None.
    let current = dir.path().join("current.sqlite3");
    Workspace::open(&current).unwrap();
    assert_eq!(
        Workspace::check_upgrade_needed(&current),
        WorkspaceUpgradeCheck::None
    );

    // 3. Old-format workspace (both standard and WAL journal mode) -> NeedsUpgrade.
    let old = dir.path().join("old.sqlite3");
    std::fs::copy(fixture(89), &old).unwrap();
    unpack_fixture(&old);
    assert_eq!(
        Workspace::check_upgrade_needed(&old),
        WorkspaceUpgradeCheck::NeedsUpgrade
    );

    let old_wal = dir.path().join("old-wal.sqlite3");
    std::fs::copy(&old, &old_wal).unwrap();
    {
        let conn = rusqlite::Connection::open(&old_wal).unwrap();
        let mode: String = conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
            .unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");
    }
    assert_eq!(
        Workspace::check_upgrade_needed(&old_wal),
        WorkspaceUpgradeCheck::NeedsUpgrade
    );

    // 4. Exclusively locked .lock -> Waiting immediately (does not block).
    let mut lock_name = old.canonicalize().unwrap().into_os_string();
    lock_name.push(".lock");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_name)
        .unwrap();
    fs2::FileExt::lock_exclusive(&lock).unwrap();
    let start = std::time::Instant::now();
    assert_eq!(
        Workspace::check_upgrade_needed(&old),
        WorkspaceUpgradeCheck::Waiting
    );
    assert!(start.elapsed() < Duration::from_secs(1));
    drop(lock);

    // 5. Legacy efforts DB -> None.
    let legacy = dir.path().join("legacy.sqlite3");
    {
        let conn = rusqlite::Connection::open(&legacy).unwrap();
        conn.execute_batch("PRAGMA user_version = 10; CREATE TABLE efforts (id TEXT PRIMARY KEY);")
            .unwrap();
    }
    assert_eq!(
        Workspace::check_upgrade_needed(&legacy),
        WorkspaceUpgradeCheck::None
    );

    // 6. Backup container -> None.
    let backup = dir.path().join("backup-container.sqlite3");
    std::fs::copy(fixture(89), &backup).unwrap();
    {
        let conn = rusqlite::Connection::open(&backup).unwrap();
        conn.pragma_update(None, "user_version", 89i64).unwrap();
    }
    assert_eq!(
        Workspace::check_upgrade_needed(&backup),
        WorkspaceUpgradeCheck::None
    );

    // 7. version == 0, version > FORMAT_VERSION, and corrupt non-SQLite files -> None.
    let uninitialized = dir.path().join("uninitialized.sqlite3");
    {
        let conn = rusqlite::Connection::open(&uninitialized).unwrap();
        conn.pragma_update(None, "user_version", 0i64).unwrap();
    }
    assert_eq!(
        Workspace::check_upgrade_needed(&uninitialized),
        WorkspaceUpgradeCheck::None
    );

    let current_version: i64 = rusqlite::Connection::open(&current)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    let future = dir.path().join("future.sqlite3");
    std::fs::copy(&current, &future).unwrap();
    {
        let conn = rusqlite::Connection::open(&future).unwrap();
        conn.pragma_update(None, "user_version", current_version + 1)
            .unwrap();
    }
    assert_eq!(
        Workspace::check_upgrade_needed(&future),
        WorkspaceUpgradeCheck::None
    );

    let corrupt = dir.path().join("corrupt.sqlite3");
    std::fs::write(&corrupt, b"not a sqlite file").unwrap();
    assert_eq!(
        Workspace::check_upgrade_needed(&corrupt),
        WorkspaceUpgradeCheck::None
    );
}
