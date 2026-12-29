//! Device-local filesystem operations for folder approvals. Readers and writers
//! share the existing layout, including records written by older versions.
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use fs2::FileExt;
use sha2::{Digest, Sha256};

pub(crate) const RECORD_LIMIT: u64 = 1024 * 1024;
pub(crate) const PACKAGE_PREFIX: &str = ".source-package-";
pub(crate) const STAGING_PREFIX: &str = ".source-stage-";
pub(crate) const PACKAGE_DIR: &str = "package";
pub(crate) const OWNERSHIP_MARKER: &str = ".ticketd-source-install";
const APPROVAL_LOCK_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Store {
    folder: Arc<Path>,
}

impl Store {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    pub(crate) fn plugin_store(&self) -> Self {
        // An older source extension may still have an installed folder
        // named for its ID directly under this registry.
        Self::new(self.folder.join(".agent-plugins"))
    }

    pub(crate) fn registry_dir(&self) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.folder)?;
        self.folder.canonicalize()
    }

    pub(super) fn exists(&self) -> io::Result<bool> {
        self.folder.try_exists()
    }

    pub(crate) fn registration_exists(&self, id: &str) -> io::Result<bool> {
        match self.record_path(id).symlink_metadata() {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read_record(&self, id: &str) -> io::Result<Vec<u8>> {
        read_limited(&self.record_path(id), RECORD_LIMIT)
    }

    pub(crate) fn record_files(&self) -> io::Result<BTreeMap<PathBuf, Vec<u8>>> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(error) => return Err(error),
        };
        let mut files = BTreeMap::new();
        for entry in entries {
            // An enumeration error leaves the registry listing incomplete.
            let entry = entry?;
            let result = (|| {
                let path = entry.path();
                if path.extension() == Some(OsStr::new("json")) && entry.file_type()?.is_file() {
                    let bytes = read_limited(&path, RECORD_LIMIT)?;
                    files.insert(path, bytes);
                }
                Ok::<_, io::Error>(())
            })();
            if let Err(error) = result
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(error_kind = ?error.kind(), "could not read a folder approval record");
            }
        }
        Ok(files)
    }

    pub(crate) fn stage_record(&self, id: &str, bytes: &[u8]) -> io::Result<StagedRecord> {
        if bytes.len() as u64 > RECORD_LIMIT {
            return Err(io::Error::other(format!(
                "folder approval record exceeds the size limit of {RECORD_LIMIT} bytes"
            )));
        }
        fs::create_dir_all(&self.folder)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
        file.write_all(bytes)?;
        file.as_file().sync_all()?;
        Ok(StagedRecord {
            file,
            destination: self.record_path(id),
        })
    }

    pub(crate) fn remove_record(&self, id: &str) -> io::Result<()> {
        fs::remove_file(self.record_path(id))
    }

    fn record_path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    pub(crate) fn lock_registry(&self) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.folder.join(".registry.lock"))?;
        FileExt::lock_exclusive(&file)?;
        Ok(file)
    }

    // Writers serialize package changes with the registry lock. Keep approval
    // locking separate so readers don't wait on probing or package cleanup.
    pub(crate) fn lock_approvals(&self, exclusive: bool) -> io::Result<File> {
        lock_file(&self.folder.join(".approvals.lock"), exclusive)
    }

    pub(super) fn lock_programs(&self, id: &str, exclusive: bool) -> io::Result<File> {
        lock_file(&self.program_lock_path(id), exclusive)
    }

    // The gate blocks new launches while a connection is being removed.
    // The separate lease proves every running program for that connection exited.
    pub(super) fn ticket_program_gate(&self, id: &str, exclusive: bool) -> io::Result<File> {
        let path = self
            .folder
            .join(format!(".source-gate-{:x}.lock", Sha256::digest(id)));
        if exclusive {
            lock_file(&path, true)
        } else {
            let file = open_lock(&path)?;
            FileExt::try_lock_shared(&file)?;
            Ok(file)
        }
    }

    pub(super) fn ticket_program_lease(&self, id: &str, exclusive: bool) -> io::Result<File> {
        lock_file(
            &self
                .folder
                .join(format!(".source-running-{:x}.lock", Sha256::digest(id))),
            exclusive,
        )
    }

    pub(super) fn program_lock_path(&self, id: &str) -> PathBuf {
        self.folder.join(format!(".running-{id}.lock"))
    }

    /// The caller holds the registry lock. If any record is ambiguous, leave
    /// copies in place so the corresponding approval can be recovered.
    pub(crate) fn reap_packages<E>(
        &self,
        approved_folder: impl Fn(&str) -> Result<Option<PathBuf>, E>,
    ) {
        let Ok(folder) = self.folder.canonicalize() else {
            return;
        };
        let Ok(entries) = fs::read_dir(&folder) else {
            return;
        };
        let mut registered = Vec::new();
        let mut owned = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else {
                return;
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Some(id) = name.strip_suffix(".json").filter(|id| valid_id(id)) {
                match approved_folder(id) {
                    Ok(Some(path)) => registered.push(path),
                    Ok(None) => (),
                    Err(_) => return,
                }
            } else if (name.starts_with(STAGING_PREFIX) || package_provider(name).is_some())
                && entry
                    .path()
                    .join(OWNERSHIP_MARKER)
                    .symlink_metadata()
                    .is_ok_and(|metadata| metadata.is_file())
            {
                owned.push(entry.path());
            }
        }
        for path in owned {
            if !registered
                .iter()
                .any(|registered| registered.starts_with(&path))
            {
                remove_package(&path);
            }
        }
    }

    pub(crate) fn remove_legacy_package(&self, id: &str, installed: &Path) {
        if let Ok(folder) = self.folder.canonicalize() {
            let legacy = folder.join(id);
            if installed == legacy {
                remove_package(&legacy);
            }
        }
    }
}

