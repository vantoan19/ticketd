//! Desktop-only updater. The WebView can request a check or confirm installation
//! of the current verified package, but cannot supply an endpoint or installer.
use crate::command_dispatch::blocking;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State, Url};
use tauri_plugin_updater::{Error, Update, Updater, UpdaterExt};

use crate::chat_commands::ChatBridge;
use crate::chats::Stopping;

const CHANGE_EVENT: &str = "ticketd://update-state";
const STARTUP_DELAY: Duration = Duration::from_secs(10);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const DOWNLOAD_PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const RELEASES: &str = "https://github.com/vantoan19/ticketd/releases";

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct UpdateInfo {
    version: String,
    release_url: String,
    upgrades_workspace: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Phase {
    Unavailable,
    Idle,
    Checking,
    UpToDate {
        checked_at: u64,
    },
    CheckFailed,
    Downloading {
        update: UpdateInfo,
        percent: Option<u8>,
        manual: bool,
    },
    DownloadFailed {
        update: UpdateInfo,
        error: &'static str,
        verification_failed: bool,
    },
    ManualInstall {
        update: UpdateInfo,
    },
    Ready {
        update: UpdateInfo,
    },
    ClosingChats {
        update: UpdateInfo,
    },
    Installing {
        update: UpdateInfo,
    },
}

impl Phase {
    fn for_public_key(key: Option<&str>) -> Self {
        if key.is_some_and(|key| !key.trim().is_empty()) {
            Self::Idle
        } else {
            Self::Unavailable
        }
    }

    fn may_check(&self, automatic: bool, manual: bool) -> bool {
        !matches!(self, Self::Unavailable) && (automatic || manual)
    }

    /// Keep the verified release (or an active install) visible until another verified release replaces it.
    fn report(&mut self, next: Self) {
        if !matches!(
            self,
            Self::Ready { .. } | Self::ClosingChats { .. } | Self::Installing { .. }
        ) || matches!(next, Self::Ready { .. })
        {
            *self = next;
        }
    }

    fn notice(&self) -> Option<&UpdateInfo> {
        match self {
            Self::DownloadFailed { update, .. }
            | Self::ManualInstall { update }
            | Self::Ready { update } => Some(update),
            _ => None,
        }
    }
}

#[derive(Clone, serde::Serialize)]
pub struct Snapshot {
    revision: u64,
    automatic: bool,
    dismissed: bool,
    install_on_quit: bool,
    #[serde(flatten)]
    phase: Phase,
}

struct ReadyUpdate<T = Update> {
    offer: T,
    bytes: Vec<u8>,
    info: UpdateInfo,
}

struct DownloadProgress {
    downloaded: u64,
    last_percent: Option<u8>,
    last_reported_at: Option<std::time::Instant>,
    interval: Duration,
}

impl DownloadProgress {
    fn new(interval: Duration) -> Self {
        Self {
            downloaded: 0,
            last_percent: None,
            last_reported_at: None,
            interval,
        }
    }

    fn on_chunk(
        &mut self,
        chunk_length: usize,
        content_length: Option<u64>,
        now: std::time::Instant,
    ) -> Option<u8> {
        self.downloaded = self
            .downloaded
            .saturating_add(u64::try_from(chunk_length).unwrap_or(u64::MAX));
        let total = content_length.filter(|total| *total > 0)?;
        let percent = u8::try_from(
            (u128::from(self.downloaded).min(u128::from(total)) * 100) / u128::from(total),
        )
        .unwrap_or(100);
        if self.last_percent.is_some_and(|last| percent <= last) {
            return None;
        }
        let should_emit = match self.last_reported_at {
            None => true,
            Some(_) if percent == 100 => true,
            Some(last_at) => now.saturating_duration_since(last_at) >= self.interval,
        };
        if should_emit {
            self.last_percent = Some(percent);
            self.last_reported_at = Some(now);
            Some(percent)
        } else {
            None
        }
    }

    fn finish(&mut self) -> Option<u8> {
        if self.last_percent.is_some_and(|last| last < 100) {
            self.last_percent = Some(100);
            Some(100)
        } else {
            None
        }
    }
}

struct Session<T = Update> {
    snapshot: Snapshot,
    dismissed: Option<String>,
    dismissed_download: Option<String>,
    sequence: u64,
    check: Option<tauri::async_runtime::JoinHandle<()>>,
    check_manual: bool,
    ready: Option<ReadyUpdate<T>>,
    installing: bool,
    check_error: Option<&'static str>,
    download_error: Option<&'static str>,
}

fn emit_snapshot(app: &AppHandle, snapshot: &Snapshot) {
    if let Err(error) = app.emit(CHANGE_EVENT, snapshot) {
        tracing::warn!(%error, "could not publish update state");
    }
}

impl<T> Session<T> {
    fn next_snapshot(&mut self) -> Snapshot {
        self.snapshot.revision += 1;
        self.snapshot.dismissed = match &self.snapshot.phase {
            Phase::Downloading {
                update,
                manual: true,
                ..
            } => self.dismissed_download.as_ref() == Some(&update.version),
            phase => phase
                .notice()
                .is_some_and(|info| self.dismissed.as_ref() == Some(&info.version)),
        };
        self.snapshot.clone()
    }

    fn publish(&mut self, app: &AppHandle) {
        let snapshot = self.next_snapshot();
        emit_snapshot(app, &snapshot);
    }

    fn begin_check(&mut self, manual: bool) -> u64 {
        self.sequence += 1;
        self.check_manual = manual;
        if manual {
            self.dismissed_download = None;
            self.dismissed = None;
        }
        self.sequence
    }

    fn promote_manual_check(&mut self) -> bool {
        self.check_manual = true;
        self.dismissed_download = None;
        self.dismissed = None;
        if let Phase::Downloading {
            manual: current_manual,
            ..
        } = &mut self.snapshot.phase
            && !*current_manual
        {
            *current_manual = true;
            return true;
        }
        false
    }

    fn report_download_progress(&mut self, sequence: u64, percent: Option<u8>) -> bool {
        if self.sequence != sequence {
            return false;
        }
        if let Phase::Downloading {
            percent: current, ..
        } = &mut self.snapshot.phase
            && *current != percent
        {
            *current = percent;
            return true;
        }
        false
    }

    fn dismiss(&mut self, version: &str) -> bool {
        if matches!(
            &self.snapshot.phase,
            Phase::Downloading {
                update,
                manual: true,
                ..
            } if update.version == version
        ) {
            self.dismissed_download = Some(version.to_owned());
            return true;
        }
        if self
            .snapshot
            .phase
            .notice()
            .is_some_and(|update| update.version == version)
        {
            self.dismissed = Some(version.to_owned());
            return true;
        }
        false
    }

    fn complete_download_ready(&mut self, offer: T, bytes: Vec<u8>, info: UpdateInfo) -> Phase {
        self.dismissed_download = None;
        if self.dismissed.as_ref() == Some(&info.version) {
            self.dismissed = None;
        }
        self.download_error = None;
        self.ready = Some(ReadyUpdate {
            offer,
            bytes,
            info: info.clone(),
        });
        Phase::Ready { update: info }
    }

    fn check_failed(
        &mut self,
        app: &AppHandle,
        error_kind: &'static str,
        error: &str,
        elapsed_ms: u64,
    ) {
        if self.check_error != Some(error_kind) {
            tracing::warn!(error_kind, error, elapsed_ms, "update check failed");
            self.check_error = Some(error_kind);
        }
        self.finish(app, Phase::CheckFailed);
    }

    fn finish_phase(&mut self, phase: Phase) -> Snapshot {
        self.check = None;
        self.check_manual = false;
        self.dismissed_download = None;
        self.snapshot.phase.report(phase);
        self.next_snapshot()
    }

    fn finish(&mut self, app: &AppHandle, phase: Phase) {
        let snapshot = self.finish_phase(phase);
        emit_snapshot(app, &snapshot);
    }
}

pub struct Updates {
    // Presence of a per-device marker disables automatic checks. We never write
    // this preference into the synced Workspace.
    disabled_file: Result<PathBuf, String>,
    session: Mutex<Session>,
}

impl Updates {
    fn lock(&self) -> MutexGuard<'_, Session> {
        self.session
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

pub fn start(app: &AppHandle) {
    let phase = Phase::for_public_key(
        app.config()
            .plugins
            .0
            .get("updater")
            .and_then(|config| config["pubkey"].as_str()),
    );
    let available = !matches!(phase, Phase::Unavailable);
    let disabled_file = app
        .path()
        .app_config_dir()
        .map(|dir| dir.join("automatic-updates-off"))
        .map_err(|error| error.to_string());
    let automatic = match disabled_file
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|path| path.try_exists().map_err(|error| error.to_string()))
    {
        Ok(disabled) => !disabled,
        Err(error) => {
            tracing::warn!(%error, "could not read automatic update preference");
            // If we don't know the saved choice, wait for an explicit check.
            false
        }
    };
    app.manage(Updates {
        disabled_file,
        session: Mutex::new(Session {
            snapshot: Snapshot {
                revision: 0,
                automatic: available && automatic,
                dismissed: false,
                install_on_quit: matches!(std::env::consts::OS, "macos" | "windows"),
                phase,
            },
            dismissed: None,
            dismissed_download: None,
            sequence: 0,
            check: None,
            check_manual: false,
            ready: None,
            installing: false,
            check_error: None,
            download_error: None,
        }),
    });

    if !available {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut timer =
            tokio::time::interval_at(tokio::time::Instant::now() + STARTUP_DELAY, CHECK_INTERVAL);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            timer.tick().await;
            start_check(&app, false);
        }
    });
}

