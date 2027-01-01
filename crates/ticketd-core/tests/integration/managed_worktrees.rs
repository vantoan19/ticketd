#![allow(clippy::unwrap_used)] // Integration fixture setup and assertions.

use std::{path::Path, process::Command};

use tempfile::TempDir;
use ticketd_core::{ChatStartPicks, Error, NewChat, NewManagedWorktree, TicketPatch, Workspace};
use uuid::Uuid;

use crate::support::worktree_git::git;

#[test]
fn a_first_send_creates_the_chosen_ref_once_and_ownership_survives_reopening() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    std::fs::create_dir(&source).unwrap();
    git(&source, &["init", "-b", "main"]);
    git(
        &source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "main",
        ],
    );
    git(&source, &["branch", "another"]);
    git(
        &source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "second",
        ],
    );
    let selected_commit = git(&source, &["rev-parse", "another"]);
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let project = workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let choices = workspace.worktree_branch_choices(&source).unwrap().unwrap();
    assert_eq!(choices.default_ref, "refs/heads/main");
    assert!(
        choices
            .local_branches
            .iter()
            .any(|branch| branch == "another")
    );
    let id = Uuid::new_v4();
    let options = NewManagedWorktree {
        base_ref: "refs/heads/another".to_owned(),
        branch: "ticketd/experiment".to_owned(),
    };

    let checkout = workspace
        .create_managed_worktree(id, &source, None, &options)
        .unwrap();
    assert_eq!(checkout.project_id, project.id);
    assert_eq!(git(&checkout.path, &["rev-parse", "HEAD"]), selected_commit);
    assert_eq!(
        git(&checkout.path, &["branch", "--show-current"]),
        "ticketd/experiment"
    );
    drop(workspace);

    let mut workspace = Workspace::open(&db).unwrap();
    let retried = workspace
        .create_managed_worktree(id, &source, None, &options)
        .unwrap();
    assert_eq!(retried, checkout);
    assert_eq!(workspace.managed_worktrees().unwrap(), [checkout]);
    assert_eq!(
        git(&source, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        2
    );
}

fn repository(path: &Path) {
    std::fs::create_dir(path).unwrap();
    git(path, &["init", "-b", "main"]);
    std::fs::write(path.join("tracked.txt"), "first").unwrap();
    git(path, &["add", "tracked.txt"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--no-gpg-sign",
            "-m",
            "first",
        ],
    );
}

#[test]
fn a_worktree_attempt_rejects_a_different_requested_ticket() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let original = workspace
        .create_ticket_in_project("First ticket", Some(&project.id))
        .unwrap();
    let other = workspace
        .create_ticket_in_project("Other ticket", Some(&project.id))
        .unwrap();

    let id = Uuid::new_v4();
    let options = NewManagedWorktree {
        base_ref: "main".into(),
        branch: "ticketd/with-ticket".into(),
    };
    let checkout = workspace
        .create_managed_worktree(id, &source, Some(&original.id), &options)
        .unwrap();
    assert_eq!(checkout.ticket_id.as_deref(), Some(original.id.as_str()));
    for changed in [Some(other.id.as_str()), None] {
        assert!(matches!(
            workspace.create_managed_worktree(id, &source, changed, &options),
            Err(Error::RequestConflict(conflict)) if conflict == id.to_string()
        ));
    }

    let unlinked_id = Uuid::new_v4();
    let unlinked_options = NewManagedWorktree {
        base_ref: "main".into(),
        branch: "ticketd/without-ticket".into(),
    };
    workspace
        .create_managed_worktree(unlinked_id, &source, None, &unlinked_options)
        .unwrap();
    assert!(matches!(
        workspace.create_managed_worktree(unlinked_id, &source, Some(&original.id), &unlinked_options),
        Err(Error::RequestConflict(conflict)) if conflict == unlinked_id.to_string()
    ));
}

