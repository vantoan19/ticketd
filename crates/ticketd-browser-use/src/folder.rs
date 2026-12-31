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
/// Windows still holds files of a program that has just ended, on a busy computer for some seconds.
const TRIES: u32 = 100;
/// After that something else holds one, such as a virus scanner.
const AGAIN: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(60),
    Duration::from_secs(600),
];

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

    /// Returns whether the folder is gone. One that stays is set aside, never used again, and tried once more
    /// a little later.
    pub async fn remove(self) -> bool {
        let gone = remove(&self.root, self.lock).await;
        if !gone && let Some(jobs) = self.root.parent().map(Path::to_owned) {
            tokio::spawn(async move {
                for wait in AGAIN {
                    tokio::time::sleep(wait).await;
                    if matches!(sweep(&jobs).await, Ok(0)) {
                        return;
                    }
                }
                tracing::warn!("files of a closed agent browser are left until the next start");
            });
        }
        gone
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
        if empty(root, Some(LOCK)).is_ok() {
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

/// Everything but `keep`. A file that can't go yet doesn't save the others: they hold what the page stored.
fn empty(folder: &Path, keep: Option<&str>) -> io::Result<()> {
    let mut outcome = Ok(());
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if keep.is_some_and(|keep| entry.file_name() == keep) {
            continue;
        }
        let path = entry.path();
        // A link isn't a folder here, so nothing outside is touched.
        let gone = if entry.file_type()?.is_dir() {
            empty(&path, None).and_then(|()| fs::remove_dir(&path))
        } else {
            fs::remove_file(&path)
        };
        outcome = outcome.and(gone);
    }
    outcome
}

fn set_aside(root: &Path) {
    let aside = root.with_file_name(format!("{ASIDE}{}", Uuid::new_v4().simple()));
    // The names are made up, so they tell nothing about a page or a person.
    match fs::rename(root, &aside) {
        Ok(()) => tracing::warn!(
            folder = ?aside.file_name(),
            "a browser folder could not be removed and is set aside"
        ),
        Err(error) => tracing::warn!(
            %error,
            folder = ?root.file_name(),
            "could not set a browser folder aside"
        ),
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

    /// Windows alone refuses to delete a file that somebody has open.
    #[cfg(windows)]
    #[tokio::test(start_paused = true)]
    async fn only_a_held_file_stays_and_it_goes_a_little_later() {
        use std::os::windows::fs::OpenOptionsExt;
        let jobs = tempfile::tempdir().unwrap();
        let folder = JobFolder::create(jobs.path()).unwrap();
        fs::create_dir(folder.profile().join("Default")).unwrap();
        let held = folder.profile().join("Default/a.log");
        fs::write(folder.profile().join("Default/Cookies"), "secret").unwrap();
        let (_log, logged) = log();
        let name = folder
            .root()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let holder = File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(held)
            .unwrap();

        assert!(!folder.remove().await);
        let said = logged();
        assert!(said.contains(&name), "{said}");
        assert!(
            !said.contains("secret") && !said.contains("Cookies"),
            "{said}"
        );

        let left = |name: &str| {
            let job = fs::read_dir(jobs.path()).unwrap().next()?;
            Some(job.unwrap().path().join(name).exists())
        };
        assert_eq!(left("profile/Default/Cookies"), Some(false));
        assert_eq!(left("profile/Default/a.log"), Some(true));
        drop(holder);
        tokio::time::sleep(AGAIN[0] + Duration::from_secs(5)).await;
        assert_eq!(left("lock"), None);
    }

    /// What is logged on this thread while the first part is kept, and a way to read it.
    #[cfg(windows)]
    fn log() -> (tracing::subscriber::DefaultGuard, impl Fn() -> String) {
        let file = tempfile::NamedTempFile::new().unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(std::sync::Arc::new(file.reopen().unwrap()))
            .finish();
        let guard = tracing::subscriber::set_default(subscriber);
        (guard, move || fs::read_to_string(file.path()).unwrap())
    }

    /// A running program can't be deleted, but its folder can be renamed.
    #[cfg(windows)]
    #[tokio::test(start_paused = true)]
    async fn a_folder_that_stays_is_set_aside_and_its_name_is_not_used_again() {
        let jobs = tempfile::tempdir().unwrap();
        let folder = JobFolder::create(jobs.path()).unwrap();
        let old = folder.root().to_owned();
        let program = folder.profile().join("held.exe");
        let system = std::env::var_os("SystemRoot").unwrap();
        fs::copy(Path::new(&system).join("System32/PING.EXE"), &program).unwrap();
        let mut running = std::process::Command::new(&program)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (_log, logged) = log();

        let removed = folder.remove().await;
        let left: Vec<String> = fs::read_dir(jobs.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        let new = JobFolder::create(jobs.path()).unwrap();
        running.kill().unwrap();
        running.wait().unwrap();

        assert!(!removed);
        assert_eq!(left.len(), 1);
        assert!(left[0].starts_with(ASIDE), "{left:?}");
        assert!(logged().contains(&left[0]), "{}", logged());
        assert!(!old.exists());
        assert_ne!(new.root(), old);
    }

    #[test]
    fn a_profile_that_cannot_be_prepared_is_refused() {
        let jobs = tempfile::tempdir().unwrap();
        fs::create_dir(jobs.path().join("Local State")).unwrap();
        assert!(prepare(jobs.path()).is_err());
    }
}
