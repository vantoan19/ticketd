//! Git telemetry, user-confirmed commits, and hosted PR link derivation for Chats.
//!
//! All Git invocations pass structured argument arrays with `stdin(Stdio::null())`
//! and `GIT_TERMINAL_PROMPT=0` inside the Chat's validated execution folder.
//! Nothing here ever passes shell strings or automatically pushes to remotes.
use std::path::Path;
use std::process::{Command, Output, Stdio};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};

use crate::chats::ChatFailure;
use crate::folder_probe::{self, Branch};

/// RFC 3986 unreserved characters are left unencoded; everything else (`/` included)
/// is percent-encoded so branch names cannot inject extra path segments or query parameters.
const URL_COMPONENT_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

const INHERITED_GIT_ENV: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatGitStatus {
    pub is_git_repo: bool,
    pub branch: Option<String>,
    pub detached: bool,
    pub ahead: u32,
    pub behind: u32,
    pub dirty_count: u32,
    pub staged_count: u32,
    pub dirty_added: u32,
    pub dirty_removed: u32,
    pub pr_url: Option<String>,
}

impl ChatGitStatus {
    pub fn non_git() -> Self {
        Self {
            is_git_repo: false,
            branch: None,
            detached: false,
            ahead: 0,
            behind: 0,
            dirty_count: 0,
            staged_count: 0,
            dirty_added: 0,
            dirty_removed: 0,
            pr_url: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatGitCommitResult {
    pub sha: String,
    pub short_sha: String,
    pub summary: String,
    pub files_changed: u32,
    pub added: u32,
    pub removed: u32,
    pub status: ChatGitStatus,
}

pub(crate) fn git_failure(message: impl Into<String>) -> ChatFailure {
    ChatFailure {
        code: "failed",
        message: message.into(),
        prepared_worktree: None,
    }
}

fn git_command(folder: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(folder)
        .stdin(Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in INHERITED_GIT_ENV {
        command.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn run_git(folder: &Path, args: &[&str]) -> Result<Output, ChatFailure> {
    git_command(folder)
        .args(args)
        .output()
        .map_err(|error| git_failure(format!("Could not run Git: {error}")))
}

fn command_error(prefix: &str, output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let detail = if !stderr.is_empty() {
        stderr
    } else {
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    if detail.is_empty() {
        format!("{prefix}.")
    } else {
        format!("{prefix}: {detail}")
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PorcelainV2Status {
    branch: Option<String>,
    detached: bool,
    ahead: u32,
    behind: u32,
    dirty_count: u32,
    staged_count: u32,
}

fn parse_porcelain_v2_branch_z(bytes: &[u8]) -> PorcelainV2Status {
    let mut status = PorcelainV2Status::default();
    let mut oid: Option<String> = None;
    let mut entries = bytes.split(|&byte| byte == 0);
    while let Some(entry) = entries.next() {
        if entry.is_empty() {
            continue;
        }
        if let Some(header) = entry.strip_prefix(b"# ") {
            let line = String::from_utf8_lossy(header);
            if let Some(value) = line.strip_prefix("branch.oid ") {
                if value != "(initial)" && !value.is_empty() {
                    oid = Some(value.to_owned());
                }
            } else if let Some(value) = line.strip_prefix("branch.head ") {
                if value == "(detached)" {
                    status.detached = true;
                } else if !value.is_empty() {
                    status.branch = Some(value.to_owned());
                    status.detached = false;
                }
            } else if let Some(value) = line.strip_prefix("branch.ab ") {
                for part in value.split_whitespace() {
                    if let Some(ahead) = part.strip_prefix('+') {
                        status.ahead = ahead.parse::<u32>().unwrap_or(0);
                    } else if let Some(behind) = part.strip_prefix('-') {
                        status.behind = behind.parse::<u32>().unwrap_or(0);
                    }
                }
            }
            continue;
        }
        match entry[0] {
            b'1' | b'2' | b'u' => {
                if entry.len() < 4 || entry[1] != b' ' {
                    continue;
                }
                status.dirty_count = status.dirty_count.saturating_add(1);
                if entry[2] != b'.' {
                    status.staged_count = status.staged_count.saturating_add(1);
                }
                if entry[0] == b'2' {
                    let _ = entries.next();
                }
            }
            b'?' if entry.len() >= 2 && entry[1] == b' ' => {
                status.dirty_count = status.dirty_count.saturating_add(1);
            }
            _ => {}
        }
    }
    if status.detached && status.branch.is_none() {
        status.branch = oid.map(|full| full.chars().take(7).collect());
    }
    status
}

fn parse_numstat(bytes: &[u8]) -> (u32, u32, u32) {
    let text = String::from_utf8_lossy(bytes);
    let mut files_changed = 0u32;
    let mut added = 0u32;
    let mut removed = 0u32;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let (Some(add_part), Some(del_part), Some(_path)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        files_changed = files_changed.saturating_add(1);
        if let Ok(count) = add_part.trim().parse::<u32>() {
            added = added.saturating_add(count);
        }
        if let Ok(count) = del_part.trim().parse::<u32>() {
            removed = removed.saturating_add(count);
        }
    }
    (files_changed, added, removed)
}

fn valid_repo_segment(segment: &str) -> bool {
    !matches!(segment, "" | "." | "..")
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn valid_branch_name(branch: &str) -> Option<&str> {
    let branch = branch.trim();
    if branch.is_empty()
        || branch == "HEAD"
        || branch
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '?' | '#' | '\\'))
        || branch
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
    {
        return None;
    }
    Some(branch)
}

/// Derives a safe `https://` compare or merge-request URL from an `origin` remote URL
/// and branch name. Returns `None` for non-`https://` schemes, local/unsafe URLs,
/// detached/invalid branches, or unsupported hosts.
pub fn derive_pr_url(remote_url: &str, branch: Option<&str>) -> Option<String> {
    let branch = valid_branch_name(branch?)?;
    let remote = remote_url.trim();
    if remote.is_empty()
        || remote
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || matches!(ch, '\\' | '?' | '#'))
    {
        return None;
    }

    let (host, raw_path) = if remote.contains("://") {
        let parsed = tauri::Url::parse(remote).ok()?;
        if parsed.scheme() != "https"
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.port().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        let path = parsed.path().trim_matches('/').to_owned();
        (host, path)
    } else {
        let (authority, path) = remote.split_once(':')?;
        let (user, host) = authority.split_once('@')?;
        if user.is_empty()
            || !user
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || host.is_empty()
            || host.contains('/')
            || host.contains('[')
            || host.contains(']')
            || path.starts_with('/')
        {
            return None;
        }
        (
            host.to_ascii_lowercase(),
            path.trim_end_matches('/').to_owned(),
        )
    };

    let clean_path = raw_path.strip_suffix(".git").unwrap_or(&raw_path);
    let segments: Vec<&str> = clean_path.split('/').collect();
    if segments.iter().any(|segment| !valid_repo_segment(segment)) {
        return None;
    }

    let encoded_branch = utf8_percent_encode(branch, URL_COMPONENT_ENCODE_SET).to_string();
    let candidate = match host.as_str() {
        "github.com" if segments.len() == 2 => {
            format!(
                "https://github.com/{}/{}/compare/{encoded_branch}?expand=1",
                segments[0], segments[1]
            )
        }
        "gitlab.com" if segments.len() >= 2 => {
            format!(
                "https://gitlab.com/{}/-/merge_requests/new?merge_request[source_branch]={encoded_branch}",
                segments.join("/")
            )
        }
        _ => return None,
    };

    let parsed = tauri::Url::parse(&candidate).ok()?;
    (parsed.scheme() == "https"
        && parsed.has_host()
        && parsed.username().is_empty()
        && parsed.password().is_none())
    .then_some(candidate)
}

pub fn git_status_in_dir(folder: &Path) -> Result<ChatGitStatus, ChatFailure> {
    let Some(probed) = folder_probe::branch(folder) else {
        return Ok(ChatGitStatus::non_git());
    };
    let status_out = run_git(folder, &["status", "--porcelain=v2", "--branch", "-z"])?;
    if !status_out.status.success() {
        let stderr = String::from_utf8_lossy(&status_out.stderr);
        if stderr.to_ascii_lowercase().contains("not a git repository") {
            return Ok(ChatGitStatus::non_git());
        }
        return Err(git_failure(command_error(
            "Could not read Git status",
            &status_out,
        )));
    }
    let parsed = parse_porcelain_v2_branch_z(&status_out.stdout);
    let (branch, detached) = match (&probed, parsed.detached, parsed.branch) {
        (Branch::Detached(sha), true, _) => (Some(sha.clone()), true),
        (Branch::Named(name), false, None) => (Some(name.clone()), false),
        (_, detached, branch) => (branch, detached),
    };
    let (ahead, behind) = if detached {
        (0, 0)
    } else {
        (parsed.ahead, parsed.behind)
    };
    let dirty_count = parsed.dirty_count;
    let staged_count = parsed.staged_count;

    let read_numstat = || -> (u32, u32) {
        match run_git(folder, &["diff", "--numstat", "HEAD"]) {
            Ok(diff_out) if diff_out.status.success() => {
                let (_files, added, removed) = parse_numstat(&diff_out.stdout);
                (added, removed)
            }
            _ => (0, 0),
        }
    };
    let read_pr_url = || -> Result<Option<String>, ChatFailure> {
        let remote = run_git(folder, &["remote", "get-url", "origin"])?;
        if remote.status.success() {
            let remote_url = String::from_utf8_lossy(&remote.stdout);
            Ok(derive_pr_url(&remote_url, branch.as_deref()))
        } else {
            Ok(None)
        }
    };

    let ((dirty_added, dirty_removed), pr_url) = if dirty_count > 0 && !detached {
        std::thread::scope(|scope| {
            let diff_handle = scope.spawn(read_numstat);
            let pr_url = read_pr_url()?;
            let numstat = diff_handle.join().unwrap_or((0, 0));
            Ok::<_, ChatFailure>((numstat, pr_url))
        })?
    } else if dirty_count > 0 {
        (read_numstat(), None)
    } else if !detached {
        ((0, 0), read_pr_url()?)
    } else {
        ((0, 0), None)
    };

    Ok(ChatGitStatus {
        is_git_repo: true,
        branch,
        detached,
        ahead,
        behind,
        dirty_count,
        staged_count,
        dirty_added,
        dirty_removed,
        pr_url,
    })
}

pub fn git_commit_in_dir(folder: &Path, message: &str) -> Result<ChatGitCommitResult, ChatFailure> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(git_failure("Commit message cannot be empty."));
    }

    if folder_probe::branch(folder).is_none() {
        return Err(git_failure("This folder is not a Git repository."));
    }
    let pre_status = run_git(folder, &["status", "--porcelain=v2", "-z"])?;
    if !pre_status.status.success() {
        let stderr = String::from_utf8_lossy(&pre_status.stderr);
        if stderr.to_ascii_lowercase().contains("not a git repository") {
            return Err(git_failure("This folder is not a Git repository."));
        }
        return Err(git_failure(command_error(
            "Could not read Git status",
            &pre_status,
        )));
    }
    let before = parse_porcelain_v2_branch_z(&pre_status.stdout);
    if before.dirty_count == 0 {
        return Err(git_failure("There are no changes to commit."));
    }

    let add_out = run_git(folder, &["add", "-A"])?;
    if !add_out.status.success() {
        return Err(git_failure(command_error(
            "Could not stage changes",
            &add_out,
        )));
    }

    let commit_out = run_git(folder, &["commit", "-m", trimmed])?;
    if !commit_out.status.success() {
        return Err(git_failure(command_error("Git commit failed", &commit_out)));
    }

    let (show_res, status_res) = std::thread::scope(|scope| {
        let show_handle = scope.spawn(|| {
            run_git(
                folder,
                &[
                    "show",
                    "-m",
                    "--first-parent",
                    "--numstat",
                    "--format=%H%x00%h%x00%s%x00",
                    "HEAD",
                ],
            )
        });
        let status_res = git_status_in_dir(folder);
        let show_res = show_handle
            .join()
            .unwrap_or_else(|_| Err(git_failure("Could not read commit details.")));
        (show_res, status_res)
    });

    let show_out = show_res?;
    if !show_out.status.success() {
        return Err(git_failure(command_error(
            "Could not read commit details",
            &show_out,
        )));
    }
    let mut parts = show_out.stdout.splitn(4, |&byte| byte == 0);
    let (Some(sha_bytes), Some(short_bytes), Some(summary_bytes), Some(numstat_bytes)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(git_failure("Could not parse commit details."));
    };
    let sha = String::from_utf8_lossy(sha_bytes).trim().to_owned();
    let short_sha = String::from_utf8_lossy(short_bytes).trim().to_owned();
    let summary = String::from_utf8_lossy(summary_bytes).trim().to_owned();
    let (files_changed, added, removed) = parse_numstat(numstat_bytes);
    let status = status_res?;

    Ok(ChatGitCommitResult {
        sha,
        short_sha,
        summary,
        files_changed,
        added,
        removed,
        status,
    })
}

pub fn resolve_pr_url_in_dir(
    folder: &Path,
    branch_override: Option<&str>,
) -> Result<String, ChatFailure> {
    let Some(probed) = folder_probe::branch(folder) else {
        return Err(git_failure("This folder is not a Git repository."));
    };

    let branch = match branch_override.map(str::trim).filter(|b| !b.is_empty()) {
        Some(explicit) => explicit.to_owned(),
        None => match probed {
            Branch::Named(name) => name,
            Branch::Detached(_) => {
                return Err(git_failure(
                    "Cannot open a pull request from a detached HEAD.",
                ));
            }
            Branch::Unreadable => {
                let sym = run_git(folder, &["symbolic-ref", "--short", "-q", "HEAD"])?;
                if !sym.status.success() {
                    let stderr = String::from_utf8_lossy(&sym.stderr);
                    if stderr.to_ascii_lowercase().contains("not a git repository") {
                        return Err(git_failure("This folder is not a Git repository."));
                    }
                    return Err(git_failure(
                        "Cannot open a pull request from a detached HEAD.",
                    ));
                }
                let name = String::from_utf8_lossy(&sym.stdout).trim().to_owned();
                if name.is_empty() {
                    return Err(git_failure("Could not determine the current Git branch."));
                }
                name
            }
        },
    };

    let remote_out = run_git(folder, &["remote", "get-url", "origin"])?;
    if !remote_out.status.success() {
        let stderr = String::from_utf8_lossy(&remote_out.stderr);
        if stderr.to_ascii_lowercase().contains("not a git repository") {
            return Err(git_failure("This folder is not a Git repository."));
        }
        return Err(git_failure(
            "No origin remote is configured for this repository.",
        ));
    }
    let remote_url = String::from_utf8_lossy(&remote_out.stdout);
    derive_pr_url(&remote_url, Some(&branch)).ok_or_else(|| {
        git_failure("No hosted pull request URL could be derived for this repository.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = git_command(dir)
            .args(args)
            .output()
            .expect("git should execute");
        assert!(
            output.status.success(),
            "git {:?} failed: stdout={} stderr={}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn init_repo_with_commit(dir: &Path) {
        git(dir, &["init", "-b", "main"]);
        git(dir, &["config", "user.name", "Test Author"]);
        git(dir, &["config", "user.email", "test@example.com"]);
        std::fs::write(dir.join("README.md"), "# Demo\nline 2\n").unwrap();
        git(dir, &["add", "README.md"]);
        git(dir, &["commit", "-m", "initial commit"]);
    }

    #[test]
    fn non_git_folder_returns_clean_non_git_status() {
        let dir = tempfile::tempdir().unwrap();
        let status = git_status_in_dir(dir.path()).unwrap();
        assert_eq!(status, ChatGitStatus::non_git());

        let commit_err = git_commit_in_dir(dir.path(), "feat: nope").unwrap_err();
        assert_eq!(commit_err.code, "failed");
        assert!(commit_err.message.contains("not a Git repository"));

        let pr_err = resolve_pr_url_in_dir(dir.path(), None).unwrap_err();
        assert_eq!(pr_err.code, "failed");
        assert!(pr_err.message.contains("not a Git repository"));
    }

    #[test]
    fn status_reads_branch_ahead_behind_dirty_and_staged_against_bare_remote() {
        let root = tempfile::tempdir().unwrap();
        let remote = root.path().join("remote.git");
        let work = root.path().join("work");
        let peer = root.path().join("peer");
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::create_dir_all(&work).unwrap();

        git(&remote, &["init", "--bare", "-b", "main"]);
        init_repo_with_commit(&work);
        git(
            &work,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(&work, &["push", "-u", "origin", "main"]);

        // Peer pushes 1 commit ahead to remote so `work` is behind by 1.
        git(
            root.path(),
            &["clone", remote.to_str().unwrap(), peer.to_str().unwrap()],
        );
        git(&peer, &["config", "user.name", "Peer Author"]);
        git(&peer, &["config", "user.email", "peer@example.com"]);
        std::fs::write(peer.join("peer.txt"), "from peer\n").unwrap();
        git(&peer, &["add", "peer.txt"]);
        git(&peer, &["commit", "-m", "peer commit"]);
        git(&peer, &["push", "origin", "main"]);
        git(&work, &["fetch", "origin"]);

        // Local repo makes 2 unpushed commits on main + 1 staged + 1 untracked file.
        std::fs::write(work.join("one.txt"), "1\n").unwrap();
        git(&work, &["add", "one.txt"]);
        git(&work, &["commit", "-m", "local 1"]);
        std::fs::write(work.join("two.txt"), "2\n").unwrap();
        git(&work, &["add", "two.txt"]);
        git(&work, &["commit", "-m", "local 2"]);

        std::fs::write(work.join("staged.txt"), "staged\n").unwrap();
        git(&work, &["add", "staged.txt"]);
        std::fs::write(work.join("untracked.txt"), "dirty\n").unwrap();

        let status = git_status_in_dir(&work).unwrap();
        assert!(status.is_git_repo);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert!(!status.detached);
        assert_eq!(status.ahead, 2);
        assert_eq!(status.behind, 1);
        assert_eq!(status.dirty_count, 2);
        assert_eq!(status.staged_count, 1);
        assert_eq!(status.dirty_added, 1);
        assert_eq!(status.dirty_removed, 0);
        // Local path bare remote has no HTTPS PR URL.
        assert_eq!(status.pr_url, None);
    }

    #[test]
    fn status_computes_live_tracked_diffstat_and_falls_back_on_unborn_head() {
        let unborn = tempfile::tempdir().unwrap();
        git(unborn.path(), &["init", "-b", "main"]);
        std::fs::write(unborn.path().join("init.txt"), "hello\n").unwrap();
        let unborn_status = git_status_in_dir(unborn.path()).unwrap();
        assert!(unborn_status.is_git_repo);
        assert_eq!(unborn_status.dirty_count, 1);
        assert_eq!(unborn_status.dirty_added, 0);
        assert_eq!(unborn_status.dirty_removed, 0);

        let repo = tempfile::tempdir().unwrap();
        init_repo_with_commit(repo.path());
        std::fs::write(
            repo.path().join("README.md"),
            "# Demo\nchanged line\nadded line\n",
        )
        .unwrap();
        std::fs::write(repo.path().join("untracked.txt"), "one\ntwo\n").unwrap();

        let dirty = git_status_in_dir(repo.path()).unwrap();
        assert_eq!(dirty.dirty_count, 2);
        assert_eq!(dirty.dirty_added, 2);
        assert_eq!(dirty.dirty_removed, 1);

        let committed = git_commit_in_dir(repo.path(), "feat: update readme").unwrap();
        assert_eq!(committed.status.dirty_count, 0);
        assert_eq!(committed.status.dirty_added, 0);
        assert_eq!(committed.status.dirty_removed, 0);
    }

    #[test]
    fn commit_reads_diffstat_for_merge_commits() {
        let dir = tempfile::tempdir().unwrap();
        init_repo_with_commit(dir.path());
        git(dir.path(), &["checkout", "-b", "feature"]);
        std::fs::write(dir.path().join("feature.rs"), "a\nb\nc\n").unwrap();
        git(dir.path(), &["add", "feature.rs"]);
        git(dir.path(), &["commit", "-m", "feat: add feature"]);

        git(dir.path(), &["checkout", "main"]);
        git(dir.path(), &["merge", "--no-commit", "--no-ff", "feature"]);

        let merged = git_commit_in_dir(dir.path(), "Merge branch 'feature'").unwrap();
        assert_eq!(merged.files_changed, 1);
        assert_eq!(merged.added, 3);
        assert_eq!(merged.removed, 0);
    }

    #[test]
    fn status_falls_back_cleanly_when_branch_has_no_upstream() {
        let dir = tempfile::tempdir().unwrap();
        init_repo_with_commit(dir.path());
        git(dir.path(), &["checkout", "-b", "feat/no-upstream"]);

        let status = git_status_in_dir(dir.path()).unwrap();
        assert_eq!(status.branch.as_deref(), Some("feat/no-upstream"));
        assert_eq!(status.ahead, 0);
        assert_eq!(status.behind, 0);
        assert_eq!(status.dirty_count, 0);
        assert_eq!(status.staged_count, 0);
    }

    #[test]
    fn commit_rejects_empty_or_clean_and_commits_without_pushing() {
        let root = tempfile::tempdir().unwrap();
        let remote = root.path().join("remote.git");
        let work = root.path().join("work");
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::create_dir_all(&work).unwrap();

        git(&remote, &["init", "--bare", "-b", "main"]);
        init_repo_with_commit(&work);
        git(
            &work,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(&work, &["push", "-u", "origin", "main"]);
        let remote_head_before = git(&remote, &["rev-parse", "refs/heads/main"]);

        // Empty/whitespace message rejected.
        let empty_err = git_commit_in_dir(&work, "   \n  ").unwrap_err();
        assert_eq!(empty_err.code, "failed");
        assert!(empty_err.message.contains("empty"));

        // Clean working tree rejected.
        let clean_err = git_commit_in_dir(&work, "feat: nothing").unwrap_err();
        assert_eq!(clean_err.code, "failed");
        assert!(clean_err.message.contains("no changes"));

        // Modify README (-1 +2) and add new file (+2).
        std::fs::write(work.join("README.md"), "# Demo\nupdated line\nextra line\n").unwrap();
        std::fs::write(work.join("added.rs"), "pub fn ok() {}\n// end\n").unwrap();

        let result = git_commit_in_dir(&work, "  feat: add guard\n\nDetails here  ").unwrap();
        assert_eq!(result.summary, "feat: add guard");
        assert_eq!(result.sha.len(), 40);
        assert!(!result.short_sha.is_empty());
        assert_eq!(result.files_changed, 2);
        assert_eq!(result.added, 4);
        assert_eq!(result.removed, 1);
        assert_eq!(result.status.ahead, 1);
        assert_eq!(result.status.dirty_count, 0);
        assert_eq!(result.status.staged_count, 0);

        // Remote MUST remain untouched (never auto-push).
        let remote_head_after = git(&remote, &["rev-parse", "refs/heads/main"]);
        assert_eq!(remote_head_before, remote_head_after);
    }

    #[test]
    fn commit_surfaces_failing_pre_commit_hook_error_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        init_repo_with_commit(dir.path());
        std::fs::write(dir.path().join("change.txt"), "hello\n").unwrap();

        let hook_path = dir.path().join(".git/hooks/pre-commit");
        std::fs::write(
            &hook_path,
            "#!/bin/sh\necho 'hook blocked commit' >&2\nexit 1\n",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&hook_path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&hook_path, perms).unwrap();
        }

        let failure = git_commit_in_dir(dir.path(), "feat: blocked").unwrap_err();
        assert_eq!(failure.code, "failed");
        assert!(
            failure.message.contains("hook blocked commit"),
            "unexpected message: {}",
            failure.message
        );
        // Working tree changes remain dirty and uncommitted.
        let status = git_status_in_dir(dir.path()).unwrap();
        assert_eq!(status.dirty_count, 1);
    }

    #[test]
    fn derive_pr_url_handles_github_gitlab_and_rejects_unsafe_remotes() {
        assert_eq!(
            derive_pr_url("git@github.com:org/repo.git", Some("chat-7277")).as_deref(),
            Some("https://github.com/org/repo/compare/chat-7277?expand=1")
        );
        assert_eq!(
            derive_pr_url("https://github.com/org/repo", Some("feat/t-ax238")).as_deref(),
            Some("https://github.com/org/repo/compare/feat%2Ft-ax238?expand=1")
        );
        assert_eq!(
            derive_pr_url("git@gitlab.com:group/sub/repo.git", Some("fix/bug 1")).as_deref(),
            None,
            "branch names with whitespace are rejected"
        );
        assert_eq!(
            derive_pr_url("git@gitlab.com:group/sub/repo.git", Some("fix/bug")).as_deref(),
            Some(
                "https://gitlab.com/group/sub/repo/-/merge_requests/new?merge_request[source_branch]=fix%2Fbug"
            )
        );
        assert_eq!(
            derive_pr_url("https://gitlab.com/org/repo.git", Some("main")).as_deref(),
            Some(
                "https://gitlab.com/org/repo/-/merge_requests/new?merge_request[source_branch]=main"
            )
        );

        // Reject unsafe schemes, credentials, traversal, unsupported hosts, and invalid branches.
        for bad_remote in [
            "http://github.com/org/repo.git",
            "file:///tmp/repo.git",
            "javascript:alert(1)",
            "git://github.com/org/repo.git",
            "ssh://git@github.com/org/repo.git",
            "https://token@github.com/org/repo.git",
            "https://github.com/org/../other.git",
            "https://bitbucket.org/org/repo.git",
            "/local/path/repo.git",
            "git@github.com:/org/repo.git",
        ] {
            assert_eq!(
                derive_pr_url(bad_remote, Some("main")),
                None,
                "remote should be rejected: {bad_remote}"
            );
        }

        for bad_branch in [
            None,
            Some(""),
            Some("   "),
            Some("HEAD"),
            Some("../evil"),
            Some("a?b=1"),
        ] {
            assert_eq!(
                derive_pr_url("https://github.com/org/repo.git", bad_branch),
                None,
                "branch should be rejected: {bad_branch:?}"
            );
        }
    }

    #[test]
    fn resolve_pr_url_validates_remote_branch_and_detached_head() {
        let dir = tempfile::tempdir().unwrap();
        init_repo_with_commit(dir.path());

        let no_remote = resolve_pr_url_in_dir(dir.path(), None).unwrap_err();
        assert!(no_remote.message.contains("No origin remote"));

        git(
            dir.path(),
            &[
                "remote",
                "add",
                "origin",
                "https://bitbucket.org/org/repo.git",
            ],
        );
        let unsupported = resolve_pr_url_in_dir(dir.path(), None).unwrap_err();
        assert!(unsupported.message.contains("No hosted pull request URL"));

        git(
            dir.path(),
            &["remote", "set-url", "origin", "git@github.com:org/repo.git"],
        );
        git(dir.path(), &["checkout", "-b", "chat-7277"]);
        assert_eq!(
            resolve_pr_url_in_dir(dir.path(), None).unwrap(),
            "https://github.com/org/repo/compare/chat-7277?expand=1"
        );

        let sha = git(dir.path(), &["rev-parse", "HEAD"]);
        git(dir.path(), &["checkout", "--detach", &sha]);
        let detached_err = resolve_pr_url_in_dir(dir.path(), None).unwrap_err();
        assert!(detached_err.message.contains("detached HEAD"));
        assert_eq!(
            resolve_pr_url_in_dir(dir.path(), Some("chat-7277")).unwrap(),
            "https://github.com/org/repo/compare/chat-7277?expand=1"
        );
    }

    #[test]
    fn porcelain_v2_parser_handles_branch_headers_renames_untracked_and_conflicts() {
        let detached = parse_porcelain_v2_branch_z(
            b"# branch.oid 0123456789abcdef0123456789abcdef01234567\0# branch.head (detached)\0",
        );
        assert_eq!(
            detached,
            PorcelainV2Status {
                branch: Some("0123456".to_owned()),
                detached: true,
                ahead: 0,
                behind: 0,
                dirty_count: 0,
                staged_count: 0,
            }
        );

        let unborn = parse_porcelain_v2_branch_z(
            b"# branch.oid (initial)\0# branch.head main\0? new file.txt\0",
        );
        assert_eq!(
            unborn,
            PorcelainV2Status {
                branch: Some("main".to_owned()),
                detached: false,
                ahead: 0,
                behind: 0,
                dirty_count: 1,
                staged_count: 0,
            }
        );

        let mixed = parse_porcelain_v2_branch_z(
            b"# branch.oid abcdef1234567890\0# branch.head feat/perf\0# branch.ab +3 -2\0\
              1 M. N... 100644 100644 100644 111 222 src/a.rs\0\
              1 .M N... 100644 100644 100644 111 222 src/b.rs\0\
              2 R. N... 100644 100644 100644 111 222 R100 new name.rs\0old name.rs\0\
              u UU N... 100644 100644 100644 100644 111 222 333 conflict.rs\0\
              ? untracked file.txt\0\
              ! ignored.log\0",
        );
        assert_eq!(
            mixed,
            PorcelainV2Status {
                branch: Some("feat/perf".to_owned()),
                detached: false,
                ahead: 3,
                behind: 2,
                dirty_count: 5,
                staged_count: 3,
            }
        );

        let clean =
            parse_porcelain_v2_branch_z(b"# branch.oid abcdef1234567890\0# branch.head main\0");
        assert_eq!(clean.ahead, 0);
        assert_eq!(clean.behind, 0);
        assert_eq!(clean.dirty_count, 0);
        assert_eq!(clean.staged_count, 0);
    }
}