#[test]
fn a_worktree_retry_uses_the_requested_ticket_after_it_moves_or_is_trashed() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    let other_source = temp.path().join("other");
    repository(&source);
    std::fs::create_dir(&other_source).unwrap();
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let project = workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let other_project = workspace
        .create_project("Other", other_source.to_str().unwrap())
        .unwrap();
    let ticket = workspace
        .create_ticket_in_project("Review the checkout", Some(&project.id))
        .unwrap();
    let id = Uuid::new_v4();
    let options = NewManagedWorktree {
        base_ref: "main".into(),
        branch: "ticketd/with-ticket".into(),
    };
    let checkout = workspace
        .create_managed_worktree(id, &source, Some(&ticket.id), &options)
        .unwrap();
    workspace
        .change_ticket(
            &ticket.reference,
            TicketPatch {
                project_id: Some(Some(other_project.id)),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(
        workspace
            .create_managed_worktree(id, &source, Some(&ticket.id), &options)
            .unwrap(),
        checkout
    );

    workspace
        .set_trashed(&ticket.reference, true, None)
        .unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(&db).unwrap();
    assert_eq!(
        workspace
            .create_managed_worktree(id, &source, Some(&ticket.id), &options)
            .unwrap(),
        checkout
    );

    let unlinked_id = Uuid::new_v4();
    let unlinked_options = NewManagedWorktree {
        base_ref: "main".into(),
        branch: "ticketd/with-ineligible-ticket".into(),
    };
    let unlinked_checkout = workspace
        .create_managed_worktree(unlinked_id, &source, Some(&ticket.id), &unlinked_options)
        .unwrap();
    assert_eq!(unlinked_checkout.ticket_id, None);
    assert_eq!(
        workspace
            .create_managed_worktree(unlinked_id, &source, Some(&ticket.id), &unlinked_options)
            .unwrap(),
        unlinked_checkout
    );
    assert!(matches!(
        workspace.create_managed_worktree(unlinked_id, &source, None, &unlinked_options),
        Err(Error::RequestConflict(conflict)) if conflict == unlinked_id.to_string()
    ));

    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE managed_worktrees SET creation = json_remove(creation, '$.requested_ticket')",
        [],
    )
    .unwrap();
    assert_eq!(
        workspace
            .create_managed_worktree(id, &source, Some(&ticket.id), &options)
            .unwrap(),
        checkout
    );
    assert_eq!(
        workspace
            .create_managed_worktree(unlinked_id, &source, Some(&ticket.id), &unlinked_options)
            .unwrap(),
        unlinked_checkout
    );
}

#[test]
fn a_fresh_first_send_requires_the_id_of_a_checkout_root_and_preserves_older_receipts() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let checkout = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/reuse".into(),
            },
        )
        .unwrap();
    let chat = |folder: &Path| NewChat {
        title: Some("Review the checkout".into()),
        harness: "codex".into(),
        execution_folder: folder.to_str().unwrap().into(),
        folder_managed: false,
        links: Vec::new(),
    };
    let mut first_send = |id: &str, folder: &Path| {
        workspace.create_chat_for_first_message(
            id,
            chat(folder),
            ChatStartPicks::default(),
            "Review the checkout",
            &[],
        )
    };
    assert!(matches!(
        first_send("new-root", &checkout.path),
        Err(Error::WorktreeSelectionRequired)
    ));
    #[cfg(unix)]
    {
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(&checkout.path, &alias).unwrap();
        assert!(matches!(
            first_send("alias-root", &alias),
            Err(Error::WorktreeSelectionRequired)
        ));
    }
    let nested = checkout.path.join("nested");
    std::fs::create_dir(&nested).unwrap();
    let nested_chat = first_send("new-nested", &nested).unwrap();
    assert_eq!(Path::new(&nested_chat.execution_folder), nested);
    assert_eq!(workspace.chat_worktree_id(&nested_chat.id).unwrap(), None);

    let historical = workspace
        .create_chat(Some("historical"), chat(&checkout.path))
        .unwrap();
    let replay = workspace
        .create_chat_for_first_message(
            "historical",
            chat(&checkout.path),
            ChatStartPicks::default(),
            "Review the checkout",
            &[],
        )
        .unwrap();
    assert_eq!(replay.id, historical.id);
    assert_eq!(workspace.chat_worktree_id(&replay.id).unwrap(), None);
}

