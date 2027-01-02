#![allow(clippy::unwrap_used)] // Integration fixture setup and assertions.

use std::path::Path;
#[cfg(unix)]
use std::process::Command;

use tempfile::TempDir;
use ticketd_core::{
    ChatLink, ChatLinkKind, ChatStartPicks, ManagedWorktree, NewChat, NewManagedWorktree,
    Workspace, WorktreeOwner, WorktreeRemovalBlocker, WorktreeRemovalOutcome,
};
use uuid::Uuid;

use crate::support::worktree_git::git;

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
fn removal_keeps_the_branch_and_retires_the_checkout_from_storage() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let sibling = temp.path().join("sibling");
    git(
        &source,
        &[
            "worktree",
            "add",
            "-b",
            "sibling",
            sibling.to_str().unwrap(),
            "main",
        ],
    );
    std::fs::write(sibling.join("tracked.txt"), "unrelated edits").unwrap();
    let ticket_id = checkout.ticket_id.as_ref().unwrap();
    let chat = workspace
        .create_chat_for_first_message_in_worktree(
            "cleanup-chat",
            NewChat {
                title: Some("Work from the original checkout".into()),
                harness: "claude-code".into(),
                execution_folder: checkout.path.to_str().unwrap().into(),
                folder_managed: false,
                links: vec![ChatLink {
                    kind: ChatLinkKind::Ticket,
                    id: ticket_id.clone(),
                }],
            },
            ChatStartPicks::default(),
            "Keep my original input",
            &[],
            checkout.id,
        )
        .unwrap();
    workspace
        .save_chat_input(None, &chat.id, "Keep my original input")
        .unwrap();
    let commit = git(&checkout.path, &["rev-parse", "HEAD"]);
    let preview = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap();
    assert_eq!(preview.path, checkout.path);
    assert_eq!(preview.branch.as_deref(), Some("ticketd/cleanup"));
    assert_eq!(preview.commit.as_deref(), Some(commit.as_str()));
    assert_eq!(preview.size_bytes, Some(5));
    assert!(preview.ignored_paths.is_empty());
    assert_eq!(preview.related_chats, ["Work from the original checkout"]);
    assert!(preview.blocker.is_none());
    assert!(checkout.path.is_dir());

    let review = preview.review.unwrap();
    let result = workspace
        .remove_managed_worktree(checkout.id, &review, false)
        .unwrap();
    assert_eq!(
        result,
        WorktreeRemovalOutcome::Removed {
            branch: "ticketd/cleanup".into(),
        }
    );
    assert!(!checkout.path.exists());
    assert_eq!(
        git(&source, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        2
    );
    assert_eq!(
        std::fs::read_to_string(sibling.join("tracked.txt")).unwrap(),
        "unrelated edits"
    );
    assert_eq!(
        git(&source, &["rev-parse", "refs/heads/ticketd/cleanup"]),
        commit
    );
    let mut reopened = Workspace::open(temp.path().join("removal.sqlite3")).unwrap();
    assert!(reopened.managed_worktrees().unwrap().is_empty());
    assert_eq!(
        reopened
            .managed_worktree(checkout.id)
            .unwrap()
            .unwrap()
            .path,
        checkout.path
    );
    assert!(
        reopened
            .acquire_managed_worktree_use(&checkout.path)
            .is_err()
    );
    let original_chat = reopened.chat(&chat.id).unwrap();
    assert_eq!(original_chat.execution_folder, chat.execution_folder);
    assert_eq!(original_chat.links, chat.links);
    assert_eq!(
        reopened.chat_worktree_id(&chat.id).unwrap(),
        Some(checkout.id)
    );
    assert_eq!(
        reopened.chat_first_input_text(&chat.id).unwrap().as_deref(),
        Some("Keep my original input")
    );
    assert!(
        !reopened
            .chat_execution_folder_available(&original_chat)
            .unwrap()
    );
    assert_eq!(
        reopened
            .list_tickets()
            .unwrap()
            .into_iter()
            .find(|ticket| &ticket.id == ticket_id)
            .unwrap()
            .title,
        "Keep after checkout removal"
    );
    assert_eq!(
        reopened
            .remove_managed_worktree(checkout.id, &review, false)
            .unwrap(),
        result
    );
}

#[test]
fn retrying_a_checkout_restores_its_branch_tip_after_storage_or_manual_removal() {
    for storage_removal in [true, false] {
        let temp = TempDir::new().unwrap();
        let (mut workspace, source, checkout) = removal_fixture(&temp);
        std::fs::write(checkout.path.join("tracked.txt"), "later").unwrap();
        git(
            &checkout.path,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "--no-gpg-sign",
                "-am",
                "later",
            ],
        );
        let commit = git(&checkout.path, &["rev-parse", "HEAD"]);
        if storage_removal {
            let review = workspace
                .preview_managed_worktree_removal(checkout.id)
                .unwrap()
                .review
                .unwrap();
            assert!(matches!(
                workspace
                    .remove_managed_worktree(checkout.id, &review, false)
                    .unwrap(),
                WorktreeRemovalOutcome::Removed { .. }
            ));
        } else {
            std::fs::remove_dir_all(&checkout.path).unwrap();
        }
        assert!(!checkout.path.exists());
        drop(workspace);

        let mut reopened = Workspace::open(temp.path().join("removal.sqlite3")).unwrap();
        let restored = reopened
            .create_managed_worktree(
                checkout.id,
                &source,
                checkout.ticket_id.as_deref(),
                &NewManagedWorktree {
                    base_ref: "main".into(),
                    branch: checkout.branch.clone(),
                },
            )
            .unwrap();
        assert_eq!(restored, checkout);
        assert_eq!(
            git(&restored.path, &["branch", "--show-current"]),
            checkout.branch
        );
        assert_eq!(git(&restored.path, &["rev-parse", "HEAD"]), commit);
        assert_eq!(
            std::fs::read_to_string(restored.path.join("tracked.txt")).unwrap(),
            "later"
        );
    }
}

fn chat_in_worktree(workspace: &mut Workspace, checkout: &ManagedWorktree) -> ticketd_core::Chat {
    let chat = workspace
        .create_chat_for_first_message_in_worktree(
            "first-chat",
            NewChat {
                title: Some("Original work".into()),
                harness: "claude-code".into(),
                execution_folder: checkout.path.to_str().unwrap().into(),
                folder_managed: false,
                links: vec![],
            },
            ChatStartPicks::default(),
            "First input",
            &[],
            checkout.id,
        )
        .unwrap();
    workspace
        .save_chat_input(None, &chat.id, "First input")
        .unwrap();
    chat
}

