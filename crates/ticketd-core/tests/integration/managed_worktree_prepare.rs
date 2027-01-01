#![allow(clippy::panic, clippy::unwrap_used)] // Disposable Git fixture setup and assertions.

use std::{
    fs,
    path::{Path, PathBuf},
};

use tempfile::TempDir;
use ticketd_core::{
    LinkedCommit, ManagedWorktree, NewManagedWorktree, PreparedWorktree, SavedWorktree, Workspace,
    WorktreeOwner, WorktreePrepareBlocker,
};
use uuid::Uuid;

use crate::support::worktree_git::git;

struct Fixture {
    temp: TempDir,
    source: PathBuf,
    workspace: Workspace,
    owner: WorktreeOwner,
    options: NewManagedWorktree,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let source = temp.path().join("project");
        fs::create_dir(&source).unwrap();
        git(&source, &["init", "-b", "main"]);
        git(&source, &["config", "user.name", "Fixture"]);
        git(&source, &["config", "user.email", "fixture@example.test"]);
        git(&source, &["config", "commit.gpgSign", "false"]);
        git(&source, &["config", "core.autocrlf", "false"]);
        git(&source, &["config", "core.hooksPath", ".git/fixture-hooks"]);
        for path in ["staged.txt", "unstaged.txt", "stash.txt", "conflict.txt"] {
            fs::write(source.join(path), "before\n").unwrap();
        }
        commit(&source, "Project base");
        let mut workspace = Workspace::open(&temp.path().join("workspace.sqlite3")).unwrap();
        let project = workspace
            .create_project("Project", source.to_str().unwrap())
            .unwrap();
        let ticket = workspace
            .create_ticket_in_project("Ticket", Some(&project.id))
            .unwrap();
        let options = NewManagedWorktree {
            base_ref: "refs/heads/main".into(),
            branch: format!("ticketd/{}", ticket.reference.to_lowercase()),
        };
        Self {
            temp,
            source,
            workspace,
            owner: WorktreeOwner::Ticket(ticket.id),
            options,
        }
    }

    fn prepare(&mut self, linked: &[LinkedCommit]) -> PreparedWorktree {
        self.workspace
            .prepare_worktree(
                &self.owner,
                Uuid::new_v4(),
                &self.source,
                &self.options,
                linked,
            )
            .unwrap()
    }

    fn ready(&mut self, linked: &[LinkedCommit]) -> ManagedWorktree {
        match self.prepare(linked) {
            PreparedWorktree::Ready(worktree) => worktree,
            outcome => panic!("expected an available worktree, got {outcome:?}"),
        }
    }

    fn linked_commit(&self, branch: &str, path: &str, content: &str, ticket: &str) -> LinkedCommit {
        git(&self.source, &["switch", "-c", branch, "main"]);
        fs::write(self.source.join(path), content).unwrap();
        let sha = commit(&self.source, branch);
        git(&self.source, &["switch", "main"]);
        LinkedCommit {
            sha,
            ticket: ticket.into(),
            computer: None,
        }
    }

    fn local_remote(&self) -> PathBuf {
        let remote = self.temp.path().join("remote.git");
        fs::create_dir(&remote).unwrap();
        git(&remote, &["init", "--bare", "-b", "main"]);
        git(
            &self.source,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        remote
    }
}

fn personal_refs(folder: &Path) -> Vec<String> {
    git(
        folder,
        &["for-each-ref", "--format=%(refname) %(objectname)"],
    )
    .lines()
    .filter(|line| !line.starts_with("refs/heads/ticketd/"))
    .map(str::to_owned)
    .collect()
}

fn commit(folder: &Path, message: &str) -> String {
    git(folder, &["add", "-A"]);
    git(folder, &["commit", "-m", message]);
    git(folder, &["rev-parse", "HEAD"])
}

