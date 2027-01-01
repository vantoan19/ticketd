//! Whether agents may have a browser at all, and which sites they may open in one.
//!
//! This belongs to this computer, so it lives in one small JSON file in the app's local data folder and
//! never reaches the Workspace: no backup, export or sync carries it.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};
use ticketd_browser_use::{Allowed, AllowedSite, May, site_origin};
use tokio::sync::watch;

const SITES_FILE: &str = "agent-browser.json";
const FILE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct SitesFile {
    version: u32,
    on: bool,
    /// Read one by one, so that an entry this version doesn't know takes only itself with it.
    sites: Vec<serde_json::Value>,
}

#[derive(Serialize, Deserialize)]
struct SavedSite {
    origin: String,
    may: May,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pictures: bool,
}

pub(super) struct Sites {
    path: PathBuf,
    /// What counts now. The browsers follow it.
    allowed: watch::Sender<Allowed>,
    /// One change at a time, from reading what counts to having saved it.
    changing: Mutex<()>,
}

impl Sites {
    /// Reads the file in `folder`. A missing, unreadable, corrupt or unknown file means off and no site.
    pub(super) fn load(folder: &Path) -> Self {
        let path = folder.join(SITES_FILE);
        Self {
            allowed: watch::Sender::new(read(&path)),
            path,
            changing: Mutex::default(),
        }
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<Allowed> {
        self.allowed.subscribe()
    }

    pub(super) fn now(&self) -> Allowed {
        self.allowed.borrow().clone()
    }

    /// Adds a site, with or without pictures. It counts only once it is saved. A yes without pictures takes
    /// none back: removing the site does.
    pub(super) fn allow(&self, origin: &str, pictures: bool) -> io::Result<()> {
        let origin = site_origin(origin).ok_or(io::ErrorKind::InvalidInput)?;
        self.change(false, |allowed| {
            match allowed.sites.iter_mut().find(|site| site.origin == origin) {
                Some(site) => site.pictures |= pictures,
                None => allowed.sites.push(AllowedSite {
                    origin,
                    may: May::Look,
                    throwaway: false,
                    pictures,
                }),
            }
        })
    }

    /// Turning on counts once it is saved. Turning off counts at once.
    pub(super) fn turn(&self, on: bool) -> io::Result<()> {
        self.change(!on, |allowed| allowed.on = on)
    }

    /// Takes a site back. It counts at once, also when it can't be saved.
    pub(super) fn forget(&self, origin: &str) -> io::Result<()> {
        self.change(true, |allowed| {
            allowed.sites.retain(|site| site.origin != origin);
        })
    }

    fn change(&self, takes_back: bool, change: impl FnOnce(&mut Allowed)) -> io::Result<()> {
        let _changing = self.changing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut allowed = self.now();
        change(&mut allowed);
        // What adds nothing needs no write, so it can't fail either.
        if !takes_back && allowed == self.now() {
            return Ok(());
        }
        let publish = |allowed: Allowed| {
            self.allowed.send_if_modified(|now| {
                let changed = *now != allowed;
                *now = allowed;
                changed
            });
        };
        if takes_back {
            publish(allowed.clone());
            write(&self.path, &allowed)
        } else {
            write(&self.path, &allowed)?;
            publish(allowed);
            Ok(())
        }
    }
}

fn read(path: &Path) -> Allowed {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Allowed::default(),
        Err(error) => {
            tracing::warn!(%error, "could not read the agent browser settings");
            return Allowed::default();
        }
    };
    let Some(file) = serde_json::from_str::<SitesFile>(&text)
        .ok()
        .filter(|file| file.version == FILE_VERSION)
    else {
        tracing::warn!("ignored unreadable agent browser settings");
        return Allowed::default();
    };
    Allowed {
        on: file.on,
        sites: file
            .sites
            .into_iter()
            .filter_map(|entry| serde_json::from_value::<SavedSite>(entry).ok())
            .filter(|site| site_origin(&site.origin).as_deref() == Some(site.origin.as_str()))
            .map(
                |SavedSite {
                     origin,
                     may,
                     pictures,
                 }| AllowedSite {
                    origin,
                    may,
                    throwaway: false,
                    pictures,
                },
            )
            .collect(),
    }
}