#[test]
fn chat_folder_recovery_rejects_a_replaced_original_worktree() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let chat = chat_in_worktree(&mut workspace, &checkout);
    let moved = temp.path().join("retained-checkout");
    let can_start = || {
        (
            workspace.chat_can_request_execution_folder(&chat).unwrap(),
            workspace
                .chat_can_request_execution_folder_batch(std::slice::from_ref(&chat))
                .unwrap()[&chat.id],
        )
    };
    assert_eq!(can_start(), (true, true));
    std::fs::rename(&checkout.path, &moved).unwrap();
    assert_eq!(can_start(), (true, true));

    std::fs::create_dir(&checkout.path).unwrap();
    let replacement = checkout.path.join("keep.txt");
    std::fs::write(&replacement, "unrelated data").unwrap();
    assert_eq!(can_start(), (false, false));
    assert!(workspace.prepare_chat_execution_folder(&chat).is_err());
    assert_eq!(
        std::fs::read_to_string(replacement).unwrap(),
        "unrelated data"
    );
    let recovered = workspace
        .set_chat_execution_folder(&chat.id, source.to_str().unwrap(), false)
        .unwrap();

    assert!(
        workspace
            .set_chat_execution_folder(&chat.id, checkout.path.to_str().unwrap(), false)
            .is_err()
    );
    assert_eq!(
        workspace.chat(&chat.id).unwrap().execution_folder,
        recovered.execution_folder
    );
    assert_eq!(
        workspace.chat_worktree_id(&chat.id).unwrap(),
        Some(checkout.id)
    );
    assert_eq!(
        workspace
            .chat_first_input_text(&chat.id)
            .unwrap()
            .as_deref(),
        Some("First input")
    );
}

#[test]
fn chat_folder_recovery_verifies_the_checkout_git_link() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let chat = chat_in_worktree(&mut workspace, &checkout);
    let link = checkout.path.join(".git");
    assert!(workspace.chat_execution_folder_available(&chat).unwrap());

    let admin = git(&checkout.path, &["rev-parse", "--git-dir"]);
    let name = Path::new(&admin).file_name().unwrap().to_str().unwrap();
    std::fs::write(
        &link,
        format!("gitdir: ../../removal-source/.git/worktrees/{name}\r\n"),
    )
    .unwrap();
    assert!(workspace.chat_execution_folder_available(&chat).unwrap());
    workspace
        .reuse_managed_worktree(checkout.id, &checkout.path)
        .unwrap();

    std::fs::write(
        &link,
        format!("gitdir: {}\n", source.join(".git").display()),
    )
    .unwrap();
    assert!(!workspace.chat_execution_folder_available(&chat).unwrap());
}

#[test]
fn portable_export_keeps_chat_history_and_omits_managed_checkout_metadata() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let chat = chat_in_worktree(&mut workspace, &checkout);

    let portable = workspace.export().unwrap();
    assert_eq!(portable["chats"][0]["id"], chat.id);
    assert_eq!(
        portable["chats"][0]["execution_folder"],
        serde_json::Value::Null
    );
    assert_eq!(portable["chat_messages"][0]["text"], "First input");

    workspace
        .set_chat_execution_folder(&chat.id, source.to_str().unwrap(), false)
        .unwrap();
    let portable = workspace.export().unwrap();
    assert_eq!(
        portable["chats"][0]["execution_folder"],
        source.to_str().unwrap()
    );
    assert_eq!(portable["chat_messages"][0]["text"], "First input");
    assert_eq!(
        workspace.chat_worktree_id(&chat.id).unwrap(),
        Some(checkout.id)
    );
}

#[test]
fn portable_export_hides_a_nested_worktree_alias_and_preserves_an_ordinary_folder() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    std::fs::create_dir(checkout.path.join("nested")).unwrap();
    let alias = temp.path().join("linked-folder");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&checkout.path, &alias).unwrap();
    #[cfg(windows)]
    {
        let path = checkout.path.to_str().unwrap();
        let target = path.strip_prefix(r"\\?\").unwrap_or(path);
        let output = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(&alias)
            .arg(target)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "could not create junction: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let aliased_folder = alias.join("nested");

    for (folder, expected) in [
        (aliased_folder.as_path(), serde_json::Value::Null),
        (&source, serde_json::json!(source.to_str().unwrap())),
    ] {
        let chat = workspace
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "claude-code".into(),
                    execution_folder: folder.to_str().unwrap().into(),
                    folder_managed: false,
                    links: vec![],
                },
            )
            .unwrap();
        assert_eq!(chat.execution_folder, folder.to_str().unwrap());
        let export = workspace.export().unwrap();
        let saved_chat = export["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|saved| saved["id"] == chat.id)
            .unwrap();
        assert_eq!(saved_chat["execution_folder"], expected);
    }
}

#[test]
fn removal_recovers_after_git_succeeds_before_the_receipt_is_saved() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let database = temp.path().join("removal.sqlite3");
    let other = rusqlite::Connection::open(&database).unwrap();
    other
        .execute_batch(
            "CREATE TRIGGER refuse_removal_receipt BEFORE UPDATE ON managed_worktrees
             WHEN json_extract(NEW.creation, '$.removed_branch') IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'test receipt failure'); END;",
        )
        .unwrap();

    let review = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap()
        .review
        .unwrap();
    assert!(
        workspace
            .remove_managed_worktree(checkout.id, &review, false)
            .is_err()
    );
    assert!(!checkout.path.exists());
    assert!(
        !git(&source, &["worktree", "list", "--porcelain"])
            .contains("branch refs/heads/ticketd/cleanup")
    );
    drop(workspace);

    other
        .execute_batch("DROP TRIGGER refuse_removal_receipt")
        .unwrap();
    let mut workspace = Workspace::open(database).unwrap();

    // The same path can be repopulated before ticketd restarts. Neither
    // inventory nor replay may treat that folder as the one Git removed.
    std::fs::create_dir(&checkout.path).unwrap();
    std::fs::write(checkout.path.join("replacement"), "keep").unwrap();
    assert_eq!(workspace.managed_worktrees().unwrap().len(), 1);
    assert!(!matches!(
        workspace
            .remove_managed_worktree(checkout.id, &review, false)
            .unwrap(),
        WorktreeRemovalOutcome::Removed { .. }
    ));
    assert_eq!(
        std::fs::read_to_string(checkout.path.join("replacement")).unwrap(),
        "keep"
    );
    std::fs::rename(&checkout.path, temp.path().join("saved-replacement")).unwrap();

    assert!(workspace.managed_worktrees().unwrap().is_empty());
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &review, false)
            .unwrap(),
        WorktreeRemovalOutcome::Removed {
            branch: "ticketd/cleanup".into()
        }
    );
    assert_eq!(
        git(&source, &["rev-parse", "refs/heads/ticketd/cleanup"]),
        git(&source, &["rev-parse", "main"])
    );
}