#[tauri::command]
pub fn updates_state(updates: State<'_, Updates>) -> Snapshot {
    updates.lock().snapshot.clone()
}

#[tauri::command]
pub fn updates_set_automatic(app: AppHandle, enabled: bool) -> Result<Snapshot, String> {
    let updates = app.state::<Updates>();
    let mut session = updates.lock();
    if matches!(session.snapshot.phase, Phase::Unavailable) || session.snapshot.automatic == enabled
    {
        return Ok(session.snapshot.clone());
    }
    let path = updates
        .disabled_file
        .as_ref()
        .map_err(ToString::to_string)?;
    save_preference(path, enabled).map_err(|error| {
        tracing::warn!(%error, "could not save automatic update preference");
        error.to_string()
    })?;
    session.snapshot.automatic = enabled;
    if !enabled && let Some(check) = session.check.take() {
        check.abort();
        session.sequence += 1;
        session.check_manual = false;
        session.dismissed_download = None;
        if matches!(
            session.snapshot.phase,
            Phase::Checking | Phase::Downloading { .. }
        ) {
            session.snapshot.phase = Phase::Idle;
        }
        tracing::info!("update request cancelled");
    }
    session.publish(&app);
    Ok(session.snapshot.clone())
}

fn save_preference(path: &Path, enabled: bool) -> io::Result<()> {
    if enabled {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    } else {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::File::create(path)?;
        Ok(())
    }
}

#[tauri::command]
pub fn updates_check(app: AppHandle) {
    start_check(&app, true);
}

fn start_check(app: &AppHandle, manual: bool) {
    let updates = app.state::<Updates>();
    let mut session = updates.lock();
    if session.installing
        || !session
            .snapshot
            .phase
            .may_check(session.snapshot.automatic, manual)
    {
        return;
    }
    if session.check.is_some() {
        if manual && session.promote_manual_check() {
            session.publish(app);
        }
        return;
    }
    let sequence = session.begin_check(manual);
    let worker_app = app.clone();
    session.check = Some(tauri::async_runtime::spawn(async move {
        check(worker_app, sequence).await;
    }));
    if session.ready.is_none() {
        session.snapshot.phase = Phase::Checking;
        session.publish(app);
    }
}