fn write(path: &Path, allowed: &Allowed) -> io::Result<()> {
    let sites = allowed
        .sites
        .iter()
        .map(|site| {
            serde_json::to_value(SavedSite {
                origin: site.origin.clone(),
                may: site.may,
                pictures: site.pictures,
            })
        })
        .collect::<Result<_, _>>()?;
    let bytes = serde_json::to_vec_pretty(&SitesFile {
        version: FILE_VERSION,
        on: allowed.on,
        sites,
    })?;
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let temporary = path.with_extension("json.tmp");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn origins(sites: &Sites) -> Vec<String> {
        sites
            .now()
            .sites
            .into_iter()
            .map(|site| site.origin)
            .collect()
    }

    #[test]
    fn what_was_allowed_is_there_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let sites = Sites::load(folder.path());
        assert_eq!(sites.now(), Allowed::default());
        sites.turn(true).unwrap();
        sites
            .allow("http://localhost:5173/issues?x=1", false)
            .unwrap();
        sites.allow("http://localhost:5173", false).unwrap();
        sites.allow("http://127.0.0.1:3000", true).unwrap();
        assert!(sites.allow("https://example.com", false).is_err());
        sites.forget("http://127.0.0.1:3000").unwrap();
        sites.allow("http://127.0.0.1:4000", true).unwrap();
        // A later yes without pictures takes none back.
        sites.allow("http://127.0.0.1:4000", false).unwrap();

        let again = Sites::load(folder.path());
        assert!(again.now().on);
        assert_eq!(
            origins(&again),
            ["http://localhost:5173", "http://127.0.0.1:4000"]
        );
        let pictures: Vec<bool> = again.now().sites.iter().map(|it| it.pictures).collect();
        assert_eq!(pictures, [false, true]);
        assert_eq!(
            fs::read_to_string(folder.path().join(SITES_FILE))
                .unwrap()
                .split_whitespace()
                .collect::<String>(),
            r#"{"version":1,"on":true,"sites":[{"origin":"http://localhost:5173","may":"look"},{"origin":"http://127.0.0.1:4000","may":"look","pictures":true}]}"#
        );
    }

    #[test]
    fn what_cannot_be_understood_allows_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let load = |text: &str| {
            fs::write(folder.path().join(SITES_FILE), text).unwrap();
            Sites::load(folder.path())
        };
        for unknown in [
            "{",
            r#"{"version":2,"on":true,"sites":[{"origin":"http://localhost:1","may":"look"}]}"#,
            r#"{"version":1,"sites":[]}"#,
        ] {
            assert_eq!(load(unknown).now(), Allowed::default(), "{unknown}");
        }
        let some = load(
            r#"{"version":1,"on":true,"sites":[
                {"origin":"http://localhost:1","may":"change"},
                {"origin":"http://example.com","may":"look"},
                {"origin":"http://localhost:2/path","may":"look"},
                {"origin":"http://localhost:3"},
                {"origin":"http://localhost:4","may":"look"}]}"#,
        );
        assert_eq!(origins(&some), ["http://localhost:4"]);
    }

    #[test]
    fn a_take_back_counts_although_it_cannot_be_saved() {
        let folder = tempfile::tempdir().unwrap();
        let sites = Sites::load(folder.path());
        sites.turn(true).unwrap();
        sites.allow("http://localhost:1", false).unwrap();
        // A folder where the file belongs can't be replaced by one.
        let path = folder.path().join(SITES_FILE);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();

        // What is so already needs no write.
        sites.turn(true).unwrap();
        sites.allow("http://localhost:1", false).unwrap();
        assert!(sites.allow("http://localhost:2", false).is_err());
        assert_eq!(origins(&sites), ["http://localhost:1"]);
        assert!(sites.forget("http://localhost:1").is_err());
        assert_eq!(origins(&sites), [""; 0]);
        assert!(sites.turn(false).is_err());
        assert!(!sites.now().on);
        assert!(sites.turn(true).is_err());
        assert!(!sites.now().on);
    }
}
