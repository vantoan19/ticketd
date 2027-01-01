//! Repository comparisons scoped to an authorized local folder.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;

const GIT_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;
const WORKTREE_READ_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 256;
const MAX_DIFF_BYTES: usize = 4 * 1024 * 1024;

pub struct ChatGitComparison {
    root: PathBuf,
    folder: DiffFolder,
    worktree: Option<PathBuf>,
}

pub enum GitComparisonScope<'a> {
    Uncommitted,
    Branch,
    Commit(&'a str),
}

pub struct GitComparisonBase {
    pub label: String,
    oid: String,
}

pub struct GitComparisonCommit {
    pub id: String,
    pub subject: String,
}

pub struct GitChangeFile {
    pub path: String,
    pub from: Option<String>,
    pub diff: Option<ChatFileDiff>,
}

#[derive(Default)]
pub struct GitChanges {
    pub files: Vec<GitChangeFile>,
    pub incomplete: bool,
}

#[derive(PartialEq, Eq)]
struct Blob<'a> {
    mode: &'a str,
    oid: &'a str,
}

struct IndexEntry<'a> {
    blob: Blob<'a>,
    modified: Option<Duration>,
    #[cfg(unix)]
    changed: Option<Duration>,
    size: Option<u64>,
}

impl IndexEntry<'_> {
    fn matches(&self, metadata: &fs::Metadata, index_time: Option<Duration>) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let changed = u64::try_from(metadata.ctime())
                .ok()
                .zip(u32::try_from(metadata.ctime_nsec()).ok())
                .map(|(secs, nanos)| Duration::new(secs, nanos));
            if self.changed != changed {
                return false;
            }
        }
        // Entries as new as the index can have matching stat data after a write.
        self.modified
            .zip(index_time)
            .is_some_and(|(recorded, index)| {
                recorded < index
                    && self.size == Some(metadata.len())
                    && metadata.modified().ok().and_then(since_epoch) == Some(recorded)
            })
    }
}

fn since_epoch(time: SystemTime) -> Option<Duration> {
    time.duration_since(UNIX_EPOCH).ok()
}

fn git_path(value: &[u8]) -> Result<&Path, Error> {
    std::str::from_utf8(value)
        .map(|path| Path::new(path.trim_end_matches(['\r', '\n'])))
        .map_err(|_| invalid("Git returned a folder that is not valid Unicode."))
}

fn index_timestamp(stat: &str, field: &str) -> Option<Duration> {
    let time = stat
        .lines()
        .find_map(|line| line.trim_start().strip_prefix(field))?;
    let (secs, nanos) = time.split_once(':')?;
    Some(Duration::new(secs.parse().ok()?, nanos.parse().ok()?))
}

fn object_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn entries(bytes: &[u8]) -> Result<BTreeMap<&str, Blob<'_>>, Error> {
    let mut tree = BTreeMap::new();
    let text = std::str::from_utf8(bytes)
        .map_err(|_| invalid("Git returned a path that is not valid Unicode."))?;
    for row in text.split_terminator('\0') {
        let (metadata, path) = row
            .split_once('\t')
            .ok_or_else(|| invalid("Git returned an incomplete file entry."))?;
        let mut fields = metadata.split_whitespace();
        let mode = fields.next().unwrap_or_default();
        let oid = fields.nth(1).unwrap_or_default();
        if !object_id(oid) {
            return Err(invalid("Git returned an invalid file object."));
        }
        tree.insert(path, Blob { mode, oid });
    }
    Ok(tree)
}

