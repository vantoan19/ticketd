use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use sha2::{Digest, Sha256};
use ticketd_core::CodexAccount;
use tokio::sync::{RwLock, oneshot};
use uuid::Uuid;

use super::{CodexAdapter, CodexSignIn, runtime};
use crate::LoginState;

type Revisions = HashMap<PathBuf, Weak<RwLock<u64>>>;
type Coordinators = HashMap<PathBuf, Weak<SignInCoordinator>>;

#[derive(Default)]
struct SignInCoordinator {
    active_ids: Mutex<HashSet<Uuid>>,
    reserved_names: Mutex<HashMap<String, Uuid>>,
    account_locks: Mutex<HashMap<Uuid, Weak<tokio::sync::Mutex<()>>>>,
}

impl SignInCoordinator {
    fn for_root(root: &Path) -> io::Result<Arc<Self>> {
        static COORDINATORS: OnceLock<Mutex<Coordinators>> = OnceLock::new();
        let canonical = root.canonicalize()?;
        let mut map = COORDINATORS
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        map.retain(|_, coordinator| coordinator.strong_count() > 0);
        let entry = map.entry(canonical).or_default();
        if let Some(existing) = entry.upgrade() {
            return Ok(existing);
        }
        let coordinator = Arc::new(Self::default());
        *entry = Arc::downgrade(&coordinator);
        Ok(coordinator)
    }

    fn account_lock(&self, id: Uuid) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .account_locks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        locks.retain(|_, lock| lock.strong_count() > 0);
        if let Some(existing) = locks.get(&id).and_then(Weak::upgrade) {
            return existing;
        }
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert(id, Arc::downgrade(&lock));
        lock
    }

    fn is_active(&self, id: Uuid) -> bool {
        self.active_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&id)
    }

    fn reserve(
        self: &Arc<Self>,
        id: Uuid,
        name_key: Option<String>,
    ) -> Result<ActiveSignInGuard, CodexSignIn> {
        if let Some(key) = &name_key {
            let mut names = self
                .reserved_names
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if names.contains_key(key) {
                return Err(CodexSignIn::NameInUse);
            }
            names.insert(key.clone(), id);
        }
        self.active_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id);
        Ok(ActiveSignInGuard {
            coordinator: Arc::clone(self),
            id,
            name_key,
        })
    }
}

struct ActiveSignInGuard {
    coordinator: Arc<SignInCoordinator>,
    id: Uuid,
    name_key: Option<String>,
}

impl Drop for ActiveSignInGuard {
    fn drop(&mut self) {
        self.coordinator
            .active_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
        if let Some(key) = &self.name_key {
            let mut names = self
                .coordinator
                .reserved_names
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if names.get(key) == Some(&self.id) {
                names.remove(key);
            }
        }
    }
}

/// The device-local account catalog. Codex owns everything under each home.
#[derive(Debug, Clone)]
pub struct CodexAccounts {
    root: PathBuf,
}

// Mirror the Settings form's Unicode Default_Ignorable_Code_Point comparison.
fn ignored_in_account_name(c: char) -> bool {
    matches!(c as u32,
        0xAD | 0x34F | 0x61C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFE00..=0xFE0F
        | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFF8 | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0000..=0xE0FFF)
}

// Scope the verifier to one binding so backups need no provider IDs or credentials.
pub(super) fn recovery_proof(id: Uuid, identity: &str) -> String {
    let digest = Sha256::new()
        .chain_update(b"ticketd:codex:recovery:v1")
        .chain_update(id.as_bytes())
        .chain_update(identity)
        .finalize();
    format!("{digest:x}")
}

impl CodexAccounts {
    pub fn local() -> Option<Self> {
        #[cfg(feature = "perf-lab")]
        let root = ticketd_core::perf_lab_home()?.join("local/ticketd/agents/codex/accounts");
        #[cfg(not(feature = "perf-lab"))]
        let root = directories::BaseDirs::new()?
            .data_local_dir()
            .join("ticketd/agents/codex/accounts");
        Some(Self { root })
    }

