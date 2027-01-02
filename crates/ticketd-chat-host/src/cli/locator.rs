//! Cross-platform Harness CLI discovery, fingerprinting, version probing, and
//! non-sensitive device-local metadata caching.
//!
//! Persisted cache files under `app_cache_dir()` hold only executable metadata
//! keys mapped to successful `--version` outputs and non-sensitive picker
//! Model/effort/permission snapshots. Credentials, identities, and usage
//! readings are never written to disk (ADR 0017).

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use ticketd_process::terminal::is_executable;
use tokio::sync::watch;

use crate::codex::discovery::{platform_triple, triple_path, windows_npm_package};
use crate::install::{LaunchEnvironment, Os};
use crate::{AppliesFrom, HarnessOptions, ModelChoice, PermissionKind, Setting, SettingOption};

const CACHE_FILE_NAME: &str = "harness-locator-v1.json";
const CACHE_SCHEMA_VERSION: u32 = 1;
const MAX_CACHED_VERSIONS: usize = 64;
pub(crate) const MAX_SHIM_BYTES: u64 = 64 * 1024;

type EnvProvider = Arc<dyn Fn() -> LaunchEnvironment + Send + Sync>;
type InitialTerminalPath = Arc<dyn Fn() -> Option<String> + Send + Sync>;
type PathRefresher = Arc<dyn Fn() -> Option<String> + Send + Sync>;
type VersionFuture = Pin<Box<dyn Future<Output = Result<String, String>> + Send>>;
type VersionRunner = Arc<dyn Fn(PathBuf, Vec<(String, String)>) -> VersionFuture + Send + Sync>;

/// The built-in Harness CLI binaries discovered by [`Locator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HarnessBinary {
    Codex,
    ClaudeCode,
    Antigravity,
}

impl HarnessBinary {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "codex" => Some(Self::Codex),
            "claude-code" => Some(Self::ClaudeCode),
            "antigravity" => Some(Self::Antigravity),
            _ => None,
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude-code",
            Self::Antigravity => "antigravity",
        }
    }

    pub(crate) const fn executable_names(self, os: Os) -> &'static [&'static str] {
        match (self, os) {
            (Self::Codex, Os::Windows) => &["codex.exe", "codex.cmd", "codex.bat"],
            (Self::Codex, Os::Mac | Os::Linux) => &["codex"],
            // The Claude Agent SDK spawns the executable directly without a shell,
            // so Windows `.cmd`/`.bat` shims are intentionally excluded.
            (Self::ClaudeCode, Os::Windows) => &["claude.exe"],
            (Self::ClaudeCode, Os::Mac | Os::Linux) => &["claude"],
            (Self::Antigravity, Os::Windows) => &["agy.exe", "agy.cmd", "agy.bat"],
            (Self::Antigravity, Os::Mac | Os::Linux) => &["agy"],
        }
    }

    fn known_directories(self, os: Os, env: &LaunchEnvironment) -> Vec<Option<PathBuf>> {
        let home = |relative: &str| env.home.as_ref().map(|home| home.join(relative));
        let fixed = |path: &str| Some(PathBuf::from(path));
        match (self, os) {
            (Self::Codex, Os::Windows) => vec![
                env.local_app_data
                    .as_ref()
                    .map(|data| data.join("Programs/OpenAI/Codex/bin")),
                env.roaming_app_data.as_ref().map(|data| data.join("npm")),
            ],
            (Self::Codex, Os::Mac) => vec![
                fixed("/opt/homebrew/bin"),
                fixed("/usr/local/bin"),
                home(".local/bin"),
                home(".npm-global/bin"),
            ],
            (Self::Codex, Os::Linux) => vec![
                home(".local/bin"),
                home(".npm-global/bin"),
                fixed("/usr/local/bin"),
                fixed("/usr/bin"),
                fixed("/home/linuxbrew/.linuxbrew/bin"),
            ],
            (Self::ClaudeCode, Os::Windows) => vec![home(".local/bin"), home(".claude/local")],
            (Self::ClaudeCode, Os::Mac) => vec![
                home(".local/bin"),
                fixed("/opt/homebrew/bin"),
                fixed("/usr/local/bin"),
                home(".claude/local"),
            ],
            (Self::ClaudeCode, Os::Linux) => vec![
                home(".local/bin"),
                fixed("/usr/local/bin"),
                fixed("/usr/bin"),
                home(".claude/local"),
            ],
            (Self::Antigravity, Os::Windows) => vec![
                home(".local/bin"),
                env.roaming_app_data.as_ref().map(|data| data.join("npm")),
                env.local_app_data
                    .as_ref()
                    .map(|data| data.join("Programs/Antigravity/bin")),
            ],
            (Self::Antigravity, Os::Mac) => vec![
                home(".local/bin"),
                fixed("/opt/homebrew/bin"),
                fixed("/usr/local/bin"),
            ],
            (Self::Antigravity, Os::Linux) => vec![home(".local/bin")],
        }
    }
}

/// Ordered executable candidates for `harness` on `os`: refreshed/cached terminal
/// `PATH`, then launch process `PATH`, then known install directories.
pub(crate) fn candidates_for(
    harness: HarnessBinary,
    os: Os,
    terminal_path: Option<&str>,
    env: &LaunchEnvironment,
) -> Vec<PathBuf> {
    let mut directories = super::path_directories(
        [terminal_path.map(OsStr::new), env.path.as_deref()]
            .into_iter()
            .flatten(),
    );
    for folder in harness.known_directories(os, env).into_iter().flatten() {
        if !folder.as_os_str().is_empty() && !directories.contains(&folder) {
            directories.push(folder);
        }
    }
    let names = harness.executable_names(os);
    directories
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .collect()
}

/// Stable file identity used to key cached `--version` outputs and fingerprints.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileStatKey {
    pub real_path: String,
    pub size: u64,
    pub mtime_secs: u64,
    pub mtime_nanos: u32,
    pub ino: u64,
}

/// Primary executable metadata plus any indirect shim/symlink target metadata.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutableKey {
    pub primary: FileStatKey,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<FileStatKey>,
}

/// Non-sensitive cached Model or effort option row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedOption {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub is_default: bool,
    pub allowed: bool,
}

