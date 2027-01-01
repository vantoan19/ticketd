use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

#[cfg(all(test, unix))]
use std::sync::atomic::{AtomicUsize, Ordering};
#[cfg(unix)]
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::Error;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{
    Folder, FolderError, PluginReview, ProgramDescriptor, ServerEntry, StartError, approved_files,
    folder::{check_reserved_name, inspect, inspect_approved, reserved_id},
    paths::copy_plugin,
    store::{
        PackageCopy, Store, folder_digest, plugin_pause_marker, remove_unpublished_plugin_copy,
    },
};

#[cfg(unix)]
#[derive(Default)]
struct ProgramVerification {
    files: Option<approved_files::VerifiedFiles>,
    checked: Option<Instant>,
}
#[cfg(unix)]
type VerifiedProgram = Arc<Mutex<ProgramVerification>>;

/// Device-local Agent Plugins approvals. Shares copying and locking with
/// source extensions, whose existing registration files keep their format.
#[derive(Clone)]
pub struct PluginRegistry {
    extensions: Store,
    pub(super) approved: Store,
    #[cfg(unix)]
    verified_files: Arc<Mutex<BTreeMap<String, VerifiedProgram>>>,
    #[cfg(all(test, unix))]
    file_verifications: Arc<AtomicUsize>,
}

pub struct PreparedPlugin {
    registry: Store,
    copy: PackageCopy,
    bundle_origin: Option<PathBuf>,
    folder: Folder,
    revision: String,
    replacing: Option<Uuid>,
    tool_changes: BTreeMap<String, ToolChanges>,
}

/// Holds a current folder approval while a transport starts to send.
pub struct ApprovalLease {
    _file: File,
}

impl PreparedPlugin {
    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Identifies the approval this staged copy would publish.
    pub fn approval_id(&self) -> Result<String, FolderError> {
        Ok(approval_id(&self.revision, self.copy.plugin_generation()?))
    }

    pub fn origin(&self) -> &Path {
        self.bundle_origin
            .as_deref()
            .unwrap_or_else(|| self.copy.source())
    }

    pub fn is_bundle(&self) -> bool {
        self.bundle_origin.is_some()
    }

    /// The images of the staged copy, which is what approval would keep.
    pub fn logos(&self) -> super::PluginLogos {
        super::logo::of_folder(self.copy.path(), &self.folder)
    }
}

#[cfg_attr(feature = "desktop-bindings", derive(ts_rs::TS))]
#[derive(Clone, Debug, Serialize)]
pub struct ApprovedPlugin {
    pub folder: Folder,
    pub origin: PathBuf,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bundle: bool,
    pub revision: String,
    pub development: bool,
    pub changes_pending: bool,
    /// When ticketd stopped the plugin because its files had changed.
    #[cfg_attr(feature = "desktop-bindings", ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<String>,
    #[cfg_attr(feature = "desktop-bindings", ts(optional, as = "Option<_>"))]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub name_reserved: bool,
    pub removal_pending: bool,
    #[serde(skip)]
    connection_fingerprints: BTreeMap<String, [u8; 32]>,
    #[serde(skip)]
    tool_changes: BTreeMap<String, ToolChanges>,
    #[serde(skip)]
    permission_generation: u64,
    #[serde(skip)]
    permission_changes: BTreeMap<String, PermissionChanges>,
    #[serde(skip)]
    pub(crate) connector_rebinds: BTreeMap<String, Uuid>,
    #[serde(skip)]
    pub installed: PathBuf,
    /// The approved copy, even when `installed` is a folder in development.
    #[serde(skip)]
    approved_copy: PathBuf,
    #[serde(skip)]
    pub(crate) generation: Uuid,
}

impl ApprovedPlugin {
    /// The images of this plugin, read from its approved copy and never from
    /// the folder it came from. One that is gone or broken is left out.
    pub fn logos(&self) -> super::PluginLogos {
        super::logo::of_folder(&self.approved_copy, &self.folder)
    }

    pub(crate) fn server_connection_fingerprint(&self, server: &ServerEntry) -> [u8; 32] {
        connection_fingerprint(server)
    }

    fn with_launch_paths(mut self, registry: &Path) -> Self {
        let root = &self.installed;
        let data = super::program_launch::data_path(registry, &self.folder.name.replace('.', "-"));
        let expand = |value: &str| {
            super::program_launch::expand(value, &root.to_string_lossy(), &data.to_string_lossy())
        };
        for server in &mut self.folder.servers {
            let Some(program) = &mut server.program else {
                continue;
            };
            if let Some(relative) = program.command.strip_prefix("./") {
                program.command = root.join(relative).display().to_string();
            }
            let cwd = program
                .cwd
                .as_deref()
                .map_or_else(|| root.clone(), |cwd| root.join(expand(cwd)));
            program.cwd = Some(cwd.display().to_string());
            for arg in &mut program.args {
                *arg = expand(arg);
            }
        }
        self
    }

    /// Identifies the exact approved install, including an identical folder added again.
    pub fn approval_id(&self) -> String {
        approval_id(&self.revision, self.generation)
    }
}

