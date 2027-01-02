#![allow(clippy::unwrap_used)] // Disposable Workspace and Git assertions.

use std::{fs, path::PathBuf};

use chrono::{Duration, Utc};
use tempfile::TempDir;
use ticketd_core::{
    ManagedWorktree, NewManagedWorktree, Status, StorageItem, Ticket, TicketPatch, Workspace,
    WorktreeOwner,
};
use uuid::Uuid;

use crate::support::worktree_git::git;

struct Fixture {
    temp: TempDir,
    workspace: Workspace,
    repo: PathBuf,
    ticket: Ticket,
    checkout: ManagedWorktree,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]);
        git(&repo, &["config", "user.name", "Fixture"]);
        git(&repo, &["config", "user.email", "fixture@example.test"]);
        git(&repo, &["config", "commit.gpgSign", "false"]);
        fs::write(repo.join("tracked"), "saved\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "Initial"]);
        let mut workspace = Workspace::open(temp.path().join("workspace.sqlite3")).unwrap();
        let project = workspace
            .create_project("Repo", repo.to_str().unwrap())
            .unwrap();
        let ticket = workspace
            .create_ticket_in_project("Work", Some(&project.id))
            .unwrap();
        let checkout = workspace
            .prepare_owned_worktree(
                &WorktreeOwner::Ticket(ticket.id.clone()),
                Uuid::new_v4(),
                &repo,
                &NewManagedWorktree {
                    base_ref: "main".into(),
                    branch: "ticketd/finished".into(),
                },
            )
            .unwrap();
        Self {
            temp,
            workspace,
            repo,
            ticket,
            checkout,
        }
    }

    fn finish(&mut self, status: Status) {
        self.workspace
            .change_ticket(
                &self.ticket.reference,
                TicketPatch {
                    status: Some(status),
                    ..TicketPatch::default()
                },
            )
            .unwrap();
    }
}

#[test]
fn finished_ticket_waits_seven_days_and_reopens_at_the_same_checkout() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    let row = fixture
        .workspace
        .storage()
        .unwrap()
        .rows
        .into_iter()
        .find(|row| row.item == StorageItem::Worktree(fixture.checkout.id))
        .unwrap();
    let due = row.cleanup_at.unwrap();
    assert!((due - Utc::now() - Duration::days(7)).num_seconds().abs() <= 1);
    let commit = git(&fixture.checkout.path, &["rev-parse", "HEAD"]);
    fixture
        .workspace
        .tidy_storage(due - Duration::hours(1))
        .unwrap();
    assert!(fixture.checkout.path.is_dir());
    fixture.workspace.tidy_storage(due).unwrap();
    assert!(!fixture.checkout.path.exists());
    assert_eq!(
        git(&fixture.repo, &["rev-parse", "ticketd/finished"]),
        commit
    );

    let mut reopened = Workspace::open(fixture.temp.path().join("workspace.sqlite3")).unwrap();
    reopened
        .record_ticket_opened(&fixture.ticket.reference, due)
        .unwrap();
    assert!(!fixture.checkout.path.exists());
    let restored = reopened
        .restore_managed_worktree(fixture.checkout.id)
        .unwrap();
    assert_eq!(restored.path, fixture.checkout.path);
    assert_eq!(restored.branch, fixture.checkout.branch);
    assert_eq!(git(&restored.path, &["rev-parse", "HEAD"]), commit);
}

#[test]
fn reopening_a_finished_ticket_resets_grace_while_reading_or_editing_does_not() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Canceled);
    let original = fixture.workspace.storage().unwrap().rows[0]
        .cleanup_at
        .unwrap();
    fixture
        .workspace
        .show_ticket(&fixture.ticket.reference)
        .unwrap();
    fixture
        .workspace
        .change_ticket(
            &fixture.ticket.reference,
            TicketPatch {
                title: Some("Updated title".into()),
                ..TicketPatch::default()
            },
        )
        .unwrap();
    assert_eq!(
        fixture.workspace.storage().unwrap().rows[0].cleanup_at,
        Some(original)
    );

    let opened = original - Duration::hours(1);
    fixture
        .workspace
        .record_ticket_opened(&fixture.ticket.reference, opened)
        .unwrap();
    fixture.workspace.tidy_storage(original).unwrap();
    assert!(fixture.checkout.path.is_dir());
    fixture
        .workspace
        .tidy_storage(opened + Duration::days(7))
        .unwrap();
    assert!(!fixture.checkout.path.exists());
}

