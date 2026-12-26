use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use flate2::read::GzDecoder;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use uuid::Uuid;

use super::discovery::MINIMUM_VERSION;
use crate::install::parse_version;
use crate::stdio::version_output;

const VERSION: &str = "0.169.0";
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Release {
    version: &'static str,
    url: String,
    digest: String,
}

impl Release {
    // Pin the compatible release and each digest to the official OpenAI GitHub release.
    pub(super) fn recommended() -> Option<Self> {
        let (target, digest) = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", "aarch64") => (
                "aarch64-apple-darwin",
                "8a232260df7a12c5e83e0b4b7659e1c8d9259b41942517bc0068d8ab55c36461",
            ),
            ("linux", "x86_64") => (
                "x86_64-unknown-linux-musl",
                "3b8ed091149cc63a59046b9f094bcfa21cdb4dda15ede441ce369bcee4a71ba0",
            ),
            ("windows", "x86_64") => (
                "x86_64-pc-windows-msvc",
                "456db280d16f4393cd99a398f11b4a14a3ede68b6bd31610ce41fb10d6b65737",
            ),
            _ => return None,
        };
        Some(Self {
            version: VERSION,
            url: format!(
                "https://github.com/openai/codex/releases/download/rust-v{VERSION}/codex-package-{target}.tar.gz"
            ),
            digest: digest.to_owned(),
        })
    }

    #[cfg(test)]
    pub(super) fn fixture(url: String, digest: String) -> Self {
        Self::fixture_version(url, digest, VERSION)
    }

    #[cfg(test)]
    pub(super) fn fixture_version(url: String, digest: String, version: &'static str) -> Self {
        Self {
            version,
            url,
            digest,
        }
    }

    pub(super) fn update_from(&self, installed: Option<&str>) -> CodexUpdate {
        match (
            installed.and_then(parse_version),
            parse_version(self.version),
        ) {
            (Some(installed), Some(recommended)) if recommended >= MINIMUM_VERSION => {
                if installed < recommended {
                    CodexUpdate::Available {
                        version: self.version,
                    }
                } else {
                    CodexUpdate::Current
                }
            }
            _ => CodexUpdate::Unavailable,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CodexUpdate {
    Available { version: &'static str },
    Current,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallStage {
    Downloading,
    Verifying,
    Activating,
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("Managed Codex installation isn’t available on this platform.")]
    Unsupported,
    #[error("ticketd couldn’t locate the local installation folder.")]
    NoLocalFolder,
    #[error("The installation was canceled.")]
    Canceled,
    #[error("No ticketd-managed Codex installation is available to update.")]
    UnmanagedUpdate,
    #[error("No compatible update is available for the managed Codex installation.")]
    NoUpdate,
    #[error("Couldn’t check the managed Codex version. Check the installation and try again.")]
    UpdateUnavailable,
    #[error("The download didn’t match the official release checksum. Download it again.")]
    Digest,
    #[error("The Codex package could not be read. Download it again.")]
    Package,
    #[error("The downloaded Codex didn’t report the expected version. Download it again.")]
    Version,
    #[error(
        "Couldn’t download Codex from OpenAI’s GitHub release. Check your connection and retry."
    )]
    Download(#[from] ureq::Error),
    #[error(
        "Couldn’t write to the local installation folder. Check available space and permissions, then retry."
    )]
    Storage(#[from] io::Error),
}

#[derive(Default)]
struct DownloadGuard(Arc<AtomicBool>);

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone)]
pub struct ManagedCodex {
    root: PathBuf,
}

impl ManagedCodex {
    pub fn local() -> Option<Self> {
        #[cfg(feature = "perf-lab")]
        {
            Some(Self::at(
                ticketd_core::perf_lab_home()?.join("local/ticketd/agents/codex"),
            ))
        }
        #[cfg(not(feature = "perf-lab"))]
        {
            let folders = directories::BaseDirs::new()?;
            Some(Self::at(
                folders.data_local_dir().join("ticketd/agents/codex"),
            ))
        }
    }