#[test]
fn nested_checkout_uses_its_exact_active_project_registration() {
    let temp = TempDir::new().unwrap();
    let outer = temp.path().join("outer");
    let nested = outer.join("nested");
    repository(&outer);
    repository(&nested);
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    workspace
        .create_project("A outer", outer.to_str().unwrap())
        .unwrap();
    let project = workspace
        .create_project("B nested", nested.to_str().unwrap())
        .unwrap();
    git(&nested, &["branch", "nested-release"]);

    let choices = workspace.worktree_branch_choices(&nested).unwrap().unwrap();
    assert!(
        choices
            .local_branches
            .contains(&"nested-release".to_owned())
    );
    let worktree = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &nested,
            None,
            &NewManagedWorktree {
                base_ref: "nested-release".into(),
                branch: "ticketd/nested".into(),
            },
        )
        .unwrap();
    assert_eq!(worktree.project_id, project.id);
    workspace.set_project_archived(&project.id, true).unwrap();
    assert!(
        workspace
            .worktree_branch_choices(&nested)
            .unwrap()
            .is_none()
    );
}

#[test]
fn project_remote_chooses_its_default_branch_in_a_fork_checkout() {
    use ticketd_core::ProjectRemoteChange;
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let commit = git(&source, &["rev-parse", "HEAD"]);
    git(
        &source,
        &[
            "remote",
            "add",
            "upstream",
            "https://example.test/team/app.git",
        ],
    );
    git(
        &source,
        &["remote", "add", "origin", "git@example.test:MyFork/app.git"],
    );
    git(
        &source,
        &["update-ref", "refs/remotes/upstream/main", &commit],
    );
    git(
        &source,
        &["update-ref", "refs/remotes/origin/stable", &commit],
    );
    git(
        &source,
        &[
            "symbolic-ref",
            "refs/remotes/upstream/HEAD",
            "refs/remotes/upstream/main",
        ],
    );
    git(
        &source,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/stable",
        ],
    );

    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    assert_eq!(
        workspace
            .worktree_branch_choices(&source)
            .unwrap()
            .unwrap()
            .default_ref,
        "refs/heads/main"
    );
    workspace
        .edit_project_with_remote(
            &project.id,
            &project.name,
            &project.path,
            ProjectRemoteChange::Set("example.test/myfork/App"),
        )
        .unwrap();
    assert_eq!(
        workspace
            .worktree_branch_choices(&source)
            .unwrap()
            .unwrap()
            .default_ref,
        "refs/remotes/origin/stable"
    );

    git(&source, &["branch", "stable"]);
    assert_eq!(
        workspace
            .worktree_branch_choices(&source)
            .unwrap()
            .unwrap()
            .default_ref,
        "refs/heads/stable"
    );
}

#[test]
fn parallel_attempts_use_their_registered_clones_and_stay_in_the_archived_inventory() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let another = temp.path().join("clone");
    git(temp.path(), &["clone", "--no-hardlinks", "source", "clone"]);
    git(&another, &["branch", "release"]);
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let project = workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    workspace
        .register_checkout(&project.id, another.to_str().unwrap())
        .unwrap();
    assert!(
        workspace
            .worktree_branch_choices(temp.path())
            .unwrap()
            .is_none()
    );
    let (one, two) = std::thread::scope(|scope| {
        let attempt = |source: &Path, reference: &str, branch: &str| {
            Workspace::open(&db)
                .unwrap()
                .create_managed_worktree(
                    Uuid::new_v4(),
                    source,
                    None,
                    &NewManagedWorktree {
                        base_ref: reference.to_owned(),
                        branch: branch.to_owned(),
                    },
                )
                .unwrap()
        };
        let source = &source;
        let another = &another;
        let one = scope.spawn(move || attempt(source, "main", "ticketd/one"));
        let two = scope.spawn(move || attempt(another, "release", "ticketd/two"));
        (one.join().unwrap(), two.join().unwrap())
    });
    assert_ne!(one.id, two.id);
    assert_ne!(one.path, two.path);
    assert_eq!(git(&source, &["branch", "--list", "ticketd/two"]), "");
    assert_eq!(git(&another, &["branch", "--list", "ticketd/one"]), "");
    workspace.set_project_archived(&project.id, true).unwrap();
    let inventory = workspace.managed_worktrees().unwrap();
    assert_eq!(inventory.len(), 2);
    assert!(inventory.contains(&one) && inventory.contains(&two));
}