/// The pause marker is written once, when the change is first seen.
fn changed_at(registry: &Path, generation: Uuid) -> Option<String> {
    let marker = fs::metadata(plugin_pause_marker(registry, generation)).ok()?;
    let seen = chrono::DateTime::<chrono::Utc>::from(marker.modified().ok()?);
    Some(seen.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
}

fn approval_id(revision: &str, generation: Uuid) -> String {
    format!("{revision}@{generation}")
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ToolChanges {
    added: Vec<String>,
    changed: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PermissionChanges {
    connection: u64,
    tools: BTreeMap<String, u64>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    package: Uuid,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    retired_packages: Vec<Uuid>,
    origin: PathBuf,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bundle: bool,
    revision: String,
    warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<[u8; 32]>,
    #[serde(default)]
    review: Option<[u8; 32]>,
    #[serde(default)]
    development: bool,
    #[serde(default)]
    connection_fingerprints: BTreeMap<String, [u8; 32]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    removing: Option<Removal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ticket_providers: Vec<String>,
    #[serde(default)]
    tool_changes: BTreeMap<String, ToolChanges>,
    #[serde(default)]
    permission_generation: u64,
    #[serde(default)]
    permission_changes: BTreeMap<String, PermissionChanges>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    connector_rebinds: BTreeMap<String, Uuid>,
}

impl Record {
    fn watched_folder(&self) -> Option<&Path> {
        (!self.bundle && !self.development).then_some(self.origin.as_path())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Removal {
    Name(String),
    Legacy(Box<Folder>),
}

impl Removal {
    fn folder(&self) -> Folder {
        match self {
            Self::Name(name) => Folder {
                name: name.clone(),
                display_name: name.clone(),
                description: None,
                publisher: None,
                version: None,
                servers: Vec::new(),
                warnings: Vec::new(),
                logo: None,
            },
            Self::Legacy(folder) => (**folder).clone(),
        }
    }
}

impl ApprovedPlugin {
    pub(crate) fn added_tools(&self, server: &str) -> &[String] {
        self.tool_changes
            .get(server)
            .map_or(&[], |change| change.added.as_slice())
    }

    pub(crate) fn permission_generation(&self) -> u64 {
        self.permission_generation
    }

    pub(crate) fn ticket_sign_in_target(&self, server: &str) -> String {
        // This generation changes only when the connection fingerprint changes
        // or the server disappears. Ordinary updates keep the sign-in eligible.
        let generation = self
            .permission_changes
            .get(server)
            .map_or(0, |change| change.connection);
        format!("{server}:{generation}")
    }

    pub(crate) fn permission_changes_since(
        &self,
        server: &str,
        reviewed: u64,
    ) -> (bool, Vec<String>) {
        let Some(changes) = self.permission_changes.get(server) else {
            return (false, Vec::new());
        };
        (
            changes.connection > reviewed,
            changes
                .tools
                .iter()
                .filter(|(_, generation)| **generation > reviewed)
                .map(|(tool, _)| tool.clone())
                .collect(),
        )
    }
}

impl PluginRegistry {
    pub(crate) fn new(extensions: Store) -> Self {
        Self {
            approved: extensions.plugin_store(),
            extensions,
            #[cfg(unix)]
            verified_files: Arc::default(),
            #[cfg(all(test, unix))]
            file_verifications: Arc::default(),
        }
    }

    pub fn prepare(&self, folder: &Path) -> Result<PreparedPlugin, FolderError> {
        self.prepare_copy(folder, |id| self.registration_exists(id))
    }

    /// A bundle's path is provenance only. Approval uses the staged files even
    /// if the download is replaced or deleted before the review finishes.
    pub fn prepare_import(
        &self,
        path: &Path,
    ) -> Result<(PreparedPlugin, Option<PluginReview>), FolderError> {
        if !super::bundle::is_bundle(path) || !path.is_file() {
            return match self.prepare(path) {
                Ok(prepared) => Ok((prepared, None)),
                Err(FolderError::NameTaken(name)) => Err(self
                    .added_from(&name, path)
                    .map_or(FolderError::NameTaken(name), FolderError::AlreadyAdded)),
                Err(error) => Err(error),
            };
        }
        let origin = path.canonicalize()?;
        let extracted = super::folder::unpack_bundle(path)?;
        let mut prepared = self.prepare_copy(extracted.path(), |id| {
            self.extensions.registration_exists(id)
        })?;
        prepared.bundle_origin = Some(origin);
        let id = checked_id(&prepared.folder.name)?;
        let _approval = self.approved.lock_approvals(false)?;
        if !self.approved.registration_exists(&id)? {
            return Ok((prepared, None));
        }
        let record = self.read_record(&id)?;
        if record.removing.is_some() {
            return Err(removal_pending().into());
        }
        if !record.bundle {
            return Err(FolderError::Bundle(
                "A linked folder already uses this name. Update the folder instead.".into(),
            ));
        }
        let registry = self.approved.registry_dir()?;
        let before = self.read_copy(&registry, &id, false)?;
        let review = Self::review_update(&registry, &record, &before.folder, &mut prepared)?;
        Ok((prepared, Some(review)))
    }

    /// The display name of the linked plugin that was added from exactly this folder.
    fn added_from(&self, name: &str, folder: &Path) -> Option<String> {
        let folder = folder.canonicalize().ok()?;
        self.list()
            .ok()?
            .into_iter()
            .find(|plugin| {
                plugin.folder.name == name
                    && plugin.origin == folder
                    && !plugin.bundle
                    && !plugin.removal_pending
            })
            .map(|plugin| plugin.folder.display_name)
    }

    fn prepare_copy(
        &self,
        folder: &Path,
        registration_exists: impl FnOnce(&str) -> io::Result<bool>,
    ) -> Result<PreparedPlugin, FolderError> {
        let mut warnings = Vec::new();
        self.reap_abandoned_copies();
        let copy = PackageCopy::prepare_in(folder, &self.approved, |root, destination| {
            copy_plugin(root, destination, &mut warnings)
        })?;
        let mut folder = inspect(copy.path(), registration_exists)?;
        folder.warnings.extend(warnings);
        let revision = folder_digest(copy.path())?;
        Ok(PreparedPlugin {
            registry: self.approved.clone(),
            copy,
            bundle_origin: None,
            folder,
            revision,
            replacing: None,
            tool_changes: BTreeMap::new(),
        })
    }

    pub fn prepare_update(
        &self,
        name: &str,
    ) -> Result<(PreparedPlugin, PluginReview), FolderError> {
        let id = checked_id(name)?;
        check_reserved_name(name, &id)?;
        let registry = self.approved.registry_dir()?;
        let _approval = self.approved.lock_approvals(false)?;
        let record = self.read_record(&id)?;
        if record.removing.is_some() {
            return Err(removal_pending().into());
        }
        if record.bundle {
            return Err(FolderError::Bundle(
                "Choose a new bundle to review an update.".into(),
            ));
        }
        let before = self.read_copy(&registry, &id, false)?;
        drop(_approval);
        if before.folder.name != name {
            return Err(FolderError::Refused("The plugin is unavailable.".into()));
        }
        let mut prepared = self.prepare_copy(&record.origin, |candidate| {
            if candidate == id {
                return Ok(false);
            }
            self.registration_exists(candidate)
        })?;
        let _approval = self.approved.lock_approvals(false)?;
        let current = self.read_record(&id)?;
        if current.removing.is_some() {
            return Err(removal_pending().into());
        }
        if current.package != record.package {
            return Err(io::Error::other("The approval changed. Review the update again.").into());
        }
        let review = Self::review_update(&registry, &record, &before.folder, &mut prepared)?;
        Ok((prepared, review))
    }

    fn review_update(
        registry: &Path,
        record: &Record,
        before: &Folder,
        prepared: &mut PreparedPlugin,
    ) -> Result<PluginReview, FolderError> {
        if before.name != prepared.folder.name {
            return Err(FolderError::Refused(
                "The plugin name changed. Keep the approved name to update this plugin.".into(),
            ));
        }
        let package = registry.join(record.package.to_string());
        let changed_files = record.files.map_or(Ok(0), |files| {
            approved_files::changed_files(
                &package,
                prepared.copy.path(),
                &package.join(super::store::PACKAGE_DIR),
                files,
                record.bundle,
            )
        })?;
        // A paused plugin's review snapshot omits private connection details.
        let mut review = PluginReview::between(
            before,
            &prepared.folder,
            (
                &package.join(super::store::PACKAGE_DIR),
                prepared.copy.path(),
            ),
            changed_files,
            &record.connection_fingerprints,
        );
        if record.bundle {
            review.include_previous(before);
        }
        prepared.replacing = Some(record.package);
        prepared.tool_changes = review
            .servers
            .iter()
            .filter(|server| {
                !server.new_tools.is_empty()
                    || !server.changed_tools.is_empty()
                    || !server.removed_tools.is_empty()
            })
            .map(|server| {
                (
                    server.name.clone(),
                    ToolChanges {
                        added: server.new_tools.clone(),
                        changed: server
                            .changed_tools
                            .iter()
                            .chain(&server.removed_tools)
                            .cloned()
                            .collect(),
                    },
                )
            })
            .collect();
        Ok(review)
    }

    pub fn add(
        &self,
        prepared: PreparedPlugin,
        workspace: &crate::Workspace,
    ) -> Result<ApprovedPlugin, FolderError> {
        let _registry = self.extensions.lock_registry()?;
        let PreparedPlugin {
            registry,
            copy,
            bundle_origin,
            folder,
            revision,
            replacing,
            tool_changes,
        } = prepared;
        if registry != self.approved {
            return Err(io::Error::other("Choose the folder again in this workspace.").into());
        }
        let id = folder.name.replace('.', "-");
        check_reserved_name(&folder.name, &id)?;
        let mut previous = if let Some(generation) = replacing {
            let previous = self.read_record(&id)?;
            if previous.removing.is_some() {
                return Err(removal_pending().into());
            }
            if previous.package != generation {
                return Err(
                    io::Error::other("The approval changed. Review the update again.").into(),
                );
            }
            Some(previous)
        } else {
            None
        };
        if self.extensions.registration_exists(&id)?
            || (previous.is_none() && self.approved.registration_exists(&id)?)
        {
            return Err(FolderError::NameTaken(folder.name));
        }
        let registry = self.approved.registry_dir()?;
        let bundle = bundle_origin.is_some();
        let source_folder = (!bundle).then_some(copy.source());
        let files = approved_files::write(copy.staging(), copy.path(), source_folder)?;
        if folder_digest(copy.path())? != revision {
            return Err(io::Error::other("The copy changed. Choose the folder again.").into());
        }
        let bytes = serde_json::to_vec(&folder).map_err(io::Error::other)?;
        let mut review = File::create_new(copy.staging().join("review.json"))?;
        review.write_all(&bytes)?;
        review.sync_all()?;
        drop(review);
        let development = previous.as_ref().is_some_and(|record| record.development);
        let changes_pending = !approved_files::matches(
            copy.staging(),
            copy.path(),
            source_folder.filter(|_| !development),
            files,
        )
        .unwrap_or(false)
            || (development
                && !copy
                    .source()
                    .canonicalize()
                    .is_ok_and(|origin| origin == copy.source()));
        let mut ticket_providers = previous
            .as_ref()
            .map_or_else(Vec::new, |record| record.ticket_providers.clone());
        let mut prior_ticket_providers = Vec::new();
        let old = previous
            .as_ref()
            .map(|_| {
                let _approval = self.approved.lock_approvals(false)?;
                self.read_copy(&registry, &id, false)
            })
            .transpose()?;
        if let Some(old) = &old {
            add_ticket_providers(&mut prior_ticket_providers, &old.folder);
            add_ticket_providers(&mut ticket_providers, &old.folder);
        }
        let mut active_ticket_providers = Vec::new();
        add_ticket_providers(&mut active_ticket_providers, &folder);
        for provider in &active_ticket_providers {
            if !prior_ticket_providers.contains(provider)
                && crate::source::has_foreign_plugin_sources(
                    &workspace.connection,
                    &folder.name,
                    provider,
                )
                .map_err(io::Error::other)?
            {
                return Err(FolderError::Refused(format!(
                    "A saved ticket source already uses {provider:?}. Remove that connection or choose another plugin name."
                )));
            }
        }
        add_ticket_providers(&mut ticket_providers, &folder);
        let connection_fingerprints = folder
            .servers
            .iter()
            .map(|server| (server.name.clone(), connection_fingerprint(server)))
            .collect::<BTreeMap<_, _>>();
        let permission_generation = previous
            .as_ref()
            .map_or(Some(1), |record| {
                record.permission_generation.checked_add(1)
            })
            .ok_or_else(|| io::Error::other("This plugin has too many saved approvals."))?;
        let mut permission_changes = BTreeMap::new();
        if let Some(previous) = &previous {
            permission_changes.clone_from(&previous.permission_changes);
            for (server, changes) in &tool_changes {
                let retired = &mut permission_changes.entry(server.clone()).or_default().tools;
                for tool in changes.changed.iter().chain(&changes.added) {
                    retired.insert(tool.clone(), permission_generation);
                }
            }
            // Reusing a server name after its destination changed or after it
            // disappeared must not revive grants, even if its old manifest returns.
            for (server, fingerprint) in &previous.connection_fingerprints {
                if connection_fingerprints.get(server) != Some(fingerprint) {
                    permission_changes
                        .entry(server.clone())
                        .or_default()
                        .connection = permission_generation;
                }
            }
        }
        let _approval = self.approved.lock_approvals(true)?;
        let mut connector_rebinds = BTreeMap::new();
        if let Some(old) = &old {
            for (server, fingerprint) in &connection_fingerprints {
                if old.connection_fingerprints.get(server) == Some(fingerprint)
                    && let Some(binding) = workspace
                        .folder_connector_rebind_candidate(old, server)
                        .map_err(io::Error::other)?
                {
                    connector_rebinds.insert(server.clone(), binding);
                }
            }
        }
        let retired_packages = previous.as_ref().map_or_else(Vec::new, |previous| {
            let mut retired = previous.retired_packages.clone();
            retired.push(previous.package);
            retired
        });
        let mut record = Record {
            package: copy.plugin_generation()?,
            retired_packages,
            removing: None,
            ticket_providers,
            origin: bundle_origin.unwrap_or_else(|| copy.source().to_owned()),
            bundle,
            revision,
            warnings: folder.warnings.clone(),
            files: Some(files),
            review: Some(Sha256::digest(&bytes).into()),
            development,
            connection_fingerprints,
            tool_changes,
            permission_generation,
            permission_changes,
            connector_rebinds,
        };
        let destination = registry.join(record.package.to_string());
        let staged_record = self
            .approved
            .stage_record(&id, &serde_json::to_vec(&record).map_err(io::Error::other)?)?;
        if let Some(previous) = &mut previous {
            // Keep the incoming package recoverable if this process exits
            // after the rename but before replacing the approval record.
            previous.retired_packages.push(record.package);
            self.write_record(&id, previous)?;
        }
        if changes_pending && !development {
            File::create_new(plugin_pause_marker(&registry, record.package))?.sync_all()?;
        }
        let installed = destination.join(super::store::PACKAGE_DIR);
        if let Err(error) = copy.publish(&destination) {
            let _ = fs::remove_file(plugin_pause_marker(&registry, record.package));
            return Err(error.into());
        }
        if let Err(error) = staged_record.commit() {
            drop(_approval);
            let _ = remove_unpublished_plugin_copy(&destination);
            let _ = fs::remove_file(plugin_pause_marker(&registry, record.package));
            return Err(error.into());
        }
        drop(_approval);
        if previous.is_some() {
            self.end_plugin_wait(&folder.name);
            match self.approved.lock_programs(&id, true) {
                Ok(stopped) => {
                    let package_count = record.retired_packages.len();
                    record.retired_packages.retain(|generation| {
                        remove_approved_package(&registry, *generation).is_err()
                    });
                    drop(stopped);
                    if record.retired_packages.len() != package_count {
                        let result = self
                            .approved
                            .lock_approvals(true)
                            .and_then(|_approval| self.write_record(&id, &record));
                        if let Err(error) = result {
                            tracing::warn!(error_kind = ?error.kind(), plugin_id = id, "could not record retired plugin cleanup");
                        }
                    }
                }
                Err(error) => {
                    // The approval is already committed. Keep the old files if
                    // any process could still be using them.
                    tracing::warn!(error_kind = ?error.kind(), plugin_id = id, "kept previous plugin package while programs stopped");
                }
            }
        }
        Ok(ApprovedPlugin {
            folder,
            installed: if record.development && !changes_pending {
                record.origin.clone()
            } else {
                installed.clone()
            },
            approved_copy: installed,
            origin: record.origin,
            bundle: record.bundle,
            revision: record.revision,
            development: record.development,
            changes_pending,
            changed_at: changed_at(&registry, record.package),
            name_reserved: false,
            connection_fingerprints: record.connection_fingerprints,
            removal_pending: false,
            tool_changes: record.tool_changes,
            permission_generation: record.permission_generation,
            permission_changes: record.permission_changes,
            connector_rebinds: record.connector_rebinds,
            generation: record.package,
        }
        .with_launch_paths(&registry))
    }

    fn reap_abandoned_copies(&self) {
        let result = self.approved.reap_plugin_copies(|id, referenced| {
            let record = self.read_record(id)?;
            referenced.insert(record.package);
            referenced.extend(record.retired_packages);
            Ok(())
        });
        if let Err(error) = result {
            tracing::debug!(error_kind = ?error.kind(), "could not reclaim abandoned plugin copies");
        }
    }

    pub fn look(&self) -> Result<Vec<ApprovedPlugin>, FolderError> {
        self.reap_abandoned_copies();
        let plugins = self.list()?;
        for plugin in &plugins {
            if plugin.changes_pending && !plugin.removal_pending {
                self.end_plugin_wait(&plugin.folder.name);
            }
        }
        Ok(plugins)
    }

    pub fn develop(&self, name: &str, enabled: bool) -> Result<ApprovedPlugin, FolderError> {
        let id = checked_id(name)?;
        check_reserved_name(name, &id)?;
        let _registry = self.extensions.lock_registry()?;
        let registry = self.approved.registry_dir()?;
        let approval = self.approved.lock_approvals(true)?;
        let mut record = self.read_record(&id)?;
        if record.removing.is_some() {
            return Err(removal_pending().into());
        }
        let before = self.read_copy(&registry, &id, false)?;
        if before.folder.name != name {
            return Err(FolderError::Refused("The plugin is unavailable.".into()));
        }
        if record.bundle {
            return Err(FolderError::Bundle(
                "Development mode requires a linked folder.".into(),
            ));
        }
        if enabled && record.origin.canonicalize()? != record.origin {
            return Err(io::Error::other("The original folder was moved or replaced.").into());
        }
        record.development = enabled;
        self.write_record(&id, &record)?;
        let updated = self.read(&registry, &id)?;
        drop(approval);
        self.end_plugin_wait(name);
        Ok(updated)
    }

    pub(super) fn removal_snapshot(
        &self,
        name: &str,
    ) -> Result<(ApprovedPlugin, Vec<String>), Error> {
        let id = checked_id(name).map_err(removal_error)?;
        let registry = self.approved.registry_dir().map_err(removal_error)?;
        let _approval = self.approved.lock_approvals(false).map_err(removal_error)?;
        self.read_for_removal(&registry, &id, name)
            .map(|(plugin, record)| (plugin, record.ticket_providers))
    }

    fn read_for_removal(
        &self,
        registry: &Path,
        id: &str,
        name: &str,
    ) -> Result<(ApprovedPlugin, Record), Error> {
        let mut record = self.read_record(id).map_err(removal_error)?;
        let plugin = self.read_copy(registry, id, false).map_err(removal_error)?;
        if plugin.folder.name != name {
            return Err(Error::Chat("The plugin is unavailable.".into()));
        }
        add_ticket_providers(&mut record.ticket_providers, &plugin.folder);
        // A legacy reserved approval can have no review or readable MCP
        // declaration. Its ticket provider still uses the normalized plugin
        // ID, and cleanup checks the connection's saved owner separately.
        if plugin.name_reserved
            && !record
                .ticket_providers
                .iter()
                .any(|provider| provider == id)
        {
            record.ticket_providers.push(id.to_owned());
        }
        Ok((plugin, record))
    }

    pub(super) fn remove(
        &self,
        name: &str,
        confirm: impl FnOnce(&ApprovedPlugin, &[String]) -> Result<(), Error>,
        unlink: impl FnOnce(&[String]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let id = checked_id(name).map_err(removal_error)?;
        // Keep this name reserved through all cleanup. An update or add must
        // never race the delete of the name-based data folder.
        let _registry = self.extensions.lock_registry().map_err(removal_error)?;
        let registry = self.approved.registry_dir().map_err(removal_error)?;
        let approval = self.approved.lock_approvals(true).map_err(removal_error)?;
        let (plugin, mut record) = self.read_for_removal(&registry, &id, name)?;
        confirm(&plugin, &record.ticket_providers)?;
        if record.removing.is_none() {
            // Recovery only needs the name, generation, and ticket providers.
            // Keep those in the record after revoking the approval even if
            // cleanup removes part or all of the installed copy.
            record.removing = Some(Removal::Name(plugin.folder.name));
            record.warnings.clear();
            record.connection_fingerprints.clear();
            record.tool_changes.clear();
            self.write_record(&id, &record).map_err(removal_error)?;
        }
        // Program shutdown and key writers may need the approval lock.
        drop(approval);
        self.end_for_removal(name).map_err(removal_error)?;
        // Launches in another ticketd process observe revocation and release
        // this lease only after their owned program has stopped.
        let programs = self.approved.lock_programs(&id, true).map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut {
                removal_error("The plugin's programs are still stopping. Try removing it again.")
            } else {
                removal_error(error)
            }
        })?;
        drop(programs);
        remove_if_present(fs::remove_file(self.approved.program_lock_path(&id)))
            .map_err(removal_error)?;
        unlink(&record.ticket_providers)?;
        self.remove_program_data(name).map_err(removal_error)?;
        for generation in record.retired_packages.into_iter().chain([record.package]) {
            remove_approved_package(&registry, generation).map_err(removal_error)?;
        }
        let _approval = self.approved.lock_approvals(true).map_err(removal_error)?;
        self.approved.remove_record(&id).map_err(removal_error)
    }

    pub fn with_current<T>(
        &self,
        plugin: &ApprovedPlugin,
        use_approval: impl FnOnce() -> T,
    ) -> Result<Option<T>, FolderError> {
        Ok(self.approval_lease(plugin)?.map(|_approval| use_approval()))
    }

    pub fn approval_lease(
        &self,
        plugin: &ApprovedPlugin,
    ) -> Result<Option<ApprovalLease>, FolderError> {
        let file = self.approved.lock_approvals(false)?;
        let id = plugin.folder.name.replace('.', "-");
        let bytes = match self.approved.read_record(&id) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let record: Record = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let registry = self.approved.registry_dir()?;
        Ok((record.revision == plugin.revision
            && record.package == plugin.generation
            && !self.paused(&registry, &id, &record))
        .then_some(ApprovalLease { _file: file }))
    }

    pub fn list(&self) -> Result<Vec<ApprovedPlugin>, FolderError> {
        let files = self.approved.record_files()?;
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let _approval = self.approved.lock_approvals(false)?;
        let registry = self.approved.registry_dir()?;
        Ok(files
            .into_keys()
            .filter_map(|path| {
                let id = path.file_stem()?.to_str()?;
                match self.read(&registry, id) {
                    Ok(plugin) => Some(plugin),
                    Err(error) => {
                        log_damaged_approval(id, &error);
                        None
                    }
                }
            })
            .collect())
    }

    /// Classify a path using approval metadata, including an edited or missing origin.
    pub fn has_approved_folder(&self, path: &Path) -> Result<bool, FolderError> {
        Ok(!self
            .check_records(&super::CheckTarget::Folder(path.to_owned()))?
            .is_empty())
    }

    pub fn has_check_name(&self, name: &str) -> Result<bool, FolderError> {
        let Some(id) = self
            .check_records(&super::CheckTarget::Name(name.to_owned()))?
            .pop()
        else {
            return Ok(false);
        };
        // A registration key folds dots into hyphens. Compare the actual installed
        // name before treating a missing "example.zip" as a live check.
        let _approval = self.approved.lock_approvals(false)?;
        let record = self.read_record(&id)?;
        let installed = self
            .approved
            .registry_dir()?
            .join(record.package.to_string())
            .join(super::store::PACKAGE_DIR);
        Ok(super::folder::manifest_name(&installed).as_deref() == Some(name))
    }

    pub fn for_check(&self, target: &super::CheckTarget) -> Result<ApprovedPlugin, FolderError> {
        let registry = self.approved.registry_dir()?;
        let _approval = self.approved.lock_approvals(false)?;
        let matches = self.check_records(target)?;
        let id = match matches.as_slice() {
            [id] => id,
            [] => {
                return Err(FolderError::Refused(
                    "Add the plugin in Settings → Plugins before running an installed check."
                        .into(),
                ));
            }
            _ => {
                return Err(FolderError::Refused(
                    "This folder matches several approvals. Check by the plugin's name.".into(),
                ));
            }
        };
        let plugin = self.read_copy(&registry, id, true)?;
        if let super::CheckTarget::Name(name) = target
            && plugin.folder.name != *name
        {
            return Err(FolderError::Refused(
                "Use the exact plugin name shown in plugin.json.".into(),
            ));
        }
        Ok(plugin)
    }

    fn check_records(&self, target: &super::CheckTarget) -> Result<Vec<String>, FolderError> {
        match target {
            super::CheckTarget::Name(name) => {
                let id = name.replace('.', "-");
                Ok(
                    if valid_plugin_id(&id) && self.approved.registration_exists(&id)? {
                        vec![id]
                    } else {
                        Vec::new()
                    },
                )
            }
            super::CheckTarget::Folder(path) => {
                let canonical = path.canonicalize().ok();
                let files = self.approved.record_files()?;
                if files.is_empty() {
                    return Ok(Vec::new());
                }
                let registry = self.approved.registry_dir()?;
                let mut matches = Vec::new();
                let mut damaged = Vec::new();
                for (file, bytes) in files {
                    let Some(id) = file.file_stem().and_then(|id| id.to_str()) else {
                        continue;
                    };
                    let record: Record = match serde_json::from_slice(&bytes) {
                        Ok(record) => record,
                        Err(error) => {
                            let error = FolderError::Storage(io::Error::other(error));
                            log_damaged_approval(id, &error);
                            damaged.push(id.to_owned());
                            continue;
                        }
                    };
                    let installed = registry
                        .join(record.package.to_string())
                        .join(super::store::PACKAGE_DIR);
                    let matches_path =
                        |saved: &Path| saved == path || canonical.as_deref() == Some(saved);
                    if matches_path(&installed) || (!record.bundle && matches_path(&record.origin))
                    {
                        matches.push(id.to_owned());
                    }
                }
                if !damaged.is_empty()
                    && canonical
                        .as_deref()
                        .and_then(super::folder::manifest_name)
                        .map(|name| name.replace('.', "-"))
                        .is_some_and(|id| damaged.contains(&id))
                {
                    return Err(FolderError::Storage(io::Error::other(
                        "The folder's plugin approval could not be read. Check its approval in Settings → Plugins.",
                    )));
                }
                Ok(matches)
            }
        }
    }

    pub(super) fn program_entry(
        &self,
        plugin: &str,
        server: &str,
        revision: &str,
    ) -> Result<ServerEntry, StartError> {
        let id = plugin.replace('.', "-");
        if !valid_plugin_id(&id) {
            return Err(StartError::NotApproved);
        }
        let registry = self
            .approved
            .registry_dir()
            .map_err(|_| StartError::NotApproved)?;
        let _approval = self
            .approved
            .lock_approvals(false)
            .map_err(|_| StartError::NotApproved)?;
        self.read_program_record(&registry, &id, plugin, revision, false)?
            .folder
            .servers
            .into_iter()
            .find(|entry| entry.name == server && entry.program().is_some())
            .ok_or(StartError::MissingServer)
    }

    pub(super) fn approved_program(
        &self,
        plugin: &str,
        server: &str,
        revision: &str,
    ) -> Result<(ApprovedPlugin, ProgramDescriptor, File, File, PathBuf), StartError> {
        let id = plugin.replace('.', "-");
        if !valid_plugin_id(&id) {
            return Err(StartError::NotApproved);
        }
        let registry = self
            .approved
            .registry_dir()
            .map_err(|_| StartError::NotApproved)?;
        let approval = self
            .approved
            .lock_approvals(false)
            .map_err(|_| StartError::NotApproved)?;
        let approved = self.read_program_record(&registry, &id, plugin, revision, true)?;
        let descriptor = approved
            .folder
            .servers
            .iter()
            .find(|entry| entry.name == server)
            .and_then(ServerEntry::program)
            .cloned()
            .ok_or(StartError::MissingServer)?;
        let running = self
            .approved
            .lock_programs(&id, false)
            .map_err(|_| StartError::NotApproved)?;
        let data = super::program_launch::data_folder(&registry, &id)
            .map_err(|_| StartError::NotStarted("The plugin data folder is unavailable.".into()))?;
        Ok((approved, descriptor, approval, running, data))
    }

    fn read_program_record(
        &self,
        registry: &Path,
        id: &str,
        plugin: &str,
        revision: &str,
        verify: bool,
    ) -> Result<ApprovedPlugin, StartError> {
        let approval = self
            .read_copy(registry, id, verify)
            .map_err(|_| StartError::NotApproved)?;
        if approval.folder.name != plugin
            || approval.revision != revision
            || approval.changes_pending
        {
            return Err(StartError::NotApproved);
        }
        Ok(approval)
    }

    pub(crate) fn program_approval_current(
        &self,
        plugin: &str,
        revision: &str,
        generation: Uuid,
    ) -> bool {
        self.lock_current_program(plugin, revision, generation, None)
            .is_some()
    }

    pub(super) fn lock_current_program(
        &self,
        plugin: &str,
        revision: &str,
        generation: Uuid,
        development: Option<bool>,
    ) -> Option<File> {
        let approval = self.approved.lock_approvals(false).ok()?;
        let id = plugin.replace('.', "-");
        if !valid_plugin_id(&id) {
            return None;
        }
        let registry = self.approved.registry_dir().ok()?;
        let record = self.read_record(&id).ok()?;
        (record.revision == revision
            && record.package == generation
            && development.is_none_or(|enabled| record.development == enabled)
            && !self.program_paused(&registry, &id, &record, false))
        .then_some(approval)
    }

    /// A monitor can observe a published revocation without waiting for an
    /// unrelated approval writer. No request can send without a shared lock.
    pub(super) fn watch_program(
        &self,
        plugin: &str,
        revision: &str,
        generation: Uuid,
        development: bool,
        verify_files: bool,
    ) -> bool {
        let id = plugin.replace('.', "-");
        let check = || -> io::Result<bool> {
            let approval = if verify_files {
                self.approved.try_lock_approvals()?
            } else {
                None
            };
            let registry = self.approved.registry_dir()?;
            let record = self.read_record(&id)?;
            Ok(record.revision == revision
                && record.package == generation
                && record.development == development
                && !self.pause_requested(&registry, &id, &record)
                && (approval.is_none() || !self.program_paused(&registry, &id, &record, true)))
        };
        valid_plugin_id(&id) && check().unwrap_or(false)
    }

    /// The caller holds this store's approval lock across the local commit.
    pub(crate) fn current_program_while_locked(
        &self,
        plugin: &str,
        revision: &str,
        generation: Uuid,
    ) -> io::Result<bool> {
        let id = plugin.replace('.', "-");
        if !valid_plugin_id(&id) {
            return Ok(false);
        }
        let registry = self.approved.registry_dir()?;
        let record = match self.read_record(&id) {
            Ok(record) => record,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        Ok(record.revision == revision
            && record.package == generation
            && !self.paused(&registry, &id, &record))
    }

    /// The most recent complete listing for this approved server. Callers may
    /// use it offline for discovery, but must check the live shape to dispatch.
    pub fn cached_program_tools(
        &self,
        plugin: &str,
        server: &str,
        revision: &str,
    ) -> Result<Vec<rmcp::model::Tool>, StartError> {
        let record = self.program_record(plugin, revision)?;
        if !self.program_approval_current(plugin, revision, record.package) {
            return Err(StartError::NotApproved);
        }
        self.read_program_tools(record.package, server)
    }

    pub(crate) fn cached_source_program_tools(
        &self,
        plugin: &str,
        server: &str,
        approval: (&str, Uuid),
        connection: &str,
        settings: &std::collections::BTreeMap<String, String>,
    ) -> Result<Vec<rmcp::model::Tool>, StartError> {
        let record = self.program_record(plugin, approval.0)?;
        if record.package != approval.1 {
            return Err(StartError::NotApproved);
        }
        // This list is a hint. Reservation holds the approval gate, and the
        // program checks live approval and capabilities before the send.
        let key = Self::source_tool_cache_key(server, connection, settings);
        self.read_program_tools(record.package, &key)
    }

    fn read_program_tools(
        &self,
        generation: Uuid,
        key: &str,
    ) -> Result<Vec<rmcp::model::Tool>, StartError> {
        let path = self.program_tools_path(generation, key)?;
        match File::open(path) {
            Ok(file) => serde_json::from_reader(std::io::BufReader::new(file)).map_err(|_| {
                StartError::NotStarted("The saved tool list could not be read.".into())
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(_) => Err(StartError::NotStarted(
                "The saved tool list is unavailable.".into(),
            )),
        }
    }

    pub(crate) fn source_tool_cache_key(
        server: &str,
        connection: &str,
        settings: &std::collections::BTreeMap<String, String>,
    ) -> String {
        // The path hashes this key. Only plain settings contribute, never keys.
        format!("{server}\0{connection}\0{settings:?}")
    }

    /// Remember the complete list observed during a verified sign-in.
    pub fn remember_program_tools(
        &self,
        plugin: &ApprovedPlugin,
        server: &str,
        tools: &[rmcp::model::Tool],
    ) {
        let _ = self.with_current(plugin, || {
            self.save_program_tools(plugin.generation, server, tools)
        });
    }

    pub(super) fn save_program_tools(
        &self,
        generation: Uuid,
        server: &str,
        tools: &[rmcp::model::Tool],
    ) {
        let result = (|| -> io::Result<()> {
            let path = self
                .program_tools_path(generation, server)
                .map_err(io::Error::other)?;
            let parent = path
                .parent()
                .ok_or_else(|| io::Error::other("missing plugin approval"))?;
            let file = tempfile::NamedTempFile::new_in(parent)?;
            serde_json::to_writer(file.as_file(), tools).map_err(io::Error::other)?;
            file.as_file().sync_all()?;
            file.persist(path).map_err(|error| error.error)?;
            Ok(())
        })();
        if let Err(error) = result {
            tracing::debug!(error_kind = ?error.kind(), "could not save a plugin tool list");
        }
    }

    fn program_tools_path(&self, generation: Uuid, server: &str) -> Result<PathBuf, StartError> {
        use sha2::{Digest, Sha256};

        let registry = self
            .approved
            .registry_dir()
            .map_err(|_| StartError::NotApproved)?;
        let package = registry.join(generation.to_string());
        if package.canonicalize().ok().as_ref() != Some(&package) {
            return Err(StartError::NotApproved);
        }
        let key = Sha256::digest(server.as_bytes());
        Ok(package.join(format!("tools-{key:x}.json")))
    }

    fn program_record(&self, plugin: &str, revision: &str) -> Result<Record, StartError> {
        let id = plugin.replace('.', "-");
        if !valid_plugin_id(&id) || reserved_id(&id) {
            return Err(StartError::NotApproved);
        }
        let record = self.read_record(&id).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                StartError::NotApproved
            } else {
                StartError::NotStarted(format!("The plugin approval could not be read: {error}"))
            }
        })?;
        if record.revision != revision || record.removing.is_some() {
            return Err(StartError::NotApproved);
        }
        Ok(record)
    }

    /// Called after removing a plugin approval and ending its processes.
    fn remove_program_data(&self, plugin: &str) -> Result<(), FolderError> {
        let id = plugin.replace('.', "-");
        if !valid_plugin_id(&id) {
            return Err(io::Error::other("Invalid plugin name.").into());
        }
        let registry = self.approved.registry_dir()?;
        let parent = registry.join("plugin-data");
        let data = parent.join(id);
        match data.symlink_metadata() {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            result => {
                result?;
            }
        }
        if data.canonicalize()? != data {
            return Err(io::Error::other("The plugin data folder was moved or replaced.").into());
        }
        fs::remove_dir_all(data)?;
        Ok(())
    }

    fn registration_exists(&self, id: &str) -> io::Result<bool> {
        Ok(self.extensions.registration_exists(id)? || self.approved.registration_exists(id)?)
    }

    fn read_record(&self, id: &str) -> io::Result<Record> {
        serde_json::from_slice(&self.approved.read_record(id)?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn write_record(&self, id: &str, record: &Record) -> io::Result<()> {
        let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
        self.approved.stage_record(id, &bytes)?.commit()
    }

    fn read(&self, registry: &Path, id: &str) -> Result<ApprovedPlugin, FolderError> {
        Ok(self
            .read_copy(registry, id, false)?
            .with_launch_paths(registry))
    }

    fn approved_files_match(&self, registry: &Path, record: &Record) -> io::Result<bool> {
        let package = registry.join(record.package.to_string());
        let installed = package.join(super::store::PACKAGE_DIR);
        if installed.canonicalize()? != installed {
            return Ok(false);
        }
        match record.files {
            Some(files) => {
                approved_files::matches(&package, &installed, record.watched_folder(), files)
            }
            None => Ok(folder_digest(&installed)? == record.revision),
        }
    }

    fn program_paused(&self, registry: &Path, id: &str, record: &Record, monitoring: bool) -> bool {
        #[cfg(unix)]
        if !record.development
            && let Some(expected) = record.files
        {
            if self.pause_requested(registry, id, record) {
                return true;
            }
            let files = self
                .verified_files
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .entry(id.to_owned())
                .or_default()
                .clone();
            let mut verified = files.lock().unwrap_or_else(|error| error.into_inner());
            let package = registry.join(record.package.to_string());
            let origin = record.watched_folder();
            if let Some(files) = &verified.files {
                if monitoring
                    && files.is_for(&package, origin, expected)
                    && verified
                        .checked
                        .is_some_and(|checked| checked.elapsed() < Duration::from_millis(450))
                {
                    return self.pause_requested(registry, id, record);
                }
                if files.unchanged(&package, origin, expected) {
                    verified.checked = Some(Instant::now());
                    return self.pause_requested(registry, id, record);
                }
            }
            let snapshot = approved_files::VerifiedFiles::capture(
                &package,
                &package.join(super::store::PACKAGE_DIR),
                origin,
                expected,
            )
            .ok();
            #[cfg(test)]
            self.file_verifications.fetch_add(1, Ordering::Relaxed);
            let paused = self.paused(registry, id, record);
            verified.files =
                snapshot.filter(|files| !paused && files.unchanged(&package, origin, expected));
            verified.checked = Some(Instant::now());
            return paused;
        }
        let _ = monitoring;
        self.paused(registry, id, record)
    }

    #[cfg(all(test, unix))]
    pub(super) fn file_verifications(&self) -> usize {
        self.file_verifications.load(Ordering::Relaxed)
    }

    fn pause_requested(&self, registry: &Path, id: &str, record: &Record) -> bool {
        reserved_id(id)
            || record.removing.is_some()
            || (!record.development
                && !matches!(
                    plugin_pause_marker(registry, record.package).try_exists(),
                    Ok(false)
                ))
    }

    // The generation-specific marker survives a restart and keeps a plugin paused
    // even if the folder is subsequently restored before somebody reviews it.
    // Callers hold the approval lock, so a marker cannot race a new generation.
    fn paused(&self, registry: &Path, id: &str, record: &Record) -> bool {
        if self.pause_requested(registry, id, record) {
            return true;
        }
        if self.approved_files_match(registry, record).unwrap_or(false)
            && (!record.development
                || record
                    .origin
                    .canonicalize()
                    .is_ok_and(|origin| origin == record.origin))
        {
            return false;
        }
        if !record.development {
            let _ = File::create_new(plugin_pause_marker(registry, record.package))
                .and_then(|file| file.sync_all());
        }
        true
    }

    fn read_copy(
        &self,
        registry: &Path,
        id: &str,
        require_approved: bool,
    ) -> Result<ApprovedPlugin, FolderError> {
        let record = self.read_record(id)?;
        let package = registry.join(record.package.to_string());
        let installed = package.join(super::store::PACKAGE_DIR);
        let name_reserved = reserved_id(id);
        let changes_pending = name_reserved || self.paused(registry, id, &record);
        if require_approved && changes_pending {
            check_reserved_name(id, id)?;
            return Err(
                io::Error::other("Review the plugin changes in Settings → Plugins.").into(),
            );
        }
        let mut folder = if let Some(folder) = &record.removing {
            folder.folder()
        } else if changes_pending {
            if let Some(expected) = record.review {
                let bytes = fs::read(package.join("review.json"))?;
                let hash: [u8; 32] = Sha256::digest(&bytes).into();
                if hash != expected {
                    return Err(io::Error::other("The approved plugin review changed.").into());
                }
                serde_json::from_slice(&bytes).map_err(io::Error::other)?
            } else {
                self.inspect_installed(&installed, &record)
                    .or_else(|error| {
                        if name_reserved
                            && let Some(name) = super::folder::manifest_name(&installed)
                        {
                            return Ok(Removal::Name(name).folder());
                        }
                        Err(error)
                    })?
            }
        } else {
            self.inspect_installed(&installed, &record)?
        };
        restore_declared_paths(&mut folder, &record.origin);
        if folder.name.replace('.', "-") != id {
            return Err(io::Error::other("The plugin name no longer matches the approval.").into());
        }
        if name_reserved {
            for server in &mut folder.servers {
                server.descriptor = None;
            }
        }
        Ok(ApprovedPlugin {
            folder,
            installed: if record.development && !changes_pending {
                record.origin.clone()
            } else {
                installed.clone()
            },
            approved_copy: installed,
            origin: record.origin,
            bundle: record.bundle,
            revision: record.revision,
            development: record.development,
            changes_pending,
            changed_at: changed_at(registry, record.package),
            name_reserved,
            connection_fingerprints: record.connection_fingerprints,
            removal_pending: record.removing.is_some(),
            tool_changes: record.tool_changes,
            permission_generation: record.permission_generation,
            permission_changes: record.permission_changes,
            connector_rebinds: record.connector_rebinds,
            generation: record.package,
        })
    }

    fn inspect_installed(&self, installed: &Path, record: &Record) -> Result<Folder, FolderError> {
        let mut folder = inspect_approved(installed)?;
        folder.warnings.clone_from(&record.warnings);
        Ok(folder)
    }
}

// Older review snapshots stored paths expanded against the chosen folder.
fn restore_declared_paths(folder: &mut Folder, origin: &Path) {
    let relative = |path: &str| {
        Path::new(path).strip_prefix(origin).ok().map(|path| {
            format!(
                "./{}",
                path.display()
                    .to_string()
                    .replace(std::path::MAIN_SEPARATOR, "/")
            )
        })
    };
    for program in folder
        .servers
        .iter_mut()
        .filter_map(|server| server.program.as_mut())
    {
        if let Some(command) = relative(&program.command) {
            program.command = command;
        }
        if let Some(cwd) = program.cwd.as_deref().and_then(relative) {
            program.cwd = Some(cwd);
        }
    }
}

pub(super) fn connection_fingerprint(server: &ServerEntry) -> [u8; 32] {
    let mut digest = Sha256::new();
    let mut field = |value: &[u8]| {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value);
    };
    if let Some(remote) = server.remote() {
        field(b"remote");
        field(remote.endpoint().as_str().as_bytes());
        let mut headers = remote.headers().keys().collect::<Vec<_>>();
        headers.sort_by_key(|name| name.as_str());
        for name in headers {
            field(b"header");
            field(name.as_str().as_bytes());
            for value in remote.headers().get_all(name) {
                field(b"value");
                field(value.as_bytes());
            }
        }
    } else {
        field(b"program");
    }
    for setting in &server.sign_in_fields {
        field(b"setting");
        field(setting.key.as_bytes());
        field(&[u8::from(setting.secret)]);
        field(setting.header().unwrap_or_default().as_bytes());
    }
    digest.finalize().into()
}

fn add_ticket_providers(providers: &mut Vec<String>, folder: &Folder) {
    for tickets in folder
        .servers
        .iter()
        .filter_map(|entry| entry.tickets.as_ref())
    {
        if !providers.contains(&tickets.id) {
            providers.push(tickets.id.clone());
        }
    }
}

fn removal_pending() -> io::Error {
    io::Error::other("Finish removing this plugin in Settings → Plugins.")
}

fn removal_error(error: impl std::fmt::Display) -> Error {
    Error::Chat(format!("Could not remove the plugin. {error}"))
}

fn remove_approved_package(registry: &Path, generation: Uuid) -> io::Result<()> {
    let package = registry.join(generation.to_string());
    match package.symlink_metadata() {
        Ok(metadata) => {
            super::store::package_entry(&metadata)?;
            if !metadata.is_dir() {
                return Err(io::Error::other(
                    "The approved package folder was replaced.",
                ));
            }
            remove_if_present(fs::remove_dir_all(package))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error),
    }
    remove_if_present(fs::remove_file(plugin_pause_marker(registry, generation)))
}

fn remove_if_present(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn checked_id(name: &str) -> Result<String, FolderError> {
    let id = name.replace('.', "-");
    if valid_plugin_id(&id) {
        Ok(id)
    } else {
        Err(FolderError::Refused("Invalid plugin name.".into()))
    }
}

fn log_damaged_approval(id: &str, error: &FolderError) {
    let error_kind = match error {
        FolderError::Bundle(_) => "bundle",
        FolderError::Refused(_) => "refused",
        FolderError::NameTaken(_) => "name_taken",
        FolderError::AlreadyAdded(_) => "already_added",
        FolderError::NothingToUse(_) => "nothing_to_use",
        FolderError::Storage(_) => "storage",
    };
    let plugin_id = valid_plugin_id(id).then_some(id);
    tracing::warn!(error_kind, plugin_id, "could not load a plugin approval");
}

fn valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}