#[test]
fn duplicate_ticket_cleanup_uses_the_terminal_kind() {
    let mut fixture = Fixture::new();
    let canonical = fixture.workspace.create_ticket("Canonical").unwrap();
    fixture
        .workspace
        .mark_duplicate(&fixture.ticket.reference, &canonical.reference, None)
        .unwrap();
    let due = fixture.workspace.storage().unwrap().rows[0]
        .cleanup_at
        .unwrap();
    fixture.workspace.tidy_storage(due).unwrap();
    assert!(!fixture.checkout.path.exists());
    assert_eq!(
        fixture
            .workspace
            .show_ticket(&fixture.ticket.reference)
            .unwrap()
            .status,
        Status::Duplicate
    );
}

#[test]
fn archived_plans_and_accepted_plan_reports_start_the_same_grace() {
    let mut fixture = Fixture::new();
    let archived = fixture.workspace.create_plan("Archived Plan").unwrap();
    let accepted = fixture.workspace.create_plan("Accepted Plan").unwrap();
    let mut checkouts = Vec::new();
    for plan in [&archived, &accepted] {
        checkouts.push(
            fixture
                .workspace
                .prepare_owned_worktree(
                    &WorktreeOwner::Plan(plan.id.clone()),
                    Uuid::new_v4(),
                    &fixture.repo,
                    &NewManagedWorktree {
                        base_ref: "main".into(),
                        branch: format!("ticketd/plan-{}", plan.id),
                    },
                )
                .unwrap(),
        );
    }
    fixture
        .workspace
        .change_plan(&archived.id, None, Some(true))
        .unwrap();
    let accepted_at = Utc::now();
    fixture
        .workspace
        .record_plan_report_accepted(&accepted.id, accepted_at)
        .unwrap();
    fixture
        .workspace
        .tidy_storage(accepted_at + Duration::days(6))
        .unwrap();
    assert!(checkouts.iter().all(|checkout| checkout.path.exists()));
    fixture
        .workspace
        .tidy_storage(accepted_at + Duration::days(7))
        .unwrap();
    assert!(checkouts.iter().all(|checkout| !checkout.path.exists()));
    assert!(fixture.checkout.path.is_dir());
}

#[test]
fn cleanup_can_remove_ignored_build_directories_but_keeps_a_single_ignored_file() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    fs::write(fixture.repo.join(".git/info/exclude"), "build/\n.env\n").unwrap();
    let build = fixture.checkout.path.join("build");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("output"), "generated").unwrap();
    let secret = fixture.checkout.path.join(".env");
    fs::write(&secret, "keep this").unwrap();

    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert!(!build.exists());
    assert_eq!(fs::read_to_string(secret).unwrap(), "keep this");
    assert_eq!(
        git(&fixture.checkout.path, &["branch", "--show-current"]),
        "ticketd/finished"
    );
}

#[test]
fn keep_persists_and_only_an_hourly_pass_can_remove_after_unkeeping() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    fixture
        .workspace
        .keep_worktree(fixture.checkout.id, true)
        .unwrap();
    let database = fixture.temp.path().join("workspace.sqlite3");
    let mut second = Workspace::open(&database).unwrap();
    let now = Utc::now() + Duration::days(8);
    assert!(second.storage().unwrap().rows[0].keep);
    assert_eq!(second.storage().unwrap().rows[0].cleanup_at, None);
    second.tidy_storage(now).unwrap();
    assert!(fixture.checkout.path.is_dir());

    fixture
        .workspace
        .keep_worktree(fixture.checkout.id, false)
        .unwrap();
    let ran = fixture
        .workspace
        .tidy_storage(now + Duration::minutes(59))
        .unwrap();
    assert!(!ran);
    assert!(fixture.checkout.path.is_dir());
    let ran = fixture
        .workspace
        .tidy_storage(now + Duration::hours(1))
        .unwrap();
    assert!(ran);
    assert!(!fixture.checkout.path.exists());
}