#[test]
fn a_moved_or_replaced_worktree_cannot_be_reused_by_a_first_send_retry() {
    use ticketd_core::WorktreeAvailability::{Missing, Moved, Unverified};
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let id = Uuid::new_v4();
    let options = NewManagedWorktree {
        base_ref: "main".to_owned(),
        branch: "ticketd/moving".to_owned(),
    };
    let created = workspace
        .create_managed_worktree(id, &source, None, &options)
        .unwrap();
    let status = |workspace: &Workspace| {
        workspace
            .managed_worktree(id)
            .unwrap()
            .unwrap()
            .availability
    };

    let moved = temp.path().join("moved");
    std::fs::rename(&created.path, &moved).unwrap();
    assert_eq!(status(&workspace), Missing);
    std::fs::create_dir(&created.path).unwrap();
    std::fs::copy(moved.join(".git"), created.path.join(".git")).unwrap();
    assert_eq!(
        git(&created.path, &["branch", "--show-current"]),
        "ticketd/moving"
    );
    assert_eq!(status(&workspace), Unverified);
    assert!(
        workspace
            .create_managed_worktree(id, &source, None, &options)
            .is_err()
    );
    std::fs::remove_dir_all(&created.path).unwrap();

    git(&source, &["worktree", "repair", moved.to_str().unwrap()]);
    assert_eq!(status(&workspace), Moved);
}

#[cfg(unix)]
#[test]
fn successful_checkout_preserves_changes_from_a_post_checkout_hook() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let hooks = source.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    fs::write(&hook, "#!/bin/sh\nprintf configured > tracked.txt\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &source,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );

    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let options = NewManagedWorktree {
        base_ref: "main".into(),
        branch: "ticketd/configured".into(),
    };
    let id = Uuid::new_v4();
    let checkout = workspace
        .create_managed_worktree(id, &source, None, &options)
        .unwrap();
    assert_eq!(
        fs::read_to_string(checkout.path.join("tracked.txt")).unwrap(),
        "configured"
    );
    assert_eq!(
        git(&checkout.path, &["status", "--porcelain"]),
        "M tracked.txt"
    );
    drop(workspace);
    assert_eq!(
        Workspace::open(&db)
            .unwrap()
            .create_managed_worktree(id, &source, None, &options)
            .unwrap(),
        checkout
    );
}

