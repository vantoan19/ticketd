//! What a person decided for a website: camera, microphone, location and clipboard
//! answers, and which apps a site may open without asking.
//!
//! Decisions belong to this computer, like browsing data, so they live in one small
//! JSON file in the app's local data folder and never reach the Workspace.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub(crate) const SITE_DECISIONS_FILE: &str = "browser-site-decisions.json";
const FILE_VERSION: u32 = 1;

/// A permission a Browser tab asks the person about.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserSitePermission {
    Camera,
    Microphone,
    Location,
    ClipboardRead,
}

impl BrowserSitePermission {
    pub(crate) fn decision_kind(self) -> BrowserSiteDecisionKind {
        match self {
            Self::Camera => BrowserSiteDecisionKind::Camera,
            Self::Microphone => BrowserSiteDecisionKind::Microphone,
            Self::Location => BrowserSiteDecisionKind::Location,
            Self::ClipboardRead => BrowserSiteDecisionKind::ClipboardRead,
        }
    }
}

/// What a remembered answer is about: a permission, or opening another app.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserSiteDecisionKind {
    Camera,
    Microphone,
    Location,
    ClipboardRead,
    ExternalApp,
}

/// One remembered answer. `scheme` is set only for `external-app`.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSiteDecision {
    pub origin: String,
    pub kind: BrowserSiteDecisionKind,
    pub scheme: Option<String>,
    pub allowed: bool,
}

type Key = (String, BrowserSiteDecisionKind, Option<String>);

#[derive(Serialize, Deserialize)]
struct DecisionsFile {
    version: u32,
    decisions: Vec<BrowserSiteDecision>,
}

/// The origin (`scheme://host[:port]`) a decision is remembered for, or `None` for a
/// page that has none. Both the page's own address and an engine-reported origin pass
/// through here so they compare equal.
pub(crate) fn site_origin(raw: &str) -> Option<String> {
    let url = tauri::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    Some(url.origin().ascii_serialization())
}

/// Only a site a network attacker cannot impersonate may have its answers remembered:
/// https, or http on this computer.
pub(crate) fn is_rememberable_origin(origin: &str) -> bool {
    let Ok(url) = tauri::Url::parse(origin) else {
        return false;
    };
    match url.scheme() {
        "https" => url.host_str().is_some_and(|host| !host.is_empty()),
        "http" => url.host_str().is_some_and(|host| {
            let host = host.trim_start_matches('[').trim_end_matches(']');
            host.eq_ignore_ascii_case("localhost")
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        }),
        _ => false,
    }
}

#[derive(Debug, Default)]
pub(crate) struct SiteDecisionStore {
    path: Option<PathBuf>,
    decisions: BTreeMap<Key, bool>,
}

impl SiteDecisionStore {
    /// Reads the file in `dir`; a missing, unreadable or corrupt file starts empty.
    pub(crate) fn load(dir: &Path) -> Self {
        let path = dir.join(SITE_DECISIONS_FILE);
        let mut store = Self {
            path: Some(path.clone()),
            decisions: BTreeMap::new(),
        };
        let Ok(text) = fs::read_to_string(&path) else {
            return store;
        };
        match serde_json::from_str::<DecisionsFile>(&text) {
            Ok(file) if file.version == FILE_VERSION => {
                for decision in file.decisions {
                    if let Some(key) = valid_key(&decision) {
                        store.decisions.insert(key, decision.allowed);
                    }
                }
            }
            _ => tracing::warn!("ignored unreadable Browser site decisions file"),
        }
        store
    }

    pub(crate) fn get(
        &self,
        origin: &str,
        kind: BrowserSiteDecisionKind,
        scheme: Option<&str>,
    ) -> Option<bool> {
        self.decisions
            .get(&(origin.to_owned(), kind, scheme.map(str::to_owned)))
            .copied()
    }

    pub(crate) fn set(
        &mut self,
        origin: &str,
        kind: BrowserSiteDecisionKind,
        scheme: Option<&str>,
        allowed: bool,
    ) {
        self.decisions.insert(
            (origin.to_owned(), kind, scheme.map(str::to_owned)),
            allowed,
        );
        self.save();
    }

    pub(crate) fn remove(
        &mut self,
        origin: &str,
        kind: BrowserSiteDecisionKind,
        scheme: Option<&str>,
    ) {
        let removed = self
            .decisions
            .remove(&(origin.to_owned(), kind, scheme.map(str::to_owned)));
        if removed.is_some() {
            self.save();
        }
    }

    pub(crate) fn clear(&mut self) {
        if !self.decisions.is_empty() {
            self.decisions.clear();
            self.save();
        }
    }

    pub(crate) fn list(&self) -> Vec<BrowserSiteDecision> {
        self.decisions
            .iter()
            .map(|((origin, kind, scheme), allowed)| BrowserSiteDecision {
                origin: origin.clone(),
                kind: *kind,
                scheme: scheme.clone(),
                allowed: *allowed,
            })
            .collect()
    }

    /// Writes the whole file through a temporary file, so a crash leaves the old one.
    fn save(&self) {
        let Some(path) = &self.path else { return };
        if let Err(error) = self.write(path) {
            tracing::warn!(%error, "could not save Browser site decisions");
        }
    }

