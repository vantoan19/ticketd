//! Local measurements for a verified linked checkout.

pub(crate) mod boundary;

use std::{
    borrow::Cow,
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
        let (setting, git) = std::thread::scope(|scope| {
            let setting = scope.spawn(|| {
                git_command(root)
                    .args([
                        "config",
                        "--type=bool",
                        "--default=false",
                        "--get",
                        "core.ignorecase",
                    ])
                    .output()
            });
            let git = git_command(root)
                .args(["ls-files", "--cached", "-z"])
                .output();
            let setting = setting.join().unwrap_or_else(|_| {
                Err(io::Error::other(
                    "Git could not read checkout case matching",
                ))
            });
            (setting, git)
        });
        let setting = setting?;
        if !setting.status.success() {
            return Err(io::Error::other(
                "Git could not read checkout case matching",
            ));
        }
        let ignore_case = setting.stdout.trim_ascii() == b"true";
        let git = git?;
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

    fn contains(&self, path: &[u8], scratch: &mut Vec<u8>) -> bool {
        if self.ignore_case && path.iter().any(u8::is_ascii_uppercase) {
            scratch.clear();
            scratch.extend_from_slice(path);
            scratch.make_ascii_lowercase();
            self.paths.contains(scratch.as_slice())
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

pub(super) fn git_path(path: &Path) -> Option<Cow<'_, [u8]>> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(Cow::Borrowed(path.as_os_str().as_bytes()))
    }
    #[cfg(windows)]
    {
        Some(Cow::Owned(path.to_str()?.replace('\\', "/").into_bytes()))
    }
}

fn check_ignored<'a>(
    root: &Path,
    paths: impl IntoIterator<Item = &'a [u8]>,
) -> io::Result<Vec<u8>> {
    let mut input = tempfile::tempfile()?;
    {
        let mut writer = io::BufWriter::new(&mut input);
        for path in paths {
            // A leading colon in a real file name must not become pathspec magic.
            writer.write_all(b"./")?;
            writer.write_all(path)?;
            writer.write_all(&[0])?;
        }
        writer.flush()?;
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
    Ok(git.stdout)
}

fn top_level_dir(path: &[u8]) -> Option<&[u8]> {
    path.iter()
        .position(|&byte| byte == b'/')
        .filter(|&index| index > 0)
        .map(|index| &path[..index])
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
    if candidates.len() > 256 {
        let dir_stdout = {
            let top_dirs: HashSet<&[u8]> = candidates
                .keys()
                .filter_map(|path| top_level_dir(path))
                .collect();
            if top_dirs.is_empty() {
                None
            } else {
                // Probe without a trailing slash so `dir/*` with `!dir/keep` does not
                // falsely match the directory itself; per gitignore(5), an ignored
                // directory excludes every descendant unconditionally.
                Some(check_ignored(root, top_dirs)?)
            }
        };
        if let Some(stdout) = dir_stdout {
            let mut ignored_dirs = HashSet::new();
            for ignored in nul_paths(&stdout) {
                if let Some(dir) = ignored.strip_prefix(b"./") {
                    ignored_dirs.insert(dir);
                } else {
                    return Err(io::Error::other("Git returned an unexpected ignored path"));
                }
            }
            if !ignored_dirs.is_empty() {
                candidates.retain(|path, _| {
                    top_level_dir(path).is_none_or(|dir| !ignored_dirs.contains(dir))
                });
                if candidates.is_empty() {
                    return Ok(None);
                }
            }
        }
    }
    let stdout = check_ignored(root, candidates.keys().map(Vec::as_slice))?;
    for ignored in nul_paths(&stdout) {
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
    let mut scratch = Vec::new();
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
                        Some((path, modified)) if tracked.contains(&path, &mut scratch) => {
                            latest_tracked = latest_tracked.max(Some(modified));
                        }
                        Some((path, modified)) => {
                            if latest_tracked.is_none_or(|latest| modified > latest) {
                                untracked.insert(path.into_owned(), modified);
                            }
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
        if let Some(latest) = latest_tracked {
            untracked.retain(|_, modified| *modified > latest);
        }
        if untracked.is_empty() {
            latest_tracked
        } else {
            match newest_unignored(root, untracked) {
                Ok(latest_untracked) => latest_tracked.max(latest_untracked),
                Err(_) => {
                    edit_complete = false;
                    None
                }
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