    #[cfg(test)]
    pub(super) fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn list(&self) -> io::Result<Vec<CodexAccount>> {
        let dirs = match self.root.read_dir() {
            Ok(dirs) => dirs,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut accounts = Vec::new();
        for dir in dirs {
            let dir = dir?;
            let Some(id) = dir
                .file_name()
                .to_str()
                .and_then(|name| Uuid::parse_str(name).ok())
            else {
                continue;
            };
            if let Some(account) = self.get(id)? {
                accounts.push(account);
            }
        }
        accounts.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        Ok(accounts)
    }

    pub fn get(&self, id: Uuid) -> io::Result<Option<CodexAccount>> {
        if entry_exists(&self.root.join(format!("removed-{id}")))? {
            return Ok(None);
        }
        let path = self.root.join(id.to_string()).join("name");
        match std::fs::read_to_string(path) {
            Ok(name) => Ok(Some(CodexAccount {
                id,
                name,
                recovery: None,
            })),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn binding(&self, id: Uuid) -> io::Result<Option<CodexAccount>> {
        let Some(mut account) = self.get(id)? else {
            return Ok(None);
        };
        account.recovery = Some(recovery_proof(id, &self.identity(id)?));
        Ok(Some(account))
    }

    pub fn default_account(&self) -> io::Result<Option<Uuid>> {
        let Some(id) = self.stored_default()? else {
            return Ok(None);
        };
        Ok(self.get(id)?.map(|account| account.id))
    }

    fn stored_default(&self) -> io::Result<Option<Uuid>> {
        match std::fs::read_to_string(self.root.join("default")) {
            Ok(value) => Ok(Uuid::parse_str(&value).ok()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn set_default(&self, id: Option<Uuid>) -> io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        let _catalog = self.lock_catalog_brief()?;
        if let Some(id) = id
            && self.get(id)?.is_none()
        {
            return Err(io::Error::new(ErrorKind::NotFound, "Codex account removed"));
        }
        self.write_default(id)
    }

    fn clear_default_if_matches(&self, id: Uuid) -> io::Result<()> {
        if self.stored_default()? == Some(id) {
            self.write_default(None)?;
        }
        Ok(())
    }

    fn write_default(&self, id: Option<Uuid>) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        if let Some(id) = id {
            write!(file, "{id}")?;
        }
        file.persist(self.root.join("default"))?;
        Ok(())
    }

    // Serialize publication and cleanup across desktop processes. A crash releases the lock.
    fn lock_catalog(&self) -> io::Result<std::fs::File> {
        let file = std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("catalog.lock"))?;
        file.try_lock()?;
        Ok(file)
    }

    // Brief retry loop for short metadata reads/writes so concurrent operations
    // do not spuriously fail with WouldBlock.
    fn lock_catalog_brief(&self) -> io::Result<std::fs::File> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
        loop {
            match self.lock_catalog() {
                Ok(file) => return Ok(file),
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn lock_catalog_brief_async(&self) -> io::Result<std::fs::File> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(50);
        loop {
            match self.lock_catalog() {
                Ok(file) => return Ok(file),
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock
                        && tokio::time::Instant::now() < deadline =>
                {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn staging_is_locked(dir: &Path) -> bool {
        let path = dir.join("staging.lock");
        let file = match std::fs::File::options().read(true).write(true).open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return false,
            Err(_) => return true,
        };
        file.try_lock().is_err()
    }

    pub fn remove(&self, id: Uuid) -> io::Result<()> {
        self.remove_files(id, false)
    }

    /// A stale cleanup list never authorizes removing a published account.
    pub fn retry_cleanup(&self, id: Uuid) -> io::Result<()> {
        self.remove_files(id, true)
    }

    fn remove_files(&self, id: Uuid, cleanup_only: bool) -> io::Result<()> {
        if !self.root.try_exists()? {
            return Ok(());
        }
        let _catalog = self.lock_catalog_brief()?;
        let revision = self.revision(id)?;
        let mut revision = revision
            .try_write()
            .map_err(|_| io::Error::new(ErrorKind::WouldBlock, "The Codex account is busy"))?;
        let root = self.root.canonicalize()?;
        let dir = root.join(id.to_string());
        let removed = root.join(format!("removed-{id}"));
        match removed.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => {
                // Earlier versions tried cleanup from a renamed directory.
                safe_directory(&removed)?;
                self.clear_default_if_matches(id)?;
                return std::fs::remove_dir_all(removed);
            }
            Ok(metadata) if metadata.is_file() && removed.canonicalize()? == removed => {}
            Ok(_) => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "Invalid Codex cleanup marker",
                ));
            }
            Err(error) if error.kind() == ErrorKind::NotFound && cleanup_only => {
                if Self::staging_is_locked(&dir) {
                    return Err(io::Error::new(
                        ErrorKind::WouldBlock,
                        "The Codex account is busy",
                    ));
                }
                discard_unpublished(&dir)?;
                return Ok(());
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if self.get(id)?.is_none() {
                    return Ok(());
                }
                safe_directory(&dir)?;
                // Windows may prevent moving a profile with open files. Revoke
                // access independently so the same cleanup can be retried.
                std::fs::File::create_new(&removed)?.sync_all()?;
                *revision = revision.wrapping_add(1);
            }
            Err(error) => return Err(error),
        }
        self.clear_default_if_matches(id)?;
        super::warm::WarmPool::evict_home_on_drop(&dir.join("home"));
        match safe_directory(&dir) {
            Ok(()) => std::fs::remove_dir_all(dir)?,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        std::fs::remove_file(removed)
    }

    pub fn pending_cleanup(&self) -> io::Result<Vec<Uuid>> {
        let entries = match self.root.read_dir() {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        // An unpublished directory may still belong to an active browser sign-in.
        let catalog = match self.lock_catalog() {
            Ok(lock) => Some(lock),
            Err(error) if error.kind() == ErrorKind::WouldBlock => None,
            Err(error) => return Err(error),
        };
        let coordinator = SignInCoordinator::for_root(&self.root).ok();
        let mut ids = HashSet::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if let Some(id) = name
                .strip_prefix("removed-")
                .and_then(|id| Uuid::parse_str(id).ok())
            {
                ids.insert(id);
            } else if catalog.is_some()
                && let Ok(id) = Uuid::parse_str(name)
                && name == id.to_string()
                && entry.file_type()?.is_dir()
                && !entry_exists(&entry.path().join("name"))?
                && !coordinator.as_ref().is_some_and(|c| c.is_active(id))
                && !Self::staging_is_locked(&entry.path())
            {
                ids.insert(id);
            }
        }
        Ok(ids.into_iter().collect())
    }

    pub(super) fn identity(&self, id: Uuid) -> io::Result<String> {
        let path = self.root.canonicalize()?.join(id.to_string());
        safe_directory(&path)?;
        let identity = path.join("identity");
        if !identity.symlink_metadata()?.is_file() || identity.canonicalize()? != identity {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Invalid Codex account binding",
            ));
        }
        let identity = std::fs::read_to_string(identity)?;
        if identity.strip_prefix("v1:").is_some_and(|hash| {
            hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        }) {
            Ok(identity)
        } else {
            Err(io::Error::new(
                ErrorKind::InvalidData,
                "Invalid Codex account binding",
            ))
        }
    }

    pub(super) fn revision(&self, id: Uuid) -> io::Result<Arc<RwLock<u64>>> {
        static REVISIONS: OnceLock<Mutex<Revisions>> = OnceLock::new();
        let path = self.root.canonicalize()?.join(id.to_string());
        let mut revisions = REVISIONS
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        revisions.retain(|_, revision| revision.strong_count() > 0);
        let entry = revisions.entry(path).or_default();
        if let Some(revision) = entry.upgrade() {
            return Ok(revision);
        }
        let revision = Arc::new(RwLock::new(0));
        *entry = Arc::downgrade(&revision);
        Ok(revision)
    }

    pub async fn sign_in_again(
        &self,
        adapter: CodexAdapter,
        id: Uuid,
        mut cancel: oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> CodexSignIn {
        let Ok(coordinator) = SignInCoordinator::for_root(&self.root) else {
            return CodexSignIn::Unavailable;
        };
        let account_lock = coordinator.account_lock(id);
        let _account_guard = tokio::select! {
            biased;
            _ = &mut cancel => return CodexSignIn::Canceled,
            guard = account_lock.lock() => guard,
        };
        let Ok(_active) = coordinator.reserve(id, None) else {
            return CodexSignIn::Unavailable;
        };
        let Ok(revision) = self.revision(id) else {
            return CodexSignIn::Unavailable;
        };
        let mut revision = tokio::select! {
            biased;
            _ = &mut cancel => return CodexSignIn::Canceled,
            guard = revision.write() => guard,
        };
        // Hold catalog.lock only briefly to validate metadata and read home/identity.
        let (home, expected) = {
            let Ok(_catalog) = self.lock_catalog_brief_async().await else {
                return CodexSignIn::Unavailable;
            };
            if !self.get(id).is_ok_and(|account| account.is_some()) {
                return CodexSignIn::Unavailable;
            }
            let Ok(home) = self.home(id) else {
                return CodexSignIn::Unavailable;
            };
            let Ok(expected) = self.identity(id) else {
                return CodexSignIn::VerificationFailed;
            };
            (home, expected)
        };
        let adapter = adapter.with_home(home);
        let executable = match adapter.named_executable().await {
            Ok(path) => path,
            Err(reason) => return reason,
        };
        let before = match adapter.probe_account(&executable, Some(&mut cancel)).await {
            Ok(reply) => reply,
            Err(outcome) => return outcome,
        };
        // Recovery must never replace a working login or move its path-bound credentials.
        match before
            .as_ref()
            .map(|reply| runtime::profile_login(reply, &expected))
        {
            Some(LoginState::SignedIn) => return CodexSignIn::SignedIn,
            Some(LoginState::SignedOut | LoginState::NonSubscription) => {}
            Some(LoginState::Unknown) | None => return CodexSignIn::VerificationFailed,
        }
        *revision = revision.wrapping_add(1);
        let mut opened = false;
        let (outcome, mut actual) = adapter
            .sign_in_at(&executable, &mut cancel, |url| {
                opened = open_browser(url);
                opened
            })
            .await;
        if opened && outcome != CodexSignIn::SignedIn {
            // Codex may have committed a login before cancellation interrupted verification.
            let Ok(Some(after)) = adapter.probe_account(&executable, None).await else {
                return CodexSignIn::CleanupFailed;
            };
            if runtime::login_state(&after) == LoginState::SignedOut {
                return outcome;
            }
            actual = runtime::account_identity(&after);
            if actual.is_none() || actual == before.as_ref().and_then(runtime::account_identity) {
                // An incomplete attempt cannot authorize signing out a pre-existing login.
                return CodexSignIn::CleanupFailed;
            }
        }
        if let Some(rejected) = actual
            && rejected != expected
        {
            let Ok(io) = adapter.account_server(&executable) else {
                return CodexSignIn::CleanupFailed;
            };
            if !runtime::discard_rejected_login(io, runtime::Options::default(), &rejected).await {
                return CodexSignIn::CleanupFailed;
            }
            if outcome != CodexSignIn::Canceled {
                return CodexSignIn::DifferentAccount;
            }
        }
        outcome
    }

    pub(super) fn home(&self, id: Uuid) -> io::Result<PathBuf> {
        let root = self.root.canonicalize()?;
        let expected = root.join(id.to_string()).join("home");
        let home = expected.canonicalize()?;
        if home != expected || !home.is_dir() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "The Codex account home is invalid",
            ));
        }
        Ok(home)
    }

