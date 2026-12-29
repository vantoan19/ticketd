use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Folder, FolderError, ProgramDescriptor, ServerEntry, StartError, approved_files,
    folder::inspect,
    paths::copy_plugin,
    store::{PackageCopy, Store, folder_digest, remove_package},
};

/// Device-local Agent Plugins approvals. Shares copying and locking with
/// source extensions, whose existing registration files keep their format.
#[derive(Clone)]
pub struct PluginRegistry {
    extensions: Store,
    pub(super) approved: Store,
}

pub struct PreparedPlugin {
    registry: Store,
    copy: PackageCopy,
    folder: Folder,
    revision: String,
}

impl PreparedPlugin {
    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    pub fn origin(&self) -> &Path {
        self.copy.source()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ApprovedPlugin {
    pub folder: Folder,
    pub origin: PathBuf,
    pub revision: String,
    #[serde(skip)]
    pub installed: PathBuf,
    #[serde(skip)]
    pub(crate) generation: Uuid,
}

impl ApprovedPlugin {
    /// Identifies the exact approved install, including an identical folder added again.
    pub fn approval_id(&self) -> String {
        format!("{}@{}", self.revision, self.generation)
    }
}

#[derive(Serialize, Deserialize)]
struct Record {
    package: Uuid,
    origin: PathBuf,
    revision: String,
    warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<[u8; 32]>,
}

impl PluginRegistry {
    pub(crate) fn new(extensions: Store) -> Self {
        Self {
            approved: extensions.plugin_store(),
            extensions,
        }
    }

    pub fn prepare(&self, folder: &Path) -> Result<PreparedPlugin, FolderError> {
        let mut warnings = Vec::new();
        let copy = PackageCopy::prepare_with(folder, |root, destination| {
            copy_plugin(root, destination, &mut warnings)
        })?;
        let mut folder = inspect(copy.path(), |id| self.registration_exists(id))?;
        folder.warnings.extend(warnings);
        Self::populate_program_paths(&mut folder, copy.source());
        let revision = folder_digest(copy.path())?;
        Ok(PreparedPlugin {
            registry: self.approved.clone(),
            copy,
            folder,
            revision,
        })
    }

    pub fn add(&self, prepared: PreparedPlugin) -> Result<ApprovedPlugin, FolderError> {
        let _registry = self.extensions.lock_registry()?;
        let PreparedPlugin {
            registry,
            copy,
            folder,
            revision,
        } = prepared;
        if registry != self.approved {
            return Err(io::Error::other("Choose the folder again in this workspace.").into());
        }
        let id = folder.name.replace('.', "-");
        if self.registration_exists(&id)? {
            return Err(FolderError::Refused(format!(
                "A plugin or ticket source already uses {:?}. Choose another name.",
                folder.name
            )));
        }
        if folder_digest(copy.path())? != revision {
            return Err(io::Error::other("The copy changed. Choose the folder again.").into());
        }
        let registry = self.approved.registry_dir()?;
        let _approval = self.approved.lock_approvals(true)?;
        let mut record = Record {
            package: Uuid::new_v4(),
            origin: copy.source().to_owned(),
            revision,
            warnings: folder.warnings.clone(),
            files: None,
        };
        let destination = registry.join(record.package.to_string());
        copy.install(&registry, &destination)?;
        let installed = destination.join(super::store::PACKAGE_DIR);
        let commit = (|| {
            if folder_digest(&installed)? != record.revision {
                return Err(io::Error::other(
                    "The copy changed. Choose the folder again.",
                ));
            }
            record.files = Some(approved_files::write(&destination, &installed)?);
            let bytes = serde_json::to_vec(&record).map_err(io::Error::other)?;
            self.approved.stage_record(&id, &bytes)?.commit()
        })();
        if let Err(error) = commit {
            remove_package(&destination);
            return Err(error.into());
        }
        Ok(ApprovedPlugin {
            folder,
            origin: record.origin,
            installed,
            revision: record.revision,
            generation: record.package,
        })
    }

    pub fn with_current<T>(
        &self,
        plugin: &ApprovedPlugin,
        use_approval: impl FnOnce() -> T,
    ) -> Result<Option<T>, FolderError> {
        let _approval = self.approved.lock_approvals(false)?;
        let id = plugin.folder.name.replace('.', "-");
        let bytes = match self.approved.read_record(&id) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let record: Record = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let installed = self
            .approved
            .registry_dir()?
            .join(record.package.to_string())
            .join(super::store::PACKAGE_DIR);
        Ok(
            (record.revision == plugin.revision && installed == plugin.installed)
                .then(use_approval),
        )
    }

    pub fn list(&self) -> Result<Vec<ApprovedPlugin>, FolderError> {
        let files = self.approved.record_files()?;
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let _approval = self.approved.lock_approvals(false)?;
        let registry = self.approved.registry_dir()?;
        Ok(files
            .into_iter()
            .filter_map(|(path, _)| {
                let id = path.file_stem()?.to_str()?;
                match self.read(&registry, id) {
                    Ok(plugin) => Some(plugin),
                    Err(_) => {
                        tracing::warn!("could not load a plugin approval");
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
        Ok(!self
            .check_records(&super::CheckTarget::Name(name.to_owned()))?
            .is_empty())
    }

    pub fn for_check(&self, target: &super::CheckTarget) -> Result<ApprovedPlugin, FolderError> {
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
        let registry = self.approved.registry_dir()?;
        let _approval = self.approved.lock_approvals(false)?;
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
                for (file, bytes) in files {
                    let Some(id) = file.file_stem().and_then(|id| id.to_str()) else {
                        continue;
                    };
                    let record: Record =
                        serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                    let installed = registry
                        .join(record.package.to_string())
                        .join(super::store::PACKAGE_DIR);
                    if [&record.origin, &installed]
                        .into_iter()
                        .any(|saved| saved == path || canonical.as_ref() == Some(saved))
                    {
                        matches.push(id.to_owned());
                    }
                }
                Ok(matches)
            }
        }
    }

    fn populate_program_paths(folder: &mut Folder, origin: &Path) {
        for server in &mut folder.servers {
            let Some(program) = &mut server.program else {
                continue;
            };
            if let Some(path) = program.command.strip_prefix("./") {
                program.command = origin.join(path).display().to_string();
            }
            let cwd = match program.cwd.as_deref() {
                None | Some("${PLUGIN_ROOT}") => Some(origin.to_owned()),
                Some(path) => path
                    .strip_prefix("./")
                    .or_else(|| path.strip_prefix("${PLUGIN_ROOT}/"))
                    .map(|path| origin.join(path)),
            };
            if let Some(cwd) = cwd {
                program.cwd = Some(cwd.display().to_string());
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
    ) -> Result<(ApprovedPlugin, ProgramDescriptor, File, PathBuf), StartError> {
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
        let data = super::program_launch::data_folder(&registry, &id)
            .map_err(|_| StartError::NotStarted("The plugin data folder is unavailable.".into()))?;
        Ok((approved, descriptor, approval, data))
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
        if approval.folder.name != plugin || approval.revision != revision {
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
        self.program_record(plugin, revision)
            .is_ok_and(|record| record.package == generation)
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
        let path = self.program_tools_path(record.package, server)?;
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
        if !valid_plugin_id(&id) {
            return Err(StartError::NotApproved);
        }
        let bytes = self
            .approved
            .read_record(&id)
            .map_err(|_| StartError::NotApproved)?;
        let record: Record = serde_json::from_slice(&bytes).map_err(|_| StartError::NotApproved)?;
        if record.revision != revision {
            return Err(StartError::NotApproved);
        }
        Ok(record)
    }

    /// Called after removing a plugin approval and ending its processes.
    pub fn remove_program_data(&self, plugin: &str) -> Result<(), FolderError> {
        let id = plugin.replace('.', "-");
        if !valid_plugin_id(&id) {
            return Err(io::Error::other("Invalid plugin name.").into());
        }
        let registry = self.approved.registry_dir()?;
        let parent = registry.join("plugin-data");
        let data = parent.join(id);
        if !data.try_exists()? {
            return Ok(());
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

    fn read(&self, registry: &Path, id: &str) -> Result<ApprovedPlugin, FolderError> {
        self.read_copy(registry, id, true)
    }

    fn read_copy(
        &self,
        registry: &Path,
        id: &str,
        verify: bool,
    ) -> Result<ApprovedPlugin, FolderError> {
        let bytes = self.approved.read_record(id)?;
        let record: Record = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let package = registry.join(record.package.to_string());
        let installed = package.join(super::store::PACKAGE_DIR);
        let matches = |files| match files {
            Some(files) => approved_files::matches(&package, &installed, files),
            None => Ok(folder_digest(&installed)? == record.revision),
        };
        if installed.canonicalize()? != installed || (verify && !matches(record.files)?) {
            return Err(io::Error::other(
                "The approved copy changed. Choose the plugin folder again.",
            )
            .into());
        }
        let mut folder = inspect(&installed, |_| Ok(false))?;
        if folder.name.replace('.', "-") != id {
            return Err(io::Error::other("The plugin name no longer matches the approval.").into());
        }
        // The approved copy omits unsupported entries. Keep their original
        // explanations for future visits without reopening the source folder.
        folder.warnings = record.warnings;
        Self::populate_program_paths(&mut folder, &record.origin);
        Ok(ApprovedPlugin {
            folder,
            origin: record.origin,
            revision: record.revision,
            installed,
            generation: record.package,
        })
    }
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
