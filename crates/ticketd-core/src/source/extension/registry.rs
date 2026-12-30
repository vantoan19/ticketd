use crate::keys::Redactions;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs::{self, File},
    io,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::process::Command;

use super::{
    Capability, Definition, ExtensionSource, Host, SourceError, host::validate_handshake,
    process::ShutdownError, wire::Description,
};
pub(crate) use crate::plugins::store::valid_id;
use crate::plugins::store::{
    PackageCopy, RECORD_LIMIT, Store, package_destination, remove_package,
};
pub(super) use crate::plugins::store::{folder_digest, read_limited};
use crate::source::{
    CONTRACT_VERSION, ConfigValues, ConformanceOptions, ConformanceReport, Engine,
    ExtensionLifecycleFailure, conformance, plugin_tickets::PluginSource,
};

pub(super) const MANIFEST: &str = "ticketd-source.json";
pub(super) const MANIFEST_LIMIT: u64 = 16 * 1024;
const METADATA_CACHE_TTL: Duration = Duration::from_secs(5);

/// The same approval survives metadata reloads. New installed copies have unique
/// package paths, and links have a generation, including when relinking the same folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Approval {
    store: Store,
    pub(super) launch: Arc<Launch>,
}

#[derive(PartialEq, Eq)]
pub(super) enum ApprovalStatus {
    Current,
    Retired,
}

impl Approval {
    // Record readers can observe an atomic cutover without waiting on a writer.
    pub(super) fn status(&self) -> Result<ApprovalStatus, SourceError> {
        match read_record(&self.store, &self.launch.manifest.id) {
            Ok(record) if record.launch == *self.launch => Ok(ApprovalStatus::Current),
            Ok(_) | Err(SourceError::UnknownProvider(_)) => Ok(ApprovalStatus::Retired),
            Err(error) => Err(error),
        }
    }

    pub(super) fn lock_current(&self) -> Result<Option<File>, SourceError> {
        let lock = approval_lock(&self.store, false)?;
        Ok((self.status()? == ApprovalStatus::Current).then_some(lock))
    }

    pub(super) fn shutdown_error(&self, error: Arc<ShutdownError>) -> SourceError {
        SourceError::shutdown_unconfirmed(
            ExtensionLifecycleFailure::ShutdownUnconfirmed,
            format_args!(
                "source extension '{}' was removed or replaced, but ticketd could not confirm its old program stopped",
                self.launch.manifest.id
            ),
            error,
        )
    }

    pub(super) fn shutdown_notice(&self, error: Arc<ShutdownError>) -> SourceError {
        SourceError::shutdown_unconfirmed(
            ExtensionLifecycleFailure::ShutdownUnconfirmed,
            format_args!(
                "ticketd could not confirm that a program for source extension '{}' stopped",
                self.launch.manifest.id
            ),
            error,
        )
    }

    pub(super) fn retired_error(&self) -> SourceError {
        retired_approval_error(&self.launch.manifest.id)
    }
}

pub(in crate::source) struct RegistryApprovals {
    store: Store,
    host: Arc<Host>,
    entries: BTreeMap<String, Approval>,
    plugins: BTreeMap<String, PluginSource>,
}

pub(in crate::source) enum ApprovalRejection<'a> {
    Retired(SourceError),
    Unreadable(SourceError),
    LockFailed(&'a SourceError),
}

impl ApprovalRejection<'_> {
    pub(in crate::source) fn error(&self) -> &SourceError {
        match self {
            Self::Retired(error) | Self::Unreadable(error) => error,
            Self::LockFailed(error) => error,
        }
    }
}

/// Keep this alive through a local commit. Acquire before starting the SQLite
/// write, and never call an adapter while this guard is held.
pub(in crate::source) struct ExtensionApprovals<'a> {
    approvals: Option<&'a RegistryApprovals>,
    extensions: Result<Option<File>, SourceError>,
    plugins: Result<Option<File>, SourceError>,
}