    /// Publish only after a new process can see Codex's saved sign-in.
    pub async fn add(
        &self,
        adapter: &CodexAdapter,
        name: &str,
        cancel: oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> io::Result<CodexSignIn> {
        self.add_or_restore(adapter, name, None, cancel, open_browser)
            .await
    }

    pub async fn restore(
        &self,
        adapter: &CodexAdapter,
        saved: &CodexAccount,
        cancel: oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> io::Result<CodexSignIn> {
        if saved.recovery.is_none() {
            return Ok(CodexSignIn::VerificationFailed);
        }
        self.add_or_restore(adapter, &saved.name, Some(saved), cancel, open_browser)
            .await
    }

    async fn add_or_restore(
        &self,
        adapter: &CodexAdapter,
        name: &str,
        restore: Option<&CodexAccount>,
        mut cancel: oneshot::Receiver<()>,
        open_browser: impl FnOnce(&str) -> bool,
    ) -> io::Result<CodexSignIn> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Enter an account name between 1 and 80 characters.",
            ));
        }
        let label = |name: &str| {
            name.replace(ignored_in_account_name, "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        let key = label(name);
        if key.is_empty() || key == "system login" {
            return Ok(CodexSignIn::NameInUse);
        }
        std::fs::create_dir_all(&self.root)?;
        let coordinator = SignInCoordinator::for_root(&self.root)?;
        let id = restore.map_or_else(Uuid::new_v4, |saved| saved.id);
        let account_lock = restore.map(|_| coordinator.account_lock(id));
        let _account_guard = if let Some(lock) = &account_lock {
            Some(tokio::select! {
                biased;
                _ = &mut cancel => return Ok(CodexSignIn::Canceled),
                guard = lock.lock() => guard,
            })
        } else {
            None
        };
        let _active = match coordinator.reserve(id, restore.is_none().then(|| key.clone())) {
            Ok(guard) => guard,
            Err(outcome) => return Ok(outcome),
        };
        let disambiguate = |existing: &HashSet<String>, base: &str| -> Option<String> {
            if !existing.contains(&key) {
                return Some(base.to_owned());
            }
            restore?;
            // The backup's label is fixed. Preserve the profile ID and disambiguate only on this device.
            let mut index = 1;
            loop {
                let suffix = if index == 1 {
                    " (restored)".to_owned()
                } else {
                    format!(" (restored {index})")
                };
                let prefix: String = base.chars().take(80 - suffix.len()).collect();
                let candidate = format!("{}{suffix}", prefix.trim_end());
                if !existing.contains(&label(&candidate)) {
                    return Some(candidate);
                }
                index += 1;
            }
        };
        // Phase 1: briefly lock catalog to validate uniqueness and stage the directory.
        let (mut pending, mut staging_lock, home) = {
            let _catalog = self.lock_catalog_brief_async().await?;
            let dir = self.root.canonicalize()?.join(id.to_string());
            if restore.is_some()
                && (entry_exists(&self.root.join(format!("removed-{id}")))?
                    || !discard_unpublished(&dir)?)
            {
                return Ok(CodexSignIn::Unavailable);
            }
            let names: HashSet<_> = self
                .list()?
                .iter()
                .map(|account| label(&account.name))
                .collect();
            if disambiguate(&names, name).is_none() {
                return Ok(CodexSignIn::NameInUse);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
            }
            #[cfg(not(unix))]
            std::fs::create_dir(&dir)?;
            // Declaration order ensures staging_lock drops BEFORE PendingAccount removes dir.
            let pending = PendingAccount {
                dir: dir.clone(),
                published: false,
            };
            let staging_file = std::fs::File::options()
                .read(true)
                .write(true)
                .create_new(true)
                .open(dir.join("staging.lock"))?;
            staging_file.try_lock()?;
            std::fs::create_dir(dir.join("home"))?;
            let home = self.home(id)?;
            (pending, Some(staging_file), home)
        };
        // Phase 2: run browser OAuth without holding catalog.lock.
        let (outcome, identity) = adapter
            .clone()
            .with_home(home)
            .sign_in_with_identity(&mut cancel, open_browser)
            .await;
        // Phase 3: briefly lock catalog to verify uniqueness and atomically publish.
        if let Some(identity) = identity {
            if let Some(saved) = restore
                && saved.recovery.as_deref() != Some(&recovery_proof(id, &identity))
            {
                return Ok(CodexSignIn::DifferentAccount);
            }
            let _catalog = self.lock_catalog_brief_async().await?;
            if restore.is_some() && entry_exists(&self.root.join(format!("removed-{id}")))? {
                return Ok(CodexSignIn::Unavailable);
            }
            let names: HashSet<_> = self
                .list()?
                .iter()
                .map(|account| label(&account.name))
                .collect();
            let Some(local_name) = disambiguate(&names, name) else {
                return Ok(CodexSignIn::NameInUse);
            };
            let dir = &pending.dir;
            std::fs::write(dir.join("identity"), identity)?;
            // A reader sees either a complete name or the still-unpublished profile.
            let mut file = std::fs::File::create_new(dir.join("pending-name"))?;
            file.write_all(local_name.as_bytes())?;
            file.sync_all()?;
            drop(file);
            if restore.is_some() {
                // Older versions left the removed profile's default on disk.
                self.clear_default_if_matches(id)?;
            }
            // Close the cancellation window at the commit point, after flushing the staged files.
            cancel.close();
            if cancel.try_recv().is_ok() {
                return Ok(CodexSignIn::Canceled);
            }
            std::fs::rename(dir.join("pending-name"), dir.join("name"))?;
            pending.published = true;
            drop(staging_lock.take());
            let _ = std::fs::remove_file(dir.join("staging.lock"));
        }
        Ok(outcome)
    }
}

fn entry_exists(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

// Only the atomic publication of "name" makes a profile live. Hold the catalog lock throughout.
fn discard_unpublished(dir: &Path) -> io::Result<bool> {
    if !entry_exists(dir)? {
        return Ok(true);
    }
    safe_directory(dir)?;
    if entry_exists(&dir.join("name"))? || CodexAccounts::staging_is_locked(dir) {
        return Ok(false);
    }
    std::fs::remove_dir_all(dir)?;
    Ok(true)
}

fn safe_directory(path: &Path) -> io::Result<()> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir() || path.canonicalize()? != path {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Invalid Codex account directory",
        ));
    }
    Ok(())
}

struct PendingAccount {
    dir: PathBuf,
    published: bool,
}

impl Drop for PendingAccount {
    fn drop(&mut self) {
        if !self.published {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}
