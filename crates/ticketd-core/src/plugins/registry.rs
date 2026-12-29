use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Folder, FolderError, ProgramDescriptor, ServerEntry, StartError,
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
}

#[derive(Serialize, Deserialize)]
struct Record {
    package: Uuid,
    origin: PathBuf,
    revision: String,
    warnings: Vec<String>,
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
        let record = Record {
            package: Uuid::new_v4(),
            origin: copy.source().to_owned(),
            revision,
            warnings: folder.warnings.clone(),
        };
        let bytes = serde_json::to_vec(&record).map_err(io::Error::other)?;
        let staged = self.approved.stage_record(&id, &bytes)?;
        let destination = registry.join(record.package.to_string());
        copy.install(&registry, &destination)?;
        let installed = destination.join(super::store::PACKAGE_DIR);
        let commit = (|| {
            if folder_digest(&installed)? != record.revision {
                return Err(io::Error::other(
                    "The copy changed. Choose the folder again.",
                ));
            }
            staged.commit()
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
        if !super::store::valid_id(&id) {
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
        self.read_program_record(&registry, &id, plugin, revision)?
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
        if !super::store::valid_id(&id) {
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
        let approved = self.read_program_record(&registry, &id, plugin, revision)?;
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
    ) -> Result<ApprovedPlugin, StartError> {
        let approval = self
            .read(registry, id)
            .map_err(|_| StartError::NotApproved)?;
        if approval.folder.name != plugin || approval.revision != revision {
            return Err(StartError::NotApproved);
        }
        Ok(approval)
    }

    pub(super) fn program_approval_current(&self, plugin: &str, revision: &str) -> bool {
        let id = plugin.replace('.', "-");
        super::store::valid_id(&id)
            && self.approved.read_record(&id).is_ok_and(|bytes| {
                serde_json::from_slice::<Record>(&bytes)
                    .is_ok_and(|record| record.revision == revision)
            })
    }

    fn registration_exists(&self, id: &str) -> io::Result<bool> {
        Ok(self.extensions.registration_exists(id)? || self.approved.registration_exists(id)?)
    }

    fn read(&self, registry: &Path, id: &str) -> Result<ApprovedPlugin, FolderError> {
        let bytes = self.approved.read_record(id)?;
        let record: Record = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let installed = registry
            .join(record.package.to_string())
            .join(super::store::PACKAGE_DIR);
        if installed.canonicalize()? != installed || folder_digest(&installed)? != record.revision {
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
        })
    }
}
