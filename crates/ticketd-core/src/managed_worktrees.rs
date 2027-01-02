//! The device-local record of which linked checkouts ticketd created.
use crate::format::{ChangeToken::Unchanged, Storage, Table, named::Migration};

pub(crate) const STORAGE: Storage = Storage {
    baseline: &[
        Table::omitted(
            "chat_worktrees",
            "Chat associations with checkouts owned by this device",
            Unchanged,
        ),
        Table::omitted(
            "managed_worktrees",
            "device-local Git checkout paths and ownership evidence",
            Unchanged,
        ),
    ],
    migrations: &[Migration {
        id: "managed-worktrees-owners",
        requires: &[],
        apply: owners::migrate,
        tables: &[],
    }],
};

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Output,
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Chat, Error, Project, Workspace,
    git::{Hooks, command},
};

#[cfg(target_os = "linux")]
pub(crate) mod linux_mounts;
mod owners;
mod pending;
mod prepare;
mod recovery;
mod removal;
mod usage;
pub use owners::WorktreeOwner;
pub use prepare::{LinkedCommit, PreparedWorktree, SavedWorktree, WorktreePrepareBlocker};
pub use removal::{WorktreeRemovalBlocker, WorktreeRemovalOutcome, WorktreeRemovalPreview};
use usage::MarkedGit;
pub use usage::{ManagedWorktreeChild, ManagedWorktreeRemovalClaim, ManagedWorktreeUse};

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewManagedWorktree {
    pub base_ref: String,
    pub branch: String,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct WorktreeBranchChoices {
    pub default_ref: String,
    pub local_branches: Vec<String>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeAvailability {
    Available,
    Missing,
    Moved,
    Unverified,
    Removed,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManagedWorktree {
    pub id: Uuid,
    pub project_id: String,
    pub ticket_id: Option<String>,
    pub path: PathBuf,
    pub branch: String,
    pub availability: WorktreeAvailability,
}

#[derive(Deserialize, Serialize)]
struct Creation {
    source: PathBuf,
    base_ref: String,
    commit: String,
    repository: PathBuf,
    repository_identity: FileIdentity,
    folder_identity: FileIdentity,
    admin: Option<AdminIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    requested_ticket: Option<RequestedTicket>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    removed_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    removing_branch: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cleanup_staged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    removal_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    requested_branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    removed_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    restoring: Option<recovery::RestoreIntent>,
}

/// An explicit no-ticket request differs from a legacy record with no fingerprint.
#[derive(Deserialize, Serialize)]
struct RequestedTicket {
    id: Option<String>,
}

#[derive(PartialEq, Eq, Deserialize, Serialize)]
struct AdminIdentity {
    path: PathBuf,
    identity: FileIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub(super) struct FileIdentity {
    created: Option<std::time::SystemTime>,
    physical: PhysicalId,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
enum PhysicalId {
    Unix { inode: u64, device: u64 },
    Windows { volume: u64, file_id: [u8; 16] },
}

impl FileIdentity {
    pub(super) fn read(path: &Path) -> std::io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(std::io::Error::other("expected a directory"));
        }
        #[cfg(unix)]
        let physical = {
            use std::os::unix::fs::MetadataExt;
            PhysicalId::Unix {
                inode: metadata.ino(),
                device: metadata.dev(),
            }
        };
        #[cfg(windows)]
        let physical = {
            use std::os::windows::fs::MetadataExt;
            const REPARSE_POINT: u32 = 0x400;
            if metadata.file_attributes() & REPARSE_POINT != 0 {
                return Err(std::io::Error::other(
                    "the folder is a Windows reparse point",
                ));
            }
            match file_id::get_high_res_file_id(path)? {
                file_id::FileId::HighRes {
                    volume_serial_number,
                    file_id,
                } => PhysicalId::Windows {
                    volume: volume_serial_number,
                    file_id: file_id.to_be_bytes(),
                },
                _ => return Err(std::io::Error::other("the volume has no full file ID")),
            }
        };
        Ok(Self {
            created: metadata.created().ok(),
            physical,
        })
    }

    pub(super) fn matches(&self, path: &Path) -> bool {
        Self::read(path).is_ok_and(|identity| identity == *self)
    }
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), Error> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS managed_worktrees (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL,
            ticket_id TEXT,
            path TEXT NOT NULL,
            branch TEXT NOT NULL,
            creation TEXT NOT NULL,
            ready INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS chat_worktrees (
            chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
            worktree_id TEXT NOT NULL REFERENCES managed_worktrees(id)
        );",
    )?;
    Ok(())
}

pub(crate) fn error(message: impl Into<String>) -> Error {
    Error::Worktree(message.into())
}

fn path_text(path: &Path) -> Result<&str, Error> {
    path.to_str()
        .ok_or_else(|| error("choose a folder whose path is valid Unicode"))
}

fn git(path: &Path, arguments: &[&str]) -> Result<Output, Error> {
    git_with_hooks(path, Hooks::On, arguments)
}

fn git_with_hooks(path: &Path, hooks: Hooks, arguments: &[&str]) -> Result<Output, Error> {
    command(path, hooks).and_then(|mut git| git.args(arguments).output()).map_err(|cause| {
        error(format!(
            "could not run Git in {}. Install Git or make the folder available, then retry: {cause}",
            path.display()
        ))
    })
}

fn output(output: &Output) -> Result<&str, Error> {
    std::str::from_utf8(&output.stdout)
        .map(|value| value.trim_end_matches(['\r', '\n']))
        .map_err(|_| error("Git returned a path or ref that is not valid Unicode"))
}

fn checked_git(path: &Path, arguments: &[&str], action: &str) -> Result<Output, Error> {
    checked_git_with_hooks(path, Hooks::On, arguments, action)
}

fn checked_git_with_hooks(
    path: &Path,
    hooks: Hooks,
    arguments: &[&str],
    action: &str,
) -> Result<Output, Error> {
    let result = git_with_hooks(path, hooks, arguments)?;
    if result.status.success() {
        Ok(result)
    } else {
        Err(error(format!(
            "{action}: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        )))
    }
}

fn canonical_git_path(value: &str) -> Result<PathBuf, Error> {
    let value = Path::new(value);
    value.canonicalize().map_err(|cause| {
        error(format!(
            "could not find Git metadata at {}: {cause}",
            value.display()
        ))
    })
}

fn git_path(path: &Path, argument: &str) -> Result<PathBuf, Error> {
    let git_path = checked_git(
        path,
        &["rev-parse", "--path-format=absolute", argument],
        "choose an available Git checkout",
    )?;
    canonical_git_path(output(&git_path)?)
}

fn git_paths<const N: usize>(path: &Path, arguments: [&str; N]) -> Result<[PathBuf; N], Error> {
    let mut args = Vec::with_capacity(2 + N);
    args.push("rev-parse");
    args.push("--path-format=absolute");
    args.extend(arguments);
    let result = checked_git(path, &args, "choose an available Git checkout")?;
    let lines: Vec<&str> = output(&result)?.lines().collect();
    let parsed: Result<Vec<PathBuf>, Error> = if lines.len() == N {
        lines.into_iter().map(canonical_git_path).collect()
    } else {
        // A path containing a newline splits across lines; fall back to one query per path.
        arguments
            .into_iter()
            .map(|argument| git_path(path, argument))
            .collect()
    };
    parsed?
        .try_into()
        .map_err(|_| error("Git returned an unexpected number of checkout paths"))
}

fn current_ref(source: &Path, name: &str) -> Result<Option<String>, Error> {
    let result = git(source, &["symbolic-ref", "--quiet", name])?;
    if result.status.success() {
        Ok(Some(output(&result)?.to_owned()))
    } else {
        Ok(None)
    }
}

fn resolve_commit(source: &Path, reference: &str) -> Result<String, Error> {
    let expression = format!("{reference}^{{commit}}");
    let resolved = checked_git(
        source,
        &["rev-parse", "--verify", "--end-of-options", &expression],
        "choose a branch or commit available in this checkout",
    )?;
    Ok(output(&resolved)?.to_owned())
}

fn linked_admin(path: &Path, repository: &Path) -> Result<AdminIdentity, Error> {
    let [admin, toplevel, common_dir] =
        git_paths(path, ["--git-dir", "--show-toplevel", "--git-common-dir"])?;
    if toplevel != path
        || admin.parent() != Some(repository.join("worktrees").as_path())
        || common_dir != repository
        || !fs::symlink_metadata(path.join(".git")).is_ok_and(|entry| entry.is_file())
        || admin_target(&admin)?.canonicalize()? != path.join(".git").canonicalize()?
    {
        return Err(error(
            "Git's linked checkout registration does not match this folder",
        ));
    }
    Ok(AdminIdentity {
        identity: FileIdentity::read(&admin)?,
        path: admin,
    })
}

fn admin_target(admin: &Path) -> Result<PathBuf, Error> {
    let target = fs::read_to_string(admin.join("gitdir"))?;
    Ok(admin.join(target.trim_end_matches(['\r', '\n'])))
}

fn checkout_admin(folder: &Path) -> Option<PathBuf> {
    let git_file = folder.join(".git");
    let metadata = fs::symlink_metadata(&git_file).ok()?;
    // Git accepts gitfiles up to 1 MiB. Bound this read on the Chat status path.
    const MAX_GITFILE_BYTES: u64 = 1024 * 1024;
    if !metadata.is_file() || metadata.len() > MAX_GITFILE_BYTES {
        return None;
    }
    let mut contents = String::new();
    File::open(git_file)
        .ok()?
        .take(MAX_GITFILE_BYTES + 1)
        .read_to_string(&mut contents)
        .ok()?;
    if contents.len() as u64 > MAX_GITFILE_BYTES {
        return None;
    }
    let target = contents
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("gitdir: ")?;
    if target.is_empty() {
        return None;
    }
    folder.join(target).canonicalize().ok()
}

impl ManagedWorktree {
    fn verify(&mut self, creation: &Creation) {
        self.availability = self.availability(creation);
    }

    fn availability(&self, creation: &Creation) -> WorktreeAvailability {
        use WorktreeAvailability::{Available, Missing, Moved, Removed, Unverified};
        if creation.removed_branch.is_some() {
            return Removed;
        }
        let Some(admin) = &creation.admin else {
            return Unverified;
        };
        if creation.repository_identity.matches(&creation.repository)
            && admin.identity.matches(&admin.path)
            && let Ok(target) = admin_target(&admin.path)
            && let Some(folder) = target.parent()
            && let Ok(folder) = folder.canonicalize()
            && folder != self.path
            && creation.folder_identity.matches(&folder)
            && linked_admin(&folder, &creation.repository).is_ok()
        {
            return Moved;
        }
        match fs::symlink_metadata(&self.path) {
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Missing,
            Err(_) => return Unverified,
            Ok(_) => {}
        }
        if self.path.canonicalize().as_ref().ok() != Some(&self.path)
            || !creation.repository_identity.matches(&creation.repository)
            || !creation.folder_identity.matches(&self.path)
        {
            return Unverified;
        }
        match linked_admin(&self.path, &creation.repository) {
            Ok(actual) if actual.path == admin.path && actual.identity == admin.identity => {
                Available
            }
            _ => Unverified,
        }
    }

    // Full reuse checks also consult Git. This inexpensive check is for the
    // recovery notice, which is rebuilt as the Chat streams its transcript.
    fn still_at_original_folder(&self, creation: &Creation) -> bool {
        let Some(admin) = &creation.admin else {
            return false;
        };
        creation.removed_branch.is_none()
            && self.path.canonicalize().as_ref().ok() == Some(&self.path)
            && creation.folder_identity.matches(&self.path)
            && creation.repository_identity.matches(&creation.repository)
            && admin.identity.matches(&admin.path)
            && checkout_admin(&self.path).as_ref() == Some(&admin.path)
            && admin_target(&admin.path)
                .and_then(|target| Ok(target.canonicalize()?))
                .is_ok_and(|target| target == self.path.join(".git"))
    }

    fn require_available(&self) -> Result<(), Error> {
        let reason = match self.availability {
            WorktreeAvailability::Available => return Ok(()),
            WorktreeAvailability::Removed => "was removed",
            WorktreeAvailability::Missing => "is missing",
            WorktreeAvailability::Moved => "was moved",
            WorktreeAvailability::Unverified => "could not be verified",
        };
        Err(error(format!(
            "the worktree at {} {reason}. Restore its original folder, or choose another folder to start a new attempt",
            self.path.display()
        )))
    }
}

struct StoredWorktree {
    worktree: ManagedWorktree,
    creation: Creation,
    ready: bool,
    owner: Option<WorktreeOwner>,
}

type WorktreeRow = (
    String,
    String,
    Option<String>,
    String,
    String,
    String,
    bool,
    String,
    Option<String>,
);

impl StoredWorktree {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorktreeRow> {
        Self::read_at(row, 0)
    }

    fn read_at(row: &rusqlite::Row<'_>, start: usize) -> rusqlite::Result<WorktreeRow> {
        Ok((
            row.get(start)?,
            row.get(start + 1)?,
            row.get(start + 2)?,
            row.get(start + 3)?,
            row.get(start + 4)?,
            row.get(start + 5)?,
            row.get(start + 6)?,
            row.get(start + 7)?,
            row.get(start + 8)?,
        ))
    }

    fn decode(row: WorktreeRow) -> Result<Self, Error> {
        let (id, project_id, ticket_id, path, branch, creation, ready, owner_kind, owner_id) = row;
        Ok(Self {
            worktree: ManagedWorktree {
                id: Uuid::parse_str(&id).map_err(|_| error("the saved worktree ID is invalid"))?,
                project_id,
                ticket_id,
                path: PathBuf::from(path),
                branch,
                availability: WorktreeAvailability::Unverified,
            },
            creation: serde_json::from_str(&creation)?,
            ready,
            owner: WorktreeOwner::decode(&owner_kind, owner_id)?,
        })
    }

    fn match_request(
        &self,
        source: &Path,
        ticket_id: Option<&str>,
        options: &NewManagedWorktree,
    ) -> Result<(), Error> {
        let canonical_source = source
            .canonicalize()
            .ok()
            .map(crate::projects::simplify_path_for_storage);
        let different_source = !crate::projects::paths_match(&self.creation.source, source)
            && !canonical_source.as_deref().is_some_and(|canonical| {
                crate::projects::paths_match(&self.creation.source, canonical)
            });
        let different_ticket = if let Some(requested) = &self.creation.requested_ticket {
            requested.id.as_deref() != ticket_id
        } else {
            // A linked ticket identifies the argument on older records. If no
            // link was saved, those records may have received an ineligible ticket.
            self.worktree
                .ticket_id
                .as_deref()
                .is_some_and(|saved| Some(saved) != ticket_id)
        };
        if different_source
            || different_ticket
            || self.creation.base_ref != options.base_ref
            || self
                .creation
                .requested_branch
                .as_ref()
                .unwrap_or(&self.worktree.branch)
                != &options.branch
        {
            return Err(Error::RequestConflict(self.worktree.id.to_string()));
        }
        Ok(())
    }
}

const RECORDS: &str = "SELECT id, project_id, ticket_id, path, branch, creation, ready, owner_kind, owner_id FROM managed_worktrees";

fn workspace_worktrees_path(connection: &Connection) -> Option<PathBuf> {
    let workspace = connection.path().filter(|path| !path.is_empty())?;
    Some(PathBuf::from(format!("{workspace}.worktrees")))
}

/// A new Chat in the exact checkout root needs its stored ID, including when
/// that root was picked through an alias. Descendants keep their own working
/// directory and use the existing runtime claim on the containing checkout.
pub(crate) fn require_worktree_selection(
    connection: &Connection,
    folder: &Path,
) -> Result<(), Error> {
    let Some(root) = workspace_worktrees_path(connection) else {
        return Ok(());
    };
    let mut query = connection.prepare(RECORDS)?;
    let mut records = query.query_map([], StoredWorktree::read)?.peekable();
    if records.peek().is_none() {
        return Ok(());
    }
    let root = root.canonicalize().unwrap_or(root);
    let canonical = folder.canonicalize().ok();
    let identity = canonical
        .as_deref()
        .and_then(|path| FileIdentity::read(path).ok());
    let folder = crate::restore::reported_path(folder.to_owned());
    for row in records {
        let stored = StoredWorktree::decode(row?)?;
        let path = stored.worktree.path;
        if path.parent() != Some(&root) {
            continue;
        }
        if canonical.as_ref() == Some(&path)
            || crate::restore::reported_path(path) == folder
            || (stored.creation.removed_branch.is_none()
                && identity.as_ref() == Some(&stored.creation.folder_identity))
        {
            return Err(Error::WorktreeSelectionRequired);
        }
    }
    Ok(())
}

/// Recognize device-local execution folders when writing a portable export.
pub(crate) fn local_worktree_folder_filter(
    connection: &Connection,
) -> Result<impl Fn(&Path) -> bool, Error> {
    let mut query = connection.prepare(RECORDS)?;
    let mut roots = Vec::new();
    let mut identities = HashSet::new();
    #[cfg(target_os = "linux")]
    let mut linux_folders = Vec::new();
    for row in query.query_map([], StoredWorktree::read)? {
        let stored = StoredWorktree::decode(row?)?;
        let path = crate::restore::reported_path(stored.worktree.path);
        let identity = stored
            .creation
            .removed_branch
            .is_none()
            .then_some(stored.creation.folder_identity);
        #[cfg(target_os = "linux")]
        linux_folders.push((path.clone(), identity.clone()));
        roots.push(path);
        if let Some(identity) = identity {
            identities.insert(identity);
        }
    }
    #[cfg(target_os = "linux")]
    let mounts = (!roots.is_empty())
        .then(|| linux_mounts::LinuxMounts::read().ok())
        .flatten();
    let cache: std::cell::RefCell<HashMap<PathBuf, bool>> = std::cell::RefCell::new(HashMap::new());

    Ok(move |folder: &Path| {
        if roots.is_empty() {
            return false;
        }
        if let Some(&cached) = cache.borrow().get(folder) {
            return cached;
        }
        let result = (|| {
            let reported = crate::restore::reported_path(folder.to_owned());
            if roots.iter().any(|root| reported.starts_with(root)) {
                return true;
            }
            let Ok(canonical) = folder.canonicalize() else {
                return false;
            };
            if !identities.is_empty()
                && canonical
                    .ancestors()
                    .filter_map(|path| FileIdentity::read(path).ok())
                    .any(|ancestor| identities.contains(&ancestor))
            {
                return true;
            }
            #[cfg(target_os = "linux")]
            if let Some(mounts) = &mounts {
                return linux_folders.iter().any(|(root, identity)| {
                    identity.as_ref().is_some_and(|known| known.matches(root))
                        && mounts.aliases_inside(&canonical, root)
                });
            }
            false
        })();
        cache.borrow_mut().insert(folder.to_owned(), result);
        result
    })
}

impl Workspace {
    pub(crate) fn registered_worktree_source(
        &self,
        path: &Path,
    ) -> Result<Option<(Project, PathBuf)>, Error> {
        let Ok(canonical) = path.canonicalize() else {
            return Ok(None);
        };
        let source = crate::projects::simplify_path_for_storage(canonical);
        Ok(self
            .list_projects()?
            .into_iter()
            .find(|project| {
                !project.archived
                    && project.paths.iter().any(|registered| {
                        crate::projects::paths_match(Path::new(registered), &source)
                    })
            })
            .map(|project| (project, source)))
    }

    /// The refs this registered checkout can provide without fetching.
    pub fn worktree_branch_choices(
        &self,
        path: &Path,
    ) -> Result<Option<WorktreeBranchChoices>, Error> {
        let Some((project, source)) = self.registered_worktree_source(path)? else {
            return Ok(None);
        };
        let has_remote = project.remote.is_some();
        let (refs_output, toplevel, initial, remote_output) = std::thread::scope(|scope| {
            let toplevel = scope.spawn(|| git_path(&source, "--show-toplevel"));
            let initial = scope.spawn(|| git(&source, &["config", "--get", "init.defaultBranch"]));
            let remote_output = has_remote.then(|| scope.spawn(|| git(&source, &["remote", "-v"])));
            let refs_output = git(
                &source,
                &[
                    "for-each-ref",
                    "--format=%(refname)%09%(symref)%09%(objecttype)",
                    "refs/heads/",
                    "refs/remotes/",
                ],
            );
            let toplevel = toplevel
                .join()
                .unwrap_or_else(|_| Err(error("could not inspect Git checkout")));
            let initial = initial
                .join()
                .unwrap_or_else(|_| Err(error("could not read Git default branch config")));
            let remote_output = remote_output.map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err(error("could not inspect Git remotes")))
            });
            (refs_output, toplevel, initial, remote_output)
        });
        let Ok(refs_output) = refs_output else {
            return Ok(None);
        };
        if !refs_output.status.success() {
            return Ok(None);
        }
        if toplevel.is_err() {
            return Ok(None);
        }
        let refs_text = output(&refs_output)?;
        let mut local_branches = Vec::new();
        let mut commit_refs = HashSet::new();
        let mut non_commit_refs = HashSet::new();
        let mut remote_head_symrefs = HashMap::new();
        for line in refs_text.lines() {
            let mut fields = line.split('\t');
            let Some(refname) = fields.next() else {
                continue;
            };
            let symref = fields.next().unwrap_or("");
            let objecttype = fields.next().unwrap_or("");
            if let Some(local) = refname.strip_prefix("refs/heads/") {
                local_branches.push(local.to_owned());
            }
            if objecttype == "commit" {
                commit_refs.insert(refname);
            } else {
                non_commit_refs.insert(refname);
            }
            if !symref.is_empty()
                && refname.starts_with("refs/remotes/")
                && refname.ends_with("/HEAD")
            {
                remote_head_symrefs.insert(refname, symref);
            }
        }
        let mut candidates = Vec::new();
        let remotes = if let Some(remote) = project.remote {
            let configured = match remote_output {
                Some(result) => result?,
                None => git(&source, &["remote", "-v"])?,
            };
            crate::project_remote::checkout_remote_candidates(&configured.stdout)
                .into_iter()
                .filter(|candidate| candidate.remote.eq_ignore_ascii_case(&remote))
                .map(|candidate| candidate.name)
                .collect()
        } else {
            vec!["upstream".to_owned(), "origin".to_owned()]
        };
        for name in remotes {
            let prefix = format!("refs/remotes/{name}/");
            let head = format!("{prefix}HEAD");
            if let Some(&reference) = remote_head_symrefs.get(head.as_str())
                && let Some(local) = reference.strip_prefix(&prefix)
            {
                candidates.push(format!("refs/heads/{local}"));
                candidates.push(reference.to_owned());
            }
        }
        let initial = initial?;
        if initial.status.success() {
            candidates.push(format!("refs/heads/{}", output(&initial)?));
        }
        candidates.extend(["main", "master", "trunk"].map(|branch| format!("refs/heads/{branch}")));
        candidates.push("HEAD".to_owned());
        let Some(default_ref) = candidates.into_iter().find(|reference| {
            if commit_refs.contains(reference.as_str()) {
                true
            } else if (reference.starts_with("refs/heads/")
                || reference.starts_with("refs/remotes/"))
                && !non_commit_refs.contains(reference.as_str())
                && !commit_refs
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(reference))
            {
                false
            } else {
                resolve_commit(&source, reference).is_ok()
            }
        }) else {
            return Ok(None);
        };
        Ok(Some(WorktreeBranchChoices {
            default_ref: if default_ref == "HEAD" {
                match current_ref(&source, "HEAD")? {
                    Some(reference) => reference,
                    None => resolve_commit(&source, "HEAD")?,
                }
            } else {
                default_ref
            },
            local_branches,
        }))
    }

    fn stored_worktree(&self, id: Uuid) -> Result<Option<StoredWorktree>, Error> {
        self.connection
            .query_row(
                &format!("{RECORDS} WHERE id = ?1"),
                [id.to_string()],
                StoredWorktree::read,
            )
            .optional()?
            .map(StoredWorktree::decode)
            .transpose()
    }

    /// The saved checkout path lets the first-send receipt replay even after removal.
    pub fn replay_managed_worktree_path(
        &self,
        id: Uuid,
        source: &Path,
        ticket_id: Option<&str>,
        options: &NewManagedWorktree,
    ) -> Result<Option<PathBuf>, Error> {
        let Some(stored) = self.stored_worktree(id)? else {
            return Ok(None);
        };
        stored.match_request(source, ticket_id, options)?;
        Ok(stored.ready.then_some(stored.worktree.path))
    }

    pub fn managed_worktree(&self, id: Uuid) -> Result<Option<ManagedWorktree>, Error> {
        self.stored_worktree(id)?
            .map(|stored| self.reconcile_worktree(stored))
            .transpose()
            .map(Option::flatten)
    }

    /// Validates the worktree and the path shown in New Chat for a reuse request.
    pub fn reuse_managed_worktree(
        &mut self,
        id: Uuid,
        path: &Path,
    ) -> Result<ManagedWorktree, Error> {
        let checkout = self
            .managed_worktree(id)?
            .ok_or_else(|| error("choose a worktree recorded in this Workspace"))?;
        if path != checkout.path {
            return Err(error(
                "the selected folder does not match the saved worktree. Pick it again",
            ));
        }
        checkout.require_available()?;
        let _use = self
            .acquire_managed_worktree_use(path)?
            .ok_or_else(|| error("the selected worktree is unavailable"))?;
        self.record_worktree_chosen_for_chat(id)?;
        Ok(checkout)
    }

    /// An attached Chat can recover to another folder without losing its original
    /// worktree attribution. The original path still needs the recorded identity.
    pub fn chat_execution_folder_available(&self, chat: &Chat) -> Result<bool, Error> {
        let folder = Path::new(&chat.execution_folder);
        if !folder.is_dir() {
            return self.chat_folder_can_return(chat);
        }
        if let Some(stored) = self.folder_worktree(&chat.id, folder)? {
            return Ok(stored.ready
                && self.worktree_root_path()?.canonicalize().ok().as_deref()
                    == stored.worktree.path.parent()
                && stored.worktree.still_at_original_folder(&stored.creation));
        }
        Ok(true)
    }

    /// A managed checkout can be requested even when its folder is currently gone.
    /// An occupied replacement still shows the folder-unavailable warning. Admission
    /// checks Git before starting a Chat in a recoverable folder.
    pub fn chat_can_request_execution_folder(&self, chat: &Chat) -> Result<bool, Error> {
        let folder = Path::new(&chat.execution_folder);
        if let Some(stored) = self.folder_worktree(&chat.id, folder)? {
            return Ok(stored.ready
                && self.local_usage_root(&stored)?.is_some()
                && stored.execution_folder_admissible(true));
        }
        Ok(folder.is_dir() || self.chat_folder_can_return(chat)?)
    }

    /// The Chat's managed worktree, when `folder` is that worktree.
    fn folder_worktree(
        &self,
        chat_id: &str,
        folder: &Path,
    ) -> Result<Option<StoredWorktree>, Error> {
        let Some(id) = self.chat_worktree_id(chat_id)? else {
            return Ok(None);
        };
        Ok(self
            .stored_worktree(id)?
            .filter(|stored| stored.matches_execution_folder(folder)))
    }

    /// The managed worktree a Chat's folder is, if ticketd manages it.
    pub(crate) fn chat_folder_worktree(
        &self,
        chat: &Chat,
    ) -> Result<Option<ManagedWorktree>, Error> {
        let folder = Path::new(&chat.execution_folder);
        Ok(self
            .folder_worktree(&chat.id, folder)?
            .map(|stored| stored.worktree))
    }

    /// Batched [`Self::chat_execution_folder_available`] for a slice of Chats, deduplicating
    /// `Path::is_dir()`, worktree lookups, and `worktree_root_path` canonicalization.
    pub fn chat_execution_folder_available_batch(
        &self,
        chats: &[Chat],
    ) -> Result<HashMap<String, bool>, Error> {
        self.execution_folders_batch(chats, false)
    }

    /// Batched [`Self::chat_can_request_execution_folder`].
    pub fn chat_can_request_execution_folder_batch(
        &self,
        chats: &[Chat],
    ) -> Result<HashMap<String, bool>, Error> {
        self.execution_folders_batch(chats, true)
    }

    fn execution_folders_batch(
        &self,
        chats: &[Chat],
        allow_recovery: bool,
    ) -> Result<HashMap<String, bool>, Error> {
        let mut result = HashMap::with_capacity(chats.len());
        if chats.is_empty() {
            return Ok(result);
        }
        let mut dir_exists: HashMap<&str, bool> = HashMap::new();
        let mut existing_ids: Vec<&str> = Vec::new();
        for chat in chats {
            let folder = chat.execution_folder.as_str();
            let is_dir = *dir_exists
                .entry(folder)
                .or_insert_with(|| Path::new(folder).is_dir());
            if is_dir || allow_recovery {
                existing_ids.push(chat.id.as_str());
            } else {
                result.insert(chat.id.clone(), self.chat_folder_can_return(chat)?);
            }
        }
        if existing_ids.is_empty() {
            return Ok(result);
        }
        let ids_json = serde_json::to_string(&existing_ids)?;
        let mut worktrees_by_chat: HashMap<String, StoredWorktree> = HashMap::new();
        {
            let mut statement = self.connection.prepare_cached(
                "SELECT cw.chat_id, mw.id, mw.project_id, mw.ticket_id, mw.path, mw.branch, mw.creation, mw.ready, mw.owner_kind, mw.owner_id
                 FROM chat_worktrees cw
                 JOIN managed_worktrees mw ON mw.id = cw.worktree_id
                 WHERE cw.chat_id IN (SELECT value FROM json_each(?1))",
            )?;
            let rows = statement.query_map([&ids_json], |row| {
                Ok((row.get::<_, String>(0)?, StoredWorktree::read_at(row, 1)?))
            })?;
            for row in rows {
                let (chat_id, worktree_row) = row?;
                worktrees_by_chat.insert(chat_id, StoredWorktree::decode(worktree_row)?);
            }
        }
        let mut canonical_root: Option<Option<PathBuf>> = None;
        let mut canonical_folders: HashMap<&str, Option<PathBuf>> = HashMap::new();
        let mut worktree_ok: HashMap<Uuid, bool> = HashMap::new();
        for chat in chats {
            if result.contains_key(&chat.id) {
                continue;
            }
            if let Some(stored) = worktrees_by_chat.get(&chat.id) {
                let folder = Path::new(&chat.execution_folder);
                let matches_path = crate::projects::paths_match(&stored.worktree.path, folder)
                    || canonical_folders
                        .entry(chat.execution_folder.as_str())
                        .or_insert_with(|| folder.canonicalize().ok())
                        .as_ref()
                        == Some(&stored.worktree.path);
                if matches_path {
                    let root = match &canonical_root {
                        Some(root) => root.as_deref(),
                        None => {
                            let resolved = self.canonical_worktree_root()?;
                            canonical_root.insert(resolved).as_deref()
                        }
                    };
                    let available = *worktree_ok.entry(stored.worktree.id).or_insert_with(|| {
                        stored.ready
                            && root == stored.worktree.path.parent()
                            && stored.execution_folder_admissible(allow_recovery)
                    });
                    result.insert(chat.id.clone(), available);
                    continue;
                }
            }
            let is_dir = dir_exists
                .get(chat.execution_folder.as_str())
                .copied()
                .unwrap_or(false);
            let available = is_dir || self.chat_folder_can_return(chat)?;
            result.insert(chat.id.clone(), available);
        }
        Ok(result)
    }

    /// Measure just the regular files in this device's verified checkout.
    pub fn measure_managed_worktree(
        &self,
        id: Uuid,
    ) -> Result<Option<crate::WorktreeStorageMeasurement>, Error> {
        let Some(worktree) = self.managed_worktree(id)? else {
            return Ok(None);
        };
        if worktree.availability != WorktreeAvailability::Available {
            return Ok(None);
        }
        let measurement = crate::worktree_storage::measure(&worktree.path);
        // An old inventory entry cannot authorize a result for a replaced folder.
        Ok(self
            .managed_worktree(id)?
            .filter(|current| current.availability == WorktreeAvailability::Available)
            .map(|_| measurement))
    }

    /// Measure the regular files in a managed worktree folder without holding a `Workspace`.
    /// Callers must verify availability before and re-verify after measuring.
    pub fn measure_managed_worktree_path(path: &Path) -> crate::WorktreeStorageMeasurement {
        crate::worktree_storage::measure(path)
    }

    /// Returns the verified checkout paths for the requested IDs that are currently `Available`.
    pub fn available_managed_worktree_paths(
        &self,
        ids: &[Uuid],
    ) -> Result<HashMap<Uuid, PathBuf>, Error> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        if ids.len() == 1 {
            let id = ids[0];
            let mut paths = HashMap::new();
            if let Some(worktree) = self.managed_worktree(id)?
                && worktree.availability == WorktreeAvailability::Available
            {
                paths.insert(worktree.id, worktree.path);
            }
            return Ok(paths);
        }
        let id_strings: Vec<String> = ids.iter().map(Uuid::to_string).collect();
        let ids_json = serde_json::to_string(&id_strings)?;
        let mut query = self.connection.prepare_cached(&format!(
            "{RECORDS} WHERE id IN (SELECT value FROM json_each(?1))"
        ))?;
        let rows = query
            .query_map([&ids_json], StoredWorktree::read)?
            .collect::<Result<Vec<_>, _>>()?;
        drop(query);
        Ok(self
            .reconcile_worktree_rows(rows)?
            .into_iter()
            .filter(|worktree| worktree.availability == WorktreeAvailability::Available)
            .map(|worktree| (worktree.id, worktree.path))
            .collect())
    }

    /// The stable checkout identity attached to a Chat when it was created.
    pub fn chat_worktree_id(&self, chat_id: &str) -> Result<Option<Uuid>, Error> {
        chat_worktree_id(&self.connection, chat_id)
    }

    /// Includes archived Projects and checkouts whose ownership can no longer be verified.
    pub fn managed_worktrees(&self) -> Result<Vec<ManagedWorktree>, Error> {
        let mut query = self.connection.prepare(&format!("{RECORDS} ORDER BY id"))?;
        let rows = query
            .query_map([], StoredWorktree::read)?
            .collect::<Result<Vec<_>, _>>()?;
        self.reconcile_worktree_rows(rows)
    }

    fn reconcile_worktree_rows(
        &self,
        rows: Vec<WorktreeRow>,
    ) -> Result<Vec<ManagedWorktree>, Error> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let root = self
            .worktree_root_path()
            .ok()
            .map(|path| path.canonicalize().ok());
        enum Slot {
            Resolved(ManagedWorktree),
            NeedsVerify(Box<StoredWorktree>),
        }
        let mut slots = Vec::with_capacity(rows.len());
        let mut verify_indices = Vec::new();
        for row in rows {
            let stored = StoredWorktree::decode(row)?;
            if stored.ready
                && stored.creation.removing_branch.is_none()
                && stored.creation.removed_branch.is_none()
                && let Some(canonical_root) = &root
                && stored
                    .worktree
                    .path
                    .parent()
                    .is_some_and(|parent| canonical_root.as_deref() == Some(parent))
            {
                verify_indices.push(slots.len());
                slots.push(Slot::NeedsVerify(Box::new(stored)));
            } else if let Some(worktree) = self.reconcile_worktree(stored)?
                && worktree.availability != WorktreeAvailability::Removed
            {
                slots.push(Slot::Resolved(worktree));
            }
        }
        match verify_indices.as_slice() {
            [] => {}
            &[index] => {
                if let Some(Slot::NeedsVerify(stored)) = slots.get_mut(index) {
                    stored.worktree.verify(&stored.creation);
                }
            }
            indices => {
                let workers = std::thread::available_parallelism()
                    .map(std::num::NonZeroUsize::get)
                    .unwrap_or(2)
                    .clamp(2, 8)
                    .min(indices.len());
                let chunk_size = indices.len().div_ceil(workers);
                let mut availabilities = vec![WorktreeAvailability::Unverified; indices.len()];
                let slots_ref = &slots;
                std::thread::scope(|scope| {
                    for (index_chunk, out_chunk) in indices
                        .chunks(chunk_size)
                        .zip(availabilities.chunks_mut(chunk_size))
                    {
                        scope.spawn(move || {
                            for (&slot_index, out) in index_chunk.iter().zip(out_chunk.iter_mut()) {
                                if let Slot::NeedsVerify(stored) = &slots_ref[slot_index] {
                                    *out = stored.worktree.availability(&stored.creation);
                                }
                            }
                        });
                    }
                });
                for (&slot_index, availability) in indices.iter().zip(availabilities) {
                    if let Some(Slot::NeedsVerify(stored)) = slots.get_mut(slot_index) {
                        stored.worktree.availability = availability;
                    }
                }
            }
        }
        Ok(slots
            .into_iter()
            .filter_map(|slot| {
                let worktree = match slot {
                    Slot::Resolved(worktree) => worktree,
                    Slot::NeedsVerify(stored) => stored.worktree,
                };
                (worktree.availability != WorktreeAvailability::Removed).then_some(worktree)
            })
            .collect())
    }

    fn reconcile_worktree(
        &self,
        mut stored: StoredWorktree,
    ) -> Result<Option<ManagedWorktree>, Error> {
        self.reconcile_interrupted_removal(&mut stored)?;
        if stored.creation.removed_branch.is_some() {
            stored.worktree.availability = WorktreeAvailability::Removed;
            return Ok(Some(stored.worktree));
        }
        let root = self.worktree_root_path()?.canonicalize().ok();
        if stored
            .worktree
            .path
            .parent()
            .is_none_or(|parent| root.as_deref() != Some(parent))
        {
            // A backup opened as another Workspace carries the historical
            // attribution but cannot manage this Workspace's checkouts.
            return Ok(stored.ready.then_some(stored.worktree));
        }
        if stored.ready {
            stored.worktree.verify(&stored.creation);
            return Ok(Some(stored.worktree));
        }
        // A completed checkout may have reached disk before the creating process
        // could save its receipt. Do not race an active creation or run Git writes.
        if !stored.worktree.path.join(".git").is_file() {
            return Ok(None);
        }
        let Some(root) = stored.worktree.path.parent() else {
            return Ok(None);
        };
        let Ok(lock) = File::options()
            .read(true)
            .write(true)
            .open(root.join(".creation.lock"))
        else {
            return Ok(None);
        };
        if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
            return Ok(None);
        }
        let Some(current) = self.stored_worktree(stored.worktree.id)? else {
            return Ok(None);
        };
        stored = current;
        if stored.ready {
            self.reconcile_interrupted_removal(&mut stored)?;
            stored.worktree.verify(&stored.creation);
            return Ok(Some(stored.worktree));
        }
        let Ok(admin) = verify_pending(&stored.worktree, &stored.creation) else {
            return Ok(None);
        };
        self.finish_worktree(&mut stored, admin).map(Some)
    }

    fn finish_worktree(
        &self,
        stored: &mut StoredWorktree,
        admin: AdminIdentity,
    ) -> Result<ManagedWorktree, Error> {
        stored.creation.admin = Some(admin);
        let finished = self.connection.execute(
            "UPDATE managed_worktrees SET ready = 1, creation = ?2 WHERE id = ?1 AND ready = 0",
            params![
                stored.worktree.id.to_string(),
                serde_json::to_string(&stored.creation)?
            ],
        )?;
        if finished != 1 {
            return Err(error(
                "the worktree record changed during checkout. Retry from New Chat",
            ));
        }
        stored.worktree.availability = WorktreeAvailability::Available;
        Ok(stored.worktree.clone())
    }

    fn worktree_root_path(&self) -> Result<PathBuf, Error> {
        workspace_worktrees_path(&self.connection)
            .ok_or_else(|| error("open a local Workspace to create a worktree"))
    }

    fn worktree_root(&self) -> Result<PathBuf, Error> {
        let root = self.worktree_root_path()?;
        fs::create_dir_all(&root)?;
        self.canonical_worktree_root()?
            .ok_or_else(|| error("the Workspace worktrees folder is no longer a regular folder"))
    }

    fn canonical_worktree_root(&self) -> Result<Option<PathBuf>, Error> {
        let root = self.worktree_root_path()?;
        // A Workspace must not use a link or reparse point to acquire another
        // Workspace's canonical root or its usage locks.
        match FileIdentity::read(&root).and_then(|_| root.canonicalize()) {
            Ok(root) => Ok(Some(root)),
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(cause) => Err(cause.into()),
        }
    }

    /// Ensure the checkout for this first-send request exists. The durable reservation
    /// precedes Git changes, so a process that loses the response can reconcile by ID.
    pub fn create_managed_worktree(
        &mut self,
        id: Uuid,
        source: &Path,
        ticket_id: Option<&str>,
        options: &NewManagedWorktree,
    ) -> Result<ManagedWorktree, Error> {
        let root = self.worktree_root()?;
        let _lock = Self::lock_worktree_creation(&root)?;
        let stored = match self.stored_worktree(id)? {
            Some(stored) => {
                stored.match_request(source, ticket_id, options)?;
                return self.ensure_worktree_checkout(&root, stored, false);
            }
            None => self.reserve_worktree(&root, id, source, ticket_id, options, None)?,
        };
        self.ensure_worktree_checkout(&root, stored, true)
    }

    fn worktree_creation_lock(root: &Path) -> Result<File, Error> {
        Ok(File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(".creation.lock"))?)
    }

    fn lock_worktree_creation(root: &Path) -> Result<File, Error> {
        let lock = Self::worktree_creation_lock(root)?;
        fs2::FileExt::lock_exclusive(&lock)?;
        Ok(lock)
    }

    fn ensure_worktree_checkout(
        &self,
        root: &Path,
        mut stored: StoredWorktree,
        space_checked: bool,
    ) -> Result<ManagedWorktree, Error> {
        let hooks = stored.hooks();
        let worktree = &mut stored.worktree;
        let id = worktree.id;
        if worktree.path.parent() != Some(root) {
            return Err(error(
                "this checkout belongs to a different Workspace folder",
            ));
        }
        let creation = &mut stored.creation;
        if stored.ready {
            return self.restore_worktree_locked(id, root);
        }
        validate_reservation(worktree, creation)?;
        if git_path(&creation.source, "--git-common-dir")? != creation.repository {
            return Err(error(
                "choose the original registered Git checkout and retry",
            ));
        }
        if !worktree.path.join(".git").exists() {
            if fs::read_dir(&worktree.path)?.next().is_some() {
                return Err(error(
                    "the reserved worktree folder is no longer empty. Choose another folder",
                ));
            }
            if !space_checked {
                self.check_worktree_space(root)?;
            }
            ensure_branch(worktree, creation, hooks)?;
            let git_destination = crate::restore::reported_path(worktree.path.clone());
            let added = checked_git_with_hooks(
                &creation.source,
                hooks,
                &[
                    "worktree",
                    "add",
                    "--no-guess-remote",
                    "--",
                    path_text(&git_destination)?,
                    &worktree.branch,
                ],
                "could not create the worktree; check that the checkout folder is writable and the branch is free, then retry",
            );
            if let Err(cause) = added {
                if let Ok(admin) = pending_admin(worktree, creation) {
                    creation.admin = Some(admin);
                    self.connection.execute(
                        "UPDATE managed_worktrees SET creation = ?2 WHERE id = ?1",
                        params![id.to_string(), serde_json::to_string(creation)?],
                    )?;
                }
                return Err(cause);
            }
            // A successful post-checkout hook can deliberately edit files.
            let admin = pending_admin(worktree, creation)?;
            return self.finish_worktree(&mut stored, admin);
        }
        let admin = match verify_pending(worktree, creation) {
            Ok(admin) => admin,
            Err(_) => {
                let admin = pending_admin(worktree, creation)?;
                self.check_worktree_space(root)?;
                pending::populate(worktree, creation, &admin, hooks)?;
                verify_pending(worktree, creation)?
            }
        };
        self.finish_worktree(&mut stored, admin)
    }

    fn reserve_worktree(
        &mut self,
        root: &Path,
        id: Uuid,
        path: &Path,
        ticket_id: Option<&str>,
        options: &NewManagedWorktree,
        owner: Option<&WorktreeOwner>,
    ) -> Result<StoredWorktree, Error> {
        let Some((project, source)) = self.registered_worktree_source(path)? else {
            return Err(error("choose an available registered Project checkout"));
        };
        if options.branch.starts_with('-')
            || options.branch == "HEAD"
            || options.base_ref.is_empty()
        {
            return Err(error(
                "enter a valid new branch name and choose a starting branch or commit",
            ));
        }
        let full_branch = format!("refs/heads/{}", options.branch);
        checked_git(
            &source,
            &["check-ref-format", &full_branch],
            "enter a valid new branch name",
        )?;
        let commit = resolve_commit(&source, &options.base_ref)?;
        let [_toplevel, repository] = git_paths(&source, ["--show-toplevel", "--git-common-dir"])?;
        let leaf = options.branch.rsplit('/').next().unwrap_or("worktree");
        let leaf: String = leaf
            .chars()
            .take(35)
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || ch == '-' {
                    ch
                } else {
                    '-'
                }
            })
            .collect();
        self.check_worktree_space(root)?;
        let folder = tempfile::Builder::new()
            .prefix(&format!("{leaf}-"))
            .tempdir_in(root)?;
        let creation = Creation {
            source,
            base_ref: options.base_ref.clone(),
            commit,
            repository_identity: FileIdentity::read(&repository)?,
            repository,
            folder_identity: FileIdentity::read(folder.path())?,
            admin: None,
            requested_ticket: Some(RequestedTicket {
                id: ticket_id.map(str::to_owned),
            }),
            removed_branch: None,
            removing_branch: None,
            cleanup_staged: false,
            removal_commit: None,
            requested_branch: None,
            removed_at: None,
            restoring: None,
        };
        let ticket_id = ticket_id
            .map(|id| {
                self.connection
                    .query_row(
                        "SELECT id FROM tickets WHERE id = ?1 AND project_id = ?2 AND trashed = 0",
                        params![id, project.id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
            })
            .transpose()?
            .flatten();
        self.validate_new_worktree_owner(owner, ticket_id.as_deref())?;
        self.connection.execute(
            "INSERT INTO managed_worktrees (id, project_id, ticket_id, path, branch, creation, owner_kind, owner_id, owner_root)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id.to_string(),
                project.id,
                ticket_id,
                path_text(folder.path())?,
                options.branch,
                serde_json::to_string(&creation)?,
                owner.map_or("chat", WorktreeOwner::kind),
                owner.map(WorktreeOwner::id),
                path_text(root)?,
            ],
        )?;
        Ok(StoredWorktree {
            worktree: ManagedWorktree {
                id,
                project_id: project.id,
                ticket_id,
                path: folder.keep(),
                branch: options.branch.clone(),
                availability: WorktreeAvailability::Unverified,
            },
            creation,
            ready: false,
            owner: owner.cloned(),
        })
    }
}