impl<'a> ExtensionApprovals<'a> {
    pub(in crate::source) fn lock<'p>(
        approvals: Option<&'a RegistryApprovals>,
        providers: impl IntoIterator<Item = &'p str>,
    ) -> Self {
        let mut extensions = false;
        let mut plugins = false;
        if let Some(registry) = approvals {
            for provider in providers {
                extensions |= registry.entries.contains_key(provider);
                plugins |= registry.plugins.contains_key(provider);
            }
        }
        let approvals = approvals.filter(|_| extensions || plugins);
        Self {
            approvals,
            extensions: approvals
                .filter(|_| extensions)
                .map(|registry| approval_lock(&registry.store, false))
                .transpose(),
            plugins: approvals
                .filter(|_| plugins)
                .map(|registry| approval_lock(&registry.store.plugin_store(), false))
                .transpose(),
        }
    }

    pub(in crate::source) fn require(
        self,
        provider: &str,
        source_id: Option<&str>,
    ) -> Result<Self, SourceError> {
        let Self {
            approvals,
            extensions,
            plugins,
        } = self;
        let guard = if approvals.is_some_and(|registry| registry.plugins.contains_key(provider)) {
            Self {
                approvals,
                extensions,
                plugins: Ok(plugins?),
            }
        } else if approvals.is_some_and(|registry| registry.entries.contains_key(provider)) {
            Self {
                approvals,
                extensions: Ok(extensions?),
                plugins,
            }
        } else {
            return Ok(Self {
                approvals,
                extensions,
                plugins,
            });
        };
        guard
            .check_current(provider, source_id)
            .map_err(|(_, error)| error)?;
        Ok(guard)
    }

    pub(in crate::source) fn accept(
        &self,
        provider: &str,
        source_id: Option<&str>,
    ) -> Result<(), ApprovalRejection<'_>> {
        if let Some(registry) = self.approvals {
            if registry.plugins.contains_key(provider) {
                self.plugins
                    .as_ref()
                    .map_err(ApprovalRejection::LockFailed)?;
            } else if registry.entries.contains_key(provider) {
                self.extensions
                    .as_ref()
                    .map_err(ApprovalRejection::LockFailed)?;
            }
        }
        self.check_current(provider, source_id)
            .map_err(|(retired, error)| {
                if retired {
                    ApprovalRejection::Retired(error)
                } else {
                    ApprovalRejection::Unreadable(error)
                }
            })
    }

    fn check_current(
        &self,
        provider: &str,
        source_id: Option<&str>,
    ) -> Result<(), (bool, SourceError)> {
        let Some(registry) = self.approvals else {
            return Ok(());
        };
        if let Some(plugin) = registry.plugins.get(provider) {
            let plugins = crate::plugins::PluginRegistry::new(registry.store.clone());
            let current = plugins
                .current_program_while_locked(&plugin.plugin, &plugin.revision, plugin.generation)
                .map_err(|error| {
                    let reason = if error.kind() == io::ErrorKind::InvalidData {
                        "the approval record is invalid".to_owned()
                    } else {
                        error.to_string()
                    };
                    (
                        false,
                        SourceError::Protocol(format!(
                            "could not read the plugin approval for '{provider}': {reason}"
                        )),
                    )
                })?;
            return if current {
                Ok(())
            } else {
                Err((true, retired_approval_error(provider)))
            };
        }
        let Some(approval) = registry.entries.get(provider) else {
            return Ok(());
        };
        match approval.status().map_err(|error| (false, error))? {
            ApprovalStatus::Current => Ok(()),
            ApprovalStatus::Retired => Err((
                true,
                registry
                    .host
                    .recorded_shutdown_error(approval, source_id)
                    .unwrap_or_else(|| approval.retired_error()),
            )),
        }
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// A device-local extension registration. Connections keep their own settings.
#[derive(Deserialize, Serialize, Clone)]
pub struct RegisteredExtension {
    pub id: String,
    pub version: String,
    pub path: PathBuf,
    pub development: bool,
    pub hosts: Vec<String>,
    /// The program and arguments as the manifest names them, such as `node dist/index.js`.
    pub command: String,
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    /// The folder an installed extension was added from, when it is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<PathBuf>,
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
/// An installed extension and whether it still matches what was approved.
#[derive(Serialize, Clone)]
pub struct ExtensionState {
    #[serde(flatten)]
    pub extension: RegisteredExtension,
    /// The exact approval this state describes, for actions confirmed against it.
    pub approval_revision: String,
    /// Its files changed or are missing, so it stays stopped until it is added again.
    pub stopped: bool,
    /// Installed with the app itself rather than added by a person.
    pub bundled: bool,
}

/// The program and arguments given to the OS after consent.
#[derive(Serialize, Clone)]
pub struct ExtensionConsent {
    pub extension: RegisteredExtension,
    pub executable: PathBuf,
    pub args: Vec<String>,
}

/// Snapshot offered for approval. It cannot be modified through the original folder.
pub struct PreparedExtension {
    consent: ExtensionConsent,
    launch: Launch,
    copy: PackageCopy,
}

impl PreparedExtension {
    pub fn consent(&self) -> &ExtensionConsent {
        &self.consent
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub id: String,
    pub version: String,
    executable: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: Vec<String>,
    #[serde(default)]
    hosts: Vec<String>,
}

impl Manifest {
    fn validate(&self) -> Result<(), SourceError> {
        if !valid_id(&self.id) || RESERVED_IDS.contains(&self.id.as_str()) {
            return Err(SourceError::Protocol(
                "the manifest needs a unique lower-case provider ID made of letters, digits and hyphens".into()
            ));
        }
        if self.version.trim().is_empty()
            || self.version.len() > 100
            || self.version.chars().any(char::is_control)
        {
            return Err(SourceError::Protocol("the manifest needs a version".into()));
        }
        if self.executable.as_os_str().is_empty()
            || self
                .executable
                .components()
                .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
            || !self
                .executable
                .components()
                .any(|part| matches!(part, Component::Normal(_)))
        {
            return Err(SourceError::Protocol(
                "the manifest executable must be a PATH command or a path inside its folder".into(),
            ));
        }
        if self.env.iter().any(|name| {
            name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        }) {
            return Err(SourceError::Protocol(
                "the manifest contains an invalid environment variable name".into(),
            ));
        }
        if self.hosts.iter().any(|host| {
            host.is_empty()
                || host.chars().any(char::is_whitespace)
                || url::Host::parse(host).is_err()
        }) {
            return Err(SourceError::Protocol(
                "the manifest hosts must be host names or IP addresses".into(),
            ));
        }
        if self.args.iter().any(|arg| arg.contains('\0')) {
            return Err(SourceError::Protocol(
                "the manifest arguments cannot contain a NUL byte".into(),
            ));
        }
        Ok(())
    }

    /// The program and its arguments in one line, quoting any that hold a space.
    fn command_line(&self) -> String {
        std::iter::once(self.executable.display().to_string())
            .chain(self.args.iter().map(|arg| {
                if arg.is_empty() || arg.contains(char::is_whitespace) {
                    format!("{arg:?}")
                } else {
                    arg.clone()
                }
            }))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(super) fn read(folder: &Path) -> Result<Self, SourceError> {
        Self::read_package(folder, false)
    }

    fn read_package(folder: &Path, bundled: bool) -> Result<Self, SourceError> {
        let bytes = read_limited(&folder.join(MANIFEST), MANIFEST_LIMIT).map_err(|error| {
            SourceError::Protocol(format!("could not read {MANIFEST}: {error}"))
        })?;
        let manifest: Self = serde_json::from_slice(&bytes)
            .map_err(|error| SourceError::Protocol(format!("invalid {MANIFEST}: {error}")))?;
        manifest.validate()?;
        // Reserve IDs when registering a folder, not in validate(): older
        // registrations still need to load, even after a name becomes reserved.
        if Engine::builtin().descriptor(&manifest.id).is_ok()
            || (!bundled
                && crate::connector_setup::PluginConnectorId::from_hosted_name(&manifest.id)
                    .is_some())
        {
            return Err(SourceError::Protocol(format!(
                "the extension ID '{}' is reserved for a built-in service. Choose a different ID",
                manifest.id
            )));
        }
        Ok(manifest)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub(super) struct Launch {
    pub manifest: Manifest,
    folder: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    development_generation: Option<uuid::Uuid>,
    /// New links retain the runtime reviewed in the window. Older links
    /// continue resolving the manifest command as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linked_executable: Option<PathBuf>,
    #[serde(default)]
    mode: LaunchMode,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
enum LaunchMode {
    #[default]
    Development,
    Installed {
        hash: String,
        executable: PathBuf,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bundled: bool,
        /// The folder the person added it from, shown on its page.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<PathBuf>,
    },
}

impl Launch {
    pub(super) fn load(path: &Path) -> Result<Self, SourceError> {
        let folder = path.canonicalize().map_err(storage_error)?;
        Ok(Self {
            manifest: Manifest::read(&folder)?,
            folder,
            development_generation: Some(uuid::Uuid::new_v4()),
            linked_executable: None,
            mode: LaunchMode::Development,
        })
    }

    fn approval_revision(&self) -> Result<String, SourceError> {
        let launch = serde_json::to_vec(self).map_err(|error| {
            SourceError::Protocol(format!(
                "could not identify the source extension approval: {error}"
            ))
        })?;
        Ok(format!("{:x}", Sha256::digest(launch)))
    }

    fn is_bundled(&self) -> bool {
        matches!(self.mode, LaunchMode::Installed { bundled: true, .. })
    }

    fn state(&self) -> Result<ExtensionState, SourceError> {
        Ok(ExtensionState {
            stopped: !self.is_bundled() && self.verify_trust().is_err(),
            bundled: self.is_bundled(),
            approval_revision: self.approval_revision()?,
            extension: self.registration(),
        })
    }

    pub(super) fn prepare_link(path: &Path) -> Result<(Self, ExtensionConsent), SourceError> {
        let mut launch = Self::load(path)?;
        let name = &launch.manifest.executable;
        let executable = if name.file_name() == Some(name.as_os_str()) {
            runtime_executable(name)?
        } else {
            launch.folder.join(name)
        };
        launch.linked_executable = Some(executable.clone());
        let consent = ExtensionConsent {
            extension: launch.registration(),
            executable,
            args: launch.manifest.args.clone(),
        };
        Ok((launch, consent))
    }

    fn registration(&self) -> RegisteredExtension {
        RegisteredExtension {
            id: self.manifest.id.clone(),
            version: self.manifest.version.clone(),
            path: self.folder.clone(),
            development: self.is_development(),
            hosts: self.manifest.hosts.clone(),
            command: self.manifest.command_line(),
            origin: match &self.mode {
                LaunchMode::Installed { origin, .. } => origin.clone(),
                LaunchMode::Development => None,
            },
        }
    }

    fn is_development(&self) -> bool {
        matches!(self.mode, LaunchMode::Development)
    }

    pub(super) fn is_installed(&self) -> bool {
        matches!(self.mode, LaunchMode::Installed { .. })
    }

    pub(super) fn verify_trust(&self) -> Result<(), SourceError> {
        let LaunchMode::Installed { hash, .. } = &self.mode else {
            return Ok(());
        };
        if self.folder.canonicalize().as_deref().ok() == Some(self.folder.as_path())
            && folder_digest(&self.folder).is_ok_and(|actual| &actual == hash)
        {
            return Ok(());
        }
        Err(SourceError::NotSent(format!(
            "installed source extension '{}' changed or is missing; add it again to approve the folder",
            self.manifest.id
        )))
    }

    pub(super) fn command(&self) -> Result<Command, SourceError> {
        let executable = match &self.mode {
            LaunchMode::Installed { executable, .. } => executable.clone(),
            LaunchMode::Development => {
                let executable = &self.manifest.executable;
                if let Some(runtime) = &self.linked_executable {
                    runtime.clone()
                } else if executable.file_name() == Some(executable.as_os_str()) {
                    executable.clone()
                } else {
                    self.folder.join(executable)
                }
            }
        };
        let mut command = Command::new(executable);
        command
            .args(&self.manifest.args)
            .current_dir(&self.folder)
            .env_clear()
            .envs(std::env::vars_os().filter(|(key, _)| allowed_env(key, &self.manifest.env)));
        if !self.folder.is_dir() {
            return Err(SourceError::NotSent(format!(
                "the linked source extension folder is missing: {}; link it again",
                self.folder.display()
            )));
        }
        Ok(command)
    }

    pub(super) fn redact_environment(&self, command: &Command, redactions: &Redactions) {
        for (key, value) in command.as_std().get_envs() {
            let (Some(key), Some(value)) = (key.to_str(), value.and_then(OsStr::to_str)) else {
                continue;
            };
            if declared_env(key, &self.manifest.env) {
                redactions.register_for_logs([value]);
            }
            if proxy_env(&key.to_ascii_uppercase())
                && let Ok(url) = url::Url::parse(value)
                && let Some(password) = url.password()
            {
                redactions.register([value, password]);
                if let Ok(decoded) = percent_decode_str(password).decode_utf8() {
                    redactions.register([decoded.as_ref()]);
                }
            }
        }
    }
}

fn allowed_env(name: &OsStr, declared: &[String]) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("TICKETD_") {
        return false;
    }
    inherited_env(&upper) || declared_env(name, declared)
}

pub(crate) fn inherited_env(upper: &str) -> bool {
    let allowed = [
        "HOME",
        "USER",
        "LOGNAME",
        "PATH",
        "SHELL",
        "TERM",
        "LANG",
        "LANGUAGE",
        "TMPDIR",
        "TMP",
        "TEMP",
        "SYSTEMROOT",
        "WINDIR",
        "USERPROFILE",
    ];
    upper.starts_with("LC_") || allowed.contains(&upper) || proxy_env(upper)
}

fn proxy_env(upper: &str) -> bool {
    matches!(
        upper,
        "HTTP_PROXY" | "HTTPS_PROXY" | "ALL_PROXY" | "NO_PROXY"
    )
}

fn declared_env(name: &str, declared: &[String]) -> bool {
    declared.iter().any(|variable| {
        if cfg!(windows) {
            variable.eq_ignore_ascii_case(name)
        } else {
            variable == name
        }
    })
}

#[derive(Deserialize, Serialize)]
struct Record {
    launch: Launch,
    hello: Description,
}

#[derive(PartialEq, Eq)]
struct FolderStamp {
    exists: bool,
    dir_modified: Option<SystemTime>,
    manifests: Vec<(OsString, u64, Option<SystemTime>)>,
}

struct StampCheck {
    stamp: (FolderStamp, FolderStamp),
    checked_at: Instant,
}

struct CachedStates {
    stamp: FolderStamp,
    states: Vec<ExtensionState>,
    checked_at: Instant,
}

struct Cache {
    files: BTreeMap<PathBuf, Vec<u8>>,
    plugin_files: BTreeMap<PathBuf, Vec<u8>>,
    engine: Engine,
    development: BTreeSet<String>,
    generation: u64,
    engine_stamp: Option<StampCheck>,
    states_cache: Option<CachedStates>,
}

/// Holds adapter registrations and subprocess sessions for one ticketd
/// process. Construct one on desktop and one for the duration of a CLI command.
pub struct ExtensionRegistry {
    store: Store,
    host: Arc<Host>,
    cache: Mutex<Cache>,
}

impl Engine {
    pub(in crate::source) fn plugin_source(&self, provider: &str) -> Option<&PluginSource> {
        self.extension_approvals()?.plugins.get(provider)
    }

    /// Name of the plugin that brings this ticket source.
    pub fn plugin_source_name(&self, provider: &str) -> Option<&str> {
        Some(&self.plugin_source(provider)?.name)
    }

    /// Exact plugin approval shown when opening a ticket source.
    pub fn plugin_source_revision(&self, provider: &str) -> Option<&str> {
        Some(&self.plugin_source(provider)?.approval)
    }

    /// Whether the program for this saved ticket source needs an explicit retry.
    pub fn plugin_source_program_stopped(&self, provider: &str, connection_id: &str) -> bool {
        self.plugin_source(provider)
            .is_some_and(|source| source.program_stopped(connection_id))
    }

    /// Return the approval that supplied this Engine's source description.
    pub fn extension_state(&self, provider: &str) -> Result<Option<ExtensionState>, SourceError> {
        self.extension_approvals()
            .and_then(|approvals| approvals.entries.get(provider))
            .map(|approval| approval.launch.state())
            .transpose()
    }
}

impl ExtensionRegistry {
    /// Check only the shared record name. A static check must not load or start a source.
    pub(crate) fn registration_exists(&self, id: &str) -> io::Result<bool> {
        Ok(self.store.registration_exists(id)?
            || self.store.plugin_store().registration_exists(id)?)
    }

    pub fn plugins(&self) -> crate::plugins::PluginRegistry {
        crate::plugins::PluginRegistry::new(self.store.clone())
    }

    fn refuse_plugin_name(&self, id: &str) -> Result<(), SourceError> {
        if self
            .store
            .plugin_store()
            .registration_exists(id)
            .map_err(storage_error)?
        {
            return Err(SourceError::NotSent(format!(
                "A plugin already uses {id:?}. Choose another name."
            )));
        }
        Ok(())
    }

    /// The device's registry sits beside its default Workspace file.
    pub fn device() -> Result<Self, crate::Error> {
        let workspace = crate::default_workspace_path()?;
        let folder = workspace.parent().unwrap_or_else(|| Path::new("."));
        #[cfg(debug_assertions)]
        let path = std::env::var_os("TICKETD_SOURCE_EXTENSIONS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| folder.join("extensions"));
        #[cfg(not(debug_assertions))]
        let path = folder.join("extensions");
        let registry = Self::new(path);
        #[cfg(feature = "perf-lab")]
        {
            registry.set_log_dir(&folder.join("logs"));
            Ok(registry)
        }
        #[cfg(all(debug_assertions, not(feature = "perf-lab")))]
        if crate::test_workspace_env().is_some() {
            registry.set_log_dir(&folder.join("logs"));
            return Ok(registry);
        }
        #[cfg(not(feature = "perf-lab"))]
        if let Some(dirs) = directories::BaseDirs::new() {
            // Match the desktop's Tauri log folder so its export can include
            // operations performed by the CLI.
            let identifier = "com.vantoan19.ticketd";
            let logs = if cfg!(target_os = "macos") {
                dirs.home_dir().join("Library/Logs").join(identifier)
            } else {
                dirs.data_local_dir().join(identifier).join("logs")
            };
            registry.set_log_dir(&logs);
        }
        #[cfg(not(feature = "perf-lab"))]
        Ok(registry)
    }

    /// Use the same local log directory as the desktop diagnostics host.
    pub fn set_log_dir(&self, path: &Path) {
        self.host.set_log_dir(path);
    }

    /// An explicit registry path is also useful for isolated development fixtures.
    pub fn new(folder: PathBuf) -> Self {
        Self {
            store: Store::new(folder),
            host: Arc::new(Host::default()),
            cache: Mutex::new(Cache {
                files: BTreeMap::new(),
                plugin_files: BTreeMap::new(),
                engine: Engine::builtin(),
                development: BTreeSet::new(),
                generation: 0,
                engine_stamp: None,
                states_cache: None,
            }),
        }
    }

    #[cfg(test)]
    pub(super) fn set_host_limits(&self, limits: super::host::Limits) {
        self.host.set_limits(limits);
    }

    #[cfg(test)]
    pub(super) fn test_approval(&self, provider: &str) -> Result<Approval, SourceError> {
        Ok(Approval {
            store: self.store.clone(),
            launch: Arc::new(self.read_record(provider)?.launch),
        })
    }

    /// The directory where this registry stores extension manifests and packages.
    pub fn folder(&self) -> &Path {
        self.store.folder()
    }

    fn invalidate_metadata_cache(&self) {
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        cache.generation = cache.generation.wrapping_add(1);
        cache.engine_stamp = None;
        cache.states_cache = None;
    }

    /// Lists cached metadata without asking subprocesses to start. A link made
    /// by a CLI while the desktop is open is visible on the next list.
    pub fn engine(&self) -> Result<Engine, SourceError> {
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        let files = self.store.record_files().map_err(storage_error)?;
        let plugin_files = self
            .store
            .plugin_store()
            .record_files()
            .map_err(storage_error)?;
        if files != cache.files || plugin_files != cache.plugin_files {
            self.host.observe_retirements();
            let mut engine = Engine::builtin();
            let mut approvals = BTreeMap::new();
            let mut development = BTreeSet::new();
            for (path, bytes) in &files {
                let result: Result<_, SourceError> = (|| {
                    let record = decode_record(path.file_stem().and_then(OsStr::to_str), bytes)?;
                    let id = record.launch.manifest.id.clone();
                    let development = record.launch.is_development();
                    let (adapter, approval) = self.adapter(record)?;
                    engine.register_source(Box::new(adapter))?;
                    approvals.insert(id.clone(), approval);
                    Ok((id, development))
                })();
                match result {
                    Ok((id, true)) => {
                        development.insert(id);
                    }
                    Ok((_, false)) => {}
                    Err(error) => {
                        tracing::warn!(error_kind = error.code(), "could not load source extension")
                    }
                }
            }
            let mut plugin_sources = BTreeMap::new();
            let plugins = self.plugins();
            for plugin in plugins
                .list()
                .map_err(|_| SourceError::Unavailable("Could not load plugin approvals.".into()))?
            {
                let Some(source) = PluginSource::new(plugins.clone(), &plugin) else {
                    continue;
                };
                match engine.register_source(Box::new(source.clone())) {
                    Ok(()) => {
                        plugin_sources.insert(source.provider.clone(), source);
                    }
                    Err(error) => tracing::warn!(
                        error_kind = error.code(),
                        "could not load plugin ticket source"
                    ),
                }
            }
            if !approvals.is_empty() || !plugin_sources.is_empty() {
                engine.set_extension_approvals(RegistryApprovals {
                    store: self.store.clone(),
                    host: self.host.clone(),
                    entries: approvals,
                    plugins: plugin_sources,
                });
            }
            cache.files = files;
            cache.plugin_files = plugin_files;
            cache.engine = engine;
            cache.development = development;
        }
        Ok(cache.engine.clone())
    }

    /// Uses the same registry snapshot to check the reviewed approval and dispatch.
    pub fn engine_for_approval(
        &self,
        provider: &str,
        approval_revision: Option<&str>,
    ) -> Result<Engine, SourceError> {
        let engine = self.engine()?;
        let launch = engine
            .extension_approvals()
            .and_then(|approvals| approvals.entries.get(provider))
            .map(|approval| &approval.launch);
        let expected = match launch {
            Some(launch) if !launch.is_bundled() => Some(launch.approval_revision()?),
            _ => engine.plugin_source_revision(provider).map(str::to_owned),
        };
        if approval_revision != expected.as_deref() {
            return Err(retired_approval_error(provider));
        }
        Ok(engine)
    }

    /// Cached [`Self::engine`] keyed on the source and plugin registry manifest stamps
    /// with a short TTL so repeated queries avoid re-reading `*.json` files.
    pub fn cached_engine(&self) -> Result<Engine, SourceError> {
        let stamp = read_folder_stamp(self.store.folder())
            .zip(read_folder_stamp(self.store.plugin_store().folder()));
        let generation = {
            let cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(stamp) = &stamp
                && let Some(entry) = &cache.engine_stamp
                && entry.checked_at.elapsed() < METADATA_CACHE_TTL
                && entry.stamp == *stamp
            {
                return Ok(cache.engine.clone());
            }
            cache.generation
        };
        let engine = self.engine()?;
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        if cache.generation == generation {
            cache.engine_stamp = stamp.map(|stamp| StampCheck {
                stamp,
                checked_at: Instant::now(),
            });
        }
        Ok(engine)
    }

    /// Cached [`Self::states`] keyed on the registry folder's manifest stamp
    /// with a short TTL. Bypasses caching whenever any non-bundled installed
    /// extension is present so package-directory trust verification is never stale.
    pub fn cached_states(&self) -> Result<Vec<ExtensionState>, SourceError> {
        let stamp = read_folder_stamp(self.store.folder());
        let generation = {
            let cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(stamp) = &stamp
                && let Some(entry) = &cache.states_cache
                && entry.checked_at.elapsed() < METADATA_CACHE_TTL
                && entry.stamp == *stamp
            {
                return Ok(entry.states.clone());
            }
            cache.generation
        };
        let states = self.states()?;
        let has_non_bundled_installed = states
            .iter()
            .any(|state| !state.bundled && !state.extension.development);
        let mut cache = self.cache.lock().unwrap_or_else(|error| error.into_inner());
        if cache.generation == generation {
            cache.states_cache =
                (!has_non_bundled_installed)
                    .then_some(stamp)
                    .flatten()
                    .map(|stamp| CachedStates {
                        stamp,
                        states: states.clone(),
                        checked_at: Instant::now(),
                    });
        }
        Ok(states)
    }

    pub fn is_development(&self, provider: &str) -> bool {
        self.cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .development
            .contains(provider)
    }

    /// Runs read-only checks and, with an explicit destination, one publication.
    pub fn conformance(
        &self,
        provider: &str,
        raw: &ConfigValues,
        options: &ConformanceOptions,
    ) -> Result<ConformanceReport, SourceError> {
        let engine = self.engine()?;
        let record = {
            let _approval = engine.lock_extension_approval(provider, None)?;
            self.read_record(provider)?
        };
        record.launch.verify_trust()?;
        let probe = Host::default();
        let launch = Arc::new(record.launch);
        let approval = Approval {
            store: self.store.clone(),
            launch: launch.clone(),
        };
        let refusal = probe.probe_registered(launch, approval, &[0]).and_then(|hello| {
            if ticketd_source_sdk::conformance::refused_version(&hello, 0, CONTRACT_VERSION) {
                Ok(())
            } else {
                Err(SourceError::Protocol(format!(
                    "the extension accepted an unsupported contract or did not list contract {CONTRACT_VERSION}"
                )))
            }
        });
        probe.shutdown();
        conformance::run(&engine, provider, raw, refusal, options)
    }

    /// Clear the pause for a saved connection before an explicit refresh.
    pub fn retry(
        &self,
        workspace: &crate::Workspace,
        engine: &Engine,
        connection_id: &str,
    ) -> Result<(), crate::Error> {
        let saved = crate::source::configured_source(&workspace.connection, connection_id)?;
        if let Some(source) = saved.and_then(|saved| engine.plugin_source(&saved.saved.provider)) {
            source.retry_program(connection_id);
        } else {
            self.host.retry(connection_id);
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        self.plugins().end_all_wait();
        self.host.shutdown();
    }

    /// Waits for new unconfirmed shutdowns from the host, independent of refresh.
    /// A local registration change reports its own outcome. Returns `None` at shutdown.
    pub async fn next_shutdown_notices(&self) -> Option<Vec<SourceError>> {
        self.host.next_shutdown_notices().await
    }

    /// Register a development folder after a successful handshake.
    pub fn link(&self, path: &Path) -> Result<RegisteredExtension, SourceError> {
        self.approve_link(Launch::load(path)?)
    }

    pub(super) fn approve_link(&self, launch: Launch) -> Result<RegisteredExtension, SourceError> {
        let _lock = self.lock()?;
        self.refuse_plugin_name(&launch.manifest.id)?;
        if launch.folder.canonicalize().map_err(storage_error)? != launch.folder
            || Manifest::read(&launch.folder)? != launch.manifest
        {
            return Err(SourceError::NotSent(
                "The folder changed. Request the link again.".into(),
            ));
        }
        let previous = match self.read_record(&launch.manifest.id) {
            Ok(record) => Some(record),
            Err(SourceError::UnknownProvider(_)) => None,
            Err(error) => return Err(error),
        };
        if previous
            .as_ref()
            .is_some_and(|record| record.launch.is_installed())
        {
            return Err(SourceError::NotSent(
                "this source extension is installed; remove it before linking a development folder"
                    .into(),
            ));
        }
        let result = launch.registration();
        self.probe_and_record(launch, previous.as_ref())?;
        self.finish_retirement(previous, RegistrationChange::Replaced)?;
        Ok(result)
    }

    /// Copy and inspect a package without executing it or registering it.
    pub fn prepare_add(&self, path: &Path) -> Result<PreparedExtension, SourceError> {
        self.prepare_install(path, false)
    }

    fn prepare_install(
        &self,
        path: &Path,
        bundled: bool,
    ) -> Result<PreparedExtension, SourceError> {
        let copy = PackageCopy::prepare(path).map_err(storage_error)?;
        let manifest = Manifest::read_package(copy.path(), bundled)?;
        let registry = self.store.registry_dir().map_err(storage_error)?;
        let folder = package_destination(&registry, &manifest.id);
        let executable =
            installed_executable(&manifest, copy.source(), copy.path(), &registry, &folder)?;
        let launch = Launch {
            manifest,
            folder,
            development_generation: None,
            linked_executable: None,
            mode: LaunchMode::Installed {
                hash: folder_digest(copy.path()).map_err(storage_error)?,
                executable: executable.clone(),
                bundled,
                origin: (!bundled).then(|| copy.source().to_owned()),
            },
        };
        let consent = ExtensionConsent {
            extension: launch.registration(),
            executable,
            args: launch.manifest.args.clone(),
        };
        Ok(PreparedExtension {
            consent,
            launch,
            copy,
        })
    }

    /// Activate the approved copy. Keep the previous package and registration
    /// usable if the new package cannot complete its handshake.
    pub fn add(&self, prepared: PreparedExtension) -> Result<RegisteredExtension, SourceError> {
        let _lock = self.lock()?;
        self.activate(prepared, None)
    }

    /// Install a sidecar supplied by the trusted application as an ordinary
    /// hashed package. Its description is available without launching it.
    pub fn install_bundled(
        &self,
        sidecar: &Path,
        version: &str,
        description: super::SourceDescription,
    ) -> Result<(), SourceError> {
        match sidecar.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => {
                return Err(SourceError::Protocol(
                    "the bundled source executable is not a regular file".into(),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(storage_error(error)),
        }
        let executable = sidecar.file_name().ok_or_else(|| {
            SourceError::Protocol("the bundled source executable has no name".into())
        })?;
        let _lock = self.lock()?;
        match self.read_record(&description.descriptor.provider) {
            Ok(record) => {
                let bundled = matches!(
                    record.launch.mode,
                    LaunchMode::Installed { bundled: true, .. }
                );
                if !bundled || record.launch.manifest.version == version {
                    return Ok(());
                }
            }
            Err(SourceError::UnknownProvider(_)) => {}
            Err(error) => return Err(error),
        }
        let manifest = Manifest {
            id: description.descriptor.provider.clone(),
            version: version.into(),
            executable: PathBuf::from(".").join(executable),
            args: Vec::new(),
            env: Vec::new(),
            hosts: description.presentation.hosts.clone(),
        };
        let original = tempfile::tempdir().map_err(storage_error)?;
        fs::copy(sidecar, original.path().join(executable)).map_err(storage_error)?;
        let manifest = serde_json::to_vec(&manifest).map_err(|_| {
            SourceError::Protocol("could not encode the bundled source manifest".into())
        })?;
        fs::write(original.path().join(MANIFEST), manifest).map_err(storage_error)?;
        let prepared = self.prepare_install(original.path(), true)?;
        let hello = Description {
            contract_versions: vec![CONTRACT_VERSION],
            contract_version: Some(CONTRACT_VERSION),
            version: version.into(),
            description: Some(description),
        };
        self.activate(prepared, Some(hello)).map(|_| ())
    }

    /// The caller holds the registry lock from approval through the record write.
    fn activate(
        &self,
        prepared: PreparedExtension,
        cached: Option<Description>,
    ) -> Result<RegisteredExtension, SourceError> {
        let registry = self.store.registry_dir().map_err(storage_error)?;
        let PreparedExtension {
            consent,
            launch,
            copy,
        } = prepared;
        let Some(destination) = launch
            .folder
            .parent()
            .filter(|path| path.parent() == Some(&registry))
            .map(Path::to_path_buf)
        else {
            return Err(SourceError::Protocol(
                "the extension was prepared for another registry".into(),
            ));
        };
        let id = launch.manifest.id.clone();
        self.refuse_plugin_name(&id)?;
        let previous = match self.read_record(&id) {
            Ok(record) => Some(record),
            Err(SourceError::UnknownProvider(_)) => None,
            Err(error) => return Err(error),
        };
        copy.install(&registry, &destination).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                SourceError::NotSent("the source extension install path is already occupied".into())
            } else {
                storage_error(error)
            }
        })?;
        let install = match cached {
            Some(hello) => self.write_record(launch, hello, previous.as_ref()),
            None => self.probe_and_record(launch, previous.as_ref()),
        };
        if let Err(error) = install {
            remove_package(&destination);
            return Err(error);
        }
        self.finish_retirement(previous, RegistrationChange::Replaced)?;
        Ok(consent.extension)
    }

    pub fn list(&self) -> Result<Vec<RegisteredExtension>, SourceError> {
        Ok(self
            .records()?
            .into_iter()
            .map(|record| record.launch.registration())
            .collect())
    }

    /// Pin the approved bundled program for a local sign-in check or commit.
    pub(crate) fn lock_bundled_source(
        &self,
        provider: &str,
    ) -> Result<Option<(File, String)>, SourceError> {
        // A fresh device has no registry directory for an approval lock yet.
        // Only absence can be decided here. Read and verify any registration under the lock.
        if !self
            .store
            .registration_exists(provider)
            .map_err(storage_error)?
        {
            return Ok(None);
        }
        let guard = approval_lock(&self.store, false)?;
        let record = match self.read_record(provider) {
            Ok(record) => record,
            Err(SourceError::UnknownProvider(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        if !record.launch.is_bundled() || record.launch.verify_trust().is_err() {
            return Ok(None);
        }
        Ok(Some((guard, record.launch.approval_revision()?)))
    }

    /// Every registered extension and whether it still matches what was approved.
    /// An installed folder is hashed, so this reads its files.
    pub fn states(&self) -> Result<Vec<ExtensionState>, SourceError> {
        self.records()?
            .into_iter()
            .map(|record| record.launch.state())
            .collect()
    }

    fn records(&self) -> Result<Vec<Record>, SourceError> {
        Ok(self
            .store
            .record_files()
            .map_err(storage_error)?
            .into_iter()
            .filter_map(|(path, bytes)| {
                match decode_record(path.file_stem().and_then(OsStr::to_str), &bytes) {
                    Ok(record) => Some(record),
                    Err(error) => {
                        tracing::warn!(
                            error_kind = error.code(),
                            "could not load source extension"
                        );
                        None
                    }
                }
            })
            .collect())
    }

    pub fn remove(&self, id: &str) -> Result<(), SourceError> {
        let _lock = self.lock()?;
        self.remove_record(self.read_record(id)?)
    }

    /// Removes the approval a person confirmed, if it is still registered.
    pub fn remove_if_current(&self, id: &str, approval_revision: &str) -> Result<(), SourceError> {
        // Lock before checking the approval so a concurrent add or link cannot
        // replace it between the check and the registry update.
        let _lock = self.store.lock_registry().map_err(storage_error)?;
        let record = self.read_record(id).map_err(|error| match error {
            SourceError::UnknownProvider(_) => retired_approval_error(id),
            other => other,
        })?;
        if record.launch.approval_revision()? != approval_revision {
            return Err(retired_approval_error(id));
        }
        self.remove_record(record)
    }

    /// Called with the registry lock held through the removal and cleanup.
    fn remove_record(&self, record: Record) -> Result<(), SourceError> {
        let id = &record.launch.manifest.id;
        // The atomic record update is authoritative. Deleting its package first
        // would let an interrupted removal strand a registered extension.
        self.commit_registration_change(Some(&record), || {
            self.store.remove_record(id).map_err(storage_error)
        })?;
        self.finish_retirement(Some(record), RegistrationChange::Removed)
    }

    fn finish_retirement(
        &self,
        previous: Option<Record>,
        change: RegistrationChange,
    ) -> Result<(), SourceError> {
        let result = if let Some(previous) = previous {
            let approval = self.approval_for(&previous);
            let stopped = self.host.retire(&approval);
            self.remove_legacy_package(&previous);
            stopped.map_err(|error| {
                let action = match change {
                    RegistrationChange::Removed => "removed",
                    RegistrationChange::Replaced => "replaced",
                };
                SourceError::shutdown_unconfirmed(
                    ExtensionLifecycleFailure::RegistrationChanged,
                    format_args!(
                        "source extension '{}' was {action}, but ticketd could not confirm its old program stopped",
                        approval.launch.manifest.id
                    ),
                    error,
                )
            })
        } else {
            Ok(())
        };
        self.reap_packages();
        result
    }

    fn lock(&self) -> Result<File, SourceError> {
        let lock = self.store.lock_registry().map_err(storage_error)?;
        self.reap_packages();
        Ok(lock)
    }

    fn reap_packages(&self) {
        self.store.reap_packages(|id| match self.read_record(id) {
            Ok(record) => Ok(Some(record.launch.folder)),
            Err(SourceError::UnknownProvider(_)) => Ok(None),
            Err(error) => Err(error),
        });
    }

    fn remove_legacy_package(&self, record: &Record) {
        if record.launch.is_installed() {
            self.store
                .remove_legacy_package(&record.launch.manifest.id, &record.launch.folder);
        }
    }

    fn read_record(&self, id: &str) -> Result<Record, SourceError> {
        read_record(&self.store, id)
    }

    fn probe_and_record(
        &self,
        launch: Launch,
        previous: Option<&Record>,
    ) -> Result<(), SourceError> {
        let probe = Host::default();
        let hello = probe.probe(Arc::new(launch.clone()), &[CONTRACT_VERSION])?;
        probe.shutdown();
        self.write_record(launch, hello, previous)
    }

    fn write_record(
        &self,
        launch: Launch,
        hello: Description,
        previous: Option<&Record>,
    ) -> Result<(), SourceError> {
        launch.verify_trust()?;
        let id = launch.manifest.id.clone();
        let mut validation = Engine::builtin();
        let record = Record { launch, hello };
        let bytes = serde_json::to_vec(&record).map_err(|error| {
            SourceError::Protocol(format!(
                "could not cache the extension description: {error}"
            ))
        })?;
        if bytes.len() as u64 > RECORD_LIMIT {
            return Err(SourceError::Protocol(
                "the extension description is too large".into(),
            ));
        }
        validation.register_source(Box::new(self.adapter(record)?.0))?;
        let staged = self
            .store
            .stage_record(&id, &bytes)
            .map_err(storage_error)?;
        self.commit_registration_change(previous, || staged.commit().map_err(storage_error))
    }

    fn commit_registration_change(
        &self,
        previous: Option<&Record>,
        commit: impl FnOnce() -> Result<(), SourceError>,
    ) -> Result<(), SourceError> {
        {
            let _approval_lock = approval_lock(&self.store, true)?;
            let previous = previous.map(|record| self.approval_for(record));
            self.host
                .commit_registration_change(previous.as_ref(), commit)?;
        }
        self.invalidate_metadata_cache();
        Ok(())
    }

    fn approval_for(&self, record: &Record) -> Approval {
        Approval {
            store: self.store.clone(),
            launch: Arc::new(record.launch.clone()),
        }
    }

    fn adapter(&self, record: Record) -> Result<(ExtensionSource, Approval), SourceError> {
        record.launch.manifest.validate()?;
        validate_handshake(&record.launch, &record.hello)?;
        let mut description = record.hello.description.clone().ok_or_else(|| {
            SourceError::Protocol("the extension did not provide its description".into())
        })?;
        if description
            .presentation
            .icon_svg
            .as_ref()
            .is_some_and(|icon| icon.len() > 16_384)
        {
            return Err(SourceError::Protocol(
                "the extension icon exceeds the size limit".into(),
            ));
        }
        if [Capability::Discover, Capability::Fetch]
            .iter()
            .any(|capability| !description.descriptor.capabilities.contains(capability))
        {
            return Err(SourceError::Protocol(
                "the extension must support discover and fetch".into(),
            ));
        }
        // Consent and Settings use the same manifest declarations.
        description
            .presentation
            .hosts
            .clone_from(&record.launch.manifest.hosts);
        let launch = Arc::new(record.launch);
        let approval = Approval {
            store: self.store.clone(),
            launch: launch.clone(),
        };
        Ok((
            ExtensionSource {
                definition: Definition {
                    launch,
                    approval: Some(approval.clone()),
                    cached: Some(Arc::new(record.hello)),
                },
                description,
                host: self.host.clone(),
            },
            approval,
        ))
    }
}

enum RegistrationChange {
    Removed,
    Replaced,
}

impl Drop for ExtensionRegistry {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn storage_error(error: io::Error) -> SourceError {
    SourceError::Protocol(format!(
        "could not read or update the source extension registry: {error}"
    ))
}

fn retired_approval_error(id: &str) -> SourceError {
    SourceError::ExtensionLifecycle {
        failure: ExtensionLifecycleFailure::ApprovalRetired,
        message: format!(
            "source extension '{id}' was removed or replaced. Add it again or retry with the current extension"
        ),
        source: None,
    }
}

fn read_folder_stamp(folder: &Path) -> Option<FolderStamp> {
    let metadata = match fs::metadata(folder) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Some(FolderStamp {
                exists: false,
                dir_modified: None,
                manifests: Vec::new(),
            });
        }
        Err(_) => return None,
    };
    let dir_modified = metadata.modified().ok();
    let entries = fs::read_dir(folder).ok()?;
    let mut manifests = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name();
        if Path::new(&name).extension() == Some(OsStr::new("json"))
            && entry.file_type().ok()?.is_file()
        {
            let file_meta = entry.metadata().ok()?;
            if file_meta.is_file() {
                manifests.push((name, file_meta.len(), file_meta.modified().ok()));
            }
        }
    }
    manifests.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Some(FolderStamp {
        exists: true,
        dir_modified,
        manifests,
    })
}

fn read_record(store: &Store, id: &str) -> Result<Record, SourceError> {
    if !valid_id(id) {
        return Err(SourceError::UnknownProvider(id.to_owned()));
    }
    let bytes = store.read_record(id).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            SourceError::UnknownProvider(id.to_owned())
        } else {
            storage_error(error)
        }
    })?;
    decode_record(Some(id), &bytes)
}

fn decode_record(id: Option<&str>, bytes: &[u8]) -> Result<Record, SourceError> {
    let record: Record = serde_json::from_slice(bytes)
        .map_err(|_| SourceError::Protocol("invalid source extension record".into()))?;
    record.launch.manifest.validate()?;
    if id != Some(record.launch.manifest.id.as_str()) {
        return Err(SourceError::Protocol(
            "the source extension record has the wrong ID".into(),
        ));
    }
    Ok(record)
}

pub(crate) const RESERVED_IDS: &[&str] = &[
    "local",
    "list",
    "add",
    "publish",
    "resolve",
    "take-ownership",
    "extension",
    "conformance",
];

fn approval_lock(store: &Store, exclusive: bool) -> Result<File, SourceError> {
    store.lock_approvals(exclusive).map_err(|error| {
        if error.kind() == io::ErrorKind::TimedOut {
            SourceError::Unavailable("the source extension registry is busy. Try again".into())
        } else {
            storage_error(error)
        }
    })
}

fn installed_executable(
    manifest: &Manifest,
    source: &Path,
    package: &Path,
    registry: &Path,
    destination: &Path,
) -> Result<PathBuf, SourceError> {
    let name = &manifest.executable;
    let missing = || {
        SourceError::NotSent(format!(
            "could not find the extension executable {:?} in its folder or on PATH",
            name
        ))
    };
    if let Some(executable) = executable_file(&package.join(name)) {
        let relative = executable.strip_prefix(package).map_err(|_| missing())?;
        return Ok(destination.join(relative));
    }
    if name.file_name() != Some(name.as_os_str()) {
        return Err(missing());
    }

    let executable = runtime_executable(name)?;
    if executable.starts_with(source) || executable.starts_with(registry) {
        return Err(SourceError::Protocol(
            "a PATH executable inside an extension folder must be included in the copied package"
                .into(),
        ));
    }
    Ok(executable)
}

fn runtime_executable(name: &Path) -> Result<PathBuf, SourceError> {
    // A PATH executable is an external runtime such as Node. Resolve it now
    // so neither a later PATH change nor a file outside the copied package
    // added to its original folder can change the program we approved.
    let search = |path: &OsStr| {
        std::env::split_paths(path)
            .filter(|directory| directory.is_absolute())
            .find_map(|directory| executable_file(&directory.join(name)))
    };
    let executable = std::env::var_os("PATH").as_deref().and_then(search);
    // Finder and the Dock may omit the user's shell profile. Only probe on a
    // miss, so an explicit launch PATH still selects the runtime to approve.
    #[cfg(target_os = "macos")]
    let executable = executable.or_else(|| {
        ticketd_process::terminal::cached_terminal_path()
            .as_deref()
            .map(OsStr::new)
            .and_then(search)
    });
    executable.ok_or_else(|| {
        SourceError::NotSent(format!(
            "could not find the extension executable {:?} on PATH",
            name
        ))
    })
}

fn executable_file(path: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let default_executable = path
        .extension()
        .is_none()
        .then(|| path.with_extension("exe"));
    #[cfg(windows)]
    let path = default_executable.as_deref().unwrap_or(path);
    #[cfg(windows)]
    if !path
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        return None;
    }
    ticketd_process::terminal::is_executable(path)
        .then(|| path.canonicalize().ok())
        .flatten()
}

#[cfg(test)]
mod bundled_tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::plugins::store::{
        OWNERSHIP_MARKER, PACKAGE_DIR, PACKAGE_PREFIX, STAGING_PREFIX, copy_package,
    };

    #[test]
    fn unused_package_generations_do_not_replace_the_installed_copy() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("registry");
        let registry = ExtensionRegistry::new(folder.clone());
        let sidecar = root
            .path()
            .join(format!("fixture-source{}", std::env::consts::EXE_SUFFIX));
        fs::write(&sidecar, "first generation").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&sidecar, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let description = fixture_description();
        registry
            .install_bundled(&sidecar, "1.0.0", description.clone())
            .unwrap();
        let installed = registry.list().unwrap().remove(0);
        let abandoned = folder.join(format!(
            "{PACKAGE_PREFIX}fixture-source.{}",
            uuid::Uuid::new_v4()
        ));
        let unowned = folder.join(format!(
            "{PACKAGE_PREFIX}fixture-source.{}",
            uuid::Uuid::new_v4()
        ));
        let abandoned_copy = folder.join(format!("{STAGING_PREFIX}interrupted"));
        fs::create_dir_all(&abandoned_copy).unwrap();
        File::create_new(abandoned_copy.join(OWNERSHIP_MARKER)).unwrap();
        fs::create_dir(&abandoned).unwrap();
        File::create_new(abandoned.join(OWNERSHIP_MARKER)).unwrap();
        copy_package(&installed.path, &abandoned.join(PACKAGE_DIR)).unwrap();
        copy_package(&installed.path, &unowned).unwrap();

        // Simulate exiting after the new package was copied, before committing
        // its registration. A second registry must still use the prior copy.
        drop(registry);
        let registry = ExtensionRegistry::new(root.path().join("registry"));
        assert_eq!(registry.list().unwrap()[0].path, installed.path);
        registry
            .read_record("fixture-source")
            .unwrap()
            .launch
            .verify_trust()
            .unwrap();
        registry
            .install_bundled(&sidecar, "1.0.0", description.clone())
            .unwrap();
        assert!(!abandoned.exists());
        assert!(!abandoned_copy.exists());
        assert!(unowned.join(MANIFEST).is_file());

        fs::write(&sidecar, "second generation").unwrap();
        registry
            .install_bundled(&sidecar, "2.0.0", description)
            .unwrap();
        let upgraded = registry.list().unwrap().remove(0);
        assert_eq!(upgraded.version, "2.0.0");
        assert_ne!(upgraded.path, installed.path);
        assert!(!installed.path.exists());
    }

    #[test]
    fn redacts_both_proxy_password_representations() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/source-extension");
        let launch = Launch::load(&folder).unwrap();
        let mut command = Command::new("unused");
        command.env("HTTPS_PROXY", "http://fixture:proxy%2Bpass@127.0.0.1:8080");
        let redactions = Redactions::default();
        launch.redact_environment(&command, &redactions);
        assert_eq!(
            redactions.text("proxy%2Bpass / proxy+pass"),
            "[redacted] / [redacted]"
        );
    }

    fn fixture_description() -> crate::source::SourceDescription {
        crate::source::SourceDescription {
            descriptor: crate::source::SourceDescriptor {
                provider: "fixture-source".into(),
                name: "Fixture Source".into(),
                contract_version: CONTRACT_VERSION,
                capabilities: vec![Capability::Discover, Capability::Fetch],
                schema: crate::source::ConfigSchema { fields: vec![] },
            },
            presentation: crate::source::SourcePresentation::default(),
        }
    }

    #[test]
    fn lists_bundled_metadata_before_the_executable_runs() {
        let root = tempfile::tempdir().unwrap();
        let registry = ExtensionRegistry::new(root.path().join("registry"));
        let name = format!("fixture-source{}", std::env::consts::EXE_SUFFIX);
        let sidecar = root.path().join(&name);
        fs::write(&sidecar, "not an executable").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // The registry checks the mode, while the invalid bytes prove it never launches.
            fs::set_permissions(&sidecar, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let description = fixture_description();

        registry
            .install_bundled(&sidecar, "1.0.0", description.clone())
            .unwrap();

        let registrations = registry.list().unwrap();
        assert_eq!(registrations.len(), 1);
        assert_eq!(registrations[0].id, "fixture-source");
        assert!(!registrations[0].development);
        assert_eq!(
            registry
                .engine()
                .unwrap()
                .descriptor("fixture-source")
                .unwrap()
                .name,
            "Fixture Source"
        );

        let installed = registrations[0].path.join(name);
        fs::write(&installed, "changed after installation").unwrap();
        registry
            .install_bundled(&sidecar, "1.0.0", description)
            .unwrap();
        assert!(
            registry
                .read_record("fixture-source")
                .unwrap()
                .launch
                .verify_trust()
                .is_err()
        );
    }
}
