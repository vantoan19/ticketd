//! Fetches the pinned driver and browser from their makers when the person turns Browser Use on, and
//! removes what is left over. Only [`Install::fetch`] ever downloads.
//!
//! Limits: a download that stopped starts from the beginning, there is no mirror and no setting for
//! the addresses, and a proxy is only what `ureq` reads from the environment.

use std::{
    fs::{self, File, TryLockError},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use flate2::read::GzDecoder;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use crate::programs::{PINS, Programs, ProgramsError, pins};

/// Each pair's folder is named like this, followed by both versions.
const PAIR: &str = "agent-browser-";
const DOWNLOAD: &str = "download-";

/// agent-browser's own `LICENSE`, as it stands at the pinned version.
const DRIVER_LICENCE: &[u8] = include_bytes!("agent-browser-LICENSE");
/// So long without a single byte, and the connection counts as lost.
const SILENCE: Duration = Duration::from_secs(60);
const PROGRESS: Duration = Duration::from_millis(250);

const CANCELLED: &str = "The download was cancelled.";
/// So long is a file that can't be read tried again before the person's download replaces it.
const HELD_FOR_A_MOMENT: Duration = Duration::from_secs(5);
const NO_ROOM: &str = "There isn't enough free space for the browser. Free some and try again.";
const NO_WRITE: &str =
    "ticketd couldn't write the browser's files. Check that you may write to ticketd's folder.";
const NO_READ: &str =
    "ticketd couldn't read the browser's files. Another program may hold one. Try again.";
const HELD: &str = "ticketd couldn't remove the damaged browser. Another program still holds a file of it, or you may not delete it. Try again in a moment, or restart the computer.";
const ANOTHER: &str = "Another ticketd is already fetching the browser.";

#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserProgramState")
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum InstallState {
    Missing,
    /// Bytes, over both parts.
    Downloading {
        #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
        done: u64,
        #[cfg_attr(feature = "desktop-bindings", ts(type = "number"))]
        total: u64,
    },
    Checking,
    Ready,
    /// One sentence for the person.
    Failed {
        why: String,
    },
}

/// Where the pinned pair comes from.
#[derive(Clone)]
pub enum Source {
    /// A folder that holds it already. Nothing is ever fetched into it.
    Folder(PathBuf),
    Install(Install),
}

impl Source {
    /// Whether the pair can be used now. Reads no file in full.
    pub fn state(&self) -> InstallState {
        let fetched = match self {
            Self::Folder(_) => InstallState::Ready,
            Self::Install(install) => install.inner.state.borrow().clone(),
        };
        if fetched == InstallState::Ready && !Programs::are_in(&self.folder()) {
            return self.damaged("A program of the agent browser is missing.");
        }
        fetched
    }

    /// The pinned programs, checked. Reads every file after a change, so don't call this on a thread
    /// that must not wait.
    pub(crate) fn programs(&self) -> Result<Programs, ProgramsError> {
        Programs::in_folder(&self.folder()).inspect_err(|error| match error {
            ProgramsError::Changed => {
                self.damaged("A file of the agent browser was changed.");
            }
            ProgramsError::Missing(cause) if cause.kind() == io::ErrorKind::NotFound => {
                self.damaged("A program of the agent browser is missing.");
            }
            // Somebody may only hold a file for a moment.
            ProgramsError::Missing(_) | ProgramsError::Unsupported => {}
        })
    }

    /// Lets everybody who follows a finished download know that it isn't finished any more.
    fn damaged(&self, why: &str) -> InstallState {
        let failed = InstallState::Failed {
            why: why.to_owned(),
        };
        if let Self::Install(install) = self {
            install.inner.state.send_if_modified(|state| {
                let ready = *state == InstallState::Ready;
                if ready {
                    state.clone_from(&failed);
                }
                ready
            });
        }
        failed
    }

    /// What an agent reads about why it can't have a browser yet, if it can't.
    pub(crate) fn waits(&self) -> Option<String> {
        waiting(&self.state())
    }

    fn folder(&self) -> PathBuf {
        match self {
            Self::Folder(folder) => folder.clone(),
            Self::Install(install) => install.folder(),
        }
    }
}

fn waiting(state: &InstallState) -> Option<String> {
    const LATER: &str = "Go on with other work and try again later.";
    let megabytes = |bytes: u64| bytes / 1_000_000;
    Some(match state {
        InstallState::Ready => return None,
        InstallState::Downloading { done, total } => format!(
            "ticketd is still fetching its browser for agents, {} of {} MB. {LATER}",
            megabytes(*done),
            megabytes(*total)
        ),
        InstallState::Checking => {
            format!("ticketd is still checking its browser for agents. {LATER}")
        }
        InstallState::Missing => "ticketd hasn't fetched its browser for agents. The person can get it in ticketd's Settings → Browser. Go on with other work.".to_owned(),
        InstallState::Failed { why } => format!(
            "ticketd has no working browser for agents. {why} The person can try again in ticketd's Settings → Browser. Go on with other work."
        ),
    })
}

/// How many bytes a release fetches.
pub fn download_size() -> u64 {
    let pair = Pair::pinned();
    pair.driver.size + pair.browser.size
}

struct Pair {
    name: &'static str,
    /// What the folder holds when it is complete.
    files: String,
    /// Whether `files` is what [`Programs::in_folder`] checks. Tests make their own.
    pinned: bool,
    driver: Part,
    browser: Part,
}

struct Part {
    maker: &'static str,
    url: String,
    sha256: String,
    size: u64,
}

impl Part {
    fn unexpected(&self) -> String {
        format!(
            "What {} sent isn't the expected file. Try again later.",
            self.maker
        )
    }
}

impl Pair {
    fn pinned() -> Self {
        Self {
            name: "agent-browser-0.45.1_headless-shell-160.0.8195.19",
            files: PINS.to_owned(),
            pinned: true,
            driver: Part {
                maker: "npm",
                url: "https://registry.npmjs.org/@agent-browser/cli-win32-x64-msvc/-/cli-win32-x64-msvc-0.45.1.tgz".to_owned(),
                sha256: "9361e7f87a51203a4b6f3c896e91620d34bcca7170650b67d1b64a5c5fbac590".to_owned(),
                size: 11_216_284,
            },
            browser: Part {
                maker: "Google",
                url: "https://storage.googleapis.com/chrome-for-testing-public/160.0.8195.19/win64/chrome-headless-shell-win64.zip".to_owned(),
                sha256: "4dec27f774b4f0dd935c81fcddd480ec8bba5f80acc3d57331164966d7dd9e25".to_owned(),
                size: 132_248_409,
            },
        }
    }
}

type Cancel = Arc<AtomicBool>;

#[derive(Default)]
struct Work {
    running: bool,
    /// Asked for and not begun.
    pending: Option<Cancel>,
    active: Option<Cancel>,
    /// The person asked for the download.
    replace: bool,
}

struct Inner {
    root: PathBuf,
    pair: Pair,
    state: watch::Sender<InstallState>,
    work: Mutex<Work>,
    #[cfg(test)]
    at_unpack: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

#[derive(Clone)]
pub struct Install {
    inner: Arc<Inner>,
}

impl Install {
    /// The pair under `root`. What an earlier run left there is removed in the background, and the
    /// state is [`InstallState::Checking`] until a pair that is there has been read.
    pub fn new(root: &Path) -> Self {
        Self::of(root, Pair::pinned())
    }

    fn of(root: &Path, pair: Pair) -> Self {
        let root = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
        let first = if root.join(pair.name).exists() {
            InstallState::Checking
        } else {
            InstallState::Missing
        };
        let inner = Arc::new(Inner {
            root,
            pair,
            state: watch::Sender::new(first),
            work: Mutex::new(Work {
                running: true,
                ..Work::default()
            }),
            #[cfg(test)]
            at_unpack: Mutex::default(),
        });
        let worker = Arc::clone(&inner);
        thread::spawn(move || {
            worker.start();
            worker.work_off();
        });
        Self { inner }
    }

    /// The folder to give [`Programs::in_folder`].
    pub fn folder(&self) -> PathBuf {
        self.inner.folder()
    }

    pub fn state(&self) -> watch::Receiver<InstallState> {
        self.inner.state.subscribe()
    }

    /// Starts fetching, or joins what already runs. A complete pair is never fetched again. A pair
    /// that was ready is looked at again, and fetched again if it isn't complete any more.
    ///
    /// Only for the person's own request: a pair that can't be read is replaced. [`Self::resume`] leaves it.
    pub fn fetch(&self) {
        self.inner.work().replace = true;
        self.resume();
    }

    /// As [`Self::fetch`], for a start of the app. A pair that can't be read stays, and the state says so.
    pub fn resume(&self) {
        let mut work = self.inner.work();
        let wanted = |cancel: &Option<Cancel>| {
            cancel
                .as_ref()
                .is_some_and(|cancel| !cancel.load(Ordering::Relaxed))
        };
        if wanted(&work.pending) || wanted(&work.active) {
            return;
        }
        work.pending = Some(Cancel::default());
        // So that nobody takes an earlier failure for the outcome of this call.
        self.inner.state.send_if_modified(|state| {
            let idle = matches!(state, InstallState::Missing | InstallState::Failed { .. });
            if idle {
                *state = self.inner.downloading(0);
            }
            idle
        });
        if !work.running {
            work.running = true;
            let worker = Arc::clone(&self.inner);
            thread::spawn(move || worker.work_off());
        }
    }

    pub fn cancel(&self) {
        let mut work = self.inner.work();
        work.replace = false;
        if let Some(active) = &work.active {
            active.store(true, Ordering::Relaxed);
        }
        if work.pending.take().is_some() && work.active.is_none() {
            self.inner.state.send_if_modified(|state| {
                // Only a look at a finished pair was taken back.
                let waiting = *state != InstallState::Ready;
                if waiting {
                    *state = InstallState::Failed {
                        why: CANCELLED.to_owned(),
                    };
                }
                waiting
            });
        }
    }
}

impl Inner {
    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn folder(&self) -> PathBuf {
        self.root.join(self.pair.name)
    }

    fn downloading(&self, done: u64) -> InstallState {
        InstallState::Downloading {
            done,
            total: self.pair.driver.size + self.pair.browser.size,
        }
    }

    /// Held while somebody changes what is under the root.
    fn lock(&self) -> Result<File, &'static str> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("lock"))
            .map_err(|error| unwritable(&error))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(ANOTHER),
            Err(TryLockError::Error(error)) => Err(unwritable(&error)),
        }
    }

    fn check(&self) -> Result<(), ProgramsError> {
        let folder = self.folder();
        if self.pair.pinned {
            Programs::in_folder(&folder).map(drop)
        } else {
            Programs::check(&folder, &self.pair.files).map(drop)
        }
    }

    /// Removes what an interrupted or damaged run left, and says whether the pair is complete. A download
    /// waits a moment for a file that can't be read. Such a pair goes only with `replace`, which the
    /// person's own request sets.
    fn tidy(&self, fetching: bool, replace: bool) -> Result<bool, &'static str> {
        let entries = fs::read_dir(&self.root).map_err(|error| unwritable(&error))?;
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(DOWNLOAD) {
                let _ = fs::remove_file(entry.path());
            }
        }
        let began = Instant::now();
        let mut checked = self.check();
        // Somebody may only hold a file for a moment.
        while fetching
            && matches!(&checked, Err(ProgramsError::Missing(error)) if error.kind() != io::ErrorKind::NotFound)
            && began.elapsed() < HELD_FOR_A_MOMENT
        {
            thread::sleep(Duration::from_millis(100));
            checked = self.check();
        }
        match checked {
            Ok(()) => {
                self.remove_old();
                return Ok(true);
            }
            Err(ProgramsError::Changed) => {}
            Err(ProgramsError::Missing(error)) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(%error, "could not read the agent browser");
                // It may be fine, so nobody but the person's download removes it.
                if !replace {
                    return Err(NO_READ);
                }
            }
        }
        if remove(&self.folder()) {
            Ok(false)
        } else {
            Err(HELD)
        }
    }

    /// What Windows still holds is tried again at the next start.
    fn remove_old(&self) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(PAIR)
                && name != self.pair.name
                && let Err(error) = fs::remove_dir_all(entry.path())
            {
                tracing::warn!(%error, "an older agent browser is left until the next start");
            }
        }
    }

    fn start(&self) {
        let complete = self.root.is_dir()
            && match self.lock() {
                Ok(_lock) => self.tidy(false, false) == Ok(true),
                Err(_) => self.check().is_ok(),
            };
        let work = self.work();
        if work.pending.is_none() {
            // A cancelled request has said so already, unless there is nothing left to fetch.
            self.state.send_if_modified(|state| {
                let found = complete || !matches!(state, InstallState::Failed { .. });
                if found {
                    *state = if complete {
                        InstallState::Ready
                    } else {
                        InstallState::Missing
                    };
                }
                found
            });
        }
    }

    fn work_off(&self) {
        loop {
            let cancel = {
                let mut work = self.work();
                work.active = work.pending.take();
                match &work.active {
                    Some(cancel) => Arc::clone(cancel),
                    None => {
                        work.running = false;
                        return;
                    }
                }
            };
            let outcome = self.attempt(&cancel);
            let mut work = self.work();
            work.active = None;
            if work.pending.is_none() {
                self.state.send_replace(match outcome {
                    Ok(()) => InstallState::Ready,
                    Err(why) => InstallState::Failed { why },
                });
            }
        }
    }

    fn attempt(&self, cancel: &AtomicBool) -> Result<(), String> {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return Err("Agent browsers don't run on this system.".to_owned());
        }
        // A finished pair needs no lock, which another ticketd may hold.
        if self.check().is_ok() {
            return Ok(());
        }
        fs::create_dir_all(&self.root).map_err(|error| unwritable(&error))?;
        let _lock = self.lock()?;
        let replace = self.work().replace;
        if self.tidy(true, replace)? {
            return Ok(());
        }
        let outcome = self.bring(cancel);
        for index in 0..2 {
            let _ = fs::remove_file(self.root.join(format!("{DOWNLOAD}{index}")));
        }
        match &outcome {
            Ok(()) => self.remove_old(),
            Err(why) => {
                tracing::warn!(why, "the agent browser was not fetched");
                remove(&self.folder());
            }
        }
        outcome
    }

    fn bring(&self, cancel: &AtomicBool) -> Result<(), String> {
        let parts = [&self.pair.driver, &self.pair.browser];
        let mut done = 0;
        let mut told = Instant::now();
        self.state.send_replace(self.downloading(0));
        for (index, part) in parts.into_iter().enumerate() {
            let into = self.root.join(format!("{DOWNLOAD}{index}"));
            download(part, &into, cancel, |bytes| {
                done += bytes;
                if told.elapsed() >= PROGRESS {
                    told = Instant::now();
                    self.state.send_replace(self.downloading(done));
                }
            })?;
        }
        self.state.send_replace(InstallState::Checking);
        #[cfg(test)]
        if let Some(hook) = self.at_unpack.lock().ok().and_then(|mut hook| hook.take()) {
            hook();
        }
        self.unpack_driver(cancel)?;
        self.unpack_browser(cancel)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_owned());
        }
        self.check().map_err(|error| {
            tracing::warn!(%error, "what was unpacked is not the pinned pair");
            "What was fetched isn't the expected browser. Try again later.".to_owned()
        })
    }

    fn unpack_driver(&self, cancel: &AtomicBool) -> Result<(), String> {
        let part = &self.pair.driver;
        let bad = |_| part.unexpected();
        let file = File::open(self.root.join(format!("{DOWNLOAD}0")))
            .map_err(|error| unwritable(&error))?;
        let mut archive = tar::Archive::new(GzDecoder::new(file));
        for entry in archive.entries().map_err(bad)? {
            let mut entry = entry.map_err(bad)?;
            if !entry.header().entry_type().is_file() {
                return Err(part.unexpected());
            }
            let to = match &*entry.path_bytes() {
                b"package/bin/agent-browser.exe" => "agent-browser/agent-browser.exe",
                b"package/README.md" => "agent-browser/README.md",
                // npm puts it in every package. Nothing here needs it.
                b"package/package.json" => continue,
                _ => return Err(part.unexpected()),
            };
            self.put(&mut entry, to, part, cancel)?;
        }
        // The driver's package carries no licence text, so ticketd lays its maker's beside it.
        let mut licence = DRIVER_LICENCE;
        self.put(&mut licence, "agent-browser/LICENSE", part, cancel)
    }

    fn unpack_browser(&self, cancel: &AtomicBool) -> Result<(), String> {
        let part = &self.pair.browser;
        let file = File::open(self.root.join(format!("{DOWNLOAD}1")))
            .map_err(|error| unwritable(&error))?;
        let mut archive = zip::ZipArchive::new(file).map_err(|_| part.unexpected())?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(|_| part.unexpected())?;
            let name = entry.name().map_err(|_| part.unexpected())?.into_owned();
            let known = name.starts_with("chrome-headless-shell-win64/")
                && pins(&self.pair.files).any(|(_, _, path)| {
                    path == name || (entry.is_dir() && path.starts_with(&name))
                });
            if !known || entry.is_symlink() {
                return Err(part.unexpected());
            }
            if !entry.is_dir() {
                self.put(&mut entry, &name, part, cancel)?;
            }
        }
        Ok(())
    }

    /// Writes one pinned file, and no more bytes than it has.
    fn put(
        &self,
        from: &mut impl Read,
        name: &str,
        part: &Part,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let size = pins(&self.pair.files)
            .find_map(|(_, size, path)| (path == name).then_some(size))
            .ok_or_else(|| part.unexpected())?;
        let path = self.folder().join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| unwritable(&error))?;
        }
        let mut file = File::create_new(path).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                part.unexpected()
            } else {
                unwritable(&error).to_owned()
            }
        })?;
        let mut buffer = vec![0; 128 * 1024];
        let mut written = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.to_owned());
            }
            let read = from.read(&mut buffer).map_err(|_| part.unexpected())?;
            written += read as u64;
            if written > size || (read == 0 && written < size) {
                return Err(part.unexpected());
            }
            if read == 0 {
                return Ok(());
            }
            file.write_all(&buffer[..read])
                .map_err(|error| unwritable(&error))?;
        }
    }
}