/// Non-sensitive cached Model choice with its effort levels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedModelChoice {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub is_default: bool,
    pub resolved: Option<String>,
    pub allowed: bool,
    pub efforts: Vec<CachedOption>,
    pub runs_as: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CachedPermissionKind {
    ReadOnly,
    Ask,
    AcceptEdits,
    FullAccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedPermissionOption {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub is_default: bool,
    pub permission: Option<CachedPermissionKind>,
    pub allowed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CachedAppliesFrom {
    NextTurn,
    NextRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachedPermissionSetting {
    pub current: Option<String>,
    pub options: Vec<CachedPermissionOption>,
    pub applies_from: CachedAppliesFrom,
}

/// Non-sensitive picker metadata snapshot persisted under `app_cache_dir()`.
/// Error strings (`model_list_error`, `unchangeable`), identities, credentials,
/// and usage readings are intentionally excluded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickerMetadataSnapshot {
    pub harness_id: String,
    pub version: Option<String>,
    pub models: Vec<CachedModelChoice>,
    pub permission: Option<CachedPermissionSetting>,
}

impl PickerMetadataSnapshot {
    pub fn from_options(harness_id: &str, version: Option<&str>, options: &HarnessOptions) -> Self {
        Self {
            harness_id: harness_id.to_owned(),
            version: version.map(str::to_owned),
            models: options
                .models
                .iter()
                .map(|choice| CachedModelChoice {
                    id: choice.model.id.clone(),
                    label: choice.model.label.clone(),
                    description: choice.model.description.clone(),
                    is_default: choice.model.is_default,
                    resolved: choice.model.resolved.clone(),
                    allowed: choice.model.allowed,
                    efforts: choice
                        .efforts
                        .iter()
                        .map(|effort| CachedOption {
                            id: effort.id.clone(),
                            label: effort.label.clone(),
                            description: effort.description.clone(),
                            is_default: effort.is_default,
                            allowed: effort.allowed,
                        })
                        .collect(),
                    runs_as: choice.runs_as.clone(),
                })
                .collect(),
            permission: options
                .permission
                .as_ref()
                .map(|setting| CachedPermissionSetting {
                    current: setting.current.clone(),
                    options: setting
                        .options
                        .iter()
                        .map(|option| CachedPermissionOption {
                            id: option.id.clone(),
                            label: option.label.clone(),
                            description: option.description.clone(),
                            is_default: option.is_default,
                            permission: option.permission.map(|kind| match kind {
                                PermissionKind::ReadOnly => CachedPermissionKind::ReadOnly,
                                PermissionKind::Ask => CachedPermissionKind::Ask,
                                PermissionKind::AcceptEdits => CachedPermissionKind::AcceptEdits,
                                PermissionKind::FullAccess => CachedPermissionKind::FullAccess,
                            }),
                            allowed: option.allowed,
                        })
                        .collect(),
                    applies_from: match setting.applies_from {
                        AppliesFrom::NextTurn => CachedAppliesFrom::NextTurn,
                        AppliesFrom::NextRequest => CachedAppliesFrom::NextRequest,
                    },
                }),
        }
    }

    pub fn to_options(&self) -> HarnessOptions {
        HarnessOptions {
            models: self
                .models
                .iter()
                .map(|choice| ModelChoice {
                    model: SettingOption {
                        id: choice.id.clone(),
                        label: choice.label.clone(),
                        description: choice.description.clone(),
                        is_default: choice.is_default,
                        resolved: choice.resolved.clone(),
                        permission: None,
                        allowed: choice.allowed,
                    },
                    efforts: choice
                        .efforts
                        .iter()
                        .map(|effort| SettingOption {
                            id: effort.id.clone(),
                            label: effort.label.clone(),
                            description: effort.description.clone(),
                            is_default: effort.is_default,
                            resolved: None,
                            permission: None,
                            allowed: effort.allowed,
                        })
                        .collect(),
                    runs_as: choice.runs_as.clone(),
                })
                .collect(),
            model_list_error: None,
            permission: self.permission.as_ref().map(|setting| Setting {
                current: setting.current.clone(),
                options: setting
                    .options
                    .iter()
                    .map(|option| SettingOption {
                        id: option.id.clone(),
                        label: option.label.clone(),
                        description: option.description.clone(),
                        is_default: option.is_default,
                        resolved: None,
                        permission: option.permission.map(|kind| match kind {
                            CachedPermissionKind::ReadOnly => PermissionKind::ReadOnly,
                            CachedPermissionKind::Ask => PermissionKind::Ask,
                            CachedPermissionKind::AcceptEdits => PermissionKind::AcceptEdits,
                            CachedPermissionKind::FullAccess => PermissionKind::FullAccess,
                        }),
                        allowed: option.allowed,
                    })
                    .collect(),
                unchangeable: None,
                applies_from: match setting.applies_from {
                    CachedAppliesFrom::NextTurn => AppliesFrom::NextTurn,
                    CachedAppliesFrom::NextRequest => AppliesFrom::NextRequest,
                },
                answered_by: None,
            }),
        }
    }
}

/// Picker metadata paired with whether it still needs live confirmation.
/// Snapshots loaded from disk always start with `stale: true`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPickerMetadata {
    pub snapshot: PickerMetadataSnapshot,
    pub stale: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CachedVersionEntry {
    key: ExecutableKey,
    version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DiskCache {
    schema_version: u32,
    #[serde(default)]
    versions: Vec<CachedVersionEntry>,
    #[serde(default)]
    picker_metadata: Vec<PickerMetadataSnapshot>,
}

#[derive(Default)]
struct LocatorState {
    terminal_path: Option<String>,
    applied_refresh_seq: u64,
    versions: Vec<CachedVersionEntry>,
    picker_metadata: HashMap<String, LoadedPickerMetadata>,
    picker_metadata_seq: HashMap<String, u64>,
}

/// Deep module centralizing Harness CLI discovery, executable fingerprinting,
/// event-driven terminal `PATH` refresh, cached `--version` probes, and
/// non-sensitive device-local picker metadata persistence.
pub struct Locator {
    os: Os,
    arch: &'static str,
    env_provider: EnvProvider,
    initial_terminal_path: InitialTerminalPath,
    path_refresher: PathRefresher,
    version_runner: VersionRunner,
    sync_global_terminal_path: bool,
    cache_path: Option<PathBuf>,
    state: Mutex<LocatorState>,
    refresh_seq: AtomicU64,
    refreshing: Mutex<Option<watch::Receiver<Option<bool>>>>,
    persist_lock: Mutex<()>,
}

impl fmt::Debug for Locator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Locator")
            .field("os", &self.os)
            .field("arch", &self.arch)
            .field("cache_path", &self.cache_path)
            .finish_non_exhaustive()
    }
}

fn production_version_runner() -> VersionRunner {
    Arc::new(|executable, extra_env| {
        Box::pin(async move {
            let borrowed: Vec<(&str, &str)> = extra_env
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            crate::stdio::version_output(&executable, &borrowed).await
        })
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Locator {
    /// Process-wide default locator (in-memory only until configured with a cache folder).
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<Locator>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self::in_memory())))
    }

    /// Isolated locator without disk persistence, using the host environment.
    pub fn in_memory() -> Self {
        Self::with_cache_dir(None)
    }

    /// Production locator backed by `cache_dir/harness-locator-v1.json` when provided.
    pub fn with_cache_dir(cache_dir: Option<PathBuf>) -> Self {
        let cache_path = cache_dir.map(|dir| dir.join(CACHE_FILE_NAME));
        let mut state = LocatorState::default();
        if let Some(path) = cache_path.as_deref() {
            load_cache_into(path, &mut state);
        }
        Self {
            os: Os::current(),
            arch: std::env::consts::ARCH,
            env_provider: Arc::new(LaunchEnvironment::current),
            initial_terminal_path: Arc::new(super::cached_terminal_path),
            path_refresher: Arc::new(super::fetch_terminal_path),
            version_runner: production_version_runner(),
            sync_global_terminal_path: true,
            cache_path,
            state: Mutex::new(state),
            refresh_seq: AtomicU64::new(0),
            refreshing: Mutex::new(None),
            persist_lock: Mutex::new(()),
        }
    }

    /// Local-substitutable constructor for deterministic cross-crate tests that only
    /// need to observe or script event-driven `PATH` refreshes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_path_refresher(path_refresher: PathRefresher) -> Self {
        Self {
            os: Os::current(),
            arch: std::env::consts::ARCH,
            env_provider: Arc::new(LaunchEnvironment::default),
            initial_terminal_path: Arc::new(|| None),
            path_refresher,
            version_runner: production_version_runner(),
            sync_global_terminal_path: false,
            cache_path: None,
            state: Mutex::new(LocatorState::default()),
            refresh_seq: AtomicU64::new(0),
            refreshing: Mutex::new(None),
            persist_lock: Mutex::new(()),
        }
    }

    /// Local-substitutable constructor for deterministic unit and integration tests.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn with_providers(
        os: Os,
        arch: &'static str,
        env_provider: EnvProvider,
        initial_terminal_path: Option<String>,
        path_refresher: PathRefresher,
        version_runner: VersionRunner,
        cache_dir: Option<PathBuf>,
    ) -> Self {
        let cache_path = cache_dir.map(|dir| dir.join(CACHE_FILE_NAME));
        let mut state = LocatorState {
            terminal_path: initial_terminal_path,
            ..LocatorState::default()
        };
        if let Some(path) = cache_path.as_deref() {
            load_cache_into(path, &mut state);
        }
        Self {
            os,
            arch,
            env_provider,
            initial_terminal_path: Arc::new(|| None),
            path_refresher,
            version_runner,
            sync_global_terminal_path: false,
            cache_path,
            state: Mutex::new(state),
            refresh_seq: AtomicU64::new(0),
            refreshing: Mutex::new(None),
            persist_lock: Mutex::new(()),
        }
    }

    fn current_terminal_path(&self) -> Option<String> {
        let stored = lock(&self.state).terminal_path.clone();
        if stored.is_some() {
            return stored;
        }
        // On Unix this lazily seeds from the login shell once per process.
        // On Windows `cached_terminal_path()` returns `None` until `refresh_path()` runs.
        let initial = (self.initial_terminal_path)();
        if let Some(ref value) = initial {
            let mut state = lock(&self.state);
            if state.terminal_path.is_none() {
                state.terminal_path = Some(value.clone());
            }
            return state.terminal_path.clone();
        }
        None
    }

    /// Finds the first executable matching `harness` using terminal `PATH`, launch
    /// `PATH`, and known install folders. Blocking (may walk `PATH` or seed Unix login shell).
    pub fn find_harness(&self, harness: HarnessBinary) -> Option<PathBuf> {
        let terminal_path = self.current_terminal_path();
        let env = (self.env_provider)();
        candidates_for(harness, self.os, terminal_path.as_deref(), &env)
            .into_iter()
            .find(|candidate| is_executable(candidate))
            .map(|candidate| std::path::absolute(&candidate).unwrap_or(candidate))
    }

    pub fn find_harness_by_key(&self, key: &str) -> Option<PathBuf> {
        self.find_harness(HarnessBinary::from_key(key)?)
    }

    pub async fn find_harness_async(self: &Arc<Self>, harness: HarnessBinary) -> Option<PathBuf> {
        let locator = Arc::clone(self);
        tokio::task::spawn_blocking(move || locator.find_harness(harness))
            .await
            .ok()
            .flatten()
    }

    pub async fn find_harness_by_key_async(self: &Arc<Self>, key: &str) -> Option<PathBuf> {
        let harness = HarnessBinary::from_key(key)?;
        self.find_harness_async(harness).await
    }

    /// Event-driven terminal `PATH` refresh. Keeps the previously cached `PATH` if the
    /// source fails and rejects out-of-order completions. Returns whether the cached
    /// `PATH` value changed.
    pub fn refresh_path(&self) -> bool {
        let seq = self.refresh_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(fresh) = (self.path_refresher)() else {
            return false;
        };
        // Hold `state` across both updates so `state.terminal_path` and global
        // `TERMINAL_PATH` never commit in opposite orders.
        let mut state = lock(&self.state);
        if seq < state.applied_refresh_seq {
            return false;
        }
        let changed = state.terminal_path.as_deref() != Some(fresh.as_str());
        state.applied_refresh_seq = seq;
        state.terminal_path = Some(fresh.clone());
        if self.sync_global_terminal_path {
            super::remember_terminal_path(&fresh);
        }
        changed
    }

    /// Coalesced, cancellation-safe async wrapper around [`Self::refresh_path`], running
    /// off async executor threads. Dropping a caller future leaves the in-flight refresh
    /// tracked until completion so overlapping refreshes cannot start.
    pub async fn refresh_path_async(self: &Arc<Self>) -> bool {
        let (mut waiter, owner) = {
            let mut refreshing = lock(&self.refreshing);
            if let Some(rx) = refreshing.as_ref() {
                (rx.clone(), None)
            } else {
                let (tx, rx) = watch::channel(None);
                *refreshing = Some(rx.clone());
                (rx, Some(tx))
            }
        };
        if let Some(tx) = owner {
            let locator = Arc::clone(self);
            tokio::spawn(async move {
                struct RefreshGuard<'a>(&'a Mutex<Option<watch::Receiver<Option<bool>>>>);
                impl Drop for RefreshGuard<'_> {
                    fn drop(&mut self) {
                        *lock(self.0) = None;
                    }
                }
                let _guard = RefreshGuard(&locator.refreshing);
                let worker = Arc::clone(&locator);
                let changed = tokio::task::spawn_blocking(move || worker.refresh_path())
                    .await
                    .unwrap_or(false);
                // Clear the in-flight slot before waking waiters so an immediate retry starts fresh.
                drop(_guard);
                let _ = tx.send(Some(changed));
            });
        }
        waiter
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|value| *value)
            .unwrap_or(false)
    }

    /// Computes the identity key of `executable`, including resolved shim/symlink targets.
    pub fn executable_key(&self, executable: &Path) -> Option<ExecutableKey> {
        let (primary, canonical) = file_stat_key_with_canonical(executable)?;
        let targets = resolve_targets(executable, canonical.as_deref(), self.os, self.arch);
        Some(ExecutableKey { primary, targets })
    }

    /// Hashes candidate presence and [`ExecutableKey`]s for cheap installation change detection.
    pub fn installation_fingerprint(&self, candidates: &[Option<PathBuf>]) -> u64 {
        let mut hasher = DefaultHasher::new();
        for candidate in candidates {
            candidate.hash(&mut hasher);
            if let Some(path) = candidate {
                self.executable_key(path).hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    /// Returns the trimmed `--version` output for `executable`, reusing a cached success
    /// whenever the [`ExecutableKey`] matches. Failures are never cached.
    pub async fn version(
        self: &Arc<Self>,
        executable: &Path,
        extra_env: &[(&str, &str)],
    ) -> Result<String, String> {
        let path = executable.to_path_buf();
        let locator = Arc::clone(self);
        let key = tokio::task::spawn_blocking(move || locator.executable_key(&path))
            .await
            .ok()
            .flatten();
        if let Some(ref key) = key
            && let Some(cached) = self.cached_version(key)
        {
            return Ok(cached);
        }
        let owned_env: Vec<(String, String)> = extra_env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let raw = (self.version_runner)(executable.to_path_buf(), owned_env).await?;
        let trimmed = raw.trim().to_owned();
        if let Some(key) = key {
            let after_path = executable.to_path_buf();
            let locator = Arc::clone(self);
            let after_key =
                tokio::task::spawn_blocking(move || locator.executable_key(&after_path))
                    .await
                    .ok()
                    .flatten();
            if after_key.as_ref() == Some(&key) {
                self.store_version(key, trimmed.clone());
                self.persist_async().await;
            }
        }
        Ok(trimmed)
    }

    fn cached_version(&self, key: &ExecutableKey) -> Option<String> {
        lock(&self.state)
            .versions
            .iter()
            .find(|entry| &entry.key == key)
            .map(|entry| entry.version.clone())
    }

    fn store_version(&self, key: ExecutableKey, version: String) {
        let mut state = lock(&self.state);
        state.versions.retain(|entry| entry.key != key);
        state.versions.push(CachedVersionEntry { key, version });
        if state.versions.len() > MAX_CACHED_VERSIONS {
            let excess = state.versions.len() - MAX_CACHED_VERSIONS;
            state.versions.drain(..excess);
        }
    }

    /// Reads the last-known non-sensitive picker metadata snapshot for `harness_id`.
    /// Entries loaded from disk are marked `stale: true` until confirmed live.
    pub fn picker_metadata(&self, harness_id: &str) -> Option<LoadedPickerMetadata> {
        lock(&self.state).picker_metadata.get(harness_id).cloned()
    }

    /// Stores a live non-sensitive picker metadata snapshot (`stale: false`) and writes it
    /// to `app_cache_dir()` when configured.
    pub async fn save_picker_metadata_async(
        self: &Arc<Self>,
        harness_id: &'static str,
        version: Option<String>,
        options: HarnessOptions,
    ) {
        let seq = {
            let state = lock(&self.state);
            state
                .picker_metadata_seq
                .get(harness_id)
                .copied()
                .unwrap_or(0)
                .wrapping_add(1)
        };
        self.save_picker_metadata_sequenced_async(harness_id, seq, version, options)
            .await;
    }

    /// Stores a live non-sensitive picker metadata snapshot only if `seq` is strictly
    /// newer than the last applied sequence for `harness_id`.
    pub async fn save_picker_metadata_sequenced_async(
        self: &Arc<Self>,
        harness_id: &'static str,
        seq: u64,
        version: Option<String>,
        options: HarnessOptions,
    ) {
        let snapshot =
            PickerMetadataSnapshot::from_options(harness_id, version.as_deref(), &options);
        {
            let mut state = lock(&self.state);
            if state
                .picker_metadata_seq
                .get(harness_id)
                .is_some_and(|&applied| seq <= applied)
            {
                return;
            }
            state.picker_metadata_seq.insert(harness_id.to_owned(), seq);
            state.picker_metadata.insert(
                harness_id.to_owned(),
                LoadedPickerMetadata {
                    snapshot,
                    stale: false,
                },
            );
        }
        self.persist_async().await;
    }

    /// Advances the applied sequence for `harness_id` and invalidates any cached metadata
    /// snapshot (`remove_from_disk` drops it from disk; otherwise it stays marked `stale`).
    pub async fn invalidate_picker_metadata_async(
        self: &Arc<Self>,
        harness_id: &'static str,
        seq: u64,
        remove_from_disk: bool,
    ) {
        let mut should_persist = false;
        {
            let mut state = lock(&self.state);
            if state
                .picker_metadata_seq
                .get(harness_id)
                .is_some_and(|&applied| seq <= applied)
            {
                return;
            }
            state.picker_metadata_seq.insert(harness_id.to_owned(), seq);
            if remove_from_disk {
                should_persist = state.picker_metadata.remove(harness_id).is_some();
            } else if let Some(entry) = state.picker_metadata.get_mut(harness_id) {
                entry.stale = true;
            }
        }
        if should_persist {
            self.persist_async().await;
        }
    }

    /// Synchronously fences out older in-flight metadata writes and marks any cached
    /// entry for `harness_id` stale.
    pub fn advance_picker_metadata_seq(&self, harness_id: &str, seq: u64) {
        let mut state = lock(&self.state);
        let applied = state
            .picker_metadata_seq
            .get(harness_id)
            .copied()
            .unwrap_or(0);
        if seq <= applied {
            return;
        }
        state.picker_metadata_seq.insert(harness_id.to_owned(), seq);
        if let Some(entry) = state.picker_metadata.get_mut(harness_id) {
            entry.stale = true;
        }
    }

    async fn persist_async(self: &Arc<Self>) {
        if self.cache_path.is_none() {
            return;
        }
        let locator = Arc::clone(self);
        let _ = tokio::task::spawn_blocking(move || locator.persist_sync()).await;
    }

    fn persist_sync(&self) {
        let Some(path) = self.cache_path.as_deref() else {
            return;
        };
        let _guard = lock(&self.persist_lock);
        let snapshot = {
            let state = lock(&self.state);
            let mut picker_metadata: Vec<PickerMetadataSnapshot> = state
                .picker_metadata
                .values()
                .map(|entry| entry.snapshot.clone())
                .collect();
            picker_metadata.sort_by(|a, b| a.harness_id.cmp(&b.harness_id));
            DiskCache {
                schema_version: CACHE_SCHEMA_VERSION,
                versions: state.versions.clone(),
                picker_metadata,
            }
        };
        let Ok(bytes) = serde_json::to_vec(&snapshot) else {
            return;
        };
        if let Err(error) = write_atomic(path, &bytes) {
            tracing::debug!(error = %error, "could not persist harness locator cache");
        }
    }
}

fn load_cache_into(path: &Path, state: &mut LocatorState) {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            tracing::debug!(error = %error, "could not read harness locator cache");
            return;
        }
    };
    let cache: DiskCache = match serde_json::from_slice::<DiskCache>(&bytes) {
        Ok(cache) if cache.schema_version == CACHE_SCHEMA_VERSION => cache,
        Ok(cache) => {
            tracing::debug!(
                schema_version = cache.schema_version,
                "ignoring harness locator cache with unexpected schema version"
            );
            return;
        }
        Err(error) => {
            tracing::debug!(error = %error, "ignoring corrupt harness locator cache");
            return;
        }
    };
    let mut versions = cache.versions;
    if versions.len() > MAX_CACHED_VERSIONS {
        let excess = versions.len() - MAX_CACHED_VERSIONS;
        versions.drain(..excess);
    }
    state.versions = versions;
    for snapshot in cache.picker_metadata {
        state.picker_metadata.insert(
            snapshot.harness_id.clone(),
            LoadedPickerMetadata {
                snapshot,
                stale: true,
            },
        );
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("cache path has no parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.persist(path).map(|_| ()).map_err(|error| error.error)
}

fn file_stat_key(path: &Path) -> Option<FileStatKey> {
    file_stat_key_with_canonical(path).map(|(key, _)| key)
}

fn file_stat_key_with_canonical(path: &Path) -> Option<(FileStatKey, Option<PathBuf>)> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let canonical = fs::canonicalize(path).ok();
    let resolved = canonical
        .as_ref()
        .cloned()
        .or_else(|| std::path::absolute(path).ok())
        .unwrap_or_else(|| path.to_path_buf());
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let (mtime_secs, mtime_nanos) = modified.map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        metadata.ino()
    };
    #[cfg(not(unix))]
    let ino = 0;
    Some((
        FileStatKey {
            real_path: resolved.to_string_lossy().into_owned(),
            size: metadata.len(),
            mtime_secs,
            mtime_nanos,
            ino,
        },
        canonical,
    ))
}