pub(super) fn removal_fixture(temp: &TempDir) -> (Workspace, std::path::PathBuf, ManagedWorktree) {
    let source = temp.path().join("removal-source");
    repository(&source);
    let mut workspace = Workspace::open(temp.path().join("removal.sqlite3")).unwrap();
    let project = workspace
        .create_project("Example", source.to_str().unwrap())
        .unwrap();
    let ticket = workspace
        .create_ticket_in_project("Keep after checkout removal", Some(&project.id))
        .unwrap();
    let checkout = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            Some(&ticket.id),
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/cleanup".into(),
            },
        )
        .unwrap();
    (workspace, source, checkout)
}

#[test]
fn removal_blocks_hidden_tracked_edits_even_if_git_status_looks_clean() {
    let temp = TempDir::new().unwrap();
    let (workspace, _, checkout) = removal_fixture(&temp);
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        git(&checkout.path, &["update-index", flag, "tracked.txt"]);
        std::fs::write(checkout.path.join("tracked.txt"), "valuable edits").unwrap();
        assert!(git(&checkout.path, &["status", "--porcelain"]).is_empty());
        let preview = workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap();
        assert_eq!(
            preview.blocker,
            Some(WorktreeRemovalBlocker::HiddenIndexChanges)
        );
        assert!(preview.review.is_none());
        assert!(checkout.path.join("tracked.txt").exists());
        std::fs::write(checkout.path.join("tracked.txt"), "first").unwrap();
        git(
            &checkout.path,
            &[
                "update-index",
                &format!("--no-{}", &flag[2..]),
                "tracked.txt",
            ],
        );
    }
}

#[test]
fn removal_rechecks_ignored_paths_branch_and_worktree_use() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let original_commit = git(&checkout.path, &["rev-parse", "HEAD"]);
    let review = |workspace: &Workspace| {
        workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap()
    };
    let name = if cfg!(windows) { ".env" } else { ".env\nlocal" };
    std::fs::write(source.join(".git/info/exclude"), ".env*\ndist/\n").unwrap();
    std::fs::write(checkout.path.join(name), "private").unwrap();
    let preview = review(&workspace);
    let display = if cfg!(windows) {
        ".env"
    } else {
        ".env\\nlocal"
    };
    assert_eq!(preview.ignored_paths, [display]);
    let first = preview.review.unwrap();
    assert!(
        workspace
            .remove_managed_worktree(checkout.id, &first, false)
            .is_err()
    );

    let other = Workspace::open(temp.path().join("removal.sqlite3")).unwrap();
    let lease = other
        .acquire_managed_worktree_use(&checkout.path)
        .unwrap()
        .unwrap();
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::ActiveUse)
    );
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &first, true)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );
    drop(lease);

    std::fs::create_dir(checkout.path.join("dist")).unwrap();
    std::fs::write(checkout.path.join("dist/bundle"), "first output").unwrap();
    assert_eq!(review(&workspace).ignored_paths, [display, "dist/"]);
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &first, true)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );
    let second = review(&workspace).review.unwrap();
    std::fs::write(checkout.path.join("dist/new-bundle"), "another file").unwrap();
    assert_eq!(review(&workspace).ignored_paths, [display, "dist/"]);
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &second, true)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );

    let third = review(&workspace).review.unwrap();
    git(
        &checkout.path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "ahead of main",
        ],
    );
    assert_ne!(
        review(&workspace).commit.as_deref(),
        Some(original_commit.as_str())
    );
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &third, true)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );
    let fourth = review(&workspace).review.unwrap();
    git(&checkout.path, &["switch", "-c", "other-keep"]);
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &fourth, true)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );

    let preview = review(&workspace);
    assert_eq!(preview.branch.as_deref(), Some("other-keep"));
    let last = preview.review.unwrap();
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &last, true)
            .unwrap(),
        WorktreeRemovalOutcome::Removed {
            branch: "other-keep".into()
        }
    );
    assert!(!checkout.path.exists());
    assert_eq!(
        git(&source, &["rev-parse", "refs/heads/other-keep"]),
        git(&source, &["rev-parse", "refs/heads/ticketd/cleanup"])
    );
}

#[test]
fn removal_requires_review_when_ignored_bytes_change_at_the_same_size_and_edit_time() {
    use std::fs::{self, FileTimes};
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    fs::write(source.join(".git/info/exclude"), "dist/\n").unwrap();
    fs::create_dir(checkout.path.join("dist")).unwrap();
    let file = checkout.path.join("dist/output");
    fs::write(&file, "first").unwrap();
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let review = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap()
        .review
        .unwrap();

    fs::write(&file, "later").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), modified);
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &review, true)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "later");
}

#[test]
fn removal_explains_local_changes_operations_and_lost_identity() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let review = |workspace: &Workspace| {
        workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap()
    };
    let first = review(&workspace).review.unwrap();
    std::fs::write(checkout.path.join("untracked.txt"), "keep").unwrap();
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::LocalChanges)
    );
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &first, false)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );
    git(&checkout.path, &["add", "untracked.txt"]);
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::LocalChanges)
    );
    git(&checkout.path, &["reset", "--hard", "HEAD"]);
    std::fs::write(checkout.path.join("tracked.txt"), "unstaged").unwrap();
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::LocalChanges)
    );
    git(&checkout.path, &["reset", "--hard", "HEAD"]);

    let path = checkout.path.to_str().unwrap().trim_start_matches(r"\\?\");
    git(
        &source,
        &["worktree", "lock", "--reason", "fixture lock", path],
    );
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::GitLocked)
    );
    git(&source, &["worktree", "unlock", path]);
    let merge_head = git(
        &checkout.path,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "MERGE_HEAD",
        ],
    );
    std::fs::write(&merge_head, git(&checkout.path, &["rev-parse", "HEAD"])).unwrap();
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::GitOperation)
    );
    std::fs::remove_file(merge_head).unwrap();
    git(&checkout.path, &["switch", "--detach"]);
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::DetachedHead)
    );
    git(&checkout.path, &["switch", "ticketd/cleanup"]);

    let moved = temp.path().join("saved");
    std::fs::rename(&checkout.path, &moved).unwrap();
    std::fs::create_dir(&checkout.path).unwrap();
    std::fs::copy(moved.join(".git"), checkout.path.join(".git")).unwrap();
    assert_eq!(
        review(&workspace).blocker,
        Some(WorktreeRemovalBlocker::Unverified)
    );
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &first, false)
            .unwrap(),
        WorktreeRemovalOutcome::ReviewAgain
    );
    assert!(checkout.path.exists());
    assert!(moved.join("tracked.txt").exists());
}