#[test]
fn chosen_chat_delegate_and_legacy_worktrees_have_no_automatic_date() {
    let mut fixture = Fixture::new();
    fixture
        .workspace
        .reuse_managed_worktree(fixture.checkout.id, &fixture.checkout.path)
        .unwrap();
    fixture.finish(Status::Done);
    let delegate = fixture
        .workspace
        .prepare_owned_worktree(
            &WorktreeOwner::Delegate("delegate".into()),
            Uuid::new_v4(),
            &fixture.repo,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/delegate".into(),
            },
        )
        .unwrap();
    let legacy = fixture
        .workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &fixture.repo,
            Some(&fixture.ticket.id),
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/legacy".into(),
            },
        )
        .unwrap();

    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert!(
        fixture
            .workspace
            .storage()
            .unwrap()
            .rows
            .iter()
            .all(|row| row.cleanup_at.is_none())
    );
    for checkout in [fixture.checkout, delegate, legacy] {
        assert!(checkout.path.is_dir());
        assert_eq!(
            git(&checkout.path, &["branch", "--show-current"]),
            checkout.branch
        );
    }
}

fn assert_cleanup_keeps(setup: impl FnOnce(&Fixture)) {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    let commit = git(&fixture.repo, &["rev-parse", &fixture.checkout.branch]);
    setup(&fixture);
    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert!(fixture.checkout.path.is_dir());
    assert_eq!(
        git(&fixture.repo, &["rev-parse", &fixture.checkout.branch]),
        commit
    );
}

#[test]
fn modified_file_keeps_checkout() {
    assert_cleanup_keeps(|fixture| {
        fs::write(fixture.checkout.path.join("tracked"), "modified").unwrap();
    });
}

#[test]
fn staged_file_keeps_checkout() {
    assert_cleanup_keeps(|fixture| {
        fs::write(fixture.checkout.path.join("tracked"), "staged").unwrap();
        git(&fixture.checkout.path, &["add", "tracked"]);
    });
}

#[test]
fn untracked_file_keeps_checkout() {
    assert_cleanup_keeps(|fixture| {
        fs::write(fixture.checkout.path.join("only-copy"), "unsaved").unwrap();
    });
}

#[test]
fn detached_commit_keeps_checkout() {
    assert_cleanup_keeps(|fixture| {
        git(&fixture.checkout.path, &["checkout", "--detach"]);
        git(
            &fixture.checkout.path,
            &["commit", "--allow-empty", "-m", "Only on detached HEAD"],
        );
    });
}

#[test]
fn merge_in_progress_keeps_checkout() {
    assert_cleanup_keeps(|fixture| {
        let commit = git(&fixture.checkout.path, &["rev-parse", "HEAD"]);
        let merge_head = git(
            &fixture.checkout.path,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "MERGE_HEAD",
            ],
        );
        fs::write(merge_head, format!("{commit}\n")).unwrap();
    });
}

#[test]
fn running_agent_keeps_checkout() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    let usage = fixture
        .workspace
        .acquire_managed_worktree_use(&fixture.checkout.path)
        .unwrap()
        .unwrap();
    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert!(fixture.checkout.path.is_dir());
    drop(usage);
}