#[test]
fn prepare_and_save_keep_the_project_checkout_isolated_and_reuse_the_managed_branch() {
    let mut fixture = Fixture::new();
    let own = fixture.linked_commit("personal-fix", "own.txt", "my fix", "T-AX1");
    let blocker = fixture.linked_commit("blocker", "blocker.txt", "unmerged", "T-AX2");
    let remote = fixture.local_remote();
    git(&fixture.source, &["push", "origin", "main"]);
    fs::write(fixture.source.join("stash.txt"), "saved in stash").unwrap();
    git(&fixture.source, &["stash", "push", "-m", "my stash"]);
    fs::write(fixture.source.join("staged.txt"), "staged").unwrap();
    git(&fixture.source, &["add", "staged.txt"]);
    fs::write(fixture.source.join("unstaged.txt"), "unstaged").unwrap();

    let index_before = fs::read(fixture.source.join(".git/index")).unwrap();
    let refs_before = personal_refs(&fixture.source);
    let remote_before = git(&remote, &["for-each-ref"]);
    let linked = [own, blocker];
    let worktree = fixture.ready(&linked);
    for change in &linked {
        git(
            &worktree.path,
            &["merge-base", "--is-ancestor", &change.sha, "HEAD"],
        );
    }
    assert_eq!(
        fs::read_to_string(worktree.path.join("own.txt")).unwrap(),
        "my fix"
    );
    assert_eq!(
        fs::read_to_string(worktree.path.join("blocker.txt")).unwrap(),
        "unmerged"
    );

    fs::write(worktree.path.join("generated.txt"), "the Agent's edit").unwrap();
    assert!(matches!(
        fixture
            .workspace
            .save_worktree(worktree.id, "Save the edit")
            .unwrap(),
        SavedWorktree::Committed { .. }
    ));
    let saved = git(&worktree.path, &["rev-parse", "HEAD"]);
    assert_eq!(
        git(&worktree.path, &["show", "HEAD:generated.txt"]),
        "the Agent's edit"
    );
    assert_eq!(fixture.ready(&linked), worktree);
    assert_eq!(
        fixture
            .workspace
            .save_worktree(worktree.id, "Save the edit")
            .unwrap(),
        SavedWorktree::NothingToCommit
    );
    assert_eq!(git(&worktree.path, &["rev-parse", "HEAD"]), saved);

    assert_eq!(
        fs::read(fixture.source.join(".git/index")).unwrap(),
        index_before
    );
    assert_eq!(
        fs::read_to_string(fixture.source.join("staged.txt")).unwrap(),
        "staged"
    );
    assert_eq!(
        fs::read_to_string(fixture.source.join("unstaged.txt")).unwrap(),
        "unstaged"
    );
    assert_eq!(
        fs::read_to_string(fixture.source.join("stash.txt")).unwrap(),
        "before\n"
    );
    assert_eq!(
        git(&fixture.source, &["symbolic-ref", "HEAD"]),
        "refs/heads/main"
    );
    assert_eq!(personal_refs(&fixture.source), refs_before);
    assert_eq!(git(&remote, &["for-each-ref"]), remote_before);
}

#[test]
fn both_blockers_are_named_and_a_clash_leaves_the_branch_index_and_files_intact() {
    let mut fixture = Fixture::new();
    let left = fixture.linked_commit("left", "conflict.txt", "left", "T-AX2");
    let right = fixture.linked_commit("right", "conflict.txt", "right", "T-AX3");
    let unrelated = fixture.linked_commit("unrelated", "other.txt", "other", "T-AX4");
    let tree = fixture.ready(&[]);
    fs::write(tree.path.join("saved.txt"), "keep this commit").unwrap();
    let SavedWorktree::Committed { sha } = fixture
        .workspace
        .save_worktree(tree.id, "Saved work")
        .unwrap()
    else {
        panic!("expected the local work to be committed");
    };
    let index = PathBuf::from(git(
        &tree.path,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    ));
    let index_before = fs::read(&index).unwrap();

    for _ in 0..2 {
        assert_eq!(
            fixture.prepare(&[unrelated.clone(), left.clone(), right.clone()]),
            PreparedWorktree::NotYet(WorktreePrepareBlocker::Clash {
                tickets: vec!["T-AX2".into(), "T-AX3".into()],
            }),
        );
        assert_eq!(fs::read(&index).unwrap(), index_before);
    }
    assert_eq!(git(&tree.path, &["rev-parse", "HEAD"]), sha);
    assert!(
        !PathBuf::from(git(
            &tree.path,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "MERGE_HEAD"
            ]
        ))
        .exists()
    );
    assert_eq!(git(&tree.path, &["status", "--porcelain"]), "");
    assert_eq!(
        fs::read_to_string(tree.path.join("conflict.txt")).unwrap(),
        "before\n"
    );
    assert!(!tree.path.join("other.txt").exists());
}

