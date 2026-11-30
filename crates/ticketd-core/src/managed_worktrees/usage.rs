//! Shared checkout use and exclusive removal, coordinated outside the checkout.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use uuid::Uuid;

use super::{FileIdentity, RECORDS, StoredWorktree, error};
use crate::{Error, Workspace};

/// Holds a shared lock for the lifetime of each admitted runtime and its children.
#[derive(Clone, Debug)]
pub struct ManagedWorktreeUse(Arc<Vec<UsageLock>>);

#[derive(Debug)]
struct UsageLock {
    file: File,
    directory: PathBuf,
}

impl Drop for UsageLock {
    fn drop(&mut self) {
        // A concurrent child can hold this file open between fork and exec.
        // Release the lock even if that child's descriptor is still open.
        let _ = fs2::FileExt::unlock(&self.file);
    }
}

/// Evidence for a child which could outlive the ticketd process that started it.
#[derive(Debug)]
pub struct ManagedWorktreeChild {
    _usage: ManagedWorktreeUse,
    markers: Vec<PathBuf>,
}

impl ManagedWorktreeUse {
    /// Writes a conservative marker before spawning so an interrupted handoff
    /// cannot turn into an idle checkout in a replacement desktop process.
    pub fn prepare_child(&self) -> Result<ManagedWorktreeChild, Error> {
        let id = Uuid::new_v4();
        let mut child = ManagedWorktreeChild {
            _usage: self.clone(),
            markers: Vec::new(),
        };
        for lock in self.0.iter() {
            let marker = lock.directory.join(format!("child-{id}"));
            if let Err(cause) = File::options().write(true).create_new(true).open(&marker) {
                child.confirm_exit();
                return Err(error(format!(
                    "could not record worktree process startup: {cause}"
                )));
            }
            child.markers.push(marker);
        }
        Ok(child)
    }
}

impl ManagedWorktreeChild {
    /// Empty reservations for a bridge that owns the native child. The bridge
    /// publishes the PID after spawn and retires the markers on confirmed exit.
    pub fn marker_paths(&self) -> &[PathBuf] {
        &self.markers
    }

    /// Records the PID before starting protocol setup. Four fixed bytes let
    /// reconciliation tell a torn write from a known PID.
    pub fn record_pid(&self, pid: u32) -> Result<(), Error> {
        if pid == 0 {
            return Err(error("the worktree process did not report a PID"));
        }
        for path in &self.markers {
            File::options()
                .write(true)
                .open(path)?
                .write_all(&pid.to_le_bytes())?;
        }
        Ok(())
    }

    /// Removes the markers only after the child exited or a spawn was refused.
    pub fn confirm_exit(self) {
        for marker in &self.markers {
            let _ = fs::remove_file(marker);
        }
    }
}

/// Excludes startup and other removal attempts until removal is reconciled.
#[derive(Debug)]
pub struct ManagedWorktreeRemovalClaim {
    _lock: UsageLock,
}

impl Workspace {
    /// An advisory indication for review. Final removal has to claim exclusive use.
    pub fn managed_worktree_in_use(&self, id: Uuid) -> Result<bool, Error> {
        let Some(stored) = self.stored_worktree(id)? else {
            return Ok(false);
        };
        let Some(root) = self.local_usage_root(&stored)? else {
            return Ok(false);
        };
        let Some(lock) = try_usage_lock(&root, id, fs2::FileExt::try_lock_exclusive)? else {
            return Ok(true);
        };
        child_may_be_live(&lock.directory)
    }

    /// Rechecks the checkout's identity after gaining sole access. Callers keep the
    /// returned claim through their remaining checks, Git, and reconciliation.
    pub fn claim_managed_worktree_removal(
        &self,
        id: Uuid,
    ) -> Result<ManagedWorktreeRemovalClaim, Error> {
        let claim = self.lock_managed_worktree_removal(id)?;
        let mut stored = self
            .stored_worktree(id)?
            .ok_or_else(|| error("the worktree is no longer recorded"))?;
        stored.worktree.verify(&stored.creation);
        stored.worktree.require_available()?;
        Ok(claim)
    }

    // Recovery may need the lock after Git has already deleted the checkout.
    pub(super) fn lock_managed_worktree_removal(
        &self,
        id: Uuid,
    ) -> Result<ManagedWorktreeRemovalClaim, Error> {
        let stored = self
            .stored_worktree(id)?
            .ok_or_else(|| error("the worktree is no longer recorded"))?;
        let root = self
            .local_usage_root(&stored)?
            .ok_or_else(|| error("the worktree does not belong to this Workspace folder"))?;
        let Some(lock) = try_usage_lock(&root, id, fs2::FileExt::try_lock_exclusive)? else {
            return Err(error(
                "a Chat or Automation is using this worktree, or removal is already in progress",
            ));
        };
        if child_may_be_live(&lock.directory)? {
            return Err(error(
                "ticketd could not confirm that a worktree process exited",
            ));
        }
        Ok(ManagedWorktreeRemovalClaim { _lock: lock })
    }

