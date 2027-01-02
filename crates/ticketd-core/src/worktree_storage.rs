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

use crate::git::{Hooks, command};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct WorktreeStorageMeasurement {
    pub size_bytes: Option<u64>,
    pub size_complete: bool,
    pub last_file_edit: Option<DateTime<Utc>>,
    pub edit_complete: bool,
}

struct TrackedPaths {
    raw: Vec<u8>,
    ignore_case: bool,
}

struct TrackedPathSet<'a> {
    paths: HashSet<&'a [u8]>,
    ignore_case: bool,
}

impl TrackedPaths {
    fn read(root: &Path) -> io::Result<Self> {
        let (setting, git) = std::thread::scope(|scope| {
            let setting = scope.spawn(|| {
                command(root, Hooks::On)?
                    .args([
                        "config",
                        "--type=bool",
                        "--default=false",
                        "--get",
                        "core.ignorecase",
                    ])
                    .output()
            });
            let git = command(root, Hooks::On)
                .and_then(|mut git| git.args(["ls-files", "--cached", "-z"]).output());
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
        let mut raw = git.stdout;
        if ignore_case {
            // Git's case-insensitive index lookup folds ASCII bytes; NUL delimiters stay intact.
            raw.make_ascii_lowercase();
        }
        Ok(Self { raw, ignore_case })
    }

    fn index(&self) -> TrackedPathSet<'_> {
        let count = self.raw.iter().filter(|&&byte| byte == 0).count();
        let mut paths = HashSet::with_capacity(count);
        for path in nul_paths(&self.raw) {
            paths.insert(path);
        }
        TrackedPathSet {
            paths,
            ignore_case: self.ignore_case,
        }
    }
}

impl TrackedPathSet<'_> {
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
    let git = command(root, Hooks::On)?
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

/// Windows Git can treat a junction as a directory. Only let its worktree
/// status inspect a checkout when every junction is under an ignored
/// directory that Git can prune and nothing tracked passes through it.
#[cfg(windows)]
pub(super) fn junctions_are_ignored(
    root: &Path,
    junctions: &[std::path::PathBuf],
) -> io::Result<bool> {
    let mut parents = Vec::with_capacity(junctions.len());
    let mut names = Vec::with_capacity(junctions.len());
    for junction in junctions {
        let Some(name) = git_path(junction) else {
            return Ok(false);
        };
        names.push(name.into_owned());
        let chain = junction
            .ancestors()
            .skip(1)
            .take_while(|parent| !parent.as_os_str().is_empty())
            .map(|parent| git_path(parent).map(Cow::into_owned))
            .collect::<Option<Vec<_>>>();
        let Some(chain) = chain else {
            return Ok(false);
        };
        parents.push(chain);
    }
    let candidates: HashSet<_> = parents.iter().flatten().map(Vec::as_slice).collect();
    let stdout = check_ignored(root, candidates)?;
    let ignored: HashSet<_> = nul_paths(&stdout)
        .filter_map(|path| path.strip_prefix(b"./"))
        .collect();
    if !parents.iter().all(|chain| {
        chain
            .iter()
            .any(|parent| ignored.contains(parent.as_slice()))
    }) {
        return Ok(false);
    }

    let tracked = TrackedPaths::read(root)?;
    Ok(names.iter_mut().all(|junction| {
        if tracked.ignore_case {
            junction.make_ascii_lowercase();
        }
        !nul_paths(&tracked.raw).any(|path| {
            path == junction.as_slice()
                || path
                    .strip_prefix(junction.as_slice())
                    .is_some_and(|rest| rest.starts_with(b"/"))
        })
    }))
}

fn ancestor_dirs(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.iter()
        .enumerate()
        .filter_map(|(index, &byte)| (byte == b'/' && index > 0).then_some(&path[..index]))
        .take(4)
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
            let dirs: HashSet<&[u8]> = candidates
                .keys()
                .flat_map(|path| ancestor_dirs(path))
                .collect();
            if dirs.is_empty() {
                None
            } else {
                // Probe without a trailing slash so `dir/*` with `!dir/keep` does not
                // falsely match the directory itself; per gitignore(5), an ignored
                // directory excludes every descendant unconditionally.
                Some(check_ignored(root, dirs)?)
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
                candidates
                    .retain(|path, _| !ancestor_dirs(path).any(|dir| ignored_dirs.contains(dir)));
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
    let mut size_complete = true;
    let mut walk_edit_complete = true;
    let mut size = 0u64;
    let mut files: Vec<(Vec<u8>, DateTime<Utc>)> = Vec::new();
    let (tracked, scan) = std::thread::scope(|scope| {
        let tracked = scope.spawn(|| TrackedPaths::read(root));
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
                    if walk_edit_complete {
                        let path_and_time =
                            git_path(path).zip(modified.and_then(|(seconds, nanos)| {
                                DateTime::from_timestamp(seconds, nanos)
                            }));
                        match path_and_time {
                            Some((path, modified)) => files.push((path.into_owned(), modified)),
                            None => walk_edit_complete = false,
                        }
                    }
                }
                boundary::Entry::Unreadable => {
                    size_complete = false;
                    walk_edit_complete = false;
                }
                _ => {}
            },
        );
        let tracked = tracked
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("Git could not read the tracked paths")));
        (tracked, scan)
    });
    size_complete &= scan.is_ok();
    let mut edit_complete = size_complete && walk_edit_complete && tracked.is_ok();
    let last_file_edit = if edit_complete && let Ok(tracked) = tracked {
        let tracked_set = tracked.index();
        let mut latest_tracked = None;
        let mut scratch = Vec::new();
        files.retain(|(path, modified)| {
            if tracked_set.contains(path, &mut scratch) {
                latest_tracked = latest_tracked.max(Some(*modified));
                false
            } else {
                true
            }
        });
        let untracked: HashMap<Vec<u8>, DateTime<Utc>> = files
            .into_iter()
            .filter(|(_, modified)| latest_tracked.is_none_or(|latest| *modified > latest))
            .collect();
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
            let output = command(root, Hooks::On)
                .unwrap()
                .args(args)
                .output()
                .unwrap();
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