    fn write(&self, path: &Path) -> std::io::Result<()> {
        let file = DecisionsFile {
            version: FILE_VERSION,
            decisions: self.list(),
        };
        let json = serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
        let mut handle = fs::File::create(&temporary)?;
        handle.write_all(&json)?;
        handle.sync_all()?;
        drop(handle);
        fs::rename(&temporary, path)
    }
}

fn valid_key(decision: &BrowserSiteDecision) -> Option<Key> {
    let origin = site_origin(&decision.origin)?;
    let scheme = match (decision.kind, decision.scheme.as_deref()) {
        (BrowserSiteDecisionKind::ExternalApp, Some(scheme)) if !scheme.is_empty() => {
            Some(scheme.to_ascii_lowercase())
        }
        (BrowserSiteDecisionKind::ExternalApp, _) => return None,
        (_, None) => None,
        (_, Some(_)) => return None,
    };
    Some((origin, decision.kind, scheme))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://meet.example.com";

    #[test]
    fn remembers_applies_and_removes_answers_across_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SiteDecisionStore::load(dir.path());
        assert_eq!(store.get(SITE, BrowserSiteDecisionKind::Camera, None), None);

        store.set(SITE, BrowserSiteDecisionKind::Camera, None, true);
        store.set(SITE, BrowserSiteDecisionKind::Microphone, None, false);
        store.set(
            SITE,
            BrowserSiteDecisionKind::ExternalApp,
            Some("zoommtg"),
            true,
        );

        let reloaded = SiteDecisionStore::load(dir.path());
        assert_eq!(
            reloaded.get(SITE, BrowserSiteDecisionKind::Camera, None),
            Some(true)
        );
        assert_eq!(
            reloaded.get(SITE, BrowserSiteDecisionKind::Microphone, None),
            Some(false)
        );
        assert_eq!(
            reloaded.get(SITE, BrowserSiteDecisionKind::ExternalApp, Some("zoommtg")),
            Some(true)
        );
        assert_eq!(
            reloaded.get(SITE, BrowserSiteDecisionKind::ExternalApp, Some("slack")),
            None
        );
        assert_eq!(
            reloaded.get(
                "https://other.example.com",
                BrowserSiteDecisionKind::Camera,
                None
            ),
            None
        );

        let mut reloaded = reloaded;
        reloaded.remove(SITE, BrowserSiteDecisionKind::Camera, None);
        let again = SiteDecisionStore::load(dir.path());
        assert_eq!(again.get(SITE, BrowserSiteDecisionKind::Camera, None), None);
        assert_eq!(again.list().len(), 2);
    }

    #[test]
    fn clear_forgets_everything_on_disk_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SiteDecisionStore::load(dir.path());
        store.set(SITE, BrowserSiteDecisionKind::Location, None, true);
        store.clear();
        assert!(store.list().is_empty());
        assert!(SiteDecisionStore::load(dir.path()).list().is_empty());
    }

    #[test]
    fn a_corrupt_or_foreign_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SITE_DECISIONS_FILE);
        for text in ["not json", "{\"version\":99,\"decisions\":[]}", ""] {
            fs::write(&path, text).unwrap();
            assert!(SiteDecisionStore::load(dir.path()).list().is_empty());
        }
    }

    #[test]
    fn invalid_entries_are_dropped_on_load() {
        let dir = tempfile::tempdir().unwrap();
        let json = r#"{"version":1,"decisions":[
            {"origin":"https://ok.example.com","kind":"camera","scheme":null,"allowed":true},
            {"origin":"file:///etc","kind":"camera","scheme":null,"allowed":true},
            {"origin":"https://ok.example.com","kind":"external-app","scheme":null,"allowed":true},
            {"origin":"https://ok.example.com","kind":"location","scheme":"zoommtg","allowed":true}
        ]}"#;
        fs::write(dir.path().join(SITE_DECISIONS_FILE), json).unwrap();
        let store = SiteDecisionStore::load(dir.path());
        assert_eq!(store.list().len(), 1);
    }

    #[test]
    fn origins_compare_the_same_from_a_page_address_and_an_engine_origin() {
        assert_eq!(
            site_origin("https://Meet.Example.com:443/room?x=1").as_deref(),
            Some("https://meet.example.com")
        );
        assert_eq!(
            site_origin("https://meet.example.com").as_deref(),
            Some("https://meet.example.com")
        );
        assert_eq!(
            site_origin("http://localhost:3000/a").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(site_origin("file:///tmp/a"), None);
        assert_eq!(site_origin("about:blank"), None);
    }

    #[test]
    fn only_https_and_local_http_sites_are_remembered() {
        assert!(is_rememberable_origin("https://example.com"));
        assert!(is_rememberable_origin("http://localhost:3000"));
        assert!(is_rememberable_origin("http://127.0.0.1:8080"));
        assert!(!is_rememberable_origin("http://example.com"));
        assert!(!is_rememberable_origin("http://192.168.1.5"));
        assert!(!is_rememberable_origin("ftp://example.com"));
    }
}