#[test]
fn admission_refuses_a_shortfall_before_reserving_a_branch_or_folder() {
    use ticketd_core::{Error, PreparedWorktree, WorktreePrepareBlocker};

    let mut fixture = Fixture::new();
    let target_volume = fixture.checkout.path.parent().unwrap().to_owned();
    fixture.workspace = fixture.workspace.with_worktree_space_probe(move |root| {
        assert_eq!(root, target_volume);
        Ok(4_999_999_999)
    });
    let options = NewManagedWorktree {
        base_ref: "main".into(),
        branch: "ticketd/refused".into(),
    };
    let id = Uuid::new_v4();
    let refs = git(
        &fixture.repo,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    );
    let entries = fs::read_dir(fixture.checkout.path.parent().unwrap())
        .unwrap()
        .count();
    let error = fixture
        .workspace
        .create_managed_worktree(id, &fixture.repo, None, &options)
        .unwrap_err();
    assert!(matches!(
        error,
        Error::WorktreeDiskNearlyFull {
            free: 4_999_999_999
        }
    ));
    let owner = WorktreeOwner::Delegate("waiting".into());
    assert_eq!(
        fixture
            .workspace
            .prepare_worktree(&owner, id, &fixture.repo, &options, &[])
            .unwrap(),
        PreparedWorktree::NotYet(WorktreePrepareBlocker::DiskNearlyFull {
            free: 4_999_999_999
        }),
    );
    assert!(fixture.workspace.managed_worktree(id).unwrap().is_none());
    assert_eq!(
        fs::read_dir(fixture.checkout.path.parent().unwrap())
            .unwrap()
            .count(),
        entries
    );
    assert_eq!(
        git(
            &fixture.repo,
            &["for-each-ref", "--format=%(refname) %(objectname)"]
        ),
        refs
    );
}

#[test]
fn low_space_reclaims_a_recently_finished_checkout_and_accepts_exactly_five_gb() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    let finished = fixture.checkout.path.clone();
    fixture.workspace = fixture.workspace.with_worktree_space_probe(move |_| {
        Ok(if finished.exists() {
            4_999_999_999
        } else {
            5_000_000_000
        })
    });
    let checkout = fixture
        .workspace
        .create_managed_worktree(
            Uuid::new_v4(),
            &fixture.repo,
            None,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/new-chat".into(),
            },
        )
        .unwrap();
    assert!(checkout.path.is_dir());
    assert!(!fixture.checkout.path.exists());
    assert_eq!(
        git(&fixture.repo, &["rev-parse", &fixture.checkout.branch]),
        git(&checkout.path, &["rev-parse", "HEAD"])
    );
}

#[test]
fn each_cleanup_receipt_checkpoint_keeps_the_checkout_whole_or_gone() {
    for before_git in [true, false] {
        let mut fixture = Fixture::new();
        fixture.finish(Status::Done);
        let database = fixture.temp.path().join("workspace.sqlite3");
        let checkpoint = rusqlite::Connection::open(&database).unwrap();
        let property = if before_git {
            "removing_branch"
        } else {
            "removed_branch"
        };
        checkpoint
            .execute_batch(&format!(
                "CREATE TRIGGER crash_checkpoint BEFORE UPDATE ON managed_worktrees
             WHEN json_extract(NEW.creation, '$.{property}') IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'interrupted cleanup'); END;"
            ))
            .unwrap();
        let expected = git(&fixture.checkout.path, &["rev-parse", "HEAD"]);
        let tracked = fixture.checkout.path.join("tracked");
        let saved_bytes = fs::read(&tracked).unwrap();
        fixture
            .workspace
            .tidy_storage(Utc::now() + Duration::days(8))
            .unwrap();
        assert_eq!(fixture.checkout.path.is_dir(), before_git);
        if before_git {
            assert_eq!(fs::read(&tracked).unwrap(), saved_bytes);
        }
        checkpoint
            .execute_batch("DROP TRIGGER crash_checkpoint")
            .unwrap();
        drop(fixture.workspace);
        let reopened = Workspace::open(database).unwrap();
        reopened.finish_interrupted_worktree_operations().unwrap();
        let restored = reopened
            .restore_managed_worktree(fixture.checkout.id)
            .unwrap();
        assert_eq!(restored.path, fixture.checkout.path);
        assert_eq!(git(&restored.path, &["rev-parse", "HEAD"]), expected);
        assert_eq!(
            git(&fixture.repo, &["rev-parse", &restored.branch]),
            expected
        );
        assert_eq!(
            fs::read(restored.path.join("tracked")).unwrap(),
            saved_bytes
        );
    }
}