fn is_windows_script(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
}

fn resolve_targets(
    executable: &Path,
    canonical: Option<&Path>,
    os: Os,
    arch: &str,
) -> Vec<FileStatKey> {
    let mut targets = Vec::new();
    let codex_package = if is_windows_script(executable) || canonical.is_some_and(is_windows_script)
    {
        windows_npm_package(executable)
    } else {
        canonical
            .filter(|path| path.ends_with("node_modules/@openai/codex/bin/codex.js"))
            .and_then(|path| path.parent()?.parent())
            .map(Path::to_owned)
    };
    if let Some(package) = codex_package {
        for rel in ["package.json", "bin/codex.js"] {
            if let Some(stat) = file_stat_key(&package.join(rel)) {
                targets.push(stat);
            }
        }
        if let Some((platform, triple)) = platform_triple(os, arch) {
            let platform_package = format!("codex-{platform}");
            let native_rel = triple_path(os, triple);
            for candidate in [
                package
                    .join("node_modules/@openai")
                    .join(&platform_package)
                    .join(&native_rel),
                package.with_file_name(&platform_package).join(&native_rel),
                package.join(&native_rel),
            ] {
                if let Some(stat) = file_stat_key(&candidate) {
                    targets.push(stat);
                }
            }
        }
    } else if is_windows_script(executable) || canonical.is_some_and(is_windows_script) {
        targets.extend(generic_cmd_shim_targets(executable));
    }
    targets.sort();
    targets.dedup();
    targets
}