    /// Takes a shared claim for the actual working directory, including an alias
    /// or a nested repository inside a managed worktree.
    pub fn acquire_managed_worktree_use(
        &self,
        folder: &Path,
    ) -> Result<Option<ManagedWorktreeUse>, Error> {
        let mut query = self
            .connection
            .prepare(&format!("{RECORDS} WHERE ready = 1"))?;
        let records = query
            .query_map([], StoredWorktree::read)?
            .collect::<Result<Vec<_>, _>>()?;
        if records.is_empty() {
            return Ok(None);
        }
        let canonical = folder.canonicalize().ok();
        #[cfg(target_os = "linux")]
        let mounts = canonical
            .as_ref()
            .map(|_| super::linux_mounts::LinuxMounts::read())
            .transpose()
            .map_err(|cause| error(format!("could not verify worktree mount ancestry: {cause}")))?;
        let ancestors = canonical
            .as_deref()
            .into_iter()
            .flat_map(Path::ancestors)
            .filter_map(|ancestor| FileIdentity::read(ancestor).ok())
            .collect::<Vec<_>>();
        let mut locks = Vec::new();
        for row in records {
            let mut stored = StoredWorktree::decode(row)?;
            let checkout = &stored.worktree.path;
            let inside = folder.starts_with(checkout)
                || canonical
                    .as_ref()
                    .is_some_and(|path| path.starts_with(checkout))
                || ancestors.contains(&stored.creation.folder_identity);
            #[cfg(target_os = "linux")]
            let inside = inside
                || canonical
                    .as_ref()
                    .zip(mounts.as_ref())
                    .is_some_and(|(path, mounts)| mounts.aliases_inside(path, checkout));
            if !inside {
                continue;
            }
            let Some(root) = self.local_usage_root(&stored)? else {
                continue;
            };
            let Some(lock) =
                try_usage_lock(&root, stored.worktree.id, fs2::FileExt::try_lock_shared)?
            else {
                return Err(error(
                    "this worktree is being removed. Try again, or pick another folder",
                ));
            };
            stored.worktree.verify(&stored.creation);
            stored.worktree.require_available()?;
            if canonical.as_ref() != folder.canonicalize().ok().as_ref() || !folder.is_dir() {
                return Err(error(
                    "the worktree folder changed. Check it again, or pick another folder",
                ));
            }
            locks.push(lock);
        }
        Ok((!locks.is_empty()).then(|| ManagedWorktreeUse(Arc::new(locks))))
    }

    fn local_usage_root(&self, stored: &StoredWorktree) -> Result<Option<PathBuf>, Error> {
        let root = self.worktree_root_path()?;
        let root = match fs::canonicalize(root) {
            Ok(root) => root,
            Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(cause) => return Err(cause.into()),
        };
        Ok((stored.ready && stored.worktree.path.parent() == Some(&root)).then_some(root))
    }
}

fn try_usage_lock(
    root: &Path,
    id: Uuid,
    acquire: fn(&File) -> io::Result<()>,
) -> Result<Option<UsageLock>, Error> {
    let directory = root.join(format!(".use-{id}"));
    match fs::create_dir(&directory) {
        Ok(()) => {}
        Err(cause)
            if cause.kind() == io::ErrorKind::AlreadyExists
                && fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.is_dir()) => {}
        Err(cause) => {
            return Err(error(format!(
                "could not open the worktree usage folder: {cause}"
            )));
        }
    }
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("claim.lock"))
        .map_err(|cause| error(format!("could not open the worktree usage lock: {cause}")))?;
    match acquire(&file) {
        Ok(()) => Ok(Some(UsageLock { file, directory })),
        Err(cause) if cause.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
            Ok(None)
        }
        Err(cause) => Err(error(format!("could not lock worktree use: {cause}"))),
    }
}

fn child_may_be_live(directory: &Path) -> Result<bool, Error> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("child-"))
        {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Ok(true);
        }
        let pid = <[u8; 4]>::try_from(fs::read(entry.path())?).map(u32::from_le_bytes);
        // Unknown evidence is still evidence of possible use. A PID which was
        // recycled conservatively protects the checkout until it too is gone.
        if !pid.is_ok_and(process_is_gone) {
            return Ok(true);
        }
        fs::remove_file(entry.path())?;
    }
    Ok(false)
}

#[cfg(unix)]
fn process_is_gone(pid: u32) -> bool {
    use rustix::process::{Pid, test_kill_process};
    i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .is_some_and(|pid| test_kill_process(pid) == Err(rustix::io::Errno::SRCH))
}

#[cfg(windows)]
fn process_is_gone(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    if pid == 0 {
        return false;
    }
    let current = Pid::from_u32(std::process::id());
    let target = Pid::from_u32(pid);
    let Ok(mut processes) = System::new() else {
        return false;
    };
    processes.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[current, target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    // An unavailable process snapshot is distinct from an absent process.
    processes.process(current).is_some() && processes.process(target).is_none()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)] // Lock fixture setup and assertions.
    fn final_use_releases_the_lock_while_an_inherited_descriptor_is_open() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let lock = try_usage_lock(root.path(), id, fs2::FileExt::try_lock_shared)
            .unwrap()
            .unwrap();
        // A process between fork and exec can still hold the same open file.
        let inherited = lock.file.try_clone().unwrap();
        let usage = ManagedWorktreeUse(Arc::new(vec![lock]));
        let runtime = usage.clone();
        let try_removal = || try_usage_lock(root.path(), id, fs2::FileExt::try_lock_exclusive);

        drop(usage);
        assert!(try_removal().unwrap().is_none());
        drop(runtime);
        assert!(try_removal().unwrap().is_some());
        drop(inherited);
    }
}
