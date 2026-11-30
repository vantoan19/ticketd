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

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct WorktreeStorageMeasurement {
    pub size_bytes: Option<u64>,
    pub size_complete: bool,
    pub last_file_edit: Option<DateTime<Utc>>,
    pub edit_complete: bool,
}

fn tracked_paths(root: &Path) -> io::Result<HashSet<Vec<u8>>> {
    let git = git_command(root)
        .args(["ls-files", "--cached", "-z"])
        .output()?;
    if !git.status.success() {
        return Err(io::Error::other("Git could not read the tracked paths"));
    }
    Ok(nul_paths(&git.stdout).map(<[u8]>::to_vec).collect())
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
    let tracked = tracked_paths(root);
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
