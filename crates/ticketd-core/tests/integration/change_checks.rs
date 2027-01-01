#![allow(clippy::unwrap_used, clippy::panic)] // Setup and assertions that fail fail the test.

//! What a requested change did to its target, read from the target itself.

use std::{path::Path, process::Command};

use ticketd_core::{ChangeCheck, ChangeTarget, DocumentPatch, Workspace};

fn workspace() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    (dir, workspace)
}

fn body(text: &str) -> DocumentPatch {
    DocumentPatch {
        body: Some(text.into()),
        ..DocumentPatch::default()
    }
}

#[test]
fn a_document_counts_as_changed_only_when_its_contents_differ_from_the_request() {
    let (_dir, mut workspace) = workspace();
    let document = workspace
        .create_document(Some("Spec"), "Retry once.")
        .unwrap();
    let target = ChangeTarget::Document {
        id: document.id.clone(),
    };
    let baseline = workspace.capture_change_baseline(&target).unwrap();

    assert_eq!(
        workspace.check_change(&baseline).unwrap(),
        ChangeCheck::Unchanged
    );
    workspace
        .change_document(&document.id, body("Retry twice."))
        .unwrap();
    let ChangeCheck::DocumentChanged { revision } = workspace.check_change(&baseline).unwrap()
    else {
        panic!("the edit was not seen");
    };
    assert!(!revision.is_empty());

    // Putting the words back leaves nothing to record.
    workspace
        .change_document(&document.id, body("Retry once."))
        .unwrap();
    assert_eq!(
        workspace.check_change(&baseline).unwrap(),
        ChangeCheck::Unchanged
    );
}

#[test]
fn a_document_in_trash_cannot_be_verified() {
    let (_dir, mut workspace) = workspace();
    let document = workspace.create_document(None, "Retry once.").unwrap();
    let target = ChangeTarget::Document {
        id: document.id.clone(),
    };
    let baseline = workspace.capture_change_baseline(&target).unwrap();
    workspace.set_document_trashed(&document.id, true).unwrap();

    assert!(matches!(
        workspace.check_change(&baseline).unwrap(),
        ChangeCheck::Unverifiable { .. }
    ));
    assert!(workspace.capture_change_baseline(&target).is_err());
}

fn git(folder: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .current_dir(folder)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", folder.join(".test-global-git-config"))
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {arguments:?}");
}

fn repository() -> (tempfile::TempDir, ChangeTarget) {
    let folder = tempfile::tempdir().unwrap();
    git(folder.path(), &["init", "--template=", "-q"]);
    std::fs::write(folder.path().join("retry.rs"), "once").unwrap();
    git(folder.path(), &["add", "retry.rs"]);
    git(folder.path(), &["commit", "-qm", "start"]);
    let target = ChangeTarget::Folder {
        path: folder.path().to_owned(),
    };
    (folder, target)
}

fn folder_change(check: ChangeCheck) -> (Vec<String>, Vec<String>, Vec<String>) {
    let ChangeCheck::FolderChanged {
        commits,
        committed,
        uncommitted,
        ..
    } = check
    else {
        panic!("expected a change, got {check:?}");
    };
    (commits, committed, uncommitted)
}

#[test]
fn an_implementation_is_what_the_folder_gained_since_the_request() {
    let (_dir, workspace) = workspace();
    let (folder, target) = repository();
    // Work already in the folder is not the request's result.
    std::fs::write(folder.path().join("notes.txt"), "mine").unwrap();
    let baseline = workspace.capture_change_baseline(&target).unwrap();
    assert_eq!(
        workspace.check_change(&baseline).unwrap(),
        ChangeCheck::Unchanged
    );

    std::fs::write(folder.path().join("retry.rs"), "twice").unwrap();
    git(folder.path(), &["commit", "-qam", "retry twice"]);
    let (commits, committed, uncommitted) =
        folder_change(workspace.check_change(&baseline).unwrap());
    assert_eq!(commits.len(), 1);
    assert_eq!(committed, ["retry.rs"]);
    assert!(uncommitted.is_empty());
}

#[test]
fn a_partial_implementation_shows_what_is_still_uncommitted() {
    let (_dir, workspace) = workspace();
    let (folder, target) = repository();
    std::fs::write(folder.path().join("notes.txt"), "mine").unwrap();
    let baseline = workspace.capture_change_baseline(&target).unwrap();

    std::fs::write(folder.path().join("retry.rs"), "half").unwrap();
    std::fs::write(folder.path().join("new file.rs"), "half").unwrap();

    let (commits, committed, uncommitted) =
        folder_change(workspace.check_change(&baseline).unwrap());
    assert!(commits.is_empty() && committed.is_empty());
    assert_eq!(uncommitted, ["new file.rs", "retry.rs"]);
}

#[test]
fn a_folder_that_cannot_be_compared_is_not_reported_as_changed() {
    let (_dir, workspace) = workspace();
    let plain = tempfile::tempdir().unwrap();
    let target = ChangeTarget::Folder {
        path: plain.path().to_owned(),
    };
    let baseline = workspace.capture_change_baseline(&target).unwrap();
    std::fs::write(plain.path().join("retry.rs"), "twice").unwrap();
    assert!(matches!(
        workspace.check_change(&baseline).unwrap(),
        ChangeCheck::Unverifiable { .. }
    ));

    // Rewritten history no longer says what the request added.
    let (folder, target) = repository();
    let baseline = workspace.capture_change_baseline(&target).unwrap();
    git(
        folder.path(),
        &["commit", "-q", "--amend", "-m", "rewritten"],
    );
    assert!(matches!(
        workspace.check_change(&baseline).unwrap(),
        ChangeCheck::Unverifiable { .. }
    ));
}

#[test]
fn unreadable_git_settings_are_reported_for_new_and_existing_change_checks() {
    let (_dir, workspace) = workspace();
    let (folder, target) = repository();
    let before = workspace.capture_change_baseline(&target).unwrap();
    let config = folder.path().join(".git/config");
    let valid = std::fs::read(&config).unwrap();
    std::fs::write(&config, "[broken section\n").unwrap();

    let ChangeCheck::Unverifiable { reason } = workspace.check_change(&before).unwrap() else {
        panic!("a folder with invalid Git settings cannot be checked");
    };
    assert!(
        reason.contains("could not read Git hook settings"),
        "{reason}"
    );
    let failed = workspace.capture_change_baseline(&target).unwrap();
    std::fs::write(config, valid).unwrap();
    let ChangeCheck::Unverifiable { reason } = workspace.check_change(&failed).unwrap() else {
        panic!("repairing Git cannot recover the original baseline");
    };
    assert!(reason.contains("request the change again"), "{reason}");
    assert!(
        reason.contains("could not read Git hook settings"),
        "{reason}"
    );
}