fn updater(app: &AppHandle) -> tauri_plugin_updater::Result<Updater> {
    let builder = app
        .updater_builder()
        .timeout(Duration::from_secs(120))
        .configure_client(|client| client.https_only(true))
        .version_comparator(|current, release| {
            release.version.pre.is_empty() && release.version > current
        });
    // Only debug builds can opt into a loopback feed. The public key still
    // comes from the bundle's build-time configuration, like a release key.
    #[cfg(debug_assertions)]
    let builder = if let Ok(endpoint) = std::env::var("TICKETD_TEST_UPDATE_ENDPOINT") {
        let url = Url::parse(&endpoint)?;
        if !is_test_url(&url) {
            return Err(Error::InsecureTransportProtocol);
        }
        builder
            .no_proxy()
            .configure_client(|client| client.https_only(false))
            .endpoints(vec![url])?
    } else {
        builder
    };
    builder.build()
}

#[cfg(debug_assertions)]
fn is_test_url(url: &Url) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
}

fn allows_download(url: &Url) -> bool {
    #[cfg(debug_assertions)]
    if std::env::var("TICKETD_TEST_UPDATE_ENDPOINT").is_ok() && is_test_url(url) {
        return true;
    }
    url.scheme() == "https"
}

async fn run_download_phase<F, Fut>(
    version: &str,
    download: F,
) -> (tauri_plugin_updater::Result<Vec<u8>>, u64)
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = tauri_plugin_updater::Result<Vec<u8>>>,
{
    let started = Instant::now();
    tracing::info!(version, "update download started");
    let result = download().await;
    (result, crate::elapsed_ms(started))
}

fn record_download_result(
    download_error: &mut Option<&'static str>,
    version: &str,
    result: tauri_plugin_updater::Result<Vec<u8>>,
    elapsed_ms: u64,
) -> Result<Vec<u8>, (&'static str, &'static str)> {
    match result {
        Ok(bytes) => {
            tracing::info!(
                version,
                bytes = bytes.len(),
                elapsed_ms,
                "update downloaded and verified"
            );
            *download_error = None;
            Ok(bytes)
        }
        Err(error) => {
            let (error_kind, message) = download_failure(&error);
            if *download_error != Some(error_kind) {
                tracing::warn!(
                    version,
                    error_kind,
                    error = message,
                    elapsed_ms,
                    "update download failed"
                );
                *download_error = Some(error_kind);
            }
            Err((error_kind, message))
        }
    }
}

async fn check(app: AppHandle, sequence: u64) {
    let check_started = Instant::now();
    tracing::info!("update check started");
    let result = match updater(&app) {
        Ok(updater) => updater.check().await,
        Err(error) => Err(error),
    };
    let check_elapsed_ms = crate::elapsed_ms(check_started);
    let updates = app.state::<Updates>();
    let (offer, info) = {
        let mut session = updates.lock();
        if session.sequence != sequence {
            return;
        }
        let offer = match result {
            Ok(Some(offer)) => offer,
            Ok(None) => {
                let checked_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                tracing::info!(
                    elapsed_ms = check_elapsed_ms,
                    "update check found no newer release"
                );
                session.check_error = None;
                session.download_error = None;
                session.finish(&app, Phase::UpToDate { checked_at });
                return;
            }
            Err(error) => {
                let (error_kind, error) = check_failure(&error);
                session.check_failed(&app, error_kind, error, check_elapsed_ms);
                return;
            }
        };
        session.check_error = None;
        let info = UpdateInfo {
            release_url: format!("{RELEASES}/tag/v{}", offer.version),
            version: offer.version.clone(),
            upgrades_workspace: upgrades_workspace(&offer.raw_json, ticketd_core::FORMAT_VERSION),
        };
        tracing::info!(
            version = %info.version,
            elapsed_ms = check_elapsed_ms,
            "update check found newer release"
        );
        if session.ready.as_ref().is_some_and(|ready| {
            !semver::Version::parse(&offer.version)
                .ok()
                .zip(semver::Version::parse(&ready.offer.version).ok())
                .is_some_and(|(offered, current)| offered.cmp_precedence(&current).is_gt())
        }) {
            session.check = None;
            session.check_manual = false;
            return;
        }
        if !can_install() {
            tracing::info!(
                version = %info.version,
                elapsed_ms = check_elapsed_ms,
                "update requires manual installation"
            );
            session.finish(&app, Phase::ManualInstall { update: info });
            return;
        }
        let manual = session.check_manual;
        session.snapshot.phase.report(Phase::Downloading {
            update: info.clone(),
            percent: None,
            manual,
        });
        session.publish(&app);
        (offer, info)
    };

    let progress = Mutex::new(DownloadProgress::new(DOWNLOAD_PROGRESS_INTERVAL));
    let (result, elapsed_ms) = run_download_phase(&info.version, || async {
        if allows_download(&offer.download_url) {
            offer
                .download(
                    |chunk_length, content_length| {
                        let next = progress
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .on_chunk(chunk_length, content_length, std::time::Instant::now());
                        report_and_publish_download_progress(&app, &updates, sequence, next);
                    },
                    || {
                        let next = progress
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .finish();
                        report_and_publish_download_progress(&app, &updates, sequence, next);
                    },
                )
                .await
        } else {
            Err(Error::InsecureTransportProtocol)
        }
    })
    .await;
    let mut session = updates.lock();
    if session.sequence != sequence {
        tracing::info!(
            version = %info.version,
            elapsed_ms,
            succeeded = result.is_ok(),
            "update download superseded"
        );
        return;
    }
    let phase = match record_download_result(
        &mut session.download_error,
        &info.version,
        result,
        elapsed_ms,
    ) {
        Ok(bytes) => session.complete_download_ready(offer, bytes, info),
        Err((error_kind, error)) => Phase::DownloadFailed {
            update: info,
            error,
            verification_failed: error_kind == "signature",
        },
    };
    session.finish(&app, phase);
}

