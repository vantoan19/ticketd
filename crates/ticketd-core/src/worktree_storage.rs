//! Local measurements for a verified linked checkout.

pub(crate) mod boundary;

use std::{
    collections::{HashMap, HashSet},
    io::{self, Seek, Write},
    path::Path,
    process::Stdio,
};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::managed_worktrees::git_command;

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct WorktreeStorageMeasurement {
    pub size_bytes: Option<u64>,
    pub size_complete: bool,
    pub last_file_edit: Option<DateTime<Utc>>,
    pub edit_complete: bool,
}

struct TrackedPaths {
    paths: HashSet<Vec<u8>>,
    ignore_case: bool,
}

impl TrackedPaths {
    fn read(root: &Path) -> io::Result<Self> {
        let setting = git_command(root)
            .args([
                "config",
                "--type=bool",
                "--default=false",
                "--get",
                "core.ignorecase",
            ])
            .output()?;
        if !setting.status.success() {
            return Err(io::Error::other(
                "Git could not read checkout case matching",
            ));
        }
        let ignore_case = setting.stdout.trim_ascii() == b"true";
        let git = git_command(root)
            .args(["ls-files", "--cached", "-z"])
            .output()?;
        if !git.status.success() {
            return Err(io::Error::other("Git could not read the tracked paths"));
        }
        // Git's case-insensitive index lookup folds ASCII bytes.
        let paths = nul_paths(&git.stdout)
            .map(|path| {
                if ignore_case {
                    path.to_ascii_lowercase()
                } else {
                    path.to_vec()
                }
            })
            .collect();
        Ok(Self { paths, ignore_case })
    }

    fn contains(&self, path: &[u8]) -> bool {
        if self.ignore_case && path.iter().any(u8::is_ascii_uppercase) {
            self.paths.contains(&path.to_ascii_lowercase())
        } else {
            self.paths.contains(path)
        }
    }
}

fn nul_paths(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output
        .split(|&byte| byte == 0)
        .filter(|path| !path.is_empty())
}

pub(super) fn git_path(path: &Path) -> Option<Vec<u8>> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(path.as_os_str().as_bytes().to_vec())
    }
    #[cfg(windows)]
    {
        Some(path.to_str()?.replace('\\', "/").into_bytes())
    }
}

fn newest_unignored(
    root: &Path,
    mut candidates: HashMap<Vec<u8>, DateTime<Utc>>,
) -> io::Result<Option<DateTime<Utc>>> {
    if candidates.is_empty() {
        return Ok(None);
    }
    // Supply only paths already visited on the checkout filesystem. Asking Git
    // to discover all untracked files would do a second, unbounded directory walk.
    let mut input = tempfile::tempfile()?;
    {
        let mut paths = io::BufWriter::new(&mut input);
        for path in candidates.keys() {
            // A leading colon in a real file name must not become pathspec magic.
            paths.write_all(b"./")?;
            paths.write_all(path)?;
            paths.write_all(&[0])?;
        }
        paths.flush()?;
    }
    input.rewind()?;
    let git = git_command(root)
        .args(["check-ignore", "--no-index", "-z", "--stdin"])
        .env_remove("GIT_LITERAL_PATHSPECS")
        .env_remove("GIT_GLOB_PATHSPECS")
        .env_remove("GIT_NOGLOB_PATHSPECS")
        .env_remove("GIT_ICASE_PATHSPECS")
        .stdin(Stdio::from(input))
        .output()?;
    if !matches!(git.status.code(), Some(0 | 1)) {
        return Err(io::Error::other("Git could not check ignored paths"));
    }
    for ignored in nul_paths(&git.stdout) {
        if let Some(path) = ignored.strip_prefix(b"./") {
            candidates.remove(path);
        } else {
            return Err(io::Error::other("Git returned an unexpected ignored path"));
        }
    }
    Ok(candidates.into_values().max())
}

pub(super) fn measure(root: &Path) -> WorktreeStorageMeasurement {
    let tracked = TrackedPaths::read(root);
    let mut edit_complete = tracked.is_ok();
    let mut size_complete = true;
    let mut size = 0u64;
    let mut latest_tracked = None;
    let mut untracked = HashMap::new();
    let scan = boundary::walk(
        root,
        |path| {
            path.file_name()
                .is_none_or(|name| !name.eq_ignore_ascii_case(".git"))
        },
        |_| false,
        |path, entry| match entry {
            boundary::Entry::File {
                bytes, modified, ..
            } => {
                size_complete &= size.checked_add(bytes).is_some();
                size = size.saturating_add(bytes);
                if let Ok(tracked) = &tracked {
                    let path_and_time = git_path(path).zip(
                        modified
                            .and_then(|(seconds, nanos)| DateTime::from_timestamp(seconds, nanos)),
                    );
                    match path_and_time {
                        Some((path, modified)) if tracked.contains(&path) => {
                            latest_tracked = latest_tracked.max(Some(modified));
                        }
                        Some((path, modified)) => {
                            untracked.insert(path, modified);
                        }
                        None => edit_complete = false,
                    }
                }
            }
            boundary::Entry::Unreadable => {
                size_complete = false;
                edit_complete = false;
            }
            _ => {}
        },
    );
    size_complete &= scan.is_ok();
    edit_complete &= size_complete;
    let last_file_edit = if edit_complete {
        match newest_unignored(root, untracked) {
            Ok(latest_untracked) => latest_tracked.max(latest_untracked),
            Err(_) => {
                edit_complete = false;
                None
            }
        }
    } else {
        None
    };
    WorktreeStorageMeasurement {
        size_bytes: (size_complete || size != 0).then_some(size),
        size_complete,
        last_file_edit,
        edit_complete,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // Disposable Git fixture and timestamp assertions.
mod tests {
    use super::*;
    use std::{
        fs::{self, File},
        time::{Duration, UNIX_EPOCH},
    };

    #[test]
    fn last_edit_matches_the_git_index_after_a_case_only_rename() {
        let checkout = tempfile::tempdir().unwrap();
        let root = checkout.path();
        let git = |args: &[&str]| {
            let output = git_command(root).args(args).output().unwrap();
            assert!(
                output.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        git(&["init", "-q"]);
        let older = root.join(".gitignore");
        fs::write(&older, "*.log\n").unwrap();
        let tracked = root.join("report.log");
        let moved = root.join("renaming");
        let renamed = root.join("REPORT.log");
        fs::write(&tracked, "tracked despite ignore rules").unwrap();
        git(&["add", "-f", "report.log"]);
        fs::rename(&tracked, &moved).unwrap();
        fs::rename(&moved, &renamed).unwrap();
        assert_eq!(git(&["ls-files", "-z"]), b"report.log\0");

        for (path, seconds) in [(&older, 1_700_000_000), (&renamed, 1_700_000_100)] {
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
                .unwrap();
        }
        for (ignore_case, expected) in [("true", 1_700_000_100), ("false", 1_700_000_000)] {
            git(&["config", "core.ignorecase", ignore_case]);
            let storage = measure(root);
            assert!(storage.edit_complete);
            assert_eq!(storage.last_file_edit.unwrap().timestamp(), expected);
        }
    }
}