#[cfg(unix)]
#[test]
fn inventory_reloads_a_pending_checkout_that_another_process_finished() {
    use std::{
        env, fs,
        os::unix::fs::PermissionsExt,
        thread,
        time::{Duration, Instant},
    };

    const FIXTURE_ROOT: &str = "TICKETD_TEST_STALE_WORKTREE_INVENTORY";
    if let Some(root) = env::var_os(FIXTURE_ROOT) {
        let root = Path::new(&root);
        let temp = TempDir::new_in(root).unwrap();
        let (mut workspace, source, first) = removal_fixture(&temp);
        let hooks = source.join(".git/hooks");
        let hook = hooks.join("post-checkout");
        fs::create_dir_all(&hooks).unwrap();
        fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        git(
            &source,
            &["config", "core.hooksPath", hooks.to_str().unwrap()],
        );
        let id = Uuid::from_u128(u128::MAX); // Sorts after the first worktree.
        let options = NewManagedWorktree {
            base_ref: "main".into(),
            branch: "ticketd/pending".into(),
        };
        assert!(
            workspace
                .create_managed_worktree(id, &source, None, &options)
                .is_err()
        );
        fs::remove_file(hook).unwrap();

        let db = temp.path().join("removal.sqlite3");
        let other = rusqlite::Connection::open(&db).unwrap();
        other
            .execute_batch(
                "CREATE TRIGGER refuse_second_finish BEFORE UPDATE OF ready ON managed_worktrees
             WHEN OLD.ready = 1
             BEGIN SELECT RAISE(ABORT, 'checkout was already finished'); END;",
            )
            .unwrap();
        fs::write(root.join("armed"), first.path.to_str().unwrap()).unwrap();
        thread::scope(|scope| {
            let inventory = scope.spawn(|| Workspace::open(&db).unwrap().managed_worktrees());
            let start = Instant::now();
            while !root.join("snapshot").exists() {
                assert!(
                    start.elapsed() < Duration::from_secs(30),
                    "inventory never reached its first Git verification"
                );
                thread::sleep(Duration::from_millis(10));
            }
            let finished = workspace.create_managed_worktree(id, &source, None, &options);
            fs::write(root.join("reconciled"), "").unwrap();
            assert_eq!(
                inventory.join().unwrap().unwrap(),
                [first, finished.unwrap()]
            );
        });
        return;
    }

    run_with_git_wrapper(
        "inventory_reloads_a_pending_checkout_that_another_process_finished",
        FIXTURE_ROOT,
        r#"#!/bin/sh
root="$TICKETD_TEST_STALE_WORKTREE_INVENTORY"
if [ -f "$root/armed" ] && [ "$PWD" = "$(cat "$root/armed")" ]; then
    rm "$root/armed"
    touch "$root/snapshot"
    attempts=0
    while [ ! -f "$root/reconciled" ]; do
        [ "$attempts" -lt 3000 ] || exit 2
        attempts=$((attempts + 1))
        sleep 0.01
    done
fi
exec "$TICKETD_TEST_REMOVAL_REAL_GIT" "$@"
"#,
    );
}

#[cfg(unix)]
#[test]
fn partial_git_removal_keeps_its_receipt_until_the_remaining_folder_is_moved() {
    use std::{fs, os::unix::fs::PermissionsExt};

    if rustix::process::geteuid().is_root() {
        return;
    }
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let admin = git(&checkout.path, &["rev-parse", "--git-dir"]);
    fs::write(source.join(".git/info/exclude"), "dist/\n").unwrap();
    let leftover = checkout.path.join("dist");
    fs::create_dir(&leftover).unwrap();
    fs::write(leftover.join("output"), "keep for review").unwrap();
    fs::set_permissions(&leftover, fs::Permissions::from_mode(0o555)).unwrap();
    let review = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap()
        .review
        .unwrap();
    let outcome = workspace.remove_managed_worktree(checkout.id, &review, true);
    // Restore permissions even when an assertion about Git's behavior fails.
    fs::set_permissions(&leftover, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!Path::new(&admin).exists());
    assert!(
        !git(&source, &["worktree", "list", "--porcelain"])
            .contains("branch refs/heads/ticketd/cleanup")
    );
    assert!(matches!(
        outcome.unwrap(),
        WorktreeRemovalOutcome::PartialRemoval { details } if !details.is_empty()
    ));
    assert_eq!(
        fs::read_to_string(leftover.join("output")).unwrap(),
        "keep for review"
    );
    drop(workspace);

    let mut workspace = Workspace::open(temp.path().join("removal.sqlite3")).unwrap();
    let preview = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap();
    assert_eq!(
        preview.blocker,
        Some(WorktreeRemovalBlocker::PartialRemoval)
    );
    assert!(preview.review.is_none());
    assert_eq!(workspace.managed_worktrees().unwrap().len(), 1);
    let outcome = workspace
        .remove_managed_worktree(checkout.id, &review, true)
        .unwrap();
    assert!(matches!(
        outcome,
        WorktreeRemovalOutcome::PartialRemoval { .. }
    ));
    let preserved = temp.path().join("preserved");
    fs::rename(&checkout.path, &preserved).unwrap();
    let preview = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap();
    assert_eq!(preview.blocker, Some(WorktreeRemovalBlocker::Removed));
    assert_eq!(preview.branch.as_deref(), Some("ticketd/cleanup"));
    assert_eq!(
        workspace
            .remove_managed_worktree(checkout.id, &review, true)
            .unwrap(),
        WorktreeRemovalOutcome::Removed {
            branch: "ticketd/cleanup".into()
        }
    );
    assert!(workspace.managed_worktrees().unwrap().is_empty());
    assert_eq!(
        fs::read_to_string(preserved.join("dist/output")).unwrap(),
        "keep for review"
    );
    assert_eq!(
        git(&source, &["rev-parse", "refs/heads/ticketd/cleanup"]),
        git(&source, &["rev-parse", "main"])
    );
}