fn report_and_publish_download_progress(
    app: &AppHandle,
    updates: &Updates,
    sequence: u64,
    next: Option<u8>,
) {
    if let Some(percent) = next {
        let mut session = updates.lock();
        if session.report_download_progress(sequence, Some(percent)) {
            session.publish(app);
        }
    }
}

// HTTP and feed errors can quote private proxy URLs or arbitrary server text.
// Record their kind and a local description, and never log the remote input.
fn check_failure(error: &Error) -> (&'static str, &'static str) {
    match error {
        Error::Reqwest(error) if error.is_timeout() => ("timeout", "update request timed out"),
        Error::Reqwest(error) if error.is_decode() => {
            ("invalid_manifest", "update manifest is not valid JSON")
        }
        Error::Reqwest(_) => ("request", "could not reach the update server"),
        Error::Serialization(_) => ("invalid_manifest", "update manifest is invalid"),
        Error::ReleaseNotFound => (
            "release_not_found",
            "update server did not return a release",
        ),
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => (
            "target_not_found",
            "release has no update for this platform",
        ),
        _ => ("check_failed", "updater could not check for a release"),
    }
}

fn download_failure(error: &Error) -> (&'static str, &'static str) {
    match error {
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => {
            ("signature", "The update signature could not be verified.")
        }
        Error::InsecureTransportProtocol => {
            ("insecure_url", "The update download link is insecure.")
        }
        Error::Reqwest(error) if error.is_timeout() => {
            ("timeout", "The update download timed out.")
        }
        _ => (
            "download_failed",
            "The update download could not be completed.",
        ),
    }
}

#[tauri::command]
pub fn updates_dismiss(app: AppHandle, version: String) {
    let updates = app.state::<Updates>();
    let mut session = updates.lock();
    if session.dismiss(&version) {
        session.publish(&app);
    }
}

fn ready_for<T>(session: &Session<T>, version: &str) -> bool {
    matches!(&session.snapshot.phase, Phase::Ready { update } if update.version == version)
}

#[tauri::command]
pub async fn updates_restart_details(app: AppHandle, version: String) -> Result<Stopping, String> {
    if !ready_for(&app.state::<Updates>().lock(), &version) {
        return Err("This update is no longer ready. Check for updates again.".into());
    }
    blocking(move || app.state::<ChatBridge>().chats().stopping())
        .await
        .map_err(|error| error.to_string())
}

#[cfg(any(not(target_os = "windows"), test))]
fn request_restart_with(version: &str, elapsed_ms: u64, request: impl FnOnce()) {
    tracing::info!(version, elapsed_ms, "update restart requested");
    request();
}

#[tauri::command]
pub async fn updates_install(app: AppHandle, version: String) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    let started = Instant::now();
    let install_app = app.clone();
    let install_version = version.clone();
    let result = blocking(move || install(&install_app, Some(&install_version)))
        .await
        .map_err(|error| error.to_string())?;
    result?;
    #[cfg(not(target_os = "windows"))]
    request_restart_with(&version, crate::elapsed_ms(started), || {
        app.request_restart();
    });
    Ok(())
}

/// Whether installing the update raises the workspace format. The release's
/// manifest names the format it ships; a manifest that doesn't (a release from
/// before it did, or one assembled by hand) is treated as raising it, so the
/// person gets the warning rather than a failed check.
fn upgrades_workspace(manifest: &serde_json::Value, installed: i64) -> bool {
    manifest["format_version"]
        .as_i64()
        .filter(|format| *format > 0)
        .is_none_or(|format| format > installed)
}

/// Quitting installs a ready update only where that needs no prompt, and only
/// when it keeps the workspace format: a format change is named in the restart
/// prompt first (ADR 0019), so it installs only from Restart to update.
fn should_install_on_quit(platform: &str, upgrades_workspace: Option<bool>) -> bool {
    matches!(platform, "macos" | "windows") && upgrades_workspace == Some(false)
}

pub fn install_on_quit(app: &AppHandle) {
    if app.try_state::<Updates>().is_some() {
        // We are already exiting. `install` decides under the session lock and
        // logs any failure before shutdown continues.
        let _ = install(app, None);
    }
}

pub fn install_in_progress(app: &AppHandle) -> bool {
    app.try_state::<Updates>()
        .is_some_and(|updates| updates.lock().installing)
}

fn run_installer_handoff(
    version: &str,
    restart: bool,
    handoff: impl FnOnce() -> tauri_plugin_updater::Result<()>,
) -> tauri_plugin_updater::Result<()> {
    let started = Instant::now();
    tracing::info!(version, restart, "update installer handoff started");
    let result = handoff();
    tracing::info!(
        version,
        restart,
        elapsed_ms = crate::elapsed_ms(started),
        succeeded = result.is_ok(),
        "update installer handoff finished"
    );
    result
}

fn install(app: &AppHandle, requested_version: Option<&str>) -> Result<(), String> {
    let updates = app.state::<Updates>();
    run_install_with(
        &updates.session,
        requested_version,
        std::env::consts::OS,
        |snapshot| emit_snapshot(app, snapshot),
        // Windows ends the program from inside the installer, without the usual quit. So what Quit
        // ends is ended first: the agents' browsers, whose programs and files are gone on return.
        (
            || crate::browser_use::shutdown(app),
            || crate::chat_commands::shutdown(app),
        ),
        || {
            crate::chat_commands::cancel_shutdown(app);
            crate::browser_use::cancel_shutdown(app);
        },
        |ready, restart| {
            let started = Instant::now();
            #[cfg(windows)]
            let result = install_windows(ready, restart);
            #[cfg(not(windows))]
            let result = install_package(ready, restart);
            result.map_err(|error| {
                let (error_kind, summary) = install_failure(&error);
                tracing::warn!(
                    version = %ready.info.version,
                    error_kind,
                    error = summary,
                    elapsed_ms = crate::elapsed_ms(started),
                    "update install failed"
                );
                match error {
                    Error::PreviousAppNotRestored(path) => format!(
                        "The previous app was left at {}.",
                        ticketd_diagnostics::display_path(&path)
                    ),
                    other => other.to_string(),
                }
            })
        },
    )
    .map(|_| ())
}