#[test]
fn active_chat_runtime_keeps_a_ticket_checkout() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    let (_, usage) = fixture
        .workspace
        .admit_managed_worktree_runtime(&fixture.checkout.path)
        .unwrap();
    let usage = usage.unwrap();
    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert!(fixture.checkout.path.is_dir());
    drop(usage);
}

#[test]
fn active_terminal_keeps_checkout_without_being_stopped() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    let (_, usage) = fixture
        .workspace
        .admit_managed_worktree_terminal(&fixture.checkout.path)
        .unwrap();
    let usage = usage.unwrap();
    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert!(fixture.checkout.path.is_dir());
    assert!(
        fixture
            .workspace
            .managed_worktree_in_use(fixture.checkout.id)
            .unwrap()
    );
    drop(usage);
}

#[test]
fn only_an_empty_managed_chat_folder_is_removed_automatically() {
    use ticketd_core::NewChat;

    let mut fixture = Fixture::new();
    let root = fixture.workspace.managed_chat_folders().unwrap();
    let mut folders = Vec::new();
    for managed in [true, true, false] {
        let folder = root.join(Uuid::new_v4().to_string());
        fs::create_dir_all(&folder).unwrap();
        fixture
            .workspace
            .create_chat(
                None,
                NewChat {
                    title: Some("Scratch fixture".into()),
                    harness: "claude-code".into(),
                    execution_folder: folder.to_str().unwrap().into(),
                    folder_managed: managed,
                    links: Vec::new(),
                },
            )
            .unwrap();
        folders.push(folder);
    }
    fs::write(folders[1].join("zero-byte-file"), []).unwrap();
    fixture.workspace.tidy_storage(Utc::now()).unwrap();
    assert!(!folders[0].exists());
    assert!(folders[1].join("zero-byte-file").is_file());
    assert!(folders[2].is_dir());
    assert!(root.is_dir());
}

#[test]
fn hard_deleted_ticket_worktree_stays_behind() {
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    // There is no public hard-delete operation. Simulate a permanently missing
    // owner via an independent connection to the disposable Workspace only.
    let db = rusqlite::Connection::open(fixture.temp.path().join("workspace.sqlite3")).unwrap();
    db.pragma_update(None, "foreign_keys", false).unwrap();
    db.execute("DELETE FROM tickets WHERE id = ?1", [&fixture.ticket.id])
        .unwrap();
    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert!(fixture.checkout.path.is_dir());
}

#[cfg(unix)]
fn while_automatic_review_waits<T>(
    action: impl FnOnce(&mut Workspace, &Fixture, chrono::DateTime<Utc>) -> T,
) {
    use std::time::{Duration as Wait, Instant, SystemTime};

    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    fs::write(
        fixture.checkout.path.join(".gitattributes"),
        "tracked filter=wait-for-test\n",
    )
    .unwrap();
    git(&fixture.checkout.path, &["add", ".gitattributes"]);
    git(
        &fixture.checkout.path,
        &["commit", "-m", "Install fixture attributes"],
    );
    // Git's clean filter stands in for slow disk I/O during the second review.
    // Everything else is a real repository, including the first review.
    let shell = fixture.temp.path().join("filter.sh");
    fs::write(
        &shell,
        r#"dir=$(dirname "$0")
if test -e "$dir/scanned"; then
  touch "$dir/reviewed"
  count=0
  while test ! -e "$dir/release"; do
    count=$((count + 1))
    test "$count" -lt 500 || exit 1
    sleep 0.02
  done
else
  touch "$dir/scanned"
fi
cat
"#,
    )
    .unwrap();
    git(
        &fixture.repo,
        &[
            "config",
            "filter.wait-for-test.clean",
            &format!("sh '{}'", shell.display()),
        ],
    );
    git(
        &fixture.repo,
        &["config", "filter.wait-for-test.required", "true"],
    );
    fs::File::open(fixture.checkout.path.join("tracked"))
        .unwrap()
        .set_modified(SystemTime::now() + Wait::from_secs(1))
        .unwrap();

    let database = fixture.temp.path().join("workspace.sqlite3");
    let mut other = Workspace::open(&database).unwrap();
    let now = Utc::now() + Duration::days(8);
    std::thread::scope(|scope| {
        let tidy = scope.spawn(move || Workspace::open(database).unwrap().tidy_storage(now));
        let started = Instant::now();
        while !fixture.temp.path().join("reviewed").exists() {
            assert!(
                started.elapsed() < Wait::from_secs(8),
                "cleanup never reached the second Git inspection"
            );
            std::thread::sleep(Wait::from_millis(10));
        }
        let held = action(&mut other, &fixture, now);
        fs::write(fixture.temp.path().join("release"), []).unwrap();
        tidy.join().unwrap().unwrap();
        drop(held);
    });
    assert!(fixture.checkout.path.is_dir());
}