#[cfg(unix)]
#[test]
fn interruption_after_git_registered_the_checkout_reconciles_on_retry() {
    use std::os::unix::fs::PermissionsExt;
    use ticketd_core::NewChat;

    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let hooks = source.join(".git/hooks");
    let failing_hook = hooks.join("post-checkout");
    std::fs::write(&failing_hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&failing_hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &source,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let options = NewManagedWorktree {
        base_ref: "main".to_owned(),
        branch: "ticketd/interrupted".to_owned(),
    };
    let id = Uuid::new_v4();
    let error = workspace
        .create_managed_worktree(id, &source, None, &options)
        .unwrap_err();
    assert!(error.to_string().contains("retry"));
    let registrations = git(&source, &["worktree", "list", "--porcelain"]);
    let pending = registrations
        .split("\n\n")
        .find(|registration| registration.contains("branch refs/heads/ticketd/interrupted"))
        .and_then(|registration| registration.lines().next()?.strip_prefix("worktree "))
        .map(Path::new)
        .unwrap();
    let alias = temp.path().join("pending-alias");
    std::os::unix::fs::symlink(pending, &alias).unwrap();
    let ordinary = workspace
        .create_chat(
            None,
            NewChat {
                title: None,
                harness: "codex".into(),
                execution_folder: source.to_str().unwrap().to_owned(),
                folder_managed: false,
                links: vec![],
            },
        )
        .unwrap();
    for folder in [pending, alias.as_path()] {
        let start = workspace.admit_managed_worktree_runtime(folder);
        assert!(
            start
                .unwrap_err()
                .to_string()
                .contains("still being prepared")
        );
        let selection =
            workspace.set_chat_execution_folder(&ordinary.id, folder.to_str().unwrap(), false);
        assert!(
            selection
                .unwrap_err()
                .to_string()
                .contains("still being prepared")
        );
    }
    assert_eq!(
        workspace.chat(&ordinary.id).unwrap().execution_folder,
        ordinary.execution_folder
    );
    drop(workspace);

    std::fs::remove_file(failing_hook).unwrap();
    let mut workspace = Workspace::open(&db).unwrap();
    let inventory = workspace.managed_worktrees().unwrap();
    assert_eq!(
        inventory.len(),
        1,
        "reopening reconciles the checkout before a retry"
    );
    assert_eq!(inventory[0].id, id);
    let retried = workspace
        .create_managed_worktree(id, &source, None, &options)
        .unwrap();
    assert_eq!(
        git(&source, &["worktree", "list", "--porcelain"]),
        registrations
    );
    assert_eq!(workspace.managed_worktrees().unwrap(), [retried]);
    assert!(
        workspace
            .admit_managed_worktree_runtime(&alias)
            .unwrap()
            .1
            .is_some()
    );
}

#[cfg(unix)]
#[test]
fn retry_populates_only_missing_files_in_a_registered_pending_checkout() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    fs::write(source.join("second.txt"), "second").unwrap();
    git(&source, &["add", "second.txt"]);
    git(
        &source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--no-gpg-sign",
            "-m",
            "Add another file",
        ],
    );
    let hook = source.join(".git/hooks/post-checkout");
    fs::write(
        &hook,
        "#!/bin/sh\nrm second.txt \"$(git rev-parse --git-path index)\" || exit 2\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let id = Uuid::new_v4();
    let options = NewManagedWorktree {
        base_ref: "main".to_owned(),
        branch: "ticketd/partial".to_owned(),
    };
    assert!(
        workspace
            .create_managed_worktree(id, &source, None, &options)
            .is_err()
    );
    fs::remove_file(hook).unwrap();
    let registration = git(&source, &["worktree", "list", "--porcelain"]);
    let registered = registration
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .nth(1)
        .unwrap();
    let checkout = Path::new(registered);
    let tracked = checkout.join("tracked.txt");
    let missing = checkout.join("second.txt");
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "first");
    assert!(!missing.exists());
    assert!(!Path::new(&git(checkout, &["rev-parse", "--git-path", "index"])).exists());

    let mut workspace = Workspace::open(&db).unwrap();
    assert!(workspace.managed_worktrees().unwrap().is_empty());

    for (reason, expected) in [
        ("initializing", "initialization lock"),
        ("deliberate fixture lock", "worktree is locked"),
    ] {
        git(
            &source,
            &["worktree", "lock", "--reason", reason, registered],
        );
        let error = workspace
            .create_managed_worktree(id, &source, None, &options)
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
        assert!(!missing.exists());
        let locked = git(&source, &["worktree", "list", "--porcelain"]);
        assert!(
            locked
                .lines()
                .any(|line| line == format!("locked {reason}"))
        );
        git(&source, &["worktree", "unlock", registered]);
    }

    fs::write(&tracked, "changes to preserve").unwrap();
    assert!(
        workspace
            .create_managed_worktree(id, &source, None, &options)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "changes to preserve");
    assert!(!missing.exists());
    fs::write(&tracked, "first").unwrap();

    let untracked = checkout.join("keep.txt");
    fs::write(&untracked, "untracked data").unwrap();
    assert!(
        workspace
            .create_managed_worktree(id, &source, None, &options)
            .is_err()
    );
    assert_eq!(fs::read_to_string(&untracked).unwrap(), "untracked data");
    assert!(!missing.exists());
    fs::rename(untracked, temp.path().join("saved-keep")).unwrap();

    let restored = workspace
        .create_managed_worktree(id, &source, None, &options)
        .unwrap();
    assert_eq!(restored.path, checkout);
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "first");
    assert_eq!(fs::read_to_string(&missing).unwrap(), "second");
    assert_eq!(git(checkout, &["status", "--porcelain"]), "");
    assert_eq!(
        git(&source, &["worktree", "list", "--porcelain"]),
        registration
    );
    assert_eq!(workspace.managed_worktrees().unwrap(), [restored]);
}

