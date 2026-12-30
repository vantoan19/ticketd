//! Path resolution and filesystem locks shared by Workspace opens and restores.

use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
};

use crate::Error;

/// The Workspace file `path` names, with links followed, also before it exists.
pub(crate) fn resolve(path: &Path) -> Result<PathBuf, Error> {
    Ok(match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            parent
                .canonicalize()
                .map_err(|e| crate::path_error("workspace folder", parent, e))?
                .join(
                    path.file_name()
                        .ok_or_else(|| Error::Backup("invalid workspace path".into()))?,
                )
        }
        Err(error) => return Err(error.into()),
    })
}

/// The lock file beside a Workspace, given its resolved path.
pub(crate) fn lock_path(resolved: &Path) -> PathBuf {
    let mut name = resolved.as_os_str().to_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

pub(crate) fn lock_file_resolved(resolved: &Path) -> Result<File, Error> {
    let name = lock_path(resolved);
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(name)?)
}

pub(crate) fn lock_file(path: &Path) -> Result<File, Error> {
    let resolved = resolve(path)?;
    lock_file_resolved(&resolved)
}