#[cfg(unix)]
#[test]
fn opening_while_cleanup_reads_the_disk_invalidates_review_and_does_not_wait_for_write_lock() {
    while_automatic_review_waits(|workspace, fixture, now| {
        workspace
            .record_ticket_opened(&fixture.ticket.reference, now)
            .unwrap();
        workspace
            .change_ticket(
                &fixture.ticket.reference,
                TicketPatch {
                    title: Some("Edited while disk work waits".into()),
                    ..TicketPatch::default()
                },
            )
            .unwrap();
        assert_eq!(
            workspace.storage().unwrap().rows[0].cleanup_at,
            chrono::DateTime::from_timestamp_millis((now + Duration::days(7)).timestamp_millis())
        );
    });
}

#[cfg(unix)]
#[test]
fn setting_keep_while_cleanup_reads_the_disk_invalidates_review() {
    while_automatic_review_waits(|workspace, fixture, _| {
        workspace.keep_worktree(fixture.checkout.id, true).unwrap();
    });
}

#[cfg(unix)]
#[test]
fn a_terminal_claim_started_during_review_prevents_cleanup() {
    while_automatic_review_waits(|workspace, fixture, _| {
        workspace
            .admit_managed_worktree_terminal(&fixture.checkout.path)
            .unwrap()
            .1
            .unwrap()
    });
}

#[cfg(unix)]
#[test]
fn interrupted_trim_quarantines_the_tree_and_recovery_keeps_checkout_identity() {
    use std::os::unix::fs::PermissionsExt;

    if rustix::process::geteuid().is_root() {
        return;
    }
    let mut fixture = Fixture::new();
    fixture.finish(Status::Done);
    fs::write(
        fixture.repo.join(".git/info/exclude"),
        "build/
",
    )
    .unwrap();
    let build = fixture.checkout.path.join("build");
    fs::create_dir(&build).unwrap();
    fs::write(build.join("blocked"), "disposable generated bytes").unwrap();
    fs::set_permissions(&build, fs::Permissions::from_mode(0o500)).unwrap();
    let commit = git(&fixture.checkout.path, &["rev-parse", "HEAD"]);

    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    let staging = fs::read_dir(fixture.checkout.path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|entry| {
            entry
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".cleanup-")
        })
        .unwrap();
    // Restore fixture permissions even if the rest of the assertions fail.
    fs::set_permissions(staging.join("build"), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!fixture.checkout.path.exists());
    assert!(
        fixture
            .workspace
            .admit_managed_worktree_runtime(&staging)
            .is_err()
    );
    assert_eq!(
        git(&fixture.repo, &["rev-parse", &fixture.checkout.branch]),
        commit
    );

    let reopened = Workspace::open(fixture.temp.path().join("workspace.sqlite3")).unwrap();
    reopened.finish_interrupted_worktree_operations().unwrap();
    assert!(!staging.exists());
    assert!(!fixture.checkout.path.exists());
    let restored = reopened
        .restore_managed_worktree(fixture.checkout.id)
        .unwrap();
    assert_eq!(restored.path, fixture.checkout.path);
    assert_eq!(restored.branch, fixture.checkout.branch);
    assert_eq!(git(&restored.path, &["rev-parse", "HEAD"]), commit);
}

