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

const CHILD: &str = "child-";
const REMOVAL_CHILD: &str = "removal-child-";

/// Holds a shared lock for the lifetime of each admitted runtime and its children.
#[derive(Clone, Debug)]
pub struct ManagedWorktreeUse(Arc<[UsageLock]>);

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
    _locks: Arc<[UsageLock]>,
    markers: Vec<PathBuf>,
}

impl ManagedWorktreeUse {
    /// Writes a conservative marker before spawning so an interrupted handoff
    /// cannot turn into an idle checkout in a replacement desktop process.
    pub fn prepare_child(&self) -> Result<ManagedWorktreeChild, Error> {
        ManagedWorktreeChild::prepare(&self.0, CHILD)
    }

    /// Plans paths for a supervised launcher to reserve before it spawns its own
    /// child. The launcher needs its own marker until it exits.
    pub fn plan_supervised_child_markers(&self) -> Vec<PathBuf> {
        child_marker_paths(&self.0, CHILD).collect()
    }
}

impl ManagedWorktreeChild {
    fn prepare(locks: &Arc<[UsageLock]>, prefix: &str) -> Result<Self, Error> {
        let mut child = Self {
            _locks: Arc::clone(locks),
            markers: Vec::new(),
        };
        for marker in child_marker_paths(locks, prefix) {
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

    /// Records the PID before starting protocol setup. Four fixed bytes let
    /// reconciliation distinguish legacy torn writes from a published PID.
    pub fn record_pid(&self, pid: u32) -> Result<(), Error> {
        if pid == 0 {
            return Err(error("the worktree process did not report a PID"));
        }
        for path in &self.markers {
            let temporary = path.with_file_name(format!(".pid-{}", Uuid::new_v4()));
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            let written = file.write_all(&pid.to_le_bytes());
            drop(file);
            if let Err(cause) = written.and_then(|()| fs::rename(&temporary, path)) {
                let _ = fs::remove_file(temporary);
                return Err(cause.into());
            }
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
    locks: Arc<[UsageLock]>,
}

impl ManagedWorktreeRemovalClaim {
    pub(super) fn prepare_child(&self) -> Result<ManagedWorktreeChild, Error> {
        ManagedWorktreeChild::prepare(&self.locks, REMOVAL_CHILD)
    }
}

impl Workspace {
    /// An advisory indication for review. Final removal has to claim exclusive use.
    pub fn managed_worktree_in_use(&self, id: Uuid) -> Result<bool, Error> {
        let Some(stored) = self.stored_worktree(id)?.filter(|stored| stored.ready) else {
            return Ok(false);
        };
        let Some(root) = self.local_usage_root(&stored)? else {
            return Ok(false);
        };
        let Some(lock) = try_usage_lock(&root, id, fs2::FileExt::try_lock_exclusive)? else {
            return Ok(true);
        };
        child_may_be_live(&lock.directory, true)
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
            .filter(|_| stored.ready)
            .ok_or_else(|| error("the worktree does not belong to this Workspace folder"))?;
        let Some(lock) = try_usage_lock(&root, id, fs2::FileExt::try_lock_exclusive)? else {
            return Err(error(
                "a Chat or Automation is using this worktree, or removal is already in progress",
            ));
        };
        if child_may_be_live(&lock.directory, true)? {
            return Err(error(
                "ticketd could not confirm that a worktree process exited",
            ));
        }
        Ok(ManagedWorktreeRemovalClaim {
            locks: Arc::from([lock]),
        })
    }

    /// Takes a shared claim for the actual working directory, including an alias
    /// or a nested repository inside a managed worktree.
    pub fn acquire_managed_worktree_use(
        &self,
        folder: &Path,
    ) -> Result<Option<ManagedWorktreeUse>, Error> {
        let canonical = folder.canonicalize().ok();
        self.acquire_managed_worktree_use_at(folder, canonical.as_deref())
    }

    /// Returns the same resolved directory used for admission, even when it is
    /// outside every managed worktree. A launch must use that path instead of
    /// resolving the original alias a second time.
    pub fn admit_managed_worktree_runtime(
        &self,
        folder: &Path,
    ) -> Result<(PathBuf, Option<ManagedWorktreeUse>), Error> {
        let canonical = folder
            .canonicalize()
            .ok()
            .filter(|path| path.is_dir())
            .ok_or_else(|| {
                error("the Chat's folder is unavailable. Restore it, or pick another folder")
            })?;
        let usage = self.acquire_managed_worktree_use_at(folder, Some(&canonical))?;
        Ok((crate::restore::reported_path(canonical), usage))
    }

    fn acquire_managed_worktree_use_at(
        &self,
        folder: &Path,
        canonical: Option<&Path>,
    ) -> Result<Option<ManagedWorktreeUse>, Error> {
        let mut query = self.connection.prepare(RECORDS)?;
        let records = query
            .query_map([], StoredWorktree::read)?
            .collect::<Result<Vec<_>, _>>()?;
        if records.is_empty() {
            return Ok(None);
        }
        #[cfg(target_os = "linux")]
        let mounts = canonical
            .map(|_| super::linux_mounts::LinuxMounts::read())
            .transpose()
            .map_err(|cause| error(format!("could not verify worktree mount ancestry: {cause}")))?;
        let ancestors = canonical
            .into_iter()
            .flat_map(Path::ancestors)
            .filter_map(|ancestor| FileIdentity::read(ancestor).ok())
            .collect::<Vec<_>>();
        let mut locks = Vec::new();
        for row in records {
            let mut stored = StoredWorktree::decode(row)?;
            let checkout = &stored.worktree.path;
            let inside = folder.starts_with(checkout)
                || canonical.is_some_and(|path| path.starts_with(checkout))
                || ancestors.contains(&stored.creation.folder_identity);
            #[cfg(target_os = "linux")]
            let inside = inside
                || canonical
                    .zip(mounts.as_ref())
                    .is_some_and(|(path, mounts)| mounts.aliases_inside(path, checkout));
            if !inside {
                continue;
            }
            let Some(root) = self.local_usage_root(&stored)? else {
                continue;
            };
            if !stored.ready {
                return Err(error(
                    "this worktree is still being prepared. Finish the original New Chat retry, or pick another folder",
                ));
            }
            let Some(lock) =
                try_usage_lock(&root, stored.worktree.id, fs2::FileExt::try_lock_shared)?
            else {
                return Err(error(
                    "this worktree is being removed. Try again, or pick another folder",
                ));
            };
            if child_may_be_live(&lock.directory, false)? {
                return Err(error(
                    "ticketd could not confirm that Git finished removing this worktree",
                ));
            }
            stored.worktree.verify(&stored.creation);
            stored.worktree.require_available()?;
            if canonical != folder.canonicalize().ok().as_deref() || !folder.is_dir() {
                return Err(error(
                    "the worktree folder changed. Check it again, or pick another folder",
                ));
            }
            locks.push(lock);
        }
        Ok((!locks.is_empty()).then(|| ManagedWorktreeUse(Arc::from(locks))))
    }

    fn local_usage_root(&self, stored: &StoredWorktree) -> Result<Option<PathBuf>, Error> {
        let root = self.worktree_root_path()?;
        let root = match fs::canonicalize(root) {
            Ok(root) => root,
            Err(cause) if cause.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(cause) => return Err(cause.into()),
        };
        Ok((stored.worktree.path.parent() == Some(&root)).then_some(root))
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

fn child_marker_paths(locks: &[UsageLock], prefix: &str) -> impl Iterator<Item = PathBuf> {
    let id = Uuid::new_v4();
    let mut name = format!("{prefix}{id}");
    if let Some(boot) = boot_session() {
        name.push_str(&format!(".{}.{}", boot.machine, boot.id.simple()));
    }
    locks.iter().map(move |lock| lock.directory.join(&name))
}

// Exclusive callers can check both types and retire stale evidence. A shared
// admission only needs to check for Git and leaves disk cleanup to removal.
fn child_may_be_live(directory: &Path, exclusive: bool) -> Result<bool, Error> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(suffix) = name
            .strip_prefix(REMOVAL_CHILD)
            .or_else(|| exclusive.then(|| name.strip_prefix(CHILD)).flatten())
        else {
            continue;
        };
        if !entry.file_type()?.is_file() {
            return Ok(true);
        }
        if !child_is_gone(suffix, boot_session(), || fs::read(entry.path()))? {
            return Ok(true);
        }
        if exclusive {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(false)
}

fn child_is_gone(
    name: &str,
    boot: Option<&BootSession>,
    read: impl FnOnce() -> io::Result<Vec<u8>>,
) -> io::Result<bool> {
    if let Some((id, stamp)) = name.split_once('.') {
        let Some((machine, session)) = stamp.split_once('.') else {
            return Ok(false);
        };
        if Uuid::parse_str(id).is_err() || session.len() != 32 {
            return Ok(false);
        }
        let (Some(boot), Ok(session)) = (boot, Uuid::parse_str(session)) else {
            return Ok(false);
        };
        // A process on another host cannot be checked here. A different boot
        // of this host rules out survival even without a published PID.
        if boot.machine != machine {
            return Ok(false);
        }
        if boot.id != session {
            return Ok(true);
        }
    }
    let pid = <[u8; 4]>::try_from(read()?).map(u32::from_le_bytes);
    // Unknown evidence is still possible use. A recycled PID protects the
    // checkout until that process is also gone.
    Ok(pid.is_ok_and(process_is_gone))
}

struct BootSession {
    machine: String,
    id: Uuid,
}

fn boot_session() -> Option<&'static BootSession> {
    static BOOT: std::sync::OnceLock<Option<BootSession>> = std::sync::OnceLock::new();
    BOOT.get_or_init(read_boot_session).as_ref()
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl BootSession {
    fn new(machine: &str, boot: &str) -> Option<Self> {
        use sha2::{Digest, Sha256};
        let machine = Uuid::parse_str(machine.trim()).ok()?.simple();
        let id = Uuid::parse_str(boot.trim()).ok()?;
        Some(Self {
            machine: format!(
                "{:x}",
                Sha256::digest(format!("ticketd worktree process machine {machine}"))
            ),
            id,
        })
    }
}

#[cfg(target_os = "linux")]
fn read_boot_session() -> Option<BootSession> {
    BootSession::new(
        &fs::read_to_string("/etc/machine-id").ok()?,
        &fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?,
    )
}

#[cfg(target_os = "macos")]
fn read_boot_session() -> Option<BootSession> {
    fn read_tool(tool: &str, args: &[&str]) -> Option<String> {
        let result = std::process::Command::new(tool).args(args).output().ok()?;
        result
            .status
            .success()
            .then(|| String::from_utf8(result.stdout).ok())?
    }

    let properties = read_tool("/usr/sbin/ioreg", &["-rd1", "-c", "IOPlatformExpertDevice"])?;
    let machine = properties.lines().find_map(|line| {
        line.trim()
            .strip_prefix("\"IOPlatformUUID\" = \"")?
            .strip_suffix('"')
    })?;
    let boot = read_tool("/usr/sbin/sysctl", &["-n", "kern.bootsessionuuid"])?;
    BootSession::new(machine, &boot)
}

// Keep unknown evidence on platforms without a verified OS boot-session ID.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn read_boot_session() -> Option<BootSession> {
    None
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Fixture setup and assertions.

    use super::*;

    #[cfg(unix)]
    #[test]
    fn final_use_releases_the_lock_while_an_inherited_descriptor_is_open() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let lock = try_usage_lock(root.path(), id, fs2::FileExt::try_lock_shared)
            .unwrap()
            .unwrap();
        // A process between fork and exec can still hold the same open file.
        let inherited = lock.file.try_clone().unwrap();
        let usage = ManagedWorktreeUse(Arc::from([lock]));
        let runtime = usage.clone();
        let try_removal = || try_usage_lock(root.path(), id, fs2::FileExt::try_lock_exclusive);

        drop(usage);
        assert!(try_removal().unwrap().is_none());
        drop(runtime);
        assert!(try_removal().unwrap().is_some());
        drop(inherited);
    }

    #[test]
    fn unknown_child_evidence_requires_a_different_boot_of_the_same_host() {
        let boot = BootSession {
            machine: "host".to_owned(),
            id: Uuid::new_v4(),
        };
        let marker = Uuid::new_v4();
        let prior_boot = Uuid::new_v4().simple();
        let current_boot = boot.id.simple();
        for bytes in [vec![], vec![1, 2, 3]] {
            let gone = |name: &str| child_is_gone(name, Some(&boot), || Ok(bytes.clone())).unwrap();
            assert!(gone(&format!("{marker}.host.{prior_boot}")));
            assert!(!gone(&format!("{marker}.host.{current_boot}")));
            assert!(!gone(&format!("{marker}.another-host.{prior_boot}")));
            assert!(!gone(&format!("{marker}.host.damaged")));
            assert!(!gone(&marker.to_string()));
        }
        let previous = format!("{marker}.host.{prior_boot}");
        assert!(!child_is_gone(&previous, None, || Ok(Vec::new())).unwrap());
    }

    #[test]
    fn removal_reservation_blocks_admission_when_its_caller_releases_the_lock() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let lock = try_usage_lock(root.path(), id, fs2::FileExt::try_lock_exclusive)
            .unwrap()
            .unwrap();
        let claim = ManagedWorktreeRemovalClaim {
            locks: Arc::from([lock]),
        };
        let marker = claim.prepare_child().unwrap();
        marker.record_pid(std::process::id()).unwrap();
        drop(claim);
        drop(marker);
        let shared = try_usage_lock(root.path(), id, fs2::FileExt::try_lock_shared)
            .unwrap()
            .unwrap();
        assert!(child_may_be_live(&shared.directory, false).unwrap());
    }
}