fn extract_cmd_tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        if ch.is_whitespace() || matches!(ch, '(' | ')' | ';') {
            continue;
        }
        // Windows cmd.exe quotes only with `"`; apostrophes occur in REM/echo prose and paths.
        if ch == '"' {
            let content_start = start + ch.len_utf8();
            let mut content_end = text.len();
            while let Some(&(idx, next)) = chars.peek() {
                if next == '"' || next == '\r' || next == '\n' {
                    content_end = idx;
                    if next == '"' {
                        let _ = chars.next();
                    }
                    break;
                }
                let _ = chars.next();
            }
            if content_start < content_end {
                tokens.push(&text[content_start..content_end]);
            }
        } else {
            let mut end = text.len();
            while let Some(&(idx, next)) = chars.peek() {
                if next.is_whitespace() || matches!(next, '"' | '(' | ')' | ';') {
                    end = idx;
                    break;
                }
                let _ = chars.next();
            }
            if start < end {
                tokens.push(&text[start..end]);
            }
        }
    }
    tokens
}

fn generic_cmd_shim_targets(launcher: &Path) -> Vec<FileStatKey> {
    let Some(parent) = launcher.parent() else {
        return Vec::new();
    };
    let Ok(meta) = fs::metadata(launcher) else {
        return Vec::new();
    };
    if meta.len() > MAX_SHIM_BYTES {
        return Vec::new();
    }
    let Ok(text) = fs::read_to_string(launcher) else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    for raw in extract_cmd_tokens(&text) {
        let token = raw.trim_matches(|ch: char| matches!(ch, '"' | '\'' | '(' | ')' | ';'));
        let lower = token.to_ascii_lowercase();
        let Some(rest) = lower
            .strip_prefix("%~dp0\\")
            .or_else(|| lower.strip_prefix("%~dp0/"))
            .or_else(|| lower.strip_prefix("%dp0%\\"))
            .or_else(|| lower.strip_prefix("%dp0%/"))
            .or_else(|| lower.strip_prefix("%~dp0"))
        else {
            continue;
        };
        let prefix_len = token.len() - rest.len();
        let relative = &token[prefix_len..];
        let ext_ok = [".js", ".mjs", ".cjs", ".exe"]
            .iter()
            .any(|ext| rest.ends_with(ext));
        if !ext_ok {
            continue;
        }
        let mut target = parent.to_path_buf();
        for segment in relative.split(['\\', '/']) {
            if !segment.is_empty() && segment != "." {
                target.push(segment);
            }
        }
        if let Some(stat) = file_stat_key(&target) {
            keys.push(stat);
            // Include the nearest package.json within 2 parent directories of the target.
            let mut dir = target.parent();
            for _ in 0..2 {
                let Some(current) = dir else {
                    break;
                };
                if let Some(pkg) = file_stat_key(&current.join("package.json")) {
                    keys.push(pkg);
                    break;
                }
                dir = current.parent();
            }
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::ffi::OsString;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn fake_locator(
        os: Os,
        arch: &'static str,
        env: LaunchEnvironment,
        initial_terminal_path: Option<String>,
        refresher: PathRefresher,
        version_runner: VersionRunner,
        cache_dir: Option<PathBuf>,
    ) -> Arc<Locator> {
        Arc::new(Locator::with_providers(
            os,
            arch,
            Arc::new(move || env.clone()),
            initial_terminal_path,
            refresher,
            version_runner,
            cache_dir,
        ))
    }

    fn counting_runner(
        reply: impl Fn(&Path, &[(String, String)]) -> Result<String, String> + Send + Sync + 'static,
    ) -> (VersionRunner, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let reply = Arc::new(reply);
        let runner: VersionRunner = Arc::new(move |path, env| {
            count.fetch_add(1, Ordering::SeqCst);
            let reply = Arc::clone(&reply);
            Box::pin(async move { reply(&path, &env) })
        });
        (runner, calls)
    }

    fn write_file(path: &Path, content: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn windows_resolves_exe_cmd_bat_priority_and_excludes_claude_shims() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        write_file(&bin.join("codex.bat"), b"@echo off\r\n");
        write_file(&bin.join("agy.bat"), b"@echo off\r\n");
        write_file(&bin.join("claude.cmd"), b"@echo off\r\n");
        write_file(&bin.join("claude.bat"), b"@echo off\r\n");

        let env = LaunchEnvironment {
            path: Some(OsString::from(&bin)),
            ..LaunchEnvironment::default()
        };
        let (runner, _) = counting_runner(|_, _| Ok("1.0.0".into()));
        let locator = fake_locator(
            Os::Windows,
            "x86_64",
            env,
            None,
            Arc::new(|| None),
            runner,
            None,
        );

        assert_eq!(
            locator.find_harness(HarnessBinary::Codex),
            Some(bin.join("codex.bat"))
        );
        assert_eq!(
            locator.find_harness(HarnessBinary::Antigravity),
            Some(bin.join("agy.bat"))
        );
        assert_eq!(locator.find_harness(HarnessBinary::ClaudeCode), None);

        write_file(&bin.join("codex.cmd"), b"@echo off\r\n");
        write_file(&bin.join("agy.cmd"), b"@echo off\r\n");
        assert_eq!(
            locator.find_harness(HarnessBinary::Codex),
            Some(bin.join("codex.cmd"))
        );
        assert_eq!(
            locator.find_harness(HarnessBinary::Antigravity),
            Some(bin.join("agy.cmd"))
        );

        write_file(&bin.join("codex.exe"), b"MZ");
        write_file(&bin.join("agy.exe"), b"MZ");
        write_file(&bin.join("claude.exe"), b"MZ");
        assert_eq!(
            locator.find_harness(HarnessBinary::Codex),
            Some(bin.join("codex.exe"))
        );
        assert_eq!(
            locator.find_harness(HarnessBinary::Antigravity),
            Some(bin.join("agy.exe"))
        );
        assert_eq!(
            locator.find_harness(HarnessBinary::ClaudeCode),
            Some(bin.join("claude.exe"))
        );
    }

    #[tokio::test]
    async fn windows_npm_codex_shim_upgrade_changes_fingerprint_and_busts_version_cache() {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("node_modules/@openai/codex");
        let pkg_json = package.join("package.json");
        let script = package.join("bin/codex.js");
        let native = package
            .join("node_modules/@openai/codex-win32-x64")
            .join("vendor/x86_64-pc-windows-msvc/bin/codex.exe");
        write_file(&pkg_json, br#"{"version":"0.177.0"}"#);
        write_file(&script, b"// codex v1");
        write_file(&native, b"MZ-v1");
        let launcher = root.path().join("codex.cmd");
        write_file(
            &launcher,
            br#"node "%dp0%\node_modules\@openai\codex\bin\codex.js" %*"#,
        );

        let (runner, calls) = counting_runner(|_, _| Ok("codex-cli 0.177.0".into()));
        let locator = fake_locator(
            Os::Windows,
            "x86_64",
            LaunchEnvironment::default(),
            None,
            Arc::new(|| None),
            runner,
            None,
        );

        let key_before = locator.executable_key(&launcher).unwrap();
        let fp_before = locator.installation_fingerprint(&[Some(launcher.clone())]);
        assert_eq!(
            locator.version(&launcher, &[]).await.unwrap(),
            "codex-cli 0.177.0"
        );
        assert_eq!(
            locator.version(&launcher, &[]).await.unwrap(),
            "codex-cli 0.177.0"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Leave codex.cmd untouched and upgrade only package.json + native binary.
        write_file(&pkg_json, br#"{"version":"0.177.4-upgrade"}"#);
        write_file(&native, b"MZ-v2-upgraded-binary");

        let key_after = locator.executable_key(&launcher).unwrap();
        let fp_after = locator.installation_fingerprint(&[Some(launcher.clone())]);
        assert_ne!(key_before, key_after);
        assert_ne!(fp_before, fp_after);
        assert_eq!(
            locator.version(&launcher, &[]).await.unwrap(),
            "codex-cli 0.177.0"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn generic_cmd_shim_tracks_target_and_package_json_changes() {
        let root = tempfile::tempdir().unwrap();
        let pkg_dir = root.path().join("node_modules/@example/agy");
        let pkg_json = pkg_dir.join("package.json");
        let entry = pkg_dir.join("bin/agy.js");
        write_file(&pkg_json, br#"{"version":"1.5.20"}"#);
        write_file(&entry, b"// v1");
        let launcher = root.path().join("agy.cmd");
        write_file(
            &launcher,
            br#"@node "%~dp0\node_modules\@example\agy\bin\agy.js" %*"#,
        );

        let (runner, calls) = counting_runner(|_, _| Ok("agy 1.5.20".into()));
        let locator = fake_locator(
            Os::Windows,
            "x86_64",
            LaunchEnvironment::default(),
            None,
            Arc::new(|| None),
            runner,
            None,
        );
        let before = locator.executable_key(&launcher).unwrap();
        assert!(!before.targets.is_empty());
        assert_eq!(locator.version(&launcher, &[]).await.unwrap(), "agy 1.5.20");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        write_file(&pkg_json, br#"{"version":"1.6.3-updated"}"#);
        let after = locator.executable_key(&launcher).unwrap();
        assert_ne!(before, after);
        assert_eq!(locator.version(&launcher, &[]).await.unwrap(), "agy 1.5.20");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[cfg(unix)]
    #[test]
    fn unix_skips_non_executable_files_and_prefers_terminal_path_for_all_harnesses() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let shell_bin = root.path().join("shell-bin");
        let launch_bin = root.path().join("launch-bin");
        fs::create_dir_all(&shell_bin).unwrap();
        fs::create_dir_all(&launch_bin).unwrap();

        for name in ["codex", "claude", "agy"] {
            let blocked = shell_bin.join(name);
            fs::write(&blocked, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&blocked, fs::Permissions::from_mode(0o644)).unwrap();
            write_file(&launch_bin.join(name), b"#!/bin/sh\n");
        }

        let env = LaunchEnvironment {
            path: Some(OsString::from(&launch_bin)),
            ..LaunchEnvironment::default()
        };
        let (runner, _) = counting_runner(|_, _| Ok("1.0.0".into()));
        let locator = fake_locator(
            Os::Linux,
            "x86_64",
            env,
            Some(shell_bin.to_string_lossy().into_owned()),
            Arc::new(|| None),
            runner,
            None,
        );

        for (harness, name) in [
            (HarnessBinary::Codex, "codex"),
            (HarnessBinary::ClaudeCode, "claude"),
            (HarnessBinary::Antigravity, "agy"),
        ] {
            assert_eq!(locator.find_harness(harness), Some(launch_bin.join(name)));
            fs::set_permissions(shell_bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(locator.find_harness(harness), Some(shell_bin.join(name)));
        }
    }

    #[tokio::test]
    async fn refresh_path_preserves_previous_value_on_failure_and_coalesces_changes() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        let second = root.path().join("second");
        write_file(&first.join("agy.exe"), b"MZ");
        write_file(&second.join("codex.exe"), b"MZ");

        let refreshed = Arc::new(Mutex::new(vec![
            None,
            Some(second.to_string_lossy().into_owned()),
        ]));
        let queue = Arc::clone(&refreshed);
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let refresher: PathRefresher = Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            queue.lock().unwrap().remove(0)
        });
        let (runner, _) = counting_runner(|_, _| Ok("1.0.0".into()));
        let locator = fake_locator(
            Os::Windows,
            "x86_64",
            LaunchEnvironment::default(),
            Some(first.to_string_lossy().into_owned()),
            refresher,
            runner,
            None,
        );

        assert!(!locator.refresh_path_async().await);
        assert_eq!(
            locator.find_harness(HarnessBinary::Antigravity),
            Some(first.join("agy.exe"))
        );
        assert_eq!(locator.find_harness(HarnessBinary::Codex), None);

        assert!(locator.refresh_path_async().await);
        assert_eq!(
            locator.find_harness(HarnessBinary::Codex),
            Some(second.join("codex.exe"))
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn disk_cache_persists_only_non_sensitive_metadata_and_successful_versions() {
        let root = tempfile::tempdir().unwrap();
        let cache_dir = root.path().join("cache");
        let binary = root.path().join("codex.exe");
        write_file(&binary, b"binary-v1");

        let (runner_one, calls_one) = counting_runner(|_, _| Ok("codex-cli 0.177.4\n".into()));
        let first = fake_locator(
            Os::Windows,
            "x86_64",
            LaunchEnvironment::default(),
            None,
            Arc::new(|| None),
            runner_one,
            Some(cache_dir.clone()),
        );
        assert_eq!(
            first.version(&binary, &[]).await.unwrap(),
            "codex-cli 0.177.4"
        );
        assert_eq!(calls_one.load(Ordering::SeqCst), 1);

        let options = HarnessOptions {
            models: vec![ModelChoice {
                model: SettingOption {
                    id: "default".into(),
                    label: "Default".into(),
                    description: Some("Recommended".into()),
                    is_default: true,
                    resolved: Some("codex-5".into()),
                    permission: None,
                    allowed: true,
                },
                efforts: vec![SettingOption {
                    id: "high".into(),
                    label: "High".into(),
                    description: None,
                    is_default: true,
                    resolved: None,
                    permission: None,
                    allowed: true,
                }],
                runs_as: Some("Codex 5".into()),
            }],
            model_list_error: Some("should-not-persist".into()),
            permission: Some(Setting {
                current: Some("own".into()),
                options: vec![SettingOption {
                    id: "own".into(),
                    label: "Own".into(),
                    description: None,
                    is_default: true,
                    resolved: None,
                    permission: Some(PermissionKind::Ask),
                    allowed: true,
                }],
                unchangeable: Some("should-not-persist".into()),
                applies_from: AppliesFrom::NextTurn,
                answered_by: None,
            }),
        };
        first
            .save_picker_metadata_async("codex", Some("0.177.4".into()), options.clone())
            .await;
        assert!(!first.picker_metadata("codex").unwrap().stale);

        // Failed version probes must never be cached or overwrite disk entries.
        let failing_bin = root.path().join("broken.exe");
        write_file(&failing_bin, b"broken");
        let (fail_runner, fail_calls) = counting_runner(|_, _| Err("boom".into()));
        let failing = fake_locator(
            Os::Windows,
            "x86_64",
            LaunchEnvironment::default(),
            None,
            Arc::new(|| None),
            fail_runner,
            Some(cache_dir.clone()),
        );
        assert!(failing.version(&failing_bin, &[]).await.is_err());
        assert!(failing.version(&failing_bin, &[]).await.is_err());
        assert_eq!(fail_calls.load(Ordering::SeqCst), 2);

        // A second Locator instance hits disk cache for version and marks metadata stale.
        let (runner_two, calls_two) = counting_runner(|_, _| Ok("codex-cli 9.9.9".into()));
        let second = fake_locator(
            Os::Windows,
            "x86_64",
            LaunchEnvironment::default(),
            None,
            Arc::new(|| None),
            runner_two,
            Some(cache_dir.clone()),
        );
        assert_eq!(
            second.version(&binary, &[]).await.unwrap(),
            "codex-cli 0.177.4"
        );
        assert_eq!(calls_two.load(Ordering::SeqCst), 0);

        let loaded = second.picker_metadata("codex").unwrap();
        assert!(loaded.stale);
        assert_eq!(loaded.snapshot.version.as_deref(), Some("0.177.4"));
        assert_eq!(loaded.snapshot.models.len(), 1);
        assert_eq!(loaded.snapshot.to_options().model_list_error, None);
        assert_eq!(
            loaded
                .snapshot
                .to_options()
                .permission
                .unwrap()
                .unchangeable,
            None
        );

        // Modifying the binary invalidates the persisted version entry.
        write_file(&binary, b"binary-v2-longer-content");
        assert_eq!(
            second.version(&binary, &[]).await.unwrap(),
            "codex-cli 9.9.9"
        );
        assert_eq!(calls_two.load(Ordering::SeqCst), 1);

        // ADR 0017 negative check: verify zero sensitive keys or error strings touch disk.
        let raw = fs::read_to_string(cache_dir.join(CACHE_FILE_NAME)).unwrap();
        // The known executable path can itself contain these words (e.g. C:\Windows\Temp).
        let executable = serde_json::to_string(&binary.canonicalize().unwrap()).unwrap();
        let lower = raw.replace(&executable, "\"\"").to_ascii_lowercase();
        for forbidden in [
            "token",
            "email",
            "account",
            "plan",
            "usage",
            "windows",
            "used_percent",
            "identity",
            "credential",
            "authorization",
            "model_list_error",
            "unchangeable",
            "should-not-persist",
        ] {
            assert!(
                !lower.contains(forbidden),
                "cache file must not contain {forbidden:?}: {raw}"
            );
        }
        // Re-saving live metadata clears the stale flag.
        second
            .save_picker_metadata_async("codex", Some("0.177.4".into()), options)
            .await;
        assert!(!second.picker_metadata("codex").unwrap().stale);
    }

    #[tokio::test]
    async fn sequenced_picker_metadata_drops_stale_writes_and_honors_invalidations() {
        let root = tempfile::tempdir().unwrap();
        let cache_dir = root.path().join("cache");
        let locator = Arc::new(Locator::with_cache_dir(Some(cache_dir.clone())));
        let make_opts = |id: &str| HarnessOptions {
            models: vec![ModelChoice {
                model: SettingOption {
                    id: id.into(),
                    label: id.into(),
                    description: None,
                    is_default: true,
                    resolved: None,
                    permission: None,
                    allowed: true,
                },
                efforts: Vec::new(),
                runs_as: None,
            }],
            model_list_error: None,
            permission: None,
        };

        // Newer seq=2 wins over delayed seq=1 in both memory and persisted disk cache.
        locator
            .save_picker_metadata_sequenced_async(
                "codex",
                2,
                Some("2.0.0".into()),
                make_opts("v2-model"),
            )
            .await;
        locator
            .save_picker_metadata_sequenced_async(
                "codex",
                1,
                Some("1.0.0".into()),
                make_opts("v1-model"),
            )
            .await;
        let current = locator.picker_metadata("codex").unwrap();
        assert_eq!(current.snapshot.version.as_deref(), Some("2.0.0"));
        assert_eq!(current.snapshot.models[0].id, "v2-model");
        let reloaded = Locator::with_cache_dir(Some(cache_dir.clone()));
        assert_eq!(
            reloaded.picker_metadata("codex").unwrap().snapshot.models[0].id,
            "v2-model"
        );

        // Sync advance marks stale and blocks seq=2/3 writes below seq=4.
        locator.advance_picker_metadata_seq("codex", 4);
        assert!(locator.picker_metadata("codex").unwrap().stale);
        locator
            .save_picker_metadata_sequenced_async(
                "codex",
                3,
                Some("3.0.0".into()),
                make_opts("v3-model"),
            )
            .await;
        assert_eq!(
            locator.picker_metadata("codex").unwrap().snapshot.models[0].id,
            "v2-model"
        );

        // Invalidation with remove_from_disk=true deletes memory + disk and rejects older seq=4.
        locator
            .invalidate_picker_metadata_async("codex", 5, true)
            .await;
        assert!(locator.picker_metadata("codex").is_none());
        locator
            .save_picker_metadata_sequenced_async(
                "codex",
                4,
                Some("4.0.0".into()),
                make_opts("v4-model"),
            )
            .await;
        assert!(locator.picker_metadata("codex").is_none());
        let after_uninstall = Locator::with_cache_dir(Some(cache_dir));
        assert!(after_uninstall.picker_metadata("codex").is_none());
    }

    #[tokio::test]
    async fn refresh_path_async_owner_cancellation_keeps_coalescing() {
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
        let entered = Arc::new(Mutex::new(Some(entered_tx)));
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let release = Arc::new(Mutex::new(release_rx));
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let refresher: PathRefresher = Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
            if let Some(tx) = entered.lock().unwrap().take() {
                let _ = tx.send(());
            }
            let _ = release.lock().unwrap().recv();
            Some("/refreshed/bin".to_owned())
        });
        let (runner, _) = counting_runner(|_, _| Ok("1.0.0".into()));
        let locator = fake_locator(
            Os::Linux,
            "x86_64",
            LaunchEnvironment::default(),
            None,
            refresher,
            runner,
            None,
        );

        let owner = tokio::spawn({
            let locator = Arc::clone(&locator);
            async move { locator.refresh_path_async().await }
        });
        entered_rx.await.unwrap();
        let waiter = tokio::spawn({
            let locator = Arc::clone(&locator);
            async move { locator.refresh_path_async().await }
        });
        tokio::task::yield_now().await;
        owner.abort();
        let _ = owner.await;
        // Starting another caller while the original blocking refresh is still active
        // must coalesce onto it rather than spawn a second subprocess.
        let late = tokio::spawn({
            let locator = Arc::clone(&locator);
            async move { locator.refresh_path_async().await }
        });
        tokio::task::yield_now().await;
        release_tx.send(()).unwrap();
        assert!(waiter.await.unwrap());
        assert!(late.await.unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn generic_cmd_shim_tracks_quoted_spaces_and_dp0_without_backslash() {
        let root = tempfile::tempdir().unwrap();
        let spaced = root.path().join("My App/bin/agy.js");
        let pkg = root.path().join("My App/package.json");
        write_file(&spaced, b"// v1");
        write_file(&pkg, br#"{"version":"1.0.0"}"#);
        let launcher_space = root.path().join("agy-space.cmd");
        write_file(&launcher_space, br#"@node "%~dp0\My App\bin\agy.js" %*"#);

        let no_slash_entry = root.path().join("node_modules/@example/agy/bin/agy.js");
        let no_slash_pkg = root.path().join("node_modules/@example/agy/package.json");
        write_file(&no_slash_entry, b"// v1");
        write_file(&no_slash_pkg, br#"{"version":"2.0.0"}"#);
        let launcher_no_slash = root.path().join("agy-noslash.cmd");
        write_file(
            &launcher_no_slash,
            br#"@node "%~dp0node_modules\@example\agy\bin\agy.js" %*"#,
        );

        let launcher_paren_prose = root.path().join("agy-prose.cmd");
        write_file(
            &launcher_paren_prose,
            b"REM don't swallow the next line\r\nif exist (%~dp0\\node_modules\\@example\\agy\\bin\\agy.js) echo ok\r\n",
        );

        let (runner, _) = counting_runner(|_, _| Ok("1.0.0".into()));
        let locator = fake_locator(
            Os::Windows,
            "x86_64",
            LaunchEnvironment::default(),
            None,
            Arc::new(|| None),
            runner,
            None,
        );
        let paren_key = locator.executable_key(&launcher_paren_prose).unwrap();
        assert!(
            paren_key
                .targets
                .iter()
                .any(|t| t.real_path.contains("agy.js"))
        );
        assert!(
            paren_key
                .targets
                .iter()
                .any(|t| t.real_path.contains("package.json"))
        );
        let space_key = locator.executable_key(&launcher_space).unwrap();
        assert!(
            space_key
                .targets
                .iter()
                .any(|t| t.real_path.contains("agy.js"))
        );
        assert!(
            space_key
                .targets
                .iter()
                .any(|t| t.real_path.contains("package.json"))
        );

        let no_slash_key = locator.executable_key(&launcher_no_slash).unwrap();
        assert!(
            no_slash_key
                .targets
                .iter()
                .any(|t| t.real_path.contains("agy.js"))
        );
        assert!(
            no_slash_key
                .targets
                .iter()
                .any(|t| t.real_path.contains("package.json"))
        );
    }
}