fn index_entries(bytes: &[u8]) -> Result<BTreeMap<&str, IndexEntry<'_>>, Error> {
    let mut index = BTreeMap::new();
    let mut text = std::str::from_utf8(bytes)
        .map_err(|_| invalid("Git returned a path that is not valid Unicode."))?;
    let invalid_index = || invalid("Git returned an incomplete index entry.");
    while !text.is_empty() {
        let (entry, rest) = text.split_once('\0').ok_or_else(invalid_index)?;
        // shortcut: Git's debug stat format, recheck the parser when Git changes it.
        let (stat, rest) = rest.split_once("\tflags: ").ok_or_else(invalid_index)?;
        let (_, next) = rest.split_once('\n').ok_or_else(invalid_index)?;
        text = next;
        let (header, path) = entry.split_once('\t').ok_or_else(invalid_index)?;
        let mut fields = header.split_whitespace();
        let (Some(mode), Some(oid), Some(stage)) = (fields.next(), fields.next(), fields.next())
        else {
            return Err(invalid_index());
        };
        if stage != "0" {
            continue;
        }
        if !object_id(oid) {
            return Err(invalid_index());
        }
        let modified = index_timestamp(stat, "mtime: ");
        let size = stat
            .lines()
            .find_map(|line| line.trim_start().strip_prefix("size: "))
            .and_then(|size| size.parse().ok());
        index.insert(
            path,
            IndexEntry {
                blob: Blob { mode, oid },
                modified,
                size,
                #[cfg(unix)]
                changed: index_timestamp(stat, "ctime: "),
            },
        );
    }
    Ok(index)
}