pub(crate) fn chat_worktree_id(
    connection: &Connection,
    chat_id: &str,
) -> Result<Option<Uuid>, Error> {
    let id: Option<String> = connection
        .query_row(
            "SELECT worktree_id FROM chat_worktrees WHERE chat_id = ?1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()?;
    id.map(|id| Uuid::parse_str(&id).map_err(|_| error("the saved worktree ID is invalid")))
        .transpose()
}

/// Distinct `project_id`s of ready, non-removed managed worktrees that contain `folder`.
pub(crate) fn ready_worktree_projects_for_folder(
    connection: &Connection,
    folder: &Path,
) -> Result<Vec<String>, Error> {
    let folder = crate::projects::canonicalize_for_matching(folder);
    let mut query = connection.prepare(&format!("{RECORDS} WHERE ready = 1 ORDER BY id"))?;
    let mut project_ids = Vec::new();
    for row in query.query_map([], StoredWorktree::read)? {
        let stored = StoredWorktree::decode(row?)?;
        if stored.creation.removed_branch.is_some() {
            continue;
        }
        let root = crate::projects::canonicalize_for_matching(&stored.worktree.path);
        if crate::projects::path_is_within(&folder, &root)
            && !project_ids
                .iter()
                .any(|existing| existing == &stored.worktree.project_id)
        {
            project_ids.push(stored.worktree.project_id);
        }
    }
    Ok(project_ids)
}

/// The `project_id` of a ready, non-removed managed worktree when `folder` is omitted
/// or still sits inside that worktree's path.
pub(crate) fn ready_worktree_project_if_folder_matches(
    connection: &Connection,
    worktree_id: Uuid,
    folder: Option<&Path>,
) -> Result<Option<String>, Error> {
    let Some(row) = connection
        .query_row(
            &format!("{RECORDS} WHERE id = ?1 AND ready = 1"),
            [worktree_id.to_string()],
            StoredWorktree::read,
        )
        .optional()?
    else {
        return Ok(None);
    };
    let stored = StoredWorktree::decode(row)?;
    if stored.creation.removed_branch.is_some() {
        return Ok(None);
    }
    if let Some(folder) = folder {
        let folder = crate::projects::canonicalize_for_matching(folder);
        let root = crate::projects::canonicalize_for_matching(&stored.worktree.path);
        if !crate::projects::path_is_within(&folder, &root) {
            return Ok(None);
        }
    }
    Ok(Some(stored.worktree.project_id))
}

pub(crate) fn attach_chat(connection: &Connection, chat: &Chat, id: Uuid) -> Result<(), Error> {
    let inserted = connection.execute(
        "INSERT INTO chat_worktrees (chat_id, worktree_id)
         SELECT ?1, id FROM managed_worktrees WHERE id = ?2 AND path = ?3 AND ready = 1",
        params![chat.id, id.to_string(), chat.execution_folder],
    )?;
    if inserted == 0 {
        return Err(error("the Chat folder does not match the saved worktree"));
    }
    connection.execute(
        "UPDATE managed_worktrees SET owner_id = ?2
         WHERE id = ?1 AND owner_kind = 'chat' AND owner_id IS NULL",
        params![id.to_string(), chat.id],
    )?;
    Ok(())
}

fn validate_reservation(worktree: &ManagedWorktree, creation: &Creation) -> Result<(), Error> {
    if !creation.folder_identity.matches(&worktree.path)
        || !creation.repository_identity.matches(&creation.repository)
        || worktree.path.canonicalize().as_ref().ok() != Some(&worktree.path)
    {
        return Err(error(
            "the source or destination folder changed. Restore the original folders or choose another folder",
        ));
    }
    Ok(())
}

fn pending_admin(worktree: &ManagedWorktree, creation: &Creation) -> Result<AdminIdentity, Error> {
    validate_reservation(worktree, creation)?;
    let admin = linked_admin(&worktree.path, &creation.repository)?;
    let full_branch = format!("refs/heads/{}", worktree.branch);
    if creation
        .admin
        .as_ref()
        .is_some_and(|recorded| recorded != &admin)
        || current_ref(&worktree.path, "HEAD")?.as_deref() != Some(&full_branch)
        || !owns_branch(&worktree.path, worktree, creation, &full_branch)?
    {
        return Err(error(
            "the linked checkout at the reserved folder changed. Restore the original checkout or choose another folder",
        ));
    }
    Ok(admin)
}

fn verify_pending(worktree: &ManagedWorktree, creation: &Creation) -> Result<AdminIdentity, Error> {
    let admin = pending_admin(worktree, creation)?;
    pending::check_git_activity(worktree, creation, &admin)?;
    if !checked_git(
        &worktree.path,
        &[
            "--no-optional-locks",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.ignoreStat=false",
            "-c",
            "core.trustctime=true",
            "-c",
            "core.checkStat=default",
            "status",
            "--porcelain",
            "--untracked-files=no",
        ],
        "could not verify the new checkout",
    )?
    .stdout
    .is_empty()
    {
        return Err(pending::incomplete());
    }
    Ok(admin)
}

fn branch_marker(id: Uuid) -> String {
    format!("ticketd worktree {id}")
}

fn owns_branch(
    folder: &Path,
    worktree: &ManagedWorktree,
    creation: &Creation,
    reference: &str,
) -> Result<bool, Error> {
    let log = git(folder, &["reflog", "show", "-1", "--format=%gs", reference])?;
    Ok(log.status.success()
        && output(&log)? == branch_marker(worktree.id)
        && resolve_commit(folder, reference)? == creation.commit)
}

fn ensure_branch(
    worktree: &ManagedWorktree,
    creation: &Creation,
    hooks: Hooks,
) -> Result<(), Error> {
    let reference = format!("refs/heads/{}", worktree.branch);
    let marker = branch_marker(worktree.id);
    let zeros = "0".repeat(creation.commit.len());
    // Compare-and-create refuses an existing branch. The reflog marker lets a retry
    // recognize the same branch after interruption without adopting another branch.
    let created = git_with_hooks(
        &creation.source,
        hooks,
        &[
            "update-ref",
            "--create-reflog",
            "-m",
            &marker,
            &reference,
            &creation.commit,
            &zeros,
        ],
    )?;
    if created.status.success() {
        return Ok(());
    }
    if owns_branch(&creation.source, worktree, creation, &reference)? {
        return Ok(());
    }
    Err(error(format!(
        "could not create branch {}. Choose a new branch name or make the repository writable, then retry: {}",
        worktree.branch,
        String::from_utf8_lossy(&created.stderr).trim()
    )))
}
