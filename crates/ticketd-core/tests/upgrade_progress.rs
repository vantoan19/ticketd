#![allow(clippy::unwrap_used)] // Setup failures fail the test.

//! What `Workspace::open_observed` tells its caller while an old workspace is upgraded.

use std::{cell::RefCell, path::Path};

use ticketd_core::{UpgradeState, Workspace};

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
        // Backing up comes before upgrading, which comes once and last before Done.
        let upgrading = seen
            .iter()
            .position(|s| *s == UpgradeState::Upgrading)
            .unwrap();
        let last_backup = seen
            .iter()
            .rposition(|s| matches!(s, UpgradeState::BackingUp { .. }))
            .unwrap();
        assert!(last_backup < upgrading, "v{version}");
        assert_eq!(seen.len(), percents.len() + 3, "v{version}: {seen:?}");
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
    assert_eq!(after.last(), Some(&UpgradeState::Done));
    assert!(!after.contains(&UpgradeState::Waiting));
}
