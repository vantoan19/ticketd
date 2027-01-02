#![allow(clippy::unwrap_used)] // Disposable Workspace and real Git fixtures.

use std::fs;

use tempfile::TempDir;
use ticketd_core::{StorageDepth, StorageItem, WorktreeRemovalBlocker};

use super::managed_worktree_removal::removal_fixture;
use crate::support::worktree_git::git;

#[test]
fn storage_preserves_an_ignored_file_while_removing_an_ignored_directory() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    fs::write(source.join(".git/info/exclude"), "build/\n.env\n").unwrap();
    let secret = checkout.path.join(".env");
    fs::write(&secret, b"only copy").unwrap();

    let item = [StorageItem::Worktree(checkout.id)];
    let review = workspace
        .review_storage(&item, StorageDepth::Everything)
        .unwrap();
    assert_eq!(
        review.entries[0].blocker,
        Some(WorktreeRemovalBlocker::IgnoredFiles)
    );
    assert_eq!(review.entries[0].kept_paths, [".env"]);
    assert!(review.entries[0].fingerprint.is_none());
    let review = workspace
        .review_storage(&item, StorageDepth::BuildFiles)
        .unwrap();
    assert_eq!(
        review.entries[0].blocker,
        Some(WorktreeRemovalBlocker::NoBuildFiles)
    );

    let build = checkout.path.join("build");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("output"), b"generated output").unwrap();

    let review = workspace
        .review_storage(&item, StorageDepth::BuildFiles)
        .unwrap();
    assert_eq!(review.entries[0].removed_paths, ["build/"]);
    assert_eq!(review.entries[0].bytes, Some(16));
    workspace.free_storage(&review).unwrap();
    assert!(!build.exists());
    assert_eq!(fs::read(&secret).unwrap(), b"only copy");
    assert_eq!(
        fs::read(checkout.path.join("tracked.txt")).unwrap(),
        b"first"
    );
    assert_eq!(
        git(&source, &["rev-parse", "ticketd/cleanup"]),
        git(&checkout.path, &["rev-parse", "HEAD"])
    );
}