#[test]
fn a_missing_commit_is_retried_through_the_remote_without_changing_its_refs_or_tracking_refs() {
    let mut fixture = Fixture::new();
    let remote = fixture.local_remote();
    git(&fixture.source, &["push", "origin", "main"]);
    let contributor = fixture.temp.path().join("contributor");
    git(
        fixture.temp.path(),
        &["clone", remote.to_str().unwrap(), "contributor"],
    );
    git(&contributor, &["config", "user.name", "Fixture"]);
    git(
        &contributor,
        &["config", "user.email", "fixture@example.test"],
    );
    git(&contributor, &["config", "commit.gpgSign", "false"]);
    git(
        &contributor,
        &["config", "core.hooksPath", ".git/fixture-hooks"],
    );
    fs::write(contributor.join("distant.txt"), "work from Desk").unwrap();
    let change = LinkedCommit {
        sha: commit(&contributor, "Linked fix"),
        ticket: "T-AX4".into(),
        computer: Some("Desk".into()),
    };
    let checkout = fixture.ready(&[]);
    let before = git(&checkout.path, &["rev-parse", "HEAD"]);
    assert_eq!(
        fixture.prepare(std::slice::from_ref(&change)),
        PreparedWorktree::NotYet(WorktreePrepareBlocker::CommitMissing {
            ticket: "T-AX4".into(),
            computer: Some("Desk".into()),
        }),
    );
    assert_eq!(git(&checkout.path, &["rev-parse", "HEAD"]), before);

    git(&contributor, &["push", "origin", "HEAD:refs/heads/linked"]);
    let tracking_before = git(&fixture.source, &["for-each-ref", "refs/remotes"]);
    let remote_before = git(&remote, &["for-each-ref"]);
    fs::write(
        fixture.source.join(".git/FETCH_HEAD"),
        "personal fetch receipt",
    )
    .unwrap();
    assert_eq!(fixture.ready(std::slice::from_ref(&change)), checkout);
    assert_eq!(git(&checkout.path, &["rev-parse", "HEAD"]), change.sha);
    assert_eq!(
        fs::read_to_string(fixture.source.join(".git/FETCH_HEAD")).unwrap(),
        "personal fetch receipt"
    );
    assert!(
        !PathBuf::from(git(
            &checkout.path,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "FETCH_HEAD"
            ]
        ))
        .exists()
    );
    assert_eq!(
        git(&fixture.source, &["for-each-ref", "refs/remotes"]),
        tracking_before
    );
    assert_eq!(git(&remote, &["for-each-ref"]), remote_before);
}

#[test]
fn preparing_again_restores_the_saved_tip_or_repairs_a_proven_git_link() {
    let mut fixture = Fixture::new();
    let tree = fixture.ready(&[]);
    fs::write(tree.path.join("saved.txt"), "saved on the branch").unwrap();
    let SavedWorktree::Committed { sha } = fixture
        .workspace
        .save_worktree(tree.id, "Saved work")
        .unwrap()
    else {
        panic!("expected a saved commit");
    };
    fs::remove_dir_all(&tree.path).unwrap();
    assert_eq!(fixture.ready(&[]), tree);
    assert_eq!(git(&tree.path, &["rev-parse", "HEAD"]), sha);
    assert_eq!(
        fs::read_to_string(tree.path.join("saved.txt")).unwrap(),
        "saved on the branch"
    );

    fs::write(tree.path.join("staged.txt"), "staged").unwrap();
    git(&tree.path, &["add", "staged.txt"]);
    fs::write(tree.path.join("unstaged.txt"), "unstaged").unwrap();
    let index = PathBuf::from(git(
        &tree.path,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    ));
    let index_before = fs::read(&index).unwrap();
    fs::remove_file(tree.path.join(".git")).unwrap();
    assert_eq!(fixture.ready(&[]), tree);
    assert_eq!(fs::read(&index).unwrap(), index_before);
    assert_eq!(git(&tree.path, &["show", ":staged.txt"]), "staged");
    assert_eq!(
        fs::read_to_string(tree.path.join("unstaged.txt")).unwrap(),
        "unstaged"
    );
    assert_eq!(git(&tree.path, &["rev-parse", "HEAD"]), sha);

    fs::write(tree.path.join(".git"), "foreign git metadata").unwrap();
    assert!(
        fixture
            .workspace
            .prepare_worktree(
                &fixture.owner,
                Uuid::new_v4(),
                &fixture.source,
                &fixture.options,
                &[],
            )
            .unwrap_err()
            .to_string()
            .contains("is taken")
    );
    assert_eq!(
        fs::read_to_string(tree.path.join(".git")).unwrap(),
        "foreign git metadata"
    );
    assert_eq!(fs::read(&index).unwrap(), index_before);

    fs::rename(&tree.path, fixture.temp.path().join("old-folder")).unwrap();
    fs::create_dir(&tree.path).unwrap();
    fs::write(tree.path.join("foreign.txt"), "leave it alone").unwrap();
    assert!(
        fixture
            .workspace
            .prepare_worktree(
                &fixture.owner,
                Uuid::new_v4(),
                &fixture.source,
                &fixture.options,
                &[],
            )
            .unwrap_err()
            .to_string()
            .contains("is taken")
    );
    assert!(!tree.path.join(".git").exists());
    assert_eq!(
        fs::read_to_string(tree.path.join("foreign.txt")).unwrap(),
        "leave it alone"
    );
}