fn run_install_with<T>(
    session_mutex: &Mutex<Session<T>>,
    requested_version: Option<&str>,
    platform: &str,
    emit: impl Fn(&Snapshot),
    (end_browsers, drain_chats): (impl FnOnce(), impl FnOnce()),
    cancel_shutdown: impl FnOnce(),
    run_installer: impl FnOnce(&ReadyUpdate<T>, bool) -> Result<(), String>,
) -> Result<bool, String> {
    let restart = requested_version.is_some();
    let (ready, closing_snapshot) = {
        let mut session = session_mutex
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if session.installing
            || requested_version.is_some_and(|version| !ready_for(&session, version))
        {
            return Err("This update is no longer ready. Check for updates again.".into());
        }
        // On quit (no requested version), decide on the update taken here, so a
        // download that finished since can't bypass the format notice.
        if requested_version.is_none()
            && !should_install_on_quit(
                platform,
                session
                    .ready
                    .as_ref()
                    .map(|ready| ready.info.upgrades_workspace),
            )
        {
            return Ok(false);
        }
        let Some(ready) = session.ready.take() else {
            return Err("This update is no longer ready. Check for updates again.".into());
        };
        if let Some(check) = session.check.take() {
            check.abort();
            session.sequence += 1;
            session.check_manual = false;
        }
        session.installing = true;
        let closing_snapshot = if restart {
            session.snapshot.phase = Phase::ClosingChats {
                update: ready.info.clone(),
            };
            Some(session.next_snapshot())
        } else {
            None
        };
        (ready, closing_snapshot)
    };

    if let Some(snapshot) = closing_snapshot {
        emit(&snapshot);
        end_browsers();
        drain_chats();
        let installing_snapshot = {
            let mut session = session_mutex
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            session.snapshot.phase = Phase::Installing {
                update: ready.info.clone(),
            };
            session.next_snapshot()
        };
        emit(&installing_snapshot);
    }

    let version = ready.info.version.as_str();
    let install_started = Instant::now();
    tracing::info!(version, "update install started");
    match run_installer(&ready, restart) {
        Ok(()) => {
            tracing::info!(
                version,
                elapsed_ms = crate::elapsed_ms(install_started),
                "update installed"
            );
            Ok(true)
        }
        Err(message) => {
            if restart {
                cancel_shutdown();
            }
            let restored_snapshot = {
                let mut session = session_mutex
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                session.installing = false;
                let restored_snapshot = if restart {
                    session.snapshot.phase = Phase::Ready {
                        update: ready.info.clone(),
                    };
                    Some(session.next_snapshot())
                } else {
                    None
                };
                session.ready = Some(ready);
                restored_snapshot
            };
            if let Some(snapshot) = restored_snapshot {
                emit(&snapshot);
            }
            Err(message)
        }
    }
}

fn install_failure(error: &Error) -> (&'static str, &'static str) {
    match error {
        Error::PreviousAppNotRestored(_) => (
            "previous_app_not_restored",
            "could not restore the previous app",
        ),
        Error::InvalidUpdaterFormat | Error::BinaryNotFoundInArchive => {
            ("invalid_package", "update package format is invalid")
        }
        Error::TempDirNotFound | Error::TempDirNotOnSameMountPoint => (
            "temporary_directory",
            "could not prepare a temporary directory",
        ),
        Error::AuthenticationFailed => (
            "authentication",
            "installer authentication failed or was cancelled",
        ),
        Error::DebInstallFailed => ("deb_install_failed", "dpkg could not install the update"),
        Error::Io(_) => ("io", "the update installer encountered an I/O error"),
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => download_failure(error),
        _ => ("install_failed", "updater could not install the package"),
    }
}

#[cfg(windows)]
fn install_windows(ready: &ReadyUpdate, restart: bool) -> tauri_plugin_updater::Result<()> {
    // The plugin exits directly after handing off to MSI. Restart now already
    // drained Chats in `install` before publishing `Phase::Installing`.
    run_installer_handoff(&ready.info.version, restart, || {
        ready
            .offer
            .clone()
            .restart_after_install(restart)
            .install(&ready.bytes)
    })
}

#[cfg(target_os = "linux")]
const PKEXEC: &str = "/usr/bin/pkexec";
#[cfg(target_os = "linux")]
const DPKG: &str = "/usr/bin/dpkg";

#[cfg(target_os = "linux")]
fn can_install() -> bool {
    Path::new(PKEXEC).is_file() && Path::new(DPKG).is_file()
}

#[cfg(not(target_os = "linux"))]
fn can_install() -> bool {
    true
}

