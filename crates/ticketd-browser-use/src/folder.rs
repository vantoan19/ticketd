//! One folder for each job. It holds the browser's profile and everything the driver writes.
//! An open lock file says that somebody still uses it.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::{Value, json};
use uuid::Uuid;

const PREFIX: &str = "job-";
/// A folder that couldn't be removed. Nothing uses it again, the next sweep tries once more.
const ASIDE: &str = "set-aside-";
const LOCK: &str = "lock";
const TRIES: u32 = 20;

/// Without this, Chromium on a new profile tests whether the Windows password is empty. That is a
/// real, failed sign-in, and a few of them lock the account on a managed computer. The browser we
/// start has no such test, every profile is prepared anyway.
fn local_state() -> Value {
    json!({"password_manager": {"os_password_blank": false, "os_password_last_changed": "18902592000000000"}})
}

pub struct JobFolder {
    root: PathBuf,
    lock: File,
}

impl JobFolder {
    /// A new folder under `jobs` with a prepared profile. Nothing may start without one.
    pub fn create(jobs: &Path) -> io::Result<Self> {
        fs::create_dir_all(jobs)?;
        // Chromium and the driver want an absolute path.
        let root = std::path::absolute(jobs)?.join(format!("{PREFIX}{}", Uuid::new_v4().simple()));
        fs::create_dir(&root)?;
        let lock = File::create_new(root.join(LOCK))?;
        lock.try_lock().map_err(io::Error::from)?;
        let folder = Self { root, lock };
        prepare(&folder.profile())?;
        Ok(folder)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn profile(&self) -> PathBuf {
        self.root.join("profile")
    }

    /// Returns whether the folder is gone. One that stays is set aside and never used again.
    pub async fn remove(self) -> bool {
        remove(&self.root, self.lock).await
    }
}

fn prepare(profile: &Path) -> io::Result<()> {
    fs::create_dir_all(profile)?;
    let file = profile.join("Local State");
    fs::write(&file, local_state().to_string())?;
    let written: Value = serde_json::from_slice(&fs::read(&file)?)?;
    if written == local_state() {
        Ok(())
    } else {
        Err(io::Error::other(
            "the browser profile could not be prepared",
        ))
    }
}

/// Removes the folders that nobody holds. Returns how many are still there for that reason.
pub async fn sweep(jobs: &Path) -> io::Result<usize> {
    let entries = match fs::read_dir(jobs) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    let mut stayed = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let ours = name
            .to_str()
            .is_some_and(|name| name.starts_with(PREFIX) || name.starts_with(ASIDE));
        if !ours || !entry.file_type()?.is_dir() {
            continue;
        }
        let root = entry.path();
        match File::options().write(true).open(root.join(LOCK)) {
            Ok(lock) => {
                if lock.try_lock().is_ok() && !remove(&root, lock).await {
                    stayed += 1;
                }
            }
            // No lock file: either just created or all but gone. Only an empty one may go.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                stayed += usize::from(fs::remove_dir(&root).is_err());
            }
            Err(_) => stayed += 1,
        }
    }
    Ok(stayed)
}

/// The lock goes last, so that a folder that is only partly removed is still found as free.
async fn remove(root: &Path, lock: File) -> bool {
    for attempt in 0..TRIES {
        if empty(root).is_ok() {
            break;
        }
        if attempt + 1 == TRIES {
            drop(lock);
            set_aside(root);
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    drop(lock);
    let gone = fs::remove_file(root.join(LOCK))
        .and_then(|()| fs::remove_dir(root))
        .is_ok();
    if !gone {
        set_aside(root);
    }
    gone
}

/// Everything but the lock file.
fn empty(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name() == LOCK {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn set_aside(root: &Path) {
    let aside = root.with_file_name(format!("{ASIDE}{}", Uuid::new_v4().simple()));
    if let Err(error) = fs::rename(root, aside) {
        tracing::warn!(%error, "could not set a browser folder aside");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_sweep_removes_only_folders_that_nobody_holds() {
        let jobs = tempfile::tempdir().unwrap();
        let held = JobFolder::create(jobs.path()).unwrap();
        let left = JobFolder::create(jobs.path()).unwrap();
        let left_root = left.root().to_owned();
        drop(left);
        fs::create_dir(jobs.path().join("somebody-elses")).unwrap();

        assert_eq!(sweep(jobs.path()).await.unwrap(), 0);

        assert!(!left_root.exists());
        assert!(jobs.path().join("somebody-elses").exists());
        let state = fs::read(held.profile().join("Local State")).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&state).unwrap(),
            local_state()
        );
        let root = held.root().to_owned();
        assert!(held.remove().await);
        assert!(!root.exists());
    }

    #[test]
    fn a_profile_that_cannot_be_prepared_is_refused() {
        let jobs = tempfile::tempdir().unwrap();
        fs::create_dir(jobs.path().join("Local State")).unwrap();
        assert!(prepare(jobs.path()).is_err());
    }
}