fn open_lock(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

fn lock_file(path: &Path, exclusive: bool) -> io::Result<File> {
    let file = open_lock(path)?;
    let deadline = Instant::now() + APPROVAL_LOCK_LIMIT;
    loop {
        let result = if exclusive {
            FileExt::try_lock_exclusive(&file)
        } else {
            FileExt::try_lock_shared(&file)
        };
        match result {
            Ok(()) => return Ok(file),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                if Instant::now() >= deadline {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(error),
        }
    }
}

pub(crate) struct StagedRecord {
    file: tempfile::NamedTempFile,
    destination: PathBuf,
}

impl StagedRecord {
    pub(crate) fn commit(self) -> io::Result<()> {
        self.file
            .persist(&self.destination)
            .map_err(|error| error.error)?;
        Ok(())
    }
}

pub(crate) struct PackageCopy {
    source: PathBuf,
    path: PathBuf,
    _staging: tempfile::TempDir,
}

impl PackageCopy {
    pub(crate) fn prepare(path: &Path) -> io::Result<Self> {
        Self::prepare_with(path, copy_package)
    }

    pub(super) fn prepare_with(
        path: &Path,
        copy: impl FnOnce(&Path, &Path) -> io::Result<()>,
    ) -> io::Result<Self> {
        let source = path.canonicalize()?;
        let staging = tempfile::tempdir()?;
        let staging_path = staging.path().canonicalize()?;
        if staging_path.starts_with(&source) {
            return Err(io::Error::other(
                "cannot copy a folder that contains the system temporary directory",
            ));
        }
        let path = staging_path.join(PACKAGE_DIR);
        copy(&source, &path)?;
        Ok(Self {
            source,
            path,
            _staging: staging,
        })
    }

    pub(crate) fn source(&self) -> &Path {
        &self.source
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Publish the copy with its ownership marker outside the hashed folder.
    /// The caller holds the registry lock and commits the record separately.
    pub(crate) fn install(self, registry: &Path, destination: &Path) -> io::Result<()> {
        match destination.symlink_metadata() {
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let transaction = tempfile::Builder::new()
            .prefix(STAGING_PREFIX)
            .tempdir_in(registry)?;
        File::create_new(transaction.path().join(OWNERSHIP_MARKER))?;
        copy_package(&self.path, &transaction.path().join(PACKAGE_DIR))?;
        fs::rename(transaction.path(), destination)?;
        let _ = transaction.keep();
        Ok(())
    }
}

pub(crate) fn package_destination(registry: &Path, id: &str) -> PathBuf {
    registry
        .join(format!("{PACKAGE_PREFIX}{id}.{}", uuid::Uuid::new_v4()))
        .join(PACKAGE_DIR)
}

pub(crate) fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other(format!(
            "file exceeds the size limit of {limit} bytes"
        )));
    }
    Ok(bytes)
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !id.ends_with('-')
}

fn package_provider(name: &str) -> Option<&str> {
    let (provider, generation) = name.strip_prefix(PACKAGE_PREFIX)?.split_once('.')?;
    (valid_id(provider) && uuid::Uuid::parse_str(generation).is_ok()).then_some(provider)
}

pub(crate) fn remove_package(path: &Path) {
    // Never follow a link or remove anything outside the registry. In-use
    // folders on Windows can be reclaimed by the next registry mutation.
    if let Ok(metadata) = path.symlink_metadata()
        && metadata.is_dir()
        && !metadata.is_symlink()
        && let Err(error) = fs::remove_dir_all(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::debug!("could not remove an unused approved package");
    }
}

pub(super) fn package_entry(metadata: &fs::Metadata) -> io::Result<()> {
    let kind = metadata.file_type();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::other(
                "approved folders cannot contain reparse points",
            ));
        }
    }
    if kind.is_file() || kind.is_dir() {
        Ok(())
    } else {
        Err(io::Error::other(
            "approved folders cannot contain symlinks or special files",
        ))
    }
}

pub(crate) fn copy_package(from: &Path, to: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(from)?;
    package_entry(&metadata)?;
    if metadata.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_package(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

pub(crate) fn folder_digest(folder: &Path) -> io::Result<String> {
    fn visit(path: &Path, digest: &mut Sha256) -> io::Result<()> {
        let metadata = fs::symlink_metadata(path)?;
        package_entry(&metadata)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            digest.update(metadata.permissions().mode().to_le_bytes());
        }
        if metadata.is_dir() {
            digest.update(b"d");
            let mut entries = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
            entries.sort_unstable_by_key(fs::DirEntry::file_name);
            for entry in entries {
                let name: OsString = entry.file_name();
                let name = name.as_encoded_bytes();
                digest.update((name.len() as u64).to_le_bytes());
                digest.update(name);
                visit(&entry.path(), digest)?;
            }
            digest.update(b"e");
        } else {
            digest.update(b"f");
            // Hash the bytes independently so the following path cannot
            // be mistaken for part of this file.
            let mut content = Sha256::new();
            io::copy(&mut File::open(path)?, &mut content)?;
            digest.update(content.finalize());
        }
        Ok(())
    }

    let mut digest = Sha256::new();
    visit(folder, &mut digest)?;
    Ok(format!("{:x}", digest.finalize()))
}