#[test]
fn worktree_use_and_removal_exclude_one_another_across_workspace_handles() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let checkout = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".to_owned(),
                branch: "ticketd/shared".to_owned(),
            },
        )
        .unwrap();
    let nested = checkout.path.join("nested");
    repository(&nested);
    #[cfg(unix)]
    let nested = {
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(&nested, &alias).unwrap();
        alias
    };
    #[cfg(windows)]
    let nested = {
        let alias = temp.path().join("alias");
        let result = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(alias.to_str().unwrap().trim_start_matches(r"\\?\"))
            .arg(nested.to_str().unwrap().trim_start_matches(r"\\?\"))
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        alias
    };
    let other = Workspace::open(&db).unwrap();
    assert!(!other.managed_worktree_in_use(checkout.id).unwrap());

    let usage = workspace
        .acquire_managed_worktree_use(&nested)
        .unwrap()
        .unwrap();
    let sharing = other
        .acquire_managed_worktree_use(&checkout.path)
        .unwrap()
        .unwrap();
    assert!(other.managed_worktree_in_use(checkout.id).unwrap());
    assert!(other.claim_managed_worktree_removal(checkout.id).is_err());
    drop(usage);
    assert!(other.claim_managed_worktree_removal(checkout.id).is_err());
    drop(sharing);

    let removal = other.claim_managed_worktree_removal(checkout.id).unwrap();
    assert!(workspace.acquire_managed_worktree_use(&nested).is_err());
    assert!(
        workspace
            .claim_managed_worktree_removal(checkout.id)
            .is_err()
    );
    drop(removal);
    assert!(!workspace.managed_worktree_in_use(checkout.id).unwrap());
    assert!(
        workspace
            .acquire_managed_worktree_use(&checkout.path)
            .unwrap()
            .is_some()
    );
    let removal = workspace
        .claim_managed_worktree_removal(checkout.id)
        .unwrap();
    std::fs::remove_dir_all(checkout.path.join("nested")).unwrap();
    git(
        &source,
        &[
            "worktree",
            "remove",
            checkout.path.to_str().unwrap().trim_start_matches(r"\\?\"),
        ],
    );
    drop(removal);
    // A cached picker selection cannot open the retired checkout.
    assert!(
        workspace
            .acquire_managed_worktree_use(&checkout.path)
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn a_live_child_outlasts_its_host_claim_and_exits_before_removal() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let db = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let checkout = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/child".into(),
            },
        )
        .unwrap();
    let usage = workspace
        .acquire_managed_worktree_use(&checkout.path)
        .unwrap()
        .unwrap();
    let marker = usage.prepare_child().unwrap();
    let mut child = Command::new("/bin/cat")
        .current_dir(&checkout.path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    marker.record_pid(child.id()).unwrap();
    // An abrupt desktop exit releases its OS claim but leaves the child alive.
    drop(marker);
    drop(usage);
    drop(workspace);
    let workspace = Workspace::open(&db).unwrap();
    let protected = workspace.managed_worktree_in_use(checkout.id).unwrap();
    let blocked = workspace
        .claim_managed_worktree_removal(checkout.id)
        .is_err();
    child.kill().unwrap();
    child.wait().unwrap();

    assert!(protected && blocked);
    assert!(!workspace.managed_worktree_in_use(checkout.id).unwrap());
    workspace
        .claim_managed_worktree_removal(checkout.id)
        .unwrap();
}

#[test]
fn storage_counts_ignored_output_without_treating_it_as_a_file_edit() {
    use std::{
        fs,
        time::{Duration, UNIX_EPOCH},
    };

    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    fs::write(source.join(".gitignore"), "build/\n").unwrap();
    git(&source, &["add", ".gitignore"]);
    git(
        &source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--no-gpg-sign",
            "-m",
            "ignore build output",
        ],
    );

    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let mut checkout = |branch: &str| {
        workspace
            .create_managed_worktree(
                Uuid::new_v4(),
                &source,
                None,
                &NewManagedWorktree {
                    base_ref: "main".to_owned(),
                    branch: branch.to_owned(),
                },
            )
            .unwrap()
    };
    let first = checkout("experiment-one");
    let second = checkout("experiment-two");
    let edit = |path: &Path, seconds: u64| {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    };
    for checkout in [&first, &second] {
        edit(&checkout.path.join("tracked.txt"), 1_700_000_000);
        edit(&checkout.path.join(".gitignore"), 1_700_000_100);
    }
    #[cfg(unix)]
    let name = ":new\n.txt";
    #[cfg(not(unix))]
    let name = "new.txt";
    fs::write(first.path.join(name), "new").unwrap();
    edit(&first.path.join(name), 1_700_000_200);
    fs::create_dir(first.path.join("build")).unwrap();
    fs::write(first.path.join("build/output"), [0; 1024]).unwrap();
    edit(&first.path.join("build/output"), 1_700_000_300);
    edit(&second.path.join("tracked.txt"), 1_700_000_250);
    workspace.set_project_archived(&project.id, true).unwrap();

    for (checkout, files, edited_at) in [
        (
            &first,
            [".gitignore", "tracked.txt", name, "build/output"].as_slice(),
            1_700_000_200,
        ),
        (
            &second,
            [".gitignore", "tracked.txt"].as_slice(),
            1_700_000_250,
        ),
    ] {
        // Git can change the line endings of tracked files during checkout.
        let bytes = files
            .iter()
            .map(|file| fs::metadata(checkout.path.join(file)).unwrap().len())
            .sum::<u64>();
        let measurement = workspace
            .measure_managed_worktree(checkout.id)
            .unwrap()
            .unwrap();
        assert_eq!(measurement.size_bytes, Some(bytes));
        assert!(measurement.size_complete);
        assert_eq!(
            measurement.last_file_edit.map(|date| date.timestamp()),
            Some(edited_at)
        );
        assert!(measurement.edit_complete);
    }
    assert!(
        workspace
            .managed_worktrees()
            .unwrap()
            .iter()
            .any(|entry| entry.id == first.id)
    );
}

#[test]
fn storage_excludes_external_tree_aliases_and_reports_missing_checkouts() {
    use std::fs;

    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let checkout = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".to_owned(),
                branch: "with-alias".to_owned(),
            },
        )
        .unwrap();
    let external = temp.path().join("external");
    fs::create_dir(&external).unwrap();
    fs::write(external.join("data"), [0; 8125]).unwrap();
    let alias = checkout.path.join("alias");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&external, &alias).unwrap();
        std::os::unix::fs::symlink(external.join("data"), checkout.path.join("linked-file"))
            .unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(checkout.path.join("named-pipe"))
                .status()
                .unwrap()
                .success()
        );
    }
    #[cfg(windows)]
    {
        let output = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(alias.to_str().unwrap().trim_start_matches(r"\\?\"))
            .arg(&external)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let measurement = workspace
        .measure_managed_worktree(checkout.id)
        .unwrap()
        .unwrap();
    assert_eq!(measurement.size_bytes, Some(5));
    assert!(measurement.size_complete);
    assert!(measurement.edit_complete);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let inaccessible = checkout.path.join("inaccessible");
        fs::create_dir(&inaccessible).unwrap();
        fs::write(inaccessible.join("lost"), [0; 128]).unwrap();
        let permissions = fs::metadata(&inaccessible).unwrap().permissions();
        fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o000)).unwrap();
        let can_read = fs::read_dir(&inaccessible).is_ok();
        let measurement = workspace.measure_managed_worktree(checkout.id);
        fs::set_permissions(&inaccessible, permissions).unwrap();
        let measurement = measurement.unwrap().unwrap();
        if can_read {
            assert_eq!(measurement.size_bytes, Some(133));
        } else {
            assert_eq!(measurement.size_bytes, Some(5));
            assert!(!measurement.size_complete);
            assert!(!measurement.edit_complete);
            assert_eq!(measurement.last_file_edit, None);
        }
    }

    fs::rename(&checkout.path, temp.path().join("missing-from-inventory")).unwrap();
    assert!(
        workspace
            .measure_managed_worktree(checkout.id)
            .unwrap()
            .is_none()
    );
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires a mount namespace with permission to bind mount"]
fn a_linux_bind_mount_of_a_subdirectory_is_claimed_as_worktree_use() {
    struct BoundDirectory(std::path::PathBuf);
    impl Drop for BoundDirectory {
        fn drop(&mut self) {
            let _ = Command::new("umount").arg(&self.0).status();
        }
    }

    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
    workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let checkout = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "test-bind".into(),
            },
        )
        .unwrap();
    let nested = checkout.path.join("inside");
    let alias = temp.path().join("bind alias");
    std::fs::create_dir(&nested).unwrap();
    std::fs::create_dir(&alias).unwrap();
    assert!(
        Command::new("mount")
            .arg("--bind")
            .arg(&nested)
            .arg(&alias)
            .status()
            .unwrap()
            .success()
    );
    let alias = BoundDirectory(alias);
    let usage = workspace
        .acquire_managed_worktree_use(&alias.0)
        .unwrap()
        .unwrap();
    assert!(
        workspace
            .claim_managed_worktree_removal(checkout.id)
            .is_err()
    );
    drop(usage);
    workspace
        .claim_managed_worktree_removal(checkout.id)
        .unwrap();
}