    pub(super) fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn recommended_version() -> Option<&'static str> {
        Release::recommended().map(|release| release.version)
    }

    pub fn check_update(installed: Option<&str>) -> CodexUpdate {
        Release::recommended().map_or(CodexUpdate::Unavailable, |release| {
            release.update_from(installed)
        })
    }

    fn active_id(&self) -> Option<String> {
        let mut selected = String::new();
        File::open(self.root.join("current"))
            .ok()?
            .take(37)
            .read_to_string(&mut selected)
            .ok()?;
        let id = Uuid::parse_str(selected.trim()).ok()?;
        Some(id.to_string())
    }

    pub fn active(&self) -> Option<PathBuf> {
        let id = self.active_id()?;
        let executable = self.root.join("releases").join(id).join(executable_name());
        executable.is_file().then_some(executable)
    }

    pub async fn install_recommended(
        &self,
        progress: impl Fn(InstallStage) -> bool,
    ) -> Result<(), InstallError> {
        let release = Release::recommended().ok_or(InstallError::Unsupported)?;
        self.install(&release, progress).await
    }

    pub(super) async fn install(
        &self,
        release: &Release,
        progress: impl Fn(InstallStage) -> bool,
    ) -> Result<(), InstallError> {
        if !progress(InstallStage::Downloading) {
            return Err(InstallError::Canceled);
        }
        let releases = self.root.join("releases");
        fs::create_dir_all(&releases)?;
        let download_directory = self.root.clone();
        let cancel_download = DownloadGuard::default();
        let canceled = Arc::clone(&cancel_download.0);
        let expected_version = release.version;
        let release = release.clone();
        let archive =
            tokio::task::spawn_blocking(move || download(&release, &download_directory, &canceled))
                .await
                .map_err(io::Error::other)??;
        if !progress(InstallStage::Verifying) {
            return Err(InstallError::Canceled);
        }

        // Windows can keep an executable's directory in use after a version check.
        // Extract to its final location and publish only by changing the selection file.
        let id = Uuid::new_v4().to_string();
        let package = tempfile::Builder::new()
            .prefix(&id)
            .rand_bytes(0)
            .tempdir_in(releases)?;
        let package = tokio::task::spawn_blocking(move || {
            extract(archive, package.path())?;
            Ok::<_, InstallError>(package)
        })
        .await
        .map_err(io::Error::other)??;
        let executable = package.path().join(executable_name());
        let version = version_output(&executable, &[])
            .await
            .map_err(|_| InstallError::Version)?;
        let expected =
            parse_version(expected_version).filter(|version| *version >= MINIMUM_VERSION);
        if expected.is_none()
            || parse_version(&version) != expected
            || version.trim() != format!("codex-cli {expected_version}")
        {
            return Err(InstallError::Version);
        }

        if !progress(InstallStage::Activating) {
            return Err(InstallError::Canceled);
        }
        let previous_id = self.active_id();
        let mut selection = NamedTempFile::new_in(&self.root)?;
        selection.write_all(id.as_bytes())?;
        selection.as_file().sync_all()?;
        selection
            .persist(self.root.join("current"))
            .map_err(|error| error.error)?;
        let _ = package.keep();
        let releases_dir = self.root.join("releases");
        let active_id = id;
        let _ = tokio::task::spawn_blocking(move || {
            prune_superseded_releases(&releases_dir, &active_id, previous_id.as_deref());
        })
        .await;
        Ok(())
    }
}

/// Best-effort cleanup of superseded `releases/<uuid>` directories after activation.
/// Retains both the active and immediately preceding release so running sessions on
/// Unix are not unlinked out from under an update; older directories are removed and
/// failures (e.g., Windows file locks) are ignored safely.
fn prune_superseded_releases(releases: &Path, active_id: &str, previous_id: Option<&str>) {
    let Ok(entries) = fs::read_dir(releases) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == active_id || previous_id == Some(name) || Uuid::parse_str(name).is_err() {
            continue;
        }
        let path = entry.path();
        if path
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_dir())
        {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn executable_name() -> &'static str {
    if cfg!(windows) {
        "bin/codex.exe"
    } else {
        "bin/codex"
    }
}

fn download(release: &Release, path: &Path, canceled: &AtomicBool) -> Result<File, InstallError> {
    let config = ureq::Agent::config_builder()
        .https_only(!cfg!(test))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(300)))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        );
    #[cfg(test)]
    let config = config.proxy(None);
    let client: ureq::Agent = config.build().into();
    let mut response = client.get(&release.url).call()?.into_body().into_reader();
    let mut archive = tempfile::tempfile_in(path)?;
    let mut sha256 = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; 128 * 1024];
    loop {
        if canceled.load(Ordering::Relaxed) {
            return Err(InstallError::Canceled);
        }
        let read = response.read(&mut buffer).map_err(ureq::Error::Io)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > MAX_DOWNLOAD_BYTES {
            return Err(InstallError::Package);
        }
        let bytes = &buffer[..read];
        sha256.update(bytes);
        archive.write_all(bytes)?;
    }
    if format!("{:x}", sha256.finalize()) != release.digest {
        return Err(InstallError::Digest);
    }
    archive.rewind()?;
    Ok(archive)
}

fn extract(archive: File, package: &Path) -> Result<(), InstallError> {
    let mut archive = tar::Archive::new(GzDecoder::new(archive));
    let mut size = 0u64;
    for entry in archive.entries().map_err(|_| InstallError::Package)? {
        let mut entry = entry.map_err(|_| InstallError::Package)?;
        let kind = entry.header().entry_type();
        size = size.saturating_add(entry.size());
        if size > MAX_EXTRACTED_BYTES || !(kind.is_file() || kind.is_dir()) {
            return Err(InstallError::Package);
        }
        if !entry.unpack_in(package)? {
            return Err(InstallError::Package);
        }
    }
    Ok(())
}