#[test]
fn a_managed_worktree_cannot_save_or_restore_onto_a_personal_branch() {
    let mut fixture = Fixture::new();
    let tree = fixture.ready(&[]);
    let personal_tip = git(&fixture.source, &["rev-parse", "HEAD"]);
    git(&fixture.source, &["branch", "personal"]);
    git(&tree.path, &["switch", "personal"]);
    fs::write(tree.path.join("edit.txt"), "keep it local").unwrap();
    assert!(
        fixture
            .workspace
            .save_worktree(tree.id, "Save the edit")
            .unwrap_err()
            .to_string()
            .contains("recorded branch")
    );
    assert_eq!(git(&tree.path, &["status", "--porcelain"]), "?? edit.txt");
    fs::remove_dir_all(&tree.path).unwrap();
    let error = fixture
        .workspace
        .prepare_worktree(
            &fixture.owner,
            Uuid::new_v4(),
            &fixture.source,
            &fixture.options,
            &[],
        )
        .unwrap_err();
    assert!(error.to_string().contains("recorded branch"), "{error}");
    assert_eq!(
        git(&fixture.source, &["rev-parse", "personal"]),
        personal_tip
    );
    assert!(!tree.path.exists());
}

#[test]
fn a_project_without_git_gets_a_typed_result_without_a_worktree() {
    let temp = TempDir::new().unwrap();
    let folder = temp.path().join("plain");
    fs::create_dir(&folder).unwrap();
    let mut workspace = Workspace::open(&temp.path().join("workspace.sqlite3")).unwrap();
    let project = workspace
        .create_project("Project", folder.to_str().unwrap())
        .unwrap();
    let ticket = workspace
        .create_ticket_in_project("Ticket", Some(&project.id))
        .unwrap();
    let result = workspace
        .prepare_worktree(
            &WorktreeOwner::Ticket(ticket.id),
            Uuid::new_v4(),
            &folder,
            &NewManagedWorktree {
                base_ref: "main".into(),
                branch: "ticketd/t-ax1".into(),
            },
            &[],
        )
        .unwrap();
    assert_eq!(
        result,
        PreparedWorktree::NotYet(WorktreePrepareBlocker::NoGit)
    );
    assert!(workspace.managed_worktrees().unwrap().is_empty());
}