#[test]
fn two_workspace_handles_prepare_one_checkout_each_for_a_ticket_and_a_plan() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source");
    repository(&source);
    let database = temp.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&database).unwrap();
    let project = workspace
        .create_project("Project", source.to_str().unwrap())
        .unwrap();
    let ticket = workspace
        .create_ticket_in_project("Ticket", Some(&project.id))
        .unwrap();
    let plan = workspace.create_plan("Plan").unwrap();
    let owners = [
        ticketd_core::WorktreeOwner::Ticket(ticket.id),
        ticketd_core::WorktreeOwner::Plan(plan.id),
    ];
    for (owner, prefix) in owners.into_iter().zip(["ticket", "plan"]) {
        let begin = std::sync::Barrier::new(2);
        let checkouts = std::thread::scope(|scope| {
            let start = |suffix| {
                let mut workspace = Workspace::open(&database).unwrap();
                begin.wait();
                workspace
                    .prepare_owned_worktree(
                        &owner,
                        Uuid::new_v4(),
                        &source,
                        &NewManagedWorktree {
                            base_ref: "main".into(),
                            branch: format!("ticketd/{prefix}-{suffix}"),
                        },
                    )
                    .unwrap()
            };
            let left = scope.spawn(move || start("first"));
            let right = scope.spawn(move || start("second"));
            [left.join().unwrap(), right.join().unwrap()]
        });
        assert_eq!(checkouts[0], checkouts[1]);
        assert_eq!(
            workspace.managed_worktree_owner(checkouts[0].id).unwrap(),
            Some(owner)
        );
    }
    assert_eq!(workspace.managed_worktrees().unwrap().len(), 2);
    assert_eq!(
        git(&source, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        3,
    );
}