/// Windows holds a file that was just written for a moment, for example while it is scanned.
fn remove(folder: &Path) -> bool {
    for _ in 0..50 {
        // Something may stand in the folder's place that is no folder.
        match fs::remove_dir_all(folder).or_else(|error| fs::remove_file(folder).map_err(|_| error))
        {
            Ok(()) => return true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return true,
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
    false
}

/// No room only when there is no room.
fn unwritable(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => NO_ROOM,
        _ => NO_WRITE,
    }
}

/// Fetches one archive into `into` and compares its size and hash. The connection has a thread of its
/// own, so that cancelling never waits for the network.
fn download(
    part: &Part,
    into: &Path,
    cancel: &AtomicBool,
    mut got: impl FnMut(u64),
) -> Result<(), String> {
    let maker = part.maker;
    let lost =
        || format!("ticketd couldn't connect to {maker}. Check your connection and try again.");
    let config = ureq::Agent::config_builder()
        .https_only(!cfg!(test))
        .timeout_connect(Some(Duration::from_secs(10)))
        // Only ends a thread that nobody listens to any more.
        .timeout_global(Some(Duration::from_secs(3600)))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        );
    #[cfg(test)]
    let config = config.proxy(None);
    let client: ureq::Agent = config.build().into();
    let url = part.url.clone();
    let (send, receive) = mpsc::sync_channel::<Result<Vec<u8>, ureq::Error>>(4);
    thread::spawn(move || {
        let mut body = match client.get(&url).call() {
            Ok(response) => response.into_body().into_reader(),
            Err(error) => {
                let _ = send.send(Err(error));
                return;
            }
        };
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let chunk = match body.read(&mut buffer) {
                Ok(0) => return,
                Ok(read) => Ok(buffer[..read].to_vec()),
                Err(error) => Err(ureq::Error::Io(error)),
            };
            let failed = chunk.is_err();
            if send.send(chunk).is_err() || failed {
                return;
            }
        }
    });

    let mut file = File::create(into).map_err(|error| unwritable(&error))?;
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut heard = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.to_owned());
        }
        match receive.recv_timeout(Duration::from_millis(100)) {
            Ok(Ok(chunk)) => {
                heard = Instant::now();
                size += chunk.len() as u64;
                if size > part.size {
                    return Err(part.unexpected());
                }
                hash.update(&chunk);
                file.write_all(&chunk).map_err(|error| unwritable(&error))?;
                got(chunk.len() as u64);
            }
            Ok(Err(ureq::Error::StatusCode(_))) => {
                return Err(format!("{maker} refused the download. Try again later."));
            }
            Ok(Err(error)) => {
                tracing::warn!(%error, maker, "a download failed");
                return Err(lost());
            }
            Err(mpsc::RecvTimeoutError::Timeout) if heard.elapsed() < SILENCE => {}
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(lost()),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if size == part.size && format!("{:x}", hash.finalize()) == part.sha256 {
        Ok(())
    } else {
        Err(part.unexpected())
    }
}

#[cfg(test)]
mod words {
    use super::*;

    #[test]
    fn only_a_full_disk_is_called_full() {
        let why = |kind| unwritable(&io::Error::from(kind));
        assert_eq!(why(io::ErrorKind::StorageFull), NO_ROOM);
        assert_eq!(why(io::ErrorKind::PermissionDenied), NO_WRITE);
        assert!(!NO_WRITE.contains("space"));
    }

    #[test]
    fn an_agent_hears_how_far_the_browser_is() {
        let heard = |state| waiting(&state).unwrap_or_default();
        assert_eq!(waiting(&InstallState::Ready), None);
        assert_eq!(
            heard(InstallState::Downloading {
                done: 62_900_000,
                total: download_size()
            }),
            "ticketd is still fetching its browser for agents, 62 of 143 MB. Go on with other work and try again later."
        );
        assert!(heard(InstallState::Checking).contains("still checking"));
        assert!(heard(InstallState::Missing).contains("Settings → Browser"));
        let failed = heard(InstallState::Failed {
            why: "npm refused the download. Try again later.".to_owned(),
        });
        assert!(failed.contains("npm refused the download. Try again later. The person can try again in ticketd's Settings → Browser."));
    }
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
#[path = "install_tests.rs"]
mod tests;
