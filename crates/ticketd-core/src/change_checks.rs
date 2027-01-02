//! Whether a requested change happened, read from the target itself. A Turn that succeeded,
//! or a reply saying the work is done, is not looked at.
//!
//! A baseline is captured when the change is requested and compared with the target later.
//! Nothing here judges whether a change is complete; that is the person's decision.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    Error, Workspace,
    git::{Hooks, command},
};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What a requested change is meant to alter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChangeTarget {
    Document {
        id: String,
    },
    /// An implementation in a folder kept by Git, such as a Chat's execution folder.
    Folder {
        path: PathBuf,
    },
    /// A new version of an Artifact, started from one exact version. Only the Agent the
    /// request is addressed to delivers it, by saving during that request's turn.
    Artifact {
        id: String,
        version_id: String,
    },
}

/// The target as it was when the change was requested.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeBaseline {
    pub target: ChangeTarget,
    seen: Seen,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Seen {
    Document(String),
    /// None means there was no starting Git revision, including older baselines
    /// that could not distinguish a missing revision from a read failure.
    Folder(Option<FolderState>),
    FolderUnavailable(String),
    /// The result is recorded by the save that delivers it, so nothing is compared.
    Artifact,
}

/// The last commit and the files that differed from it, by the fingerprint of each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FolderState {
    head: String,
    dirty: BTreeMap<String, Option<String>>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// What the target shows now, compared with its baseline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChangeCheck {
    /// The target reads as it did; there is no result to record.
    Unchanged,
    /// The Document's title or contents differ. `revision` identifies what was read.
    DocumentChanged { revision: String },
    /// The folder gained commits or uncommitted edits. Files that already differed when
    /// the change was requested are listed only if they differ from that now.
    FolderChanged {
        revision: String,
        commits: Vec<String>,
        committed: Vec<String>,
        uncommitted: Vec<String>,
    },
    /// The requested version was saved.
    ArtifactSaved {
        artifact_id: String,
        version_id: String,
        number: u32,
    },
    /// The Agent submitted what was already saved, so no version was added.
    ArtifactUnchanged,
    /// Current moved on: the Agent's save is kept beside it for the person to decide.
    ArtifactStale { draft_version_id: String },
    /// Current moved on before a Design save: the unfinished version `number` is kept for
    /// the person to decide.
    ArtifactWaiting { attempt_id: String, number: u32 },
    /// The target cannot be read, so no result can be confirmed.
    Unverifiable { reason: String },
}

fn fingerprint(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hex(hash)
}

fn hex(hash: Sha256) -> String {
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn git(folder: &Path, arguments: &[&str]) -> std::io::Result<Option<String>> {
    let output = command(folder, Hooks::Off)?
        .args(["-c", "core.quotePath=false"])
        .args(arguments)
        .output()?;
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout))
        .transpose()
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

fn file_fingerprint(path: &Path) -> Option<String> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if metadata.is_symlink() {
        let link = std::fs::read_link(path).ok()?;
        return Some(fingerprint(&[b"link", link.as_os_str().as_encoded_bytes()]));
    }
    if !metadata.is_file() {
        return None;
    }
    // Read in pieces: an untracked file can be larger than memory.
    let mut hash = Sha256::new();
    hash.update(b"file");
    std::io::copy(&mut std::fs::File::open(path).ok()?, &mut hash).ok()?;
    Some(hex(hash))
}

fn folder_state(folder: &Path) -> std::io::Result<Option<FolderState>> {
    let Some(root) = git(folder, &["rev-parse", "--show-toplevel"])? else {
        return Ok(None);
    };
    let root = PathBuf::from(root.trim_end());
    let Some(head) = git(folder, &["rev-parse", "--verify", "HEAD"])? else {
        return Ok(None);
    };
    let head = head.trim_end().to_owned();
    let status = git(
        folder,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ],
    )?
    .ok_or_else(|| std::io::Error::other("Git could not read the checkout status"))?;
    let dirty = status
        .split('\0')
        .filter_map(|entry| entry.get(3..))
        .map(|path| (path.to_owned(), file_fingerprint(&root.join(path))))
        .collect();
    Ok(Some(FolderState { head, dirty }))
}

fn check_folder(folder: &Path, before: Option<&FolderState>) -> ChangeCheck {
    check_folder_state(folder, before).unwrap_or_else(|error| ChangeCheck::Unverifiable {
        reason: format!(
            "Git could not read the folder. Check the Git settings and try again. {error}"
        ),
    })
}