#[test]
fn stale_review_keeps_changed_folders_and_removes_unchanged_build_files() {
    use ticketd_core::{NewManagedWorktree, StorageFreed};
    use uuid::Uuid;

    let temp = TempDir::new().unwrap();
    let (mut workspace, source, first) = removal_fixture(&temp);
    let second = workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &source,
            None,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/another".into(),
            },
        )
        .unwrap();
    fs::write(source.join(".git/info/exclude"), "build/\n").unwrap();
    for checkout in [&first.path, &second.path] {
        fs::create_dir(checkout.join("build")).unwrap();
        fs::write(checkout.join("build/output"), b"original").unwrap();
    }
    let outside = temp.path().join("keep-outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("important"), b"outside bytes").unwrap();
    let link = second.path.join("build/shortcut");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    #[cfg(windows)]
    {
        let output = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(link.to_str().unwrap().trim_start_matches(r"\\?\"))
            .arg(&outside)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let first_item = StorageItem::Worktree(first.id);
    let second_item = StorageItem::Worktree(second.id);
    let review = workspace
        .review_storage(&[first_item, second_item], StorageDepth::BuildFiles)
        .unwrap();
    assert!(
        review
            .entries
            .iter()
            .all(|entry| entry.fingerprint.is_some())
    );
    fs::write(first.path.join("build/output"), b"new edit!").unwrap();
    assert_eq!(
        workspace.free_storage(&review).unwrap(),
        [
            StorageFreed::ReviewAgain { item: first_item },
            StorageFreed::Freed {
                item: second_item,
                bytes: 8
            },
        ],
    );
    assert_eq!(
        fs::read(first.path.join("build/output")).unwrap(),
        b"new edit!"
    );
    assert!(!second.path.join("build").exists());
    assert_eq!(
        fs::read(outside.join("important")).unwrap(),
        b"outside bytes"
    );
}

#[test]
fn scratch_storage_lists_only_managed_chats_and_keeps_folders_in_use() {
    use ticketd_core::{NewChat, StorageFreed, Workspace};
    use uuid::Uuid;

    let temp = TempDir::new().unwrap();
    let mut workspace = Workspace::open(temp.path().join("storage.sqlite")).unwrap();
    let root = workspace.managed_chat_folders().unwrap();
    let id = Uuid::new_v4();
    let scratch = root.join(id.to_string());
    fs::create_dir_all(&scratch).unwrap();
    fs::write(scratch.join("handwritten.txt"), b"Chat scratch file").unwrap();
    let arbitrary = root.join(Uuid::new_v4().to_string());
    fs::create_dir(&arbitrary).unwrap();
    let elsewhere = temp.path().join(Uuid::new_v4().to_string());
    fs::create_dir(&elsewhere).unwrap();

    for (path, managed, title) in [
        (&scratch, true, "Local planning notes"),
        (&arbitrary, false, "Manually selected folder"),
        (&elsewhere, true, "Different folder"),
    ] {
        workspace
            .create_chat(
                None,
                NewChat {
                    title: Some(title.into()),
                    harness: "claude-code".into(),
                    execution_folder: path.to_str().unwrap().to_owned(),
                    folder_managed: managed,
                    links: Vec::new(),
                },
            )
            .unwrap();
    }
    #[cfg(windows)]
    workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Local planning notes".into()),
                harness: "claude-code".into(),
                execution_folder: scratch.canonicalize().unwrap().to_str().unwrap().to_owned(),
                folder_managed: true,
                links: Vec::new(),
            },
        )
        .unwrap();
    let item = StorageItem::ChatFolder(id);
    workspace.measure_storage(&[item]).unwrap();
    drop(workspace);
    let mut workspace = Workspace::open(temp.path().join("storage.sqlite")).unwrap();
    let snapshot = workspace.storage().unwrap();
    assert_eq!(snapshot.rows.len(), 1);
    assert_eq!(snapshot.rows[0].item, item);
    assert_eq!(snapshot.rows[0].owner, "Local planning notes");
    assert_eq!(snapshot.rows[0].branch, None);
    assert!(snapshot.rows[0].measured_at.is_some());
    assert_eq!(snapshot.bytes, 17);
    assert_eq!(snapshot.reclaimable_bytes, 17);

    let mut other = Workspace::open(temp.path().join("other.sqlite")).unwrap();
    let cross_workspace = other
        .review_storage(&[item], StorageDepth::Everything)
        .unwrap();
    assert_eq!(
        cross_workspace.entries[0].blocker,
        Some(WorktreeRemovalBlocker::Unverified)
    );
    other.free_storage(&cross_workspace).unwrap();
    assert!(scratch.exists());

    let review = workspace
        .review_storage(&[item], StorageDepth::Everything)
        .unwrap();
    let (_, claim) = workspace.admit_managed_worktree_runtime(&scratch).unwrap();
    let claim = claim.unwrap();
    assert_eq!(
        workspace.free_storage(&review).unwrap(),
        [StorageFreed::Stayed {
            item,
            blocker: WorktreeRemovalBlocker::ActiveUse
        }],
    );
    assert!(scratch.exists());
    drop(claim);
    assert_eq!(
        workspace.free_storage(&review).unwrap(),
        [StorageFreed::Freed { item, bytes: 17 }],
    );
    assert!(workspace.storage().unwrap().rows.is_empty());
    assert!(!scratch.exists());
    assert!(root.is_dir());
    assert!(arbitrary.is_dir());
    assert!(elsewhere.is_dir());
}

#[test]
fn whole_folder_storage_review_rechecks_usage_and_keeps_the_branch() {
    use ticketd_core::StorageFreed;

    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    let item = StorageItem::Worktree(checkout.id);
    let review = workspace
        .review_storage(&[item], StorageDepth::Everything)
        .unwrap();
    let usage = workspace
        .acquire_managed_worktree_use(&checkout.path)
        .unwrap()
        .unwrap();
    assert_eq!(
        workspace.free_storage(&review).unwrap(),
        [StorageFreed::Stayed {
            item,
            blocker: WorktreeRemovalBlocker::ActiveUse
        }],
    );
    assert!(checkout.path.is_dir());
    drop(usage);
    let head = git(&checkout.path, &["rev-parse", "HEAD"]);
    assert_eq!(
        workspace.free_storage(&review).unwrap(),
        [StorageFreed::Freed { item, bytes: 5 }],
    );
    assert!(!checkout.path.exists());
    assert_eq!(git(&source, &["rev-parse", "ticketd/cleanup"]), head);
    assert!(workspace.storage().unwrap().rows.is_empty());
}

#[test]
fn storage_opens_from_saved_inventory_with_hundreds_of_live_rows() {
    use rusqlite::{Connection, params};
    use std::time::{Duration, Instant};
    use ticketd_core::Workspace;
    use uuid::Uuid;

    let temp = TempDir::new().unwrap();
    let db = temp.path().join("storage.sqlite");
    let mut workspace = Workspace::open(&db).unwrap();
    let ticket = workspace.create_ticket("Fix flaky sorting").unwrap();
    let plan = workspace.create_plan("Verify the release").unwrap();
    let mut fixture = Connection::open(&db).unwrap();
    let transaction = fixture.transaction().unwrap();
    for index in 0..2300 {
        let id = Uuid::new_v4().to_string();
        let branch = format!("ticketd/example-{index}");
        let receipt = if index < 300 {
            "{}"
        } else {
            r#"{"removed_branch":"retired"}"#
        };
        let checkout = temp.path().join(&id);
        let (owner_kind, owner_id) = match index {
            0 => ("ticket", Some(ticket.id.as_str())),
            1 => ("plan", Some(plan.id.as_str())),
            _ => ("chat", None),
        };
        transaction
            .execute(
                "INSERT INTO managed_worktrees
               (id, project_id, path, branch, creation, ready, owner_kind, owner_id)
             VALUES (?1, 'project', ?2, ?3, ?4, 1, ?5, ?6)",
                params![id, checkout.to_str(), branch, receipt, owner_kind, owner_id],
            )
            .unwrap();
        transaction.execute(
            "INSERT INTO disk_storage_measurements (kind, id, bytes, measured_at, reclaimable_bytes)
             VALUES ('worktree', ?1, 200, '2027-01-01T00:00:00Z', 100)",
            [id],
        ).unwrap();
    }
    transaction.commit().unwrap();

    let start = Instant::now();
    let snapshot = workspace.storage().unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(200),
        "Storage opened in {elapsed:?}"
    );
    assert_eq!(snapshot.rows.len(), 300);
    assert_eq!(snapshot.unmeasured, 0);
    assert_eq!(snapshot.bytes, 60_000);
    assert_eq!(snapshot.reclaimable_bytes, 30_000);
    assert!(
        snapshot
            .rows
            .iter()
            .any(|row| row.owner == "Verify the release")
    );
    assert!(
        snapshot
            .rows
            .iter()
            .any(|row| row.owner == format!("{} · Fix flaky sorting", ticket.reference))
    );
}