#[cfg(target_os = "linux")]
fn install_package(ready: &ReadyUpdate, restart: bool) -> tauri_plugin_updater::Result<()> {
    run_installer_handoff(&ready.info.version, restart, || {
        // The plugin's Linux installer falls back to sudo (including after an
        // admin prompt is cancelled). Only the system admin prompt is used here.
        ready.offer.verify(&ready.bytes)?;
        let directory = tempfile::tempdir()?;
        let package = directory.path().join("ticketd.deb");
        std::fs::write(&package, &ready.bytes)?;
        let status = std::process::Command::new(PKEXEC)
            .args([DPKG, "-i"])
            .arg(&package)
            .status()?;
        match status.code() {
            Some(0) => Ok(()),
            Some(126 | 127) => Err(Error::AuthenticationFailed),
            _ => Err(Error::DebInstallFailed),
        }
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
fn install_package(ready: &ReadyUpdate, restart: bool) -> tauri_plugin_updater::Result<()> {
    run_installer_handoff(&ready.info.version, restart, || {
        ready.offer.install(&ready.bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_installs_only_an_already_verified_update_on_unattended_platforms() {
        for platform in ["macos", "windows"] {
            assert!(should_install_on_quit(platform, Some(false)));
            assert!(!should_install_on_quit(platform, None));
            assert!(
                !should_install_on_quit(platform, Some(true)),
                "a format change installs only after the restart prompt names it"
            );
        }
        assert!(!should_install_on_quit("linux", Some(false)));
    }

    #[test]
    fn the_manifest_names_whether_an_update_raises_the_workspace_format() {
        let manifest = |format: serde_json::Value| serde_json::json!({ "format_version": format });
        assert!(!upgrades_workspace(&manifest(5.into()), 5));
        assert!(!upgrades_workspace(&manifest(4.into()), 5));
        assert!(upgrades_workspace(&manifest(6.into()), 5));
    }

    #[test]
    fn a_manifest_without_a_usable_format_is_assumed_to_raise_it() {
        assert!(upgrades_workspace(&serde_json::json!({}), 5));
        for format in [
            serde_json::json!(null),
            serde_json::json!("6"),
            serde_json::json!(0),
            serde_json::json!(-1),
        ] {
            assert!(upgrades_workspace(
                &serde_json::json!({ "format_version": format }),
                5
            ));
        }
    }

    #[test]
    fn a_ready_version_remains_visible_until_the_replacement_is_verified() {
        let update = |version: &str| UpdateInfo {
            version: version.into(),
            release_url: format!("{RELEASES}/tag/v{version}"),
            upgrades_workspace: false,
        };
        let mut phase = Phase::Ready {
            update: update("0.2.0"),
        };
        phase.report(Phase::Downloading {
            update: update("0.3.0"),
            percent: None,
            manual: false,
        });
        assert_eq!(phase.notice().unwrap().version, "0.2.0");
        phase.report(Phase::DownloadFailed {
            update: update("0.3.0"),
            error: "The update signature could not be verified.",
            verification_failed: true,
        });
        assert!(matches!(&phase, Phase::Ready { update } if update.version == "0.2.0"));
        phase.report(Phase::UpToDate { checked_at: 1 });
        assert_eq!(phase.notice().unwrap().version, "0.2.0");
        phase.report(Phase::Ready {
            update: update("0.3.0"),
        });
        assert_eq!(phase.notice().unwrap().version, "0.3.0");
    }

    #[test]
    fn builds_without_an_embedded_key_skip_scheduled_and_manual_checks() {
        for key in [None, Some(""), Some("  ")] {
            let phase = Phase::for_public_key(key);
            assert!(!phase.may_check(true, false));
            assert!(!phase.may_check(true, true));
        }
        let phase = Phase::for_public_key(Some("embedded public key"));
        assert!(phase.may_check(true, false));
        assert!(!phase.may_check(false, false));
        assert!(phase.may_check(false, true));
    }

    fn sample_info(version: &str, upgrades_workspace: bool) -> UpdateInfo {
        UpdateInfo {
            version: version.into(),
            release_url: format!("{RELEASES}/tag/v{version}"),
            upgrades_workspace,
        }
    }

    fn test_session(phase: Phase, ready: Option<ReadyUpdate<()>>) -> Mutex<Session<()>> {
        Mutex::new(Session {
            snapshot: Snapshot {
                revision: 0,
                automatic: true,
                dismissed: false,
                install_on_quit: true,
                phase,
            },
            dismissed: None,
            dismissed_download: None,
            sequence: 0,
            check: None,
            check_manual: false,
            ready,
            installing: false,
            check_error: None,
            download_error: None,
        })
    }

    #[test]
    fn download_and_installer_handoff_log_phase_timings_without_urls_or_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let logs = ticketd_diagnostics::DesktopLogs::open(dir.path(), Default::default());
        let ok_info = sample_info("0.3.0", false);
        let ok_session = test_session(
            Phase::Ready {
                update: ok_info.clone(),
            },
            Some(ReadyUpdate {
                offer: (),
                bytes: vec![1, 2, 3],
                info: ok_info,
            }),
        );
        let fail_info = sample_info("0.3.1", false);
        let fail_session = test_session(
            Phase::Ready {
                update: fail_info.clone(),
            },
            Some(ReadyUpdate {
                offer: (),
                bytes: vec![1, 2, 3],
                info: fail_info,
            }),
        );

        logs.with_default(|| {
            let mut download_error = None;
            let (ok_bytes, elapsed_ms) =
                tauri::async_runtime::block_on(run_download_phase("0.3.0", || async {
                    Ok(vec![1u8; 64])
                }));
            assert_eq!(
                record_download_result(&mut download_error, "0.3.0", ok_bytes, elapsed_ms)
                    .map(|bytes| bytes.len()),
                Ok(64)
            );

            let (err_bytes, err_ms) =
                tauri::async_runtime::block_on(run_download_phase("0.3.1", || async {
                    Err(Error::InsecureTransportProtocol)
                }));
            assert!(
                record_download_result(&mut download_error, "0.3.1", err_bytes, err_ms).is_err()
            );

            let ok = run_install_with(
                &ok_session,
                Some("0.3.0"),
                "macos",
                |_| {},
                (|| {}, || {}),
                || {},
                |ready, restart| {
                    run_installer_handoff(&ready.info.version, restart, || Ok(()))
                        .map_err(|error| error.to_string())
                },
            );
            assert_eq!(ok, Ok(true));
            request_restart_with("0.3.0", 15, || {});

            let failed = run_install_with(
                &fail_session,
                Some("0.3.1"),
                "macos",
                |_| {},
                (|| {}, || {}),
                || {},
                |ready, restart| {
                    let started = Instant::now();
                    run_installer_handoff(&ready.info.version, restart, || {
                        Err(Error::AuthenticationFailed)
                    })
                    .map_err(|error| {
                        let (error_kind, summary) = install_failure(&error);
                        tracing::warn!(
                            version = %ready.info.version,
                            error_kind,
                            error = summary,
                            elapsed_ms = crate::elapsed_ms(started),
                            "update install failed"
                        );
                        error.to_string()
                    })
                },
            );
            assert!(failed.is_err());
        });

        let mut lines = Vec::new();
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "log") {
                for line in std::fs::read_to_string(path).unwrap().lines() {
                    lines.push(serde_json::from_str::<serde_json::Value>(line).unwrap());
                }
            }
        }
        for line in &lines {
            assert!(!line.to_string().contains("https://"));
        }

        assert!(
            lines
                .iter()
                .any(|l| { l["message"] == "update download started" && l["version"] == "0.3.0" })
        );
        let downloaded = lines
            .iter()
            .find(|l| l["message"] == "update downloaded and verified")
            .expect("downloaded event");
        assert_eq!(downloaded["bytes"], 64);
        assert!(downloaded["elapsed_ms"].is_u64());

        let download_failed = lines
            .iter()
            .find(|l| l["message"] == "update download failed")
            .expect("download failed event");
        assert_eq!(download_failed["error_kind"], "insecure_url");
        assert!(download_failed["elapsed_ms"].is_u64());

        let handoff_started = lines
            .iter()
            .find(|l| l["message"] == "update installer handoff started" && l["version"] == "0.3.0")
            .expect("handoff started");
        assert_eq!(handoff_started["restart"], true);

        let handoff_finished = lines
            .iter()
            .find(|l| {
                l["message"] == "update installer handoff finished" && l["version"] == "0.3.0"
            })
            .expect("handoff finished");
        assert_eq!(handoff_finished["succeeded"], true);
        assert!(handoff_finished["elapsed_ms"].is_u64());

        let installed = lines
            .iter()
            .find(|l| l["message"] == "update installed" && l["version"] == "0.3.0")
            .expect("installed event");
        assert!(installed["elapsed_ms"].is_u64());

        let restart = lines
            .iter()
            .find(|l| l["message"] == "update restart requested" && l["version"] == "0.3.0")
            .expect("restart requested");
        assert_eq!(restart["elapsed_ms"], 15);

        let install_failed = lines
            .iter()
            .find(|l| l["message"] == "update install failed" && l["version"] == "0.3.1")
            .expect("install failed");
        assert_eq!(install_failed["error_kind"], "authentication");
        assert!(install_failed["elapsed_ms"].is_u64());
    }

    #[test]
    fn download_progress_throttles_known_lengths_and_stays_indeterminate_when_unknown() {
        let t0 = std::time::Instant::now();
        let mut unknown = DownloadProgress::new(Duration::from_millis(100));
        assert_eq!(unknown.on_chunk(4096, None, t0), None);
        assert_eq!(
            unknown.on_chunk(4096, Some(0), t0 + Duration::from_millis(200)),
            None
        );
        assert_eq!(unknown.finish(), None);

        let mut known = DownloadProgress::new(Duration::from_millis(100));
        // First chunk emits immediately.
        assert_eq!(known.on_chunk(50, Some(1000), t0), Some(5));
        // Intermediate progress within 100ms is throttled.
        assert_eq!(
            known.on_chunk(50, Some(1000), t0 + Duration::from_millis(20)),
            None
        );
        // Once the throttle window elapses and percentage rises, emit.
        assert_eq!(
            known.on_chunk(100, Some(1000), t0 + Duration::from_millis(100)),
            Some(20)
        );
        // Same integer percent is skipped even after the throttle interval.
        assert_eq!(
            known.on_chunk(0, Some(1000), t0 + Duration::from_millis(250)),
            None
        );
        // Completion (100%) emits immediately without waiting for the throttle interval.
        assert_eq!(
            known.on_chunk(800, Some(1000), t0 + Duration::from_millis(110)),
            Some(100)
        );
        assert_eq!(known.finish(), None);

        // If the final chunk landed below 100% within the throttle window, finish reports 100%.
        let mut finishing = DownloadProgress::new(Duration::from_millis(100));
        assert_eq!(finishing.on_chunk(100, Some(1000), t0), Some(10));
        assert_eq!(
            finishing.on_chunk(890, Some(1000), t0 + Duration::from_millis(20)),
            None
        );
        assert_eq!(finishing.finish(), Some(100));
    }

    #[test]
    fn repeated_identical_download_failures_log_once_until_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let logs = ticketd_diagnostics::DesktopLogs::open(dir.path(), Default::default());
        logs.with_default(|| {
            let mut download_error = None;
            assert!(
                record_download_result(
                    &mut download_error,
                    "0.3.1",
                    Err(Error::InsecureTransportProtocol),
                    10
                )
                .is_err()
            );
            // Same failure kind on repeat check must not emit another log entry.
            assert!(
                record_download_result(
                    &mut download_error,
                    "0.3.1",
                    Err(Error::InsecureTransportProtocol),
                    12
                )
                .is_err()
            );
            // Different failure kind emits once, then recovery resets state.
            assert!(
                record_download_result(
                    &mut download_error,
                    "0.3.1",
                    Err(Error::MissingSignedVersion),
                    14
                )
                .is_err()
            );
            assert!(record_download_result(&mut download_error, "0.3.1", Ok(vec![1]), 16).is_ok());
            assert!(
                record_download_result(
                    &mut download_error,
                    "0.3.1",
                    Err(Error::InsecureTransportProtocol),
                    18
                )
                .is_err()
            );
        });

        let mut failed_kinds = Vec::new();
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "log") {
                for line in std::fs::read_to_string(path).unwrap().lines() {
                    let v = serde_json::from_str::<serde_json::Value>(line).unwrap();
                    if v["message"] == "update download failed" {
                        failed_kinds.push(v["error_kind"].as_str().unwrap().to_owned());
                    }
                }
            }
        }
        assert_eq!(
            failed_kinds,
            vec!["insecure_url", "signature", "insecure_url"]
        );
    }

    #[test]
    fn manual_download_records_origin_can_be_dismissed_and_reappears_when_ready() {
        let session = test_session(Phase::Idle, None);
        let info = sample_info("0.3.0", false);

        {
            let mut guard = session.lock().unwrap();
            assert_eq!(guard.begin_check(false), 1);
            assert_eq!(guard.sequence, 1);
            assert!(!guard.check_manual);
            let manual = guard.check_manual;
            guard.snapshot.phase.report(Phase::Downloading {
                update: info.clone(),
                percent: None,
                manual,
            });
            assert!(matches!(
                guard.snapshot.phase,
                Phase::Downloading {
                    percent: None,
                    manual: false,
                    ..
                }
            ));
            // Stale sequence updates are ignored.
            assert!(!guard.report_download_progress(0, Some(50)));
            assert!(guard.report_download_progress(1, Some(25)));
            // A manual check during an automatic download promotes `manual` to true.
            assert!(guard.promote_manual_check());
            assert!(matches!(
                guard.snapshot.phase,
                Phase::Downloading {
                    percent: Some(25),
                    manual: true,
                    ..
                }
            ));
            // Dismissing a manual download hides the prompt without suppressing Ready.
            assert!(guard.dismiss("0.3.0"));
            let snap = guard.next_snapshot();
            assert!(snap.dismissed);

            let ready_phase = guard.complete_download_ready((), Vec::new(), info.clone());
            let ready_snap = guard.finish_phase(ready_phase);
            assert!(!ready_snap.dismissed);
            assert!(matches!(ready_snap.phase, Phase::Ready { .. }));
        }
    }

    #[test]
    fn restart_now_ends_browsers_and_chats_before_installing_and_emits_live_phases() {
        let info = sample_info("0.3.0", true);
        let session = test_session(
            Phase::Ready {
                update: info.clone(),
            },
            Some(ReadyUpdate {
                offer: (),
                bytes: vec![1, 2, 3],
                info,
            }),
        );
        let events = Mutex::new(Vec::<String>::new());

        let result = run_install_with(
            &session,
            Some("0.3.0"),
            "macos",
            |snapshot| {
                let status = serde_json::to_value(snapshot).unwrap()["status"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                events.lock().unwrap().push(format!("emit:{status}"));
            },
            (
                || events.lock().unwrap().push("end_browsers".into()),
                || events.lock().unwrap().push("drain_chats".into()),
            ),
            || {
                events.lock().unwrap().push("cancel_shutdown".into());
            },
            |_ready, restart| {
                events.lock().unwrap().push(format!("install:{restart}"));
                Ok(())
            },
        );

        assert_eq!(result, Ok(true));
        assert_eq!(
            *events.lock().unwrap(),
            vec![
                "emit:closing_chats",
                "end_browsers",
                "drain_chats",
                "emit:installing",
                "install:true",
            ]
        );
    }

    #[test]
    fn failed_restart_install_cancels_shutdown_and_restores_ready_phase() {
        let info = sample_info("0.3.0", false);
        let session = test_session(
            Phase::Ready {
                update: info.clone(),
            },
            Some(ReadyUpdate {
                offer: (),
                bytes: vec![1, 2, 3],
                info,
            }),
        );
        let events = Mutex::new(Vec::<String>::new());

        let result = run_install_with(
            &session,
            Some("0.3.0"),
            "linux",
            |snapshot| {
                let status = serde_json::to_value(snapshot).unwrap()["status"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                events.lock().unwrap().push(format!("emit:{status}"));
            },
            (
                || events.lock().unwrap().push("end_browsers".into()),
                || events.lock().unwrap().push("drain_chats".into()),
            ),
            || events.lock().unwrap().push("cancel_shutdown".into()),
            |_ready, _restart| Err("cancelled".into()),
        );

        assert_eq!(result, Err("cancelled".into()));
        assert_eq!(
            *events.lock().unwrap(),
            vec![
                "emit:closing_chats",
                "end_browsers",
                "drain_chats",
                "emit:installing",
                "cancel_shutdown",
                "emit:ready",
            ]
        );
        let guard = session.lock().unwrap();
        assert!(!guard.installing);
        assert!(guard.ready.is_some());
        assert!(matches!(guard.snapshot.phase, Phase::Ready { .. }));
    }

    #[test]
    fn silent_install_on_quit_runs_without_restart_phases_or_chat_drain() {
        let info = sample_info("0.3.0", false);
        let session = test_session(
            Phase::Ready {
                update: info.clone(),
            },
            Some(ReadyUpdate {
                offer: (),
                bytes: vec![1, 2, 3],
                info,
            }),
        );
        let events = Mutex::new(Vec::<String>::new());

        let result = run_install_with(
            &session,
            None,
            "windows",
            |snapshot| {
                let status = serde_json::to_value(snapshot).unwrap()["status"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                events.lock().unwrap().push(format!("emit:{status}"));
            },
            (
                || events.lock().unwrap().push("end_browsers".into()),
                || events.lock().unwrap().push("drain_chats".into()),
            ),
            || events.lock().unwrap().push("cancel_shutdown".into()),
            |_ready, restart| {
                events.lock().unwrap().push(format!("install:{restart}"));
                Ok(())
            },
        );

        assert_eq!(result, Ok(true));
        assert_eq!(*events.lock().unwrap(), vec!["install:false"]);
    }
}

command_family![
    updates_state,
    updates_set_automatic: blocking,
    updates_check,
    updates_dismiss,
    updates_restart_details,
    updates_install,
];