fn check_folder_state(folder: &Path, before: Option<&FolderState>) -> std::io::Result<ChangeCheck> {
    let unverifiable = |reason: &str| ChangeCheck::Unverifiable {
        reason: reason.into(),
    };
    let Some(before) = before else {
        return Ok(unverifiable(
            "the folder had no Git history when the change was requested, so there is nothing to compare",
        ));
    };
    let Some(now) = folder_state(folder)? else {
        return Ok(unverifiable(
            "the folder or its Git history can no longer be read",
        ));
    };
    if git(
        folder,
        &["merge-base", "--is-ancestor", &before.head, &now.head],
    )?
    .is_none()
    {
        return Ok(unverifiable(
            "the folder's history no longer contains where the request started",
        ));
    }
    let range = format!("{}..{}", before.head, now.head);
    let lines = |output: Option<String>| -> Option<Vec<String>> {
        Some(
            output?
                .split(['\0', '\n'])
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    };
    let (Some(commits), Some(committed)) = (
        lines(git(folder, &["rev-list", &range])?),
        lines(git(
            folder,
            &["diff", "--name-only", "-z", "--no-renames", &range, "--"],
        )?),
    ) else {
        return Ok(unverifiable("Git could not list what the folder gained"));
    };
    let mut uncommitted: Vec<String> = now
        .dirty
        .iter()
        .filter(|(path, fingerprint)| before.dirty.get(*path) != Some(*fingerprint))
        .map(|(path, _)| path.clone())
        .collect();
    // A file that differed at the request and was put back, without a commit, changed too.
    uncommitted.extend(
        before
            .dirty
            .keys()
            .filter(|path| !now.dirty.contains_key(*path) && !committed.contains(path))
            .cloned(),
    );
    uncommitted.sort();
    if commits.is_empty() && uncommitted.is_empty() {
        return Ok(ChangeCheck::Unchanged);
    }
    let mut parts = vec![now.head.as_bytes()];
    for (path, state) in &now.dirty {
        parts.push(path.as_bytes());
        parts.push(state.as_deref().unwrap_or_default().as_bytes());
    }
    Ok(ChangeCheck::FolderChanged {
        revision: fingerprint(&parts),
        commits,
        committed,
        uncommitted,
    })
}

impl Workspace {
    /// What an Agent that may not change files changed all the same: new commits, and
    /// files of the project that differ from `baseline`. New files that a test run
    /// leaves behind don't count. `None` when nothing did.
    pub(crate) fn changed_project_files(
        &self,
        baseline: &ChangeBaseline,
    ) -> Result<Option<String>, Error> {
        let ChangeTarget::Folder { path } = &baseline.target else {
            return Ok(None);
        };
        let Seen::Folder(Some(before)) = &baseline.seen else {
            return Ok(None);
        };
        Ok(match self.check_change(baseline)? {
            ChangeCheck::FolderChanged {
                commits,
                uncommitted,
                ..
            } => {
                if !commits.is_empty() {
                    return Ok(Some("a new commit was made".to_owned()));
                }
                let files: Vec<String> = uncommitted
                    .into_iter()
                    .filter(|file| {
                        before.dirty.contains_key(file)
                            || git(path, &["ls-files", "--error-unmatch", "--", file])
                                .is_ok_and(|found| found.is_some())
                    })
                    .collect();
                (!files.is_empty()).then(|| format!("{} changed", files.join(", ")))
            }
            ChangeCheck::Unverifiable { reason } => Some(reason),
            ChangeCheck::Unchanged
            | ChangeCheck::DocumentChanged { .. }
            | ChangeCheck::ArtifactSaved { .. }
            | ChangeCheck::ArtifactUnchanged
            | ChangeCheck::ArtifactStale { .. }
            | ChangeCheck::ArtifactWaiting { .. } => None,
        })
    }

    fn document_revision(&self, id: &str) -> Result<String, Error> {
        let document = self.show_document(id)?;
        if document.trashed {
            return Err(Error::DocumentTrashed(id.to_owned()));
        }
        Ok(fingerprint(&[
            document.title.unwrap_or_default().as_bytes(),
            document.body.as_bytes(),
        ]))
    }

    /// Record how the target reads before a change to it is requested. A folder that
    /// cannot be compared is still accepted; its check says why nothing can be confirmed.
    pub fn capture_change_baseline(&self, target: &ChangeTarget) -> Result<ChangeBaseline, Error> {
        Ok(ChangeBaseline {
            target: target.clone(),
            seen: match target {
                ChangeTarget::Document { id } => Seen::Document(self.document_revision(id)?),
                ChangeTarget::Folder { path } => match folder_state(path) {
                    Ok(state) => Seen::Folder(state),
                    Err(error) => Seen::FolderUnavailable(error.to_string()),
                },
                ChangeTarget::Artifact { id, version_id } => {
                    self.artifact(id, Some(version_id))?;
                    Seen::Artifact
                }
            },
        })
    }

    /// Read the target again and say what differs from the baseline.
    pub fn check_change(&self, baseline: &ChangeBaseline) -> Result<ChangeCheck, Error> {
        let (id, before) = match (&baseline.target, &baseline.seen) {
            (ChangeTarget::Document { id }, Seen::Document(revision)) => (id, revision),
            (ChangeTarget::Folder { path }, Seen::Folder(state)) => {
                return Ok(check_folder(path, state.as_ref()));
            }
            (ChangeTarget::Folder { .. }, Seen::FolderUnavailable(error)) => {
                return Ok(ChangeCheck::Unverifiable {
                    reason: format!(
                        "Git could not read the folder when the change was requested. Check the Git settings and request the change again. {error}"
                    ),
                });
            }
            // `change_requests` reads what the save recorded.
            (ChangeTarget::Artifact { .. }, Seen::Artifact) => return Ok(ChangeCheck::Unchanged),
            _ => {
                return Ok(ChangeCheck::Unverifiable {
                    reason: "what was recorded does not match the target".into(),
                });
            }
        };
        Ok(match self.document_revision(id) {
            Ok(revision) if revision == *before => ChangeCheck::Unchanged,
            Ok(revision) => ChangeCheck::DocumentChanged { revision },
            Err(error @ (Error::DocumentNotFound(_) | Error::DocumentTrashed(_))) => {
                ChangeCheck::Unverifiable {
                    reason: error.to_string(),
                }
            }
            Err(error) => return Err(error),
        })
    }
}