#[test]
fn an_ignored_directory_with_its_own_repository_stays() {
    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    fs::write(source.join(".git/info/exclude"), "build/\n").unwrap();
    let nested = checkout.path.join("build");
    fs::create_dir(&nested).unwrap();
    git(&nested, &["init", "-b", "main"]);
    fs::write(nested.join("notes"), b"separate work").unwrap();
    let item = StorageItem::Worktree(checkout.id);
    for depth in [StorageDepth::BuildFiles, StorageDepth::Everything] {
        let review = workspace.review_storage(&[item], depth).unwrap();
        assert_eq!(
            review.entries[0].blocker,
            Some(WorktreeRemovalBlocker::UnsupportedSubmodule)
        );
        assert!(review.entries[0].fingerprint.is_none());
        workspace.free_storage(&review).unwrap();
    }
    assert_eq!(fs::read(nested.join("notes")).unwrap(), b"separate work");
    assert!(nested.join(".git").is_dir());
}

#[test]
fn an_ignored_bare_repository_stays_in_reviews_made_before_and_after_it_appears() {
    use ticketd_core::{StorageFreed, Workspace};

    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    fs::write(source.join(".git/info/exclude"), "build/\n").unwrap();
    fs::create_dir(checkout.path.join("build")).unwrap();
    fs::write(checkout.path.join("build/output"), b"generated").unwrap();
    let item = StorageItem::Worktree(checkout.id);
    let depths = [StorageDepth::BuildFiles, StorageDepth::Everything];
    let earlier = depths.map(|depth| workspace.review_storage(&[item], depth).unwrap());
    assert!(
        earlier
            .iter()
            .all(|review| review.entries[0].fingerprint.is_some())
    );

    git(
        &checkout.path,
        &["clone", "--mirror", ".", "build/mirror.git"],
    );
    let mirror = checkout.path.join("build/mirror.git");
    let head = git(&mirror, &["rev-parse", "HEAD"]);
    let stayed = [StorageFreed::Stayed {
        item,
        blocker: WorktreeRemovalBlocker::UnsupportedSubmodule,
    }];
    for review in &earlier {
        assert_eq!(workspace.free_storage(review).unwrap(), stayed);
    }
    for depth in depths {
        let review = workspace.review_storage(&[item], depth).unwrap();
        assert_eq!(
            review.entries[0].blocker,
            Some(WorktreeRemovalBlocker::UnsupportedSubmodule)
        );
        assert!(review.entries[0].fingerprint.is_none());
        workspace.free_storage(&review).unwrap();
    }
    assert_eq!(git(&mirror, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read(checkout.path.join("build/output")).unwrap(),
        b"generated"
    );
}

#[test]
fn a_chat_folder_that_holds_a_bare_repository_stays() {
    use ticketd_core::{NewChat, Workspace};
    use uuid::Uuid;

    let temp = TempDir::new().unwrap();
    let mut workspace = Workspace::open(temp.path().join("storage.sqlite")).unwrap();
    // One repository in a subfolder, and one that is the Chat folder itself.
    for inside in ["mirror.git", "."] {
        let id = Uuid::new_v4();
        let scratch = workspace
            .managed_chat_folders()
            .unwrap()
            .join(id.to_string());
        fs::create_dir_all(&scratch).unwrap();
        git(&scratch, &["init", "--bare", "-b", "main", inside]);
        workspace
            .create_chat(
                None,
                NewChat {
                    title: Some("Synthetic mirror".into()),
                    harness: "claude-code".into(),
                    execution_folder: scratch.to_str().unwrap().to_owned(),
                    folder_managed: true,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let review = workspace
            .review_storage(&[StorageItem::ChatFolder(id)], StorageDepth::Everything)
            .unwrap();
        assert_eq!(
            review.entries[0].blocker,
            Some(WorktreeRemovalBlocker::UnsupportedSubmodule)
        );
        workspace.free_storage(&review).unwrap();
        assert!(scratch.join(inside).join("HEAD").is_file());
    }
}

#[test]
fn everything_reviews_build_files_when_an_ignored_file_keeps_the_checkout() {
    use ticketd_core::{NewChat, StorageFreed};
    use uuid::Uuid;

    let temp = TempDir::new().unwrap();
    let (mut workspace, source, checkout) = removal_fixture(&temp);
    fs::write(source.join(".git/info/exclude"), "build/\n.env\n").unwrap();
    let build = checkout.path.join("build");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("artifact"), b"generated").unwrap();
    let env = checkout.path.join(".env");
    fs::write(&env, b"secret").unwrap();
    let scratch_id = Uuid::new_v4();
    let scratch = workspace
        .managed_chat_folders()
        .unwrap()
        .join(scratch_id.to_string());
    fs::create_dir_all(&scratch).unwrap();
    fs::write(scratch.join("notes"), b"scratch").unwrap();
    workspace
        .create_chat(
            None,
            NewChat {
                title: Some("Synthetic planning Chat".into()),
                harness: "claude-code".into(),
                execution_folder: scratch.to_str().unwrap().to_owned(),
                folder_managed: true,
                links: Vec::new(),
            },
        )
        .unwrap();
    let first = StorageItem::Worktree(checkout.id);
    let second = StorageItem::ChatFolder(scratch_id);
    let items = [first, second];
    let review = workspace
        .review_storage(&items, StorageDepth::Everything)
        .unwrap();
    let trim = &review.entries[0];
    assert_eq!(trim.removal_depth, Some(StorageDepth::BuildFiles));
    assert_eq!(trim.blocker, Some(WorktreeRemovalBlocker::IgnoredFiles));
    assert_eq!(trim.removed_paths, ["build/"]);
    assert_eq!(trim.kept_paths, [".env"]);
    assert_eq!(trim.bytes, Some(9));
    assert_eq!(
        review.entries[1].removal_depth,
        Some(StorageDepth::Everything)
    );
    assert_eq!(
        workspace.free_storage(&review).unwrap(),
        [
            StorageFreed::Freed {
                item: first,
                bytes: 9
            },
            StorageFreed::Freed {
                item: second,
                bytes: 7
            }
        ],
    );
    assert!(!build.exists());
    assert!(!scratch.exists());
    assert_eq!(fs::read(&env).unwrap(), b"secret");
    assert_eq!(
        fs::read(checkout.path.join("tracked.txt")).unwrap(),
        b"first"
    );
    let snapshot = workspace.storage().unwrap();
    assert_eq!(snapshot.bytes, 11);
    assert_eq!(snapshot.reclaimable_bytes, 0);

    fs::create_dir(&build).unwrap();
    fs::write(build.join("artifact"), b"generated again").unwrap();
    let tracked = checkout.path.join("tracked.txt");
    fs::write(&tracked, b"unsaved edit").unwrap();
    let blocked = workspace
        .review_storage(&[first], StorageDepth::Everything)
        .unwrap();
    assert_eq!(
        blocked.entries[0].blocker,
        Some(WorktreeRemovalBlocker::LocalChanges)
    );
    assert!(blocked.entries[0].fingerprint.is_none());
    fs::write(&tracked, b"first").unwrap();

    let partial = workspace
        .review_storage(&[first], StorageDepth::Everything)
        .unwrap();
    fs::remove_file(&env).unwrap();
    assert_eq!(
        workspace.free_storage(&partial).unwrap(),
        [StorageFreed::ReviewAgain { item: first }]
    );
    assert!(build.is_dir());
    let whole = workspace
        .review_storage(&[first], StorageDepth::Everything)
        .unwrap();
    fs::write(&env, b"new secret").unwrap();
    assert_eq!(
        workspace.free_storage(&whole).unwrap(),
        [StorageFreed::ReviewAgain { item: first }]
    );
    assert_eq!(fs::read(&env).unwrap(), b"new secret");
    assert!(build.is_dir());
}