fn write_hook(path: &Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn prepare_save_and_recovery_skip_repository_and_configured_hooks() {
    for hook_folder in [".git/hooks", ".git/project-hooks"] {
        let mut fixture = Fixture::new();
        let first = fixture.linked_commit("one", "left.txt", "left", "T-AX2");
        let second = fixture.linked_commit("two", "right.txt", "right", "T-AX3");
        let hook_folder = fixture.source.join(hook_folder);
        fs::create_dir_all(&hook_folder).unwrap();
        git(
            &fixture.source,
            &["config", "core.hooksPath", hook_folder.to_str().unwrap()],
        );
        for event in [
            "post-checkout",
            "post-index-change",
            "post-merge",
            "pre-commit",
        ] {
            write_hook(
                &hook_folder.join(event),
                "printf ran >> filesystem-hook-ran",
            );
        }
        let supports_configured_hooks =
            ticketd_core::git_command(&fixture.source, ticketd_core::Hooks::On)
                .unwrap()
                .args(["hook", "list", "pre-commit"])
                .output()
                .unwrap();
        if matches!(supports_configured_hooks.status.code(), Some(0 | 1)) {
            git(
                &fixture.source,
                &["config", "hook.fixture.event", "pre-commit"],
            );
            git(
                &fixture.source,
                &["config", "--add", "hook.fixture.event", "post-index-change"],
            );
            git(
                &fixture.source,
                &[
                    "config",
                    "hook.fixture.command",
                    "printf ran >> config-hook-ran",
                ],
            );
        }

        git(
            &fixture.source,
            &["commit", "--allow-empty", "-m", "Personal commit"],
        );
        assert!(fixture.source.join("filesystem-hook-ran").is_file());
        if matches!(supports_configured_hooks.status.code(), Some(0 | 1)) {
            assert!(fixture.source.join("config-hook-ran").is_file());
        }

        let worktree = fixture.ready(&[first, second]);
        fs::write(worktree.path.join("new.txt"), "work").unwrap();
        let outcome = fixture
            .workspace
            .save_worktree(worktree.id, "Save work")
            .unwrap();
        assert!(matches!(outcome, SavedWorktree::Committed { .. }));
        for marker in ["filesystem-hook-ran", "config-hook-ran"] {
            assert!(!worktree.path.join(marker).exists());
        }

        // A recovered worktree builds a temporary index and installs it. These
        // Git operations also have to suppress post-index-change.
        fs::remove_dir_all(&worktree.path).unwrap();
        assert_eq!(fixture.ready(&[]), worktree);
        for marker in ["filesystem-hook-ran", "config-hook-ran"] {
            assert!(!worktree.path.join(marker).exists());
        }
        assert_eq!(git(&worktree.path, &["status", "--porcelain"]), "");
    }
}

#[cfg(unix)]
#[test]
fn prepare_holds_the_worktree_claim_but_not_a_workspace_write_lock_while_git_waits() {
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    let mut fixture = Fixture::new();
    let tree = fixture.ready(&[]);
    let remote = fixture.local_remote();
    git(&fixture.source, &["push", "origin", "main"]);
    let contributor = fixture.temp.path().join("contributor");
    git(
        fixture.temp.path(),
        &["clone", remote.to_str().unwrap(), "contributor"],
    );
    git(&contributor, &["config", "user.name", "Fixture"]);
    git(
        &contributor,
        &["config", "user.email", "fixture@example.test"],
    );
    git(&contributor, &["config", "commit.gpgSign", "false"]);
    git(
        &contributor,
        &["config", "core.hooksPath", ".git/fixture-hooks"],
    );
    fs::write(contributor.join("from-remote.txt"), "remote change").unwrap();
    let linked = LinkedCommit {
        sha: commit(&contributor, "Remote fix"),
        ticket: "T-AX6".into(),
        computer: None,
    };
    git(&contributor, &["push", "origin", "HEAD:refs/heads/fix"]);

    let gate = TempDir::new().unwrap();
    let started = gate.path().join("started");
    let release = gate.path().join("release");
    let upload = gate.path().join("upload");
    let quote = |path: &Path| format!("'{}'", path.to_str().unwrap().replace('\'', "'\\''"));
    write_hook(
        &upload,
        &format!(
            "touch {}\nfor retry in $(seq 1 400); do\n  if test -f {}; then exec git-upload-pack \"$@\"; fi\n  sleep 0.05\ndone\nexit 1",
            quote(&started),
            quote(&release),
        ),
    );
    git(
        &fixture.source,
        &["config", "remote.origin.uploadpack", &quote(&upload)],
    );

    let mut writer = Workspace::open(&fixture.temp.path().join("workspace.sqlite3")).unwrap();
    let (sent, received) = mpsc::channel();
    thread::scope(|scope| {
        let prepare = scope.spawn(|| fixture.ready(&[linked]));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !started.is_file() && Instant::now() < deadline && !prepare.is_finished() {
            thread::sleep(Duration::from_millis(10));
        }
        let blocked_in_git = started.is_file() && !prepare.is_finished();
        let claim_conflict = writer.acquire_managed_worktree_use(&tree.path).is_err();
        scope.spawn(move || {
            sent.send(writer.create_ticket("Independent write"))
                .unwrap()
        });
        let write_result = received.recv_timeout(Duration::from_secs(5));
        fs::write(&release, "").unwrap();
        assert!(
            blocked_in_git,
            "prepare did not reach the blocked Git transport"
        );
        assert!(claim_conflict);
        assert_eq!(write_result.unwrap().unwrap().title, "Independent write");
        assert_eq!(prepare.join().unwrap(), tree);
    });
}