#[test]
fn cleanup_keeps_a_finished_checkout_with_an_ignored_bare_repository() {
    let mut fixture = Fixture::new();
    fs::write(fixture.repo.join(".git/info/exclude"), "build/\n").unwrap();
    fs::create_dir(fixture.checkout.path.join("build")).unwrap();
    git(
        &fixture.checkout.path,
        &["clone", "--mirror", ".", "build/mirror.git"],
    );
    let mirror = fixture.checkout.path.join("build/mirror.git");
    let head = git(&mirror, &["rev-parse", "HEAD"]);
    fixture.finish(Status::Done);
    fixture
        .workspace
        .tidy_storage(Utc::now() + Duration::days(8))
        .unwrap();
    assert_eq!(git(&mirror, &["rev-parse", "HEAD"]), head);
}

#[test]
fn a_chat_goes_on_after_its_empty_folder_was_cleared() {
    use ticketd_core::{NewChat, StorageDepth};

    let mut fixture = Fixture::new();
    let root = fixture.workspace.managed_chat_folders().unwrap();
    let mut chat = |folder: PathBuf, folder_managed| {
        fs::create_dir_all(&folder).unwrap();
        fixture
            .workspace
            .create_chat(
                None,
                NewChat {
                    title: Some("Scratch fixture".into()),
                    harness: "claude-code".into(),
                    execution_folder: folder.to_str().unwrap().into(),
                    folder_managed,
                    links: Vec::new(),
                },
            )
            .unwrap()
    };
    let tidied_id = Uuid::new_v4();
    let tidied = chat(root.join(tidied_id.to_string()), true);
    let chosen = chat(fixture.temp.path().join("chosen"), false);
    // Marked as ticketd's own, but outside this Workspace's folder, as after a restore.
    let elsewhere = chat(
        fixture
            .temp
            .path()
            .join("old.chats")
            .join(Uuid::new_v4().to_string()),
        true,
    );
    let by_hand_id = Uuid::new_v4();
    let by_hand = chat(root.join(by_hand_id.to_string()), true);
    fs::write(root.join(by_hand_id.to_string()).join("note"), "x").unwrap();

    fixture.workspace.tidy_storage(Utc::now()).unwrap();
    let item = [StorageItem::ChatFolder(by_hand_id)];
    let review = fixture
        .workspace
        .review_storage(&item, StorageDepth::Everything)
        .unwrap();
    fixture.workspace.free_storage(&review).unwrap();
    for gone in [&chosen, &elsewhere] {
        fs::remove_dir(&gone.execution_folder).unwrap();
    }

    let workspace = &fixture.workspace;
    for chat in [&tidied, &by_hand] {
        let folder = PathBuf::from(&chat.execution_folder);
        assert!(!folder.exists());
        assert!(workspace.chat_can_request_execution_folder(chat).unwrap());
        assert!(workspace.chat_execution_folder_available(chat).unwrap());
        let batch = workspace
            .chat_can_request_execution_folder_batch(std::slice::from_ref(chat))
            .unwrap();
        assert!(batch[&chat.id]);
        workspace.prepare_chat_execution_folder(chat).unwrap();
        assert!(folder.is_dir());
        workspace.admit_managed_worktree_runtime(&folder).unwrap();
    }
    for chat in [&chosen, &elsewhere] {
        assert!(!workspace.chat_can_request_execution_folder(chat).unwrap());
        workspace.prepare_chat_execution_folder(chat).unwrap();
        assert!(!PathBuf::from(&chat.execution_folder).exists());
    }

    #[cfg(unix)]
    {
        let folder = PathBuf::from(&tidied.execution_folder);
        fs::remove_dir(&folder).unwrap();
        std::os::unix::fs::symlink(fixture.temp.path().join("nowhere"), &folder).unwrap();
        assert!(
            !workspace
                .chat_can_request_execution_folder(&tidied)
                .unwrap()
        );
    }
}