#[cfg(unix)]
#[test]
fn removal_reports_git_refusal_and_can_retry_after_a_fresh_review() {
    use std::{env, fs};

    const FIXTURE_ROOT: &str = "TICKETD_TEST_WORKTREE_REMOVAL_RACE";
    if let Some(root) = env::var_os(FIXTURE_ROOT) {
        let temp = TempDir::new_in(root).unwrap();
        let (mut workspace, source, checkout) = removal_fixture(&temp);
        git(&source, &["config", "status.showUntrackedFiles", "no"]);
        let preview = |workspace: &Workspace| {
            workspace
                .preview_managed_worktree_removal(checkout.id)
                .unwrap()
        };
        let first = preview(&workspace).review.unwrap();
        let result = workspace
            .remove_managed_worktree(checkout.id, &first, false)
            .unwrap();
        assert!(
            matches!(result, WorktreeRemovalOutcome::GitRefused { details } if !details.is_empty())
        );
        assert_eq!(
            preview(&workspace).blocker,
            Some(WorktreeRemovalBlocker::LocalChanges)
        );
        assert_eq!(workspace.managed_worktrees().unwrap().len(), 1);
        let arriving_file = checkout.path.join("arrived-during-removal");
        assert!(arriving_file.is_file());
        fs::remove_file(arriving_file).unwrap();
        let next = preview(&workspace).review.unwrap();
        assert!(matches!(
            workspace
                .remove_managed_worktree(checkout.id, &next, false)
                .unwrap(),
            WorktreeRemovalOutcome::Removed { .. }
        ));
        return;
    }

    // Real Git checks for untracked data that arrives after ticketd's last scan.
    run_with_git_wrapper(
        "removal_reports_git_refusal_and_can_retry_after_a_fresh_review",
        FIXTURE_ROOT,
        r#"#!/bin/sh
previous=
operation=
for argument in "$@"; do
    if [ "$previous" = worktree ] && [ "$argument" = remove ]; then
        operation=remove
    fi
    previous="$argument"
done
if [ "$operation" = remove ] && [ ! -e "$TICKETD_TEST_WORKTREE_REMOVAL_RACE/attempted" ]; then
    case "$previous" in
        "$TICKETD_TEST_WORKTREE_REMOVAL_RACE"/*) ;;
        *) exit 2 ;;
    esac
    : > "$TICKETD_TEST_WORKTREE_REMOVAL_RACE/attempted"
    : > "$previous/arrived-during-removal"
fi
exec "$TICKETD_TEST_REMOVAL_REAL_GIT" "$@"
"#,
    );
}

#[cfg(unix)]
#[test]
fn removal_requires_review_when_the_attached_branch_changes_during_checks() {
    use std::{env, fs};
    const FIXTURE_ROOT: &str = "TICKETD_TEST_LATE_BRANCH_ROOT";
    if let Some(root) = env::var_os(FIXTURE_ROOT) {
        let root = Path::new(&root);
        let temp = TempDir::new_in(root).unwrap();
        let (mut workspace, source, checkout) = removal_fixture(&temp);
        git(&source, &["branch", "replacement", "ticketd/cleanup"]);
        let preview = workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap();
        assert_eq!(preview.branch.as_deref(), Some("ticketd/cleanup"));
        fs::write(root.join("armed"), checkout.path.to_str().unwrap()).unwrap();
        assert_eq!(
            workspace
                .remove_managed_worktree(checkout.id, &preview.review.unwrap(), false)
                .unwrap(),
            WorktreeRemovalOutcome::ReviewAgain
        );
        let fresh = workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap();
        assert_eq!(fresh.branch.as_deref(), Some("replacement"));
        assert_eq!(fresh.commit, preview.commit);
        assert_eq!(
            workspace
                .remove_managed_worktree(checkout.id, &fresh.review.unwrap(), false)
                .unwrap(),
            WorktreeRemovalOutcome::Removed {
                branch: "replacement".into()
            }
        );
        assert_eq!(
            git(&source, &["rev-parse", "replacement"]),
            git(&source, &["rev-parse", "ticketd/cleanup"])
        );
        return;
    }

    // Keep the commit and the checkout files identical while changing only HEAD.
    run_with_git_wrapper(
        "removal_requires_review_when_the_attached_branch_changes_during_checks",
        FIXTURE_ROOT,
        r#"#!/bin/sh
case " $* " in
    *" status --porcelain=v1 "*)
        armed="$TICKETD_TEST_LATE_BRANCH_ROOT/armed"
        if [ -f "$armed" ]; then
            "$TICKETD_TEST_REMOVAL_REAL_GIT" "$@" || exit $?
            checkout=$(cat "$armed") || exit 2
            case "$checkout" in
                "$TICKETD_TEST_LATE_BRANCH_ROOT"/*) ;;
                *) exit 2 ;;
            esac
            rm "$armed"
            exec "$TICKETD_TEST_REMOVAL_REAL_GIT" -C "$checkout" symbolic-ref HEAD refs/heads/replacement
        fi
        ;;
esac
exec "$TICKETD_TEST_REMOVAL_REAL_GIT" "$@"
"#,
    );
}

#[cfg(unix)]
#[test]
fn removal_requires_review_for_ignored_data_that_arrives_during_git_checks() {
    use std::{env, fs};
    const FIXTURE_ROOT: &str = "TICKETD_TEST_LATE_IGNORED_ROOT";
    if let Some(root) = env::var_os(FIXTURE_ROOT) {
        let root = Path::new(&root);
        let temp = TempDir::new_in(root).unwrap();
        let (mut workspace, source, checkout) = removal_fixture(&temp);
        fs::write(source.join(".git/info/exclude"), "dist/\n").unwrap();
        fs::create_dir(checkout.path.join("dist")).unwrap();
        fs::write(checkout.path.join("dist/first"), "reviewed").unwrap();
        let preview = workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap();
        assert_eq!(preview.ignored_paths, ["dist/"]);
        fs::write(root.join("armed"), checkout.path.to_str().unwrap()).unwrap();
        assert_eq!(
            workspace
                .remove_managed_worktree(checkout.id, &preview.review.unwrap(), true)
                .unwrap(),
            WorktreeRemovalOutcome::ReviewAgain
        );
        assert_eq!(
            fs::read_to_string(checkout.path.join("dist/late")).unwrap(),
            "new data"
        );
        return;
    }

    run_with_git_wrapper(
        "removal_requires_review_for_ignored_data_that_arrives_during_git_checks",
        FIXTURE_ROOT,
        r#"#!/bin/sh
case " $* " in
    *" status --porcelain=v1 "*)
        armed="$TICKETD_TEST_LATE_IGNORED_ROOT/armed"
        if [ -f "$armed" ]; then
            "$TICKETD_TEST_REMOVAL_REAL_GIT" "$@" || exit $?
            checkout=$(cat "$armed") || exit 2
            case "$checkout" in
                "$TICKETD_TEST_LATE_IGNORED_ROOT"/*) ;;
                *) exit 2 ;;
            esac
            rm "$armed"
            printf "new data" > "$checkout/dist/late"
            exit $?
        fi
        ;;
esac
exec "$TICKETD_TEST_REMOVAL_REAL_GIT" "$@"
"#,
    );
}

#[cfg(unix)]
fn run_with_git_wrapper(test: &str, fixture_root: &str, script: &str) {
    use std::{env, fs, os::unix::fs::PermissionsExt};
    let temp = TempDir::new().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let wrapper = root.join("git");
    fs::write(&wrapper, script).unwrap();
    fs::set_permissions(wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let original_path = env::var_os("PATH").unwrap();
    let path =
        env::join_paths(std::iter::once(root.clone()).chain(env::split_paths(&original_path)))
            .unwrap();
    let real_git = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap();
    assert!(real_git.status.success());
    let real_git = String::from_utf8(real_git.stdout).unwrap();
    let outcome = Command::new(env::current_exe().unwrap())
        .args(["--exact", &format!("managed_worktree_removal::{test}")])
        .env("PATH", path)
        .env(fixture_root, &root)
        .env("TICKETD_TEST_REMOVAL_REAL_GIT", real_git.trim_end())
        .output()
        .unwrap();
    assert!(
        outcome.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&outcome.stdout),
        String::from_utf8_lossy(&outcome.stderr)
    );
}

#[cfg(unix)]
#[test]
fn removal_does_not_follow_an_ignored_symbolic_link() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let external = temp.path().join("external");
    std::fs::create_dir(&external).unwrap();
    std::fs::write(external.join("keep.txt"), "outside this checkout").unwrap();
    std::fs::write(source.join(".git/info/exclude"), ".alias\n").unwrap();
    symlink(&external, checkout.path.join(".alias")).unwrap();

    let preview = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap();
    assert_eq!(preview.ignored_paths, [".alias"]);
    assert_eq!(preview.size_bytes, Some(5));
    assert!(matches!(
        workspace
            .remove_managed_worktree(checkout.id, &preview.review.unwrap(), true)
            .unwrap(),
        WorktreeRemovalOutcome::Removed { .. }
    ));
    assert_eq!(
        std::fs::read_to_string(external.join("keep.txt")).unwrap(),
        "outside this checkout"
    );
}

#[test]
fn removal_blocks_a_checkout_with_a_git_submodule_entry() {
    let temp = TempDir::new().unwrap();
    let (workspace, _, checkout) = removal_fixture(&temp);
    let head = git(&checkout.path, &["rev-parse", "HEAD"]);
    let gitlink = format!("160000,{head},dependency");
    git(
        &checkout.path,
        &["update-index", "--add", "--cacheinfo", &gitlink],
    );
    git(
        &checkout.path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "--no-gpg-sign",
            "-m",
            "gitlink",
        ],
    );
    let preview = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap();
    assert_eq!(
        preview.blocker,
        Some(WorktreeRemovalBlocker::UnsupportedSubmodule)
    );
    assert!(preview.review.is_none());
    assert!(checkout.path.exists());
}

#[test]
fn a_cleaned_up_tickets_checkout_takes_its_branch_as_it_is_now() {
    // What happened to the branch, and what a crash left behind.
    for case in [
        "moved",
        "gone",
        "no receipt",
        "moved mid-restore",
        "gone mid-restore",
    ] {
        let temp = TempDir::new().unwrap();
        let source = temp.path().join("removal-source");
        repository(&source);
        let db = temp.path().join("removal.sqlite3");
        let mut workspace = Workspace::open(&db).unwrap();
        let project = workspace
            .create_project("Example", source.to_str().unwrap())
            .unwrap();
        let ticket = workspace
            .create_ticket_in_project("Start again", Some(&project.id))
            .unwrap();
        let owner = WorktreeOwner::Ticket(ticket.id.clone());
        let checkout = workspace
            .prepare_owned_worktree(
                &owner,
                Uuid::new_v4(),
                &source,
                &NewManagedWorktree {
                    base_ref: "main".into(),
                    branch: "ticketd/cleanup".into(),
                },
            )
            .unwrap();
        let commit = |message: &str| {
            git(&source, &["config", "user.name", "Fixture"]);
            git(&source, &["config", "user.email", "fixture@example.test"]);
            git(&source, &["config", "commit.gpgSign", "false"]);
            git(&source, &["commit", "--allow-empty", "-m", message]);
            git(&source, &["rev-parse", "HEAD"])
        };
        let preview = workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap();
        workspace
            .remove_managed_worktree(checkout.id, &preview.review.unwrap(), false)
            .unwrap();
        let newer = commit("newer");
        let fault = rusqlite::Connection::open(&db).unwrap();
        match case {
            "moved" => {
                git(&source, &["branch", "-f", &checkout.branch, &newer]);
            }
            "gone" => {
                git(&source, &["branch", "-D", &checkout.branch]);
            }
            "no receipt" => {
                fault
                    .execute(
                        "UPDATE managed_worktrees SET creation = json_remove(
                           json_set(creation, '$.removing_branch', branch),
                           '$.removed_branch', '$.removed_at')",
                        [],
                    )
                    .unwrap();
                git(&source, &["branch", "-f", &checkout.branch, &newer]);
            }
            _ => {
                let reference = format!("refs/heads/{}", checkout.branch);
                if case == "gone mid-restore" {
                    git(&source, &["update-ref", "-d", &reference]);
                }
                // The restore stops after Git registered the folder, before that is saved.
                fault
                    .execute_batch(
                        "CREATE TRIGGER stop_restore BEFORE UPDATE OF creation ON managed_worktrees
                         WHEN json_extract(NEW.creation, '$.restoring.admin') IS NOT NULL
                         BEGIN SELECT RAISE(ABORT, 'interrupted recovery'); END;",
                    )
                    .unwrap();
                assert!(workspace.restore_owned_worktree(&owner).is_err(), "{case}");
                fault.execute_batch("DROP TRIGGER stop_restore").unwrap();
                let newest = commit("newest");
                git(&source, &["update-ref", &reference, &newest]);
            }
        }
        let expected = if case == "gone" {
            newer.clone()
        } else {
            git(&source, &["rev-parse", &checkout.branch])
        };

        let restored = workspace.restore_owned_worktree(&owner).unwrap().unwrap();
        assert_eq!(restored.path, checkout.path, "{case}");
        assert_eq!(restored.branch, checkout.branch, "{case}");
        assert_eq!(
            git(&restored.path, &["rev-parse", "HEAD"]),
            expected,
            "{case}"
        );
        assert_eq!(git(&source, &["rev-parse", &checkout.branch]), expected);
    }
}

#[test]
fn recovery_names_a_missing_branch_another_checkout_and_an_occupied_path() {
    for blocker in ["branch", "branch moved", "other checkout", "occupied path"] {
        let temp = TempDir::new().unwrap();
        let (mut workspace, source, checkout) = removal_fixture(&temp);
        let commit = git(&checkout.path, &["rev-parse", "HEAD"]);
        let preview = workspace
            .preview_managed_worktree_removal(checkout.id)
            .unwrap();
        workspace
            .remove_managed_worktree(checkout.id, &preview.review.unwrap(), false)
            .unwrap();
        let other = temp.path().join("other-checkout");
        match blocker {
            "branch" => {
                git(&source, &["branch", "-D", &checkout.branch]);
            }
            "branch moved" => {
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
                        "advanced",
                    ],
                );
                git(&source, &["branch", "-f", &checkout.branch, "main"]);
            }
            "other checkout" => {
                git(
                    &source,
                    &["worktree", "add", other.to_str().unwrap(), &checkout.branch],
                );
            }
            "occupied path" => {
                std::fs::create_dir(&checkout.path).unwrap();
                std::fs::write(checkout.path.join("local.txt"), "keep").unwrap();
            }
            _ => unreachable!(),
        }
        let message = workspace
            .restore_managed_worktree(checkout.id)
            .unwrap_err()
            .to_string();
        match blocker {
            "branch" => {
                assert!(
                    message.contains(&checkout.branch) && message.contains("gone"),
                    "{message}"
                );
                assert!(!checkout.path.exists());
                git(&source, &["branch", &checkout.branch, &commit]);
            }
            "branch moved" => {
                assert!(message.contains("different commit"), "{message}");
                assert!(!checkout.path.exists());
                assert_eq!(
                    git(&source, &["rev-parse", &checkout.branch]),
                    git(&source, &["rev-parse", "main"]),
                );
                git(&source, &["branch", "-f", &checkout.branch, &commit]);
            }
            "other checkout" => {
                assert!(
                    message.contains("already checked out") && message.contains("other-checkout"),
                    "{message}"
                );
                assert!(!checkout.path.exists());
                assert_eq!(git(&other, &["rev-parse", "HEAD"]), commit);
                git(&source, &["worktree", "remove", other.to_str().unwrap()]);
            }
            "occupied path" => {
                assert!(message.contains("is taken"), "{message}");
                assert_eq!(
                    std::fs::read_to_string(checkout.path.join("local.txt")).unwrap(),
                    "keep"
                );
                std::fs::remove_dir_all(&checkout.path).unwrap();
            }
            _ => unreachable!(),
        }
        let restored = workspace.restore_managed_worktree(checkout.id).unwrap();
        assert_eq!(restored, checkout);
        assert_eq!(git(&checkout.path, &["rev-parse", "HEAD"]), commit);
    }
}

#[test]
fn an_interrupted_restore_finishes_missing_files_without_discarding_new_data() {
    let temp = TempDir::new().unwrap();
    let (workspace, _, checkout) = removal_fixture(&temp);
    let commit = git(&checkout.path, &["rev-parse", "HEAD"]);
    std::fs::remove_dir_all(&checkout.path).unwrap();
    let db = temp.path().join("removal.sqlite3");
    let fault = rusqlite::Connection::open(&db).unwrap();
    fault
        .execute_batch(
            "CREATE TRIGGER refuse_final_restore BEFORE UPDATE OF creation ON managed_worktrees
         WHEN json_extract(OLD.creation, '$.restoring') IS NOT NULL
          AND json_extract(NEW.creation, '$.restoring') IS NULL
         BEGIN SELECT RAISE(ABORT, 'interrupted recovery'); END;",
        )
        .unwrap();
    assert!(
        workspace
            .restore_managed_worktree(checkout.id)
            .unwrap_err()
            .to_string()
            .contains("interrupted recovery")
    );
    assert_eq!(git(&checkout.path, &["rev-parse", "HEAD"]), commit);
    std::fs::remove_file(checkout.path.join("tracked.txt")).unwrap();
    std::fs::write(checkout.path.join("new.txt"), "keep").unwrap();
    fault
        .execute_batch("DROP TRIGGER refuse_final_restore")
        .unwrap();
    drop(workspace);

    let reopened = Workspace::open(&db).unwrap();
    assert!(reopened.restore_managed_worktree(checkout.id).is_err());
    assert_eq!(
        std::fs::read_to_string(checkout.path.join("new.txt")).unwrap(),
        "keep"
    );
    assert!(!checkout.path.join("tracked.txt").exists());
    std::fs::remove_file(checkout.path.join("new.txt")).unwrap();

    let restored = reopened.restore_managed_worktree(checkout.id).unwrap();
    assert_eq!(restored, checkout);
    assert_eq!(git(&checkout.path, &["rev-parse", "HEAD"]), commit);
    assert_eq!(
        std::fs::read_to_string(checkout.path.join("tracked.txt")).unwrap(),
        "first"
    );
}

#[test]
fn opening_a_worktree_backup_under_another_workspace_cannot_recreate_the_original_folder() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let chat = chat_in_worktree(&mut workspace, &checkout);
    let commit = git(&checkout.path, &["rev-parse", "HEAD"]);
    let preview = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap();
    workspace
        .remove_managed_worktree(checkout.id, &preview.review.unwrap(), false)
        .unwrap();
    let backup = temp.path().join("backup.sqlite3");
    workspace.backup(&backup).unwrap();

    let renamed_workspace = temp.path().join("other.sqlite3");
    Workspace::restore(&renamed_workspace, &backup).unwrap();
    let other = Workspace::open(&renamed_workspace).unwrap();
    let copied = other.chat(&chat.id).unwrap();
    assert_eq!(
        other.chat_worktree_id(&copied.id).unwrap(),
        Some(checkout.id)
    );
    assert!(!other.chat_can_request_execution_folder(&copied).unwrap());
    assert!(
        other
            .prepare_chat_execution_folder(&copied)
            .unwrap_err()
            .to_string()
            .contains("different Workspace")
    );
    assert!(!checkout.path.exists());
    assert_eq!(git(&source, &["rev-parse", &checkout.branch]), commit);

    workspace.prepare_chat_execution_folder(&chat).unwrap();
    assert!(workspace.chat_execution_folder_available(&chat).unwrap());
    assert!(!other.chat_can_request_execution_folder(&copied).unwrap());
}

#[test]
fn existing_worktree_ownership_follows_the_original_chat_after_upgrade() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, _, checkout) = removal_fixture(&temp);
    let chat = chat_in_worktree(&mut workspace, &checkout);
    let db = temp.path().join("removal.sqlite3");
    let commit = git(&checkout.path, &["rev-parse", "HEAD"]);
    drop(workspace);
    let legacy = rusqlite::Connection::open(&db).unwrap();
    legacy
        .execute_batch(
            "DROP VIEW disk_storage_worktree_policy;
         DROP TRIGGER disk_storage_ticket_created;
         DROP TRIGGER disk_storage_ticket_transition;
         DROP TRIGGER disk_storage_plan_created;
         DROP TRIGGER disk_storage_plan_archive;
         DROP TABLE disk_storage_ticket_times;
         DROP TABLE disk_storage_plan_times;
         DROP TABLE disk_storage_worktree_preferences;
         DROP TABLE disk_storage_cleanup_pass;
         DROP INDEX managed_worktrees_storage_inventory;
         DROP INDEX chats_storage_managed_folder;
         DROP TABLE disk_storage_measurements;
         DROP INDEX managed_worktrees_single_owner;
         ALTER TABLE managed_worktrees DROP COLUMN owner_id;
         ALTER TABLE managed_worktrees DROP COLUMN owner_kind;
         ALTER TABLE managed_worktrees DROP COLUMN owner_root;
         DELETE FROM workspace_migrations
           WHERE id IN ('managed-worktrees-owners', 'disk-storage-inventory', 'disk-storage-cleanup');",
        )
        .unwrap();
    drop(legacy);

    let upgraded = Workspace::open(&db).unwrap();
    assert_eq!(
        upgraded.managed_worktree_owner(checkout.id).unwrap(),
        Some(ticketd_core::WorktreeOwner::Chat(chat.id.clone())),
    );
    assert_eq!(
        upgraded.chat_worktree_id(&chat.id).unwrap(),
        Some(checkout.id)
    );
    assert_eq!(
        upgraded.managed_worktrees().unwrap(),
        std::slice::from_ref(&checkout)
    );
    let inventory = upgraded.storage().unwrap();
    assert_eq!(
        inventory.rows[0].item,
        ticketd_core::StorageItem::Worktree(checkout.id)
    );
    assert_eq!(
        Some(inventory.rows[0].owner.as_str()),
        chat.title.as_deref()
    );
    assert_eq!(git(&checkout.path, &["rev-parse", "HEAD"]), commit);
}

#[test]
fn recovery_finishes_a_git_registration_interrupted_before_head_was_written() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let review = workspace
        .preview_managed_worktree_removal(checkout.id)
        .unwrap();
    workspace
        .remove_managed_worktree(checkout.id, &review.review.unwrap(), false)
        .unwrap();
    let db = temp.path().join("removal.sqlite3");
    let fault = rusqlite::Connection::open(&db).unwrap();
    fault
        .execute_batch(
            "CREATE TRIGGER refuse_git_registration BEFORE UPDATE OF creation ON managed_worktrees
         WHEN json_extract(OLD.creation, '$.restoring.admin') IS NULL
          AND json_extract(NEW.creation, '$.restoring.admin') IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'interrupted Git registration'); END;",
        )
        .unwrap();
    assert!(
        workspace
            .restore_managed_worktree(checkout.id)
            .unwrap_err()
            .to_string()
            .contains("interrupted Git registration")
    );
    let admin = git(&checkout.path, &["rev-parse", "--absolute-git-dir"]);
    std::fs::remove_file(Path::new(&admin).join("HEAD")).unwrap();
    fault
        .execute_batch("DROP TRIGGER refuse_git_registration")
        .unwrap();
    drop(workspace);

    let reopened = Workspace::open(&db).unwrap();
    reopened.finish_interrupted_worktree_operations().unwrap();
    assert_eq!(
        reopened.managed_worktree(checkout.id).unwrap(),
        Some(checkout.clone())
    );
    assert_eq!(
        git(&checkout.path, &["branch", "--show-current"]),
        checkout.branch
    );
    assert_eq!(
        git(&checkout.path, &["rev-parse", "HEAD"]),
        git(&source, &["rev-parse", "main"])
    );
    assert_eq!(
        git(&source, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        2
    );
}

#[test]
fn recovery_keeps_a_manually_deleted_worktrees_staged_index() {
    let temp = TempDir::new().unwrap();
    let (workspace, _, checkout) = removal_fixture(&temp);
    let admin = git(&checkout.path, &["rev-parse", "--absolute-git-dir"]);
    std::fs::write(checkout.path.join("tracked.txt"), "staged work").unwrap();
    git(&checkout.path, &["add", "tracked.txt"]);
    let index = Path::new(&admin).join("index");
    let before = std::fs::read(&index).unwrap();
    std::fs::remove_dir_all(&checkout.path).unwrap();

    let report = workspace
        .restore_managed_worktree(checkout.id)
        .unwrap_err()
        .to_string();
    assert!(report.contains("staged changes"), "{report}");
    assert!(!checkout.path.exists());
    assert_eq!(std::fs::read(index).unwrap(), before);
}