impl ChatGitComparison {
    pub fn open(path: &Path) -> Result<Option<Self>, Error> {
        let Ok(root) = local_path_syntax(path) else {
            return Ok(None);
        };
        if !root.is_absolute() {
            return Ok(None);
        }
        let Ok(_opened) = open_local(&root, &root, true, false) else {
            return Ok(None);
        };
        let root = local_path_syntax(&fs::canonicalize(&root)?)?;
        let folder = DiffFolder::bind(&root)?;
        let mut repo = Self {
            root,
            folder,
            worktree: None,
        };
        match repo.git(&["rev-parse", "--is-inside-work-tree"]) {
            Ok(output) if output.status.success() && output.stdout.starts_with(b"true") => {
                let top = repo.checked(&["rev-parse", "--show-toplevel"])?;
                let prefix = repo.checked(&["rev-parse", "--show-prefix"])?;
                let top = local_path_syntax(git_path(&top)?)?;
                let prefix = local_path_syntax(git_path(&prefix)?)?;
                if !top.is_absolute() || prefix.is_absolute() || top.join(prefix) != repo.root {
                    return Err(invalid(
                        "The Git worktree does not contain the Chat's folder.",
                    ));
                }
                repo.worktree = Some(top);
                Ok(Some(repo))
            }
            Ok(_) => Ok(None),
            Err(Error::Directory(error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn git(&self, args: &[&str]) -> Result<Output, Error> {
        self.folder.verify(&self.root)?;
        let mut git = read_git(&self.root);
        if let Some(worktree) = &self.worktree {
            git.env("GIT_WORK_TREE", worktree);
        }
        let mut child = git
            .args(["--no-pager", "-c", "core.fsmonitor=false"])
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut bytes = Vec::new();
        let read = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Git output unavailable"))
            .and_then(|stdout| stdout.take(GIT_OUTPUT_BYTES + 1).read_to_end(&mut bytes));
        if read.is_err() || bytes.len() as u64 > GIT_OUTPUT_BYTES {
            let _ = child.kill();
        }
        let mut output = child.wait_with_output()?;
        self.folder.verify(&self.root)?;
        if read? as u64 > GIT_OUTPUT_BYTES {
            return Err(invalid("This Git comparison is too large."));
        }
        output.stdout = bytes;
        Ok(output)
    }

    fn checked(&self, args: &[&str]) -> Result<Vec<u8>, Error> {
        let output = self.git(args)?;
        if !output.status.success() {
            return Err(invalid("Git could not read this comparison."));
        }
        Ok(output.stdout)
    }

    fn resolve(&self, revision: &str) -> Result<Option<String>, Error> {
        let output = self.git(&[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            revision,
        ])?;
        let oid = String::from_utf8_lossy(&output.stdout);
        Ok((output.status.success() && object_id(oid.trim())).then(|| oid.trim().to_owned()))
    }

    pub fn resolve_commit(&self, sha: &str) -> Result<Option<String>, Error> {
        if !(7..=64).contains(&sha.len()) || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid("Choose a valid Git commit ID."));
        }
        let oid = self.resolve(&format!("{sha}^{{commit}}"))?;
        Ok(oid.filter(|oid| {
            oid.to_ascii_lowercase()
                .starts_with(&sha.to_ascii_lowercase())
        }))
    }

    pub fn commits(&self) -> Result<Vec<GitComparisonCommit>, Error> {
        if self.resolve("HEAD")?.is_none() {
            return Ok(Vec::new());
        }
        let log = self.checked(&[
            "log",
            "--no-show-signature",
            "--no-notes",
            "--max-count=40",
            "--format=%H%x00%s",
            "-z",
            "HEAD",
            "--",
            ".",
        ])?;
        let log = String::from_utf8_lossy(&log);
        let mut fields = log.split_terminator('\0');
        let mut commits = Vec::new();
        while let Some((id, subject)) = fields.next().zip(fields.next()) {
            if object_id(id) {
                commits.push(GitComparisonCommit {
                    id: id.to_owned(),
                    subject: subject.chars().take(120).collect(),
                });
            }
        }
        Ok(commits)
    }

    pub fn branch_base(&self) -> Result<Option<GitComparisonBase>, Error> {
        let Some(head) = self.resolve("HEAD")? else {
            return Ok(None);
        };
        let mut same_as_head = None;
        for reference in [
            "refs/remotes/origin/HEAD",
            "refs/heads/main",
            "refs/heads/master",
            "@{upstream}",
        ] {
            let Some(commit) = self.resolve(&format!("{reference}^{{commit}}"))? else {
                continue;
            };
            let label = if reference == "@{upstream}" {
                "upstream"
            } else {
                reference
                    .trim_start_matches("refs/heads/")
                    .trim_start_matches("refs/remotes/")
            }
            .to_owned();
            if commit == head {
                same_as_head = Some(GitComparisonBase { label, oid: commit });
                continue;
            }
            let base = self.git(&["merge-base", &head, &commit])?;
            let oid = String::from_utf8_lossy(&base.stdout);
            if base.status.success() && object_id(oid.trim()) {
                return Ok(Some(GitComparisonBase {
                    label,
                    oid: oid.trim().to_owned(),
                }));
            }
        }
        Ok(same_as_head)
    }

    fn tree(&self, revision: Option<&str>) -> Result<Vec<u8>, Error> {
        revision.map_or_else(
            || Ok(Vec::new()),
            |oid| self.checked(&["ls-tree", "-r", "-z", oid, "--", "."]),
        )
    }

    fn blob(&self, file: Option<&Blob<'_>>) -> Result<Option<Vec<u8>>, Error> {
        let Some(file) = file else { return Ok(None) };
        if !matches!(file.mode, "100644" | "100755") {
            return Err(invalid("This Git entry is not an ordinary file."));
        }
        let size = self.checked(&["cat-file", "-s", file.oid])?;
        let size = String::from_utf8_lossy(&size)
            .trim()
            .parse::<u64>()
            .map_err(|_| invalid("Git did not report the file size."))?;
        if size > DIFF_FILE_BYTES {
            return Err(invalid("This Git file is too large to diff."));
        }
        self.folder.verify(&self.root)?;
        let bytes = read_blob(&self.root, file.oid, size)?;
        self.folder.verify(&self.root)?;
        Ok(Some(bytes))
    }

    pub fn read(&self, scope: GitComparisonScope<'_>) -> Result<GitChanges, Error> {
        let (before, after) = match scope {
            GitComparisonScope::Commit(sha) => {
                let commit = self
                    .resolve_commit(sha)?
                    .ok_or_else(|| invalid("This commit is unavailable in this checkout."))?;
                (self.resolve(&format!("{commit}^1"))?, Some(commit))
            }
            GitComparisonScope::Branch => {
                let base = self
                    .branch_base()?
                    .ok_or_else(|| invalid("This branch has no available comparison base."))?;
                (Some(base.oid), self.resolve("HEAD")?)
            }
            GitComparisonScope::Uncommitted => (self.resolve("HEAD")?, None),
        };
        let before_bytes = self.tree(before.as_deref())?;
        let before = entries(&before_bytes)?;
        let Some(after) = after else {
            return self.uncommitted(&before);
        };
        let after_bytes = self.tree(Some(&after))?;
        let after = entries(&after_bytes)?;
        let mut changes = GitChanges::default();
        let mut budget = MAX_DIFF_BYTES;
        let paths = before
            .keys()
            .chain(after.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for path in paths {
            let old = before.get(path);
            let new = after.get(path);
            if old == new {
                continue;
            }
            if changes.files.len() == MAX_FILES || budget == 0 {
                changes.incomplete = true;
                break;
            }
            let diff = self.blob(old).and_then(|old| {
                let new = self.blob(new)?;
                diff_bytes(path, old.as_deref(), new.as_deref())
            });
            changes.add(path, diff.ok(), &mut budget);
        }
        Ok(changes)
    }

    fn uncommitted(&self, before: &BTreeMap<&str, Blob<'_>>) -> Result<GitChanges, Error> {
        // The index lists candidates without asking Git to open worktree files or run clean filters.
        let index_path =
            self.checked(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?;
        let index_time = git_path(&index_path)
            .ok()
            .and_then(|path| fs::symlink_metadata(path).ok())
            .and_then(|metadata| metadata.modified().ok())
            .and_then(since_epoch);
        let indexed = self.checked(&["ls-files", "--stage", "--debug", "-z", "--", "."])?;
        let indexed = index_entries(&indexed)?;
        let untracked = self.checked(&[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ])?;
        let untracked = std::str::from_utf8(&untracked)
            .map_err(|_| invalid("Git returned a path that is not valid Unicode."))?;
        let paths = before
            .keys()
            .chain(indexed.keys())
            .copied()
            .chain(untracked.split_terminator('\0'))
            .collect::<BTreeSet<_>>();
        let mut changes = GitChanges::default();
        let mut budget = MAX_DIFF_BYTES;
        let mut read_bytes = 0;
        let batch = LocalFileBatch::new(&self.root)?;
        for path in paths {
            if changes.files.len() == MAX_FILES || budget == 0 || read_bytes >= WORKTREE_READ_BYTES
            {
                changes.incomplete = true;
                break;
            }
            let old = before.get(path);
            let entry = indexed.get(path);
            let staged = entry.map(|entry| &entry.blob);
            let local_path = Path::new(path);
            // An unchanged indexed file needs no content read, including when Git checked out CRLF.
            let matches_index = if let Some(entry) = entry {
                batch
                    .metadata(local_path)
                    .is_ok_and(|metadata| entry.matches(&metadata, index_time))
            } else {
                false
            };
            if matches_index && old == staged {
                continue;
            }
            let current = if matches_index {
                self.blob(staged)
            } else {
                batch.read(local_path, DIFF_FILE_BYTES).map(Some)
            };
            let current = match current {
                Ok(bytes) => bytes,
                Err(Error::Directory(error)) if error.kind() == io::ErrorKind::NotFound => None,
                Err(_) => {
                    changes.add(path, None, &mut budget);
                    continue;
                }
            };
            read_bytes += current.as_ref().map_or(0, |bytes| bytes.len() as u64);
            let diff = self.blob(old).and_then(|old_bytes| {
                let current = current.as_deref();
                let before = old_bytes.as_deref();
                if same_text(before, current) {
                    return if old == staged {
                        Ok(None)
                    } else {
                        Ok(Some(diff_bytes(
                            path,
                            before,
                            self.blob(staged)?.as_deref(),
                        )?))
                    };
                }
                Ok(Some(diff_bytes(path, before, current)?))
            });
            if matches!(diff, Ok(None)) {
                continue;
            }
            changes.add(path, diff.ok().flatten(), &mut budget);
        }
        self.folder.verify(&self.root)?;
        Ok(changes)
    }
}

fn same_text(before: Option<&[u8]>, after: Option<&[u8]>) -> bool {
    if before == after {
        return true;
    }
    let Some((before, after)) = before.zip(after) else {
        return false;
    };
    let (Ok(before), Ok(after)) = (std::str::from_utf8(before), std::str::from_utf8(after)) else {
        return false;
    };
    !before.contains('\0')
        && !after.contains('\0')
        && before.replace("\r\n", "\n") == after.replace("\r\n", "\n")
}

impl GitChanges {
    fn add(&mut self, path: &str, diff: Option<ChatFileDiff>, budget: &mut usize) {
        let size = diff.as_ref().map_or(0, |diff| {
            diff.hunks
                .iter()
                .flat_map(|hunk| &hunk.lines)
                .map(|line| line.text.len() + 30)
                .sum()
        });
        let diff = if size <= *budget {
            diff
        } else {
            self.incomplete = true;
            None
        };
        *budget = budget.saturating_sub(size);
        self.files.push(GitChangeFile {
            path: path.to_owned(),
            from: None,
            diff,
        });
    }
}
