//! Installs the bundled ticketd discovery skill into agent harnesses' skill folders.
//!
//! Each installed copy has a marker beside it holding the hash of the `SKILL.md`
//! ticketd wrote and the version that wrote it. Install and update only touch
//! copies an older or the same ticketd wrote and nobody changed; any other copy
//! is replaced only on request, after a backup.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::io::{Error, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

/// The discovery skill shipped with this build.
pub const DISCOVERY_SKILL: &str = include_str!("../../../skills/ticketd/SKILL.md");
const SKILL_FILE: &str = "SKILL.md";
const MARKER_FILE: &str = ".ticketd-managed";
const LOCK_FILE: &str = ".ticketd-managed.lock";
const SKILL_NAME: &str = "ticketd";
/// The version recorded in the marker, so a newer copy is never downgraded.
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub use crate::harnesses::{HARNESS_DESCRIPTORS as AGENTS, HarnessDescriptor as Agent};
use crate::harnesses::{SkillLocation, descriptor};

impl Agent {
    pub fn find(id: &str) -> Option<&'static Self> {
        descriptor(id)
    }

    fn home(&self, user_home: &Path, env: impl Fn(&str) -> Option<OsString>) -> PathBuf {
        self.config_home_env
            .and_then(env)
            .filter(|value| !value.is_empty())
            .map_or_else(|| user_home.join(self.config_home), PathBuf::from)
    }

    /// The folder that holds this harness's copy of the ticketd skill. `env`
    /// looks up the variables that relocate a harness home, such as
    /// `std::env::var_os`.
    pub fn skill_directory(
        &self,
        user_home: &Path,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> PathBuf {
        let (mut base, skills) = match self.skills {
            SkillLocation::ConfigHome(skills) => (self.home(user_home, env), skills),
            SkillLocation::UserHome(skills) => (user_home.to_path_buf(), skills),
        };
        base.extend(Path::new(skills).components());
        base.join(SKILL_NAME)
    }

    /// Whether the harness has run for this user: its home folder holds
    /// something besides the skills folder, which installing may create itself.
    pub fn detected(&self, user_home: &Path, env: impl Fn(&str) -> Option<OsString>) -> bool {
        let skill_root = match self.skills {
            SkillLocation::ConfigHome(path) => {
                Path::new(path).components().find_map(|part| match part {
                    Component::Normal(name) => Some(name),
                    _ => None,
                })
            }
            SkillLocation::UserHome(_) => None,
        };
        std::fs::read_dir(self.home(user_home, env)).is_ok_and(|mut entries| {
            entries.any(|entry| {
                entry.is_ok_and(|entry| {
                    let name = entry.file_name();
                    name != "skills" && Some(name.as_os_str()) != skill_root
                })
            })
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillState {
    /// The copy matches this build.
    Installed,
    /// ticketd wrote the copy, nobody changed it, and this build ships another version.
    UpdateAvailable,
    /// A newer ticketd wrote the copy and nobody changed it; this build leaves it alone.
    Newer,
    NotInstalled,
    /// ticketd wrote the copy and someone changed it since.
    Edited,
    /// The copy was not written by ticketd, or its marker cannot be read.
    Other,
    /// `SKILL.md` is a link or folder. ticketd never writes through or over it.
    NotAFile,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    Unchanged,
    Installed,
    Updated,
    /// The previous `SKILL.md` was saved at this path first.
    Replaced {
        backup: PathBuf,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// The copy is someone else's; installing needs an explicit replacement.
    #[error("{0}; review it, then replace it to install this version")]
    Conflict(&'static str),
    #[error("SKILL.md is a link or folder; remove it, then install again")]
    NotAFile,
    #[error(transparent)]
    Io(#[from] Error),
}

fn hash(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

enum Marker<'a> {
    MissingOrUnreadable,
    HashMismatch,
    Matched(Option<&'a str>),
}

fn parse_marker<'a>(marker: Option<&'a str>, content_hash: &str) -> Marker<'a> {
    let Some(marker) = marker else {
        return Marker::MissingOrUnreadable;
    };
    let mut lines = marker.lines().map(str::trim);
    if lines.next() != Some(content_hash) {
        return Marker::HashMismatch;
    }
    Marker::Matched(lines.next().filter(|version| !version.is_empty()))
}

/// Reads the state of the skill copy in `directory`.
pub fn skill_state(directory: &Path) -> std::io::Result<SkillState> {
    skill_state_for(directory, DISCOVERY_SKILL, VERSION)
}

fn inspect_skill(
    directory: &Path,
    skill: &str,
    version: &str,
) -> std::io::Result<(SkillState, bool)> {
    let path = directory.join(SKILL_FILE);
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok((SkillState::NotInstalled, false));
        }
        Err(error) => return Err(error),
    };
    if !metadata.is_file() {
        return Ok((SkillState::NotAFile, false));
    }
    let content = std::fs::read(&path)?;
    let content_hash = hash(&content);
    let marker = std::fs::read_to_string(directory.join(MARKER_FILE)).ok();
    // Check the marker even when the body matches so an older release whose
    // copy happens to have identical text still reports Newer and leaves the
    // newer version's marker intact. A marker that is missing, unreadable, or
    // not text proves nothing about who wrote a different copy.
    let parsed = parse_marker(marker.as_deref(), &content_hash);
    match parsed {
        Marker::Matched(Some(written_by)) if is_newer(written_by, version) => {
            Ok((SkillState::Newer, false))
        }
        _ if content == skill.as_bytes() => {
            let needs_marker_refresh = !matches!(
                parsed,
                Marker::Matched(Some(written_by))
                    if written_by == version || is_newer(written_by, version)
            );
            Ok((SkillState::Installed, needs_marker_refresh))
        }
        Marker::MissingOrUnreadable => Ok((SkillState::Other, false)),
        Marker::HashMismatch => Ok((SkillState::Edited, false)),
        Marker::Matched(_) => Ok((SkillState::UpdateAvailable, false)),
    }
}

fn skill_state_for(directory: &Path, skill: &str, version: &str) -> std::io::Result<SkillState> {
    inspect_skill(directory, skill, version).map(|(state, _)| state)
}

struct SemVer<'a> {
    core: [&'a str; 3],
    prerelease: Vec<PrereleaseId<'a>>,
}

enum PrereleaseId<'a> {
    Numeric(&'a str),
    Alpha(&'a str),
}

fn is_numeric_id(part: &str) -> bool {
    part == "0"
        || (part
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_digit() && *byte != b'0')
            && part.bytes().all(|byte| byte.is_ascii_digit()))
}

fn is_ident_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-'
}

fn parse_semver(version: &str) -> Option<SemVer<'_>> {
    let (without_build, build) = match version.split_once('+') {
        Some((prefix, build)) => (prefix, Some(build)),
        None => (version, None),
    };
    if let Some(build) = build
        && (build.is_empty()
            || !build
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(is_ident_char)))
    {
        return None;
    }
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (without_build, None),
    };
    let mut core_parts = core_str.split('.');
    let major = core_parts.next()?;
    let minor = core_parts.next()?;
    let patch = core_parts.next()?;
    if core_parts.next().is_some()
        || !is_numeric_id(major)
        || !is_numeric_id(minor)
        || !is_numeric_id(patch)
    {
        return None;
    }
    let prerelease = match pre_str {
        None => Vec::new(),
        Some("") => return None,
        Some(pre) => pre
            .split('.')
            .map(|part| {
                if part.is_empty() || !part.bytes().all(is_ident_char) {
                    return None;
                }
                if part.bytes().all(|byte| byte.is_ascii_digit()) {
                    is_numeric_id(part).then_some(PrereleaseId::Numeric(part))
                } else {
                    Some(PrereleaseId::Alpha(part))
                }
            })
            .collect::<Option<Vec<_>>>()?,
    };
    Some(SemVer {
        core: [major, minor, patch],
        prerelease,
    })
}

fn cmp_numeric(left: &str, right: &str) -> std::cmp::Ordering {
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

fn compare_semver(left: &SemVer<'_>, right: &SemVer<'_>) -> std::cmp::Ordering {
    for (a, b) in left.core.iter().zip(right.core.iter()) {
        let ord = cmp_numeric(a, b);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    match (left.prerelease.is_empty(), right.prerelease.is_empty()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        (false, false) => {
            for (a, b) in left.prerelease.iter().zip(right.prerelease.iter()) {
                let ord = match (a, b) {
                    (PrereleaseId::Numeric(x), PrereleaseId::Numeric(y)) => cmp_numeric(x, y),
                    (PrereleaseId::Numeric(_), PrereleaseId::Alpha(_)) => std::cmp::Ordering::Less,
                    (PrereleaseId::Alpha(_), PrereleaseId::Numeric(_)) => {
                        std::cmp::Ordering::Greater
                    }
                    (PrereleaseId::Alpha(x), PrereleaseId::Alpha(y)) => x.cmp(y),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            left.prerelease.len().cmp(&right.prerelease.len())
        }
    }
}

/// Whether release `version` comes after `than` under SemVer 2.0.0 precedence.
/// Build metadata is ignored for precedence; an unparseable version is not newer,
/// so legacy copies update as they did before versions were recorded.
fn is_newer(version: &str, than: &str) -> bool {
    matches!(
        (parse_semver(version), parse_semver(than)),
        (Some(version), Some(than)) if compare_semver(&version, &than) == std::cmp::Ordering::Greater
    )
}

/// Copies `SKILL.md` to a backup name no existing file uses.
fn back_up(directory: &Path) -> std::io::Result<PathBuf> {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let content = std::fs::read(directory.join(SKILL_FILE))?;
    for attempt in 0..1000 {
        let name = match attempt {
            0 => format!("{SKILL_FILE}.backup-{seconds}"),
            _ => format!("{SKILL_FILE}.backup-{seconds}-{attempt}"),
        };
        let backup = directory.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
        {
            Ok(mut file) => {
                file.write_all(&content)?;
                file.sync_all()?;
                return Ok(backup);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(Error::other(
        "cannot choose a free backup name for SKILL.md",
    ))
}

/// Installs or updates the bundled skill in `directory`.
///
/// An edited or foreign copy is left alone unless `replace` is set, in which
/// case it is first saved beside the new one as `SKILL.md.backup-<seconds>`.
pub fn install_skill(directory: &Path, replace: bool) -> Result<InstallOutcome, InstallError> {
    install_skill_for(directory, replace, DISCOVERY_SKILL, VERSION)
}

fn install_skill_for(
    directory: &Path,
    replace: bool,
    skill: &str,
    version: &str,
) -> Result<InstallOutcome, InstallError> {
    install_skill_inner(directory, replace, skill, version, || {})
}

/// Serializes concurrent installers targeting the same skill folder. Keep the
/// lock file on disk so every process locks the same inode; the OS releases the
/// lock automatically when the handle drops or the process dies.
fn lock_directory(directory: &Path) -> std::io::Result<std::fs::File> {
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(LOCK_FILE))?;
    fs2::FileExt::lock_exclusive(&lock)?;
    Ok(lock)
}

fn install_skill_inner(
    directory: &Path,
    replace: bool,
    skill: &str,
    version: &str,
    after_check: impl FnOnce(),
) -> Result<InstallOutcome, InstallError> {
    std::fs::create_dir_all(directory)?;
    let _lock = lock_directory(directory)?;
    let (state, needs_marker_refresh) = inspect_skill(directory, skill, version)?;
    let path = directory.join(SKILL_FILE);
    let backup = match state {
        SkillState::Installed => {
            if needs_marker_refresh {
                write_marker(directory, skill, version);
            }
            return Ok(InstallOutcome::Unchanged);
        }
        // Its marker stays as the newer ticketd wrote it.
        SkillState::Newer => return Ok(InstallOutcome::Unchanged),
        SkillState::NotAFile => return Err(InstallError::NotAFile),
        SkillState::NotInstalled | SkillState::UpdateAvailable => {
            after_check();
            None
        }
        SkillState::Edited if !replace => {
            return Err(InstallError::Conflict(
                "SKILL.md was edited after ticketd installed it",
            ));
        }
        SkillState::Other if !replace => {
            return Err(InstallError::Conflict(
                "SKILL.md was not installed by ticketd",
            ));
        }
        SkillState::Edited | SkillState::Other => {
            after_check();
            Some(back_up(directory)?)
        }
    };

    // Stage beside the destination so a failed write never leaves a partial skill.
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    staged.write_all(skill.as_bytes())?;
    staged.flush()?;
    if state == SkillState::NotInstalled {
        staged
            .persist_noclobber(&path)
            .map_err(|error| error.error)?;
    } else {
        staged.persist(&path).map_err(|error| error.error)?;
    }
    write_marker(directory, skill, version);
    Ok(match (state, backup) {
        (_, Some(backup)) => InstallOutcome::Replaced { backup },
        (SkillState::NotInstalled, None) => InstallOutcome::Installed,
        _ => InstallOutcome::Updated,
    })
}

/// Records what ticketd wrote via atomic rename. Best effort: the skill is
/// already in place, and without a marker a later version asks before replacing
/// it rather than updating silently, which is the safe direction.
fn write_marker(directory: &Path, skill: &str, version: &str) {
    let content = format!("{}\n{version}\n", hash(skill.as_bytes()));
    let Ok(mut staged) = tempfile::NamedTempFile::new_in(directory) else {
        return;
    };
    if staged.write_all(content.as_bytes()).is_err() || staged.flush().is_err() {
        return;
    }
    let _ignored = staged.persist(directory.join(MARKER_FILE));
}

/// What happened to one agent's copy when ticketd refreshed its skills.
#[derive(Debug)]
pub struct Refreshed {
    pub agent: &'static Agent,
    pub result: Result<(), InstallError>,
}

/// Rewrites every copy ticketd installed and nobody edited, for all agents.
///
/// "Unedited" is exactly [`SkillState::UpdateAvailable`]: the marker's hash is
/// the hash of the `SKILL.md` ticketd wrote, and the file on disk still has
/// that hash. A copy that is missing, current, newer, edited, someone else's or
/// not a file is skipped, so this never creates a copy in a new agent and never
/// touches anything the person changed. Run it after ticketd updates; it is safe
/// to run at any time.
pub fn refresh_unedited(
    user_home: &Path,
    env: impl Fn(&str) -> Option<OsString>,
) -> Vec<Refreshed> {
    AGENTS
        .iter()
        .filter_map(|agent| {
            let directory = agent.skill_directory(user_home, &env);
            let result = match skill_state(&directory) {
                Ok(SkillState::UpdateAvailable) => install_skill(&directory, false).map(drop),
                Ok(_) => return None,
                Err(error) => Err(error.into()),
            };
            Some(Refreshed { agent, result })
        })
        .collect()
}

fn resolve_user_home(perf_home: Option<std::ffi::OsString>) -> std::io::Result<PathBuf> {
    #[cfg(feature = "perf-lab")]
    {
        crate::perf_lab_home_from(perf_home).ok_or_else(|| {
            Error::new(
                ErrorKind::NotFound,
                "TICKETD_PERF_HOME must be set for perf-lab builds",
            )
        })
    }
    #[cfg(not(feature = "perf-lab"))]
    {
        let _ = perf_home;
        directories::BaseDirs::new()
            .map(|dirs| dirs.home_dir().to_path_buf())
            .ok_or_else(|| Error::new(ErrorKind::NotFound, "cannot find your home folder"))
    }
}

/// The user's home folder.
pub fn user_home() -> std::io::Result<PathBuf> {
    resolve_user_home(std::env::var_os("TICKETD_PERF_HOME"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_home_resolution_respects_perf_lab_isolation() {
        let isolated = std::ffi::OsString::from("/tmp/perflab/home");
        let with_override = resolve_user_home(Some(isolated.clone()));
        #[cfg(feature = "perf-lab")]
        {
            assert_eq!(with_override.ok(), Some(PathBuf::from(&isolated)));
            assert!(resolve_user_home(None).is_err());
            assert!(resolve_user_home(Some(std::ffi::OsString::from("   "))).is_err());
        }
        #[cfg(not(feature = "perf-lab"))]
        {
            // Default builds ignore TICKETD_PERF_HOME and resolve the normal user home.
            let default_home = resolve_user_home(None).ok();
            assert_eq!(with_override.ok(), default_home);
        }
    }

    #[test]
    fn states_follow_who_wrote_the_copy_and_whether_it_changed() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join(SKILL_FILE);
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::NotInstalled);

        assert_eq!(
            install_skill(dir.path(), false).unwrap(),
            InstallOutcome::Installed
        );
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Installed);
        assert_eq!(
            install_skill(dir.path(), false).unwrap(),
            InstallOutcome::Unchanged
        );

        // An older ticketd copy nobody touched updates without asking.
        std::fs::write(&skill, "older ticketd skill").unwrap();
        std::fs::write(dir.path().join(MARKER_FILE), hash(b"older ticketd skill")).unwrap();
        assert_eq!(
            skill_state(dir.path()).unwrap(),
            SkillState::UpdateAvailable
        );
        assert_eq!(
            install_skill(dir.path(), false).unwrap(),
            InstallOutcome::Updated
        );

        // A user's edit is kept until replacement, which saves it first.
        std::fs::write(&skill, "user edit").unwrap();
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Edited);
        assert!(matches!(
            install_skill(dir.path(), false),
            Err(InstallError::Conflict(_))
        ));
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "user edit");
        let InstallOutcome::Replaced { backup } = install_skill(dir.path(), true).unwrap() else {
            panic!("expected a replacement");
        };
        assert_eq!(std::fs::read_to_string(backup).unwrap(), "user edit");
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Installed);
    }

    #[test]
    fn a_copy_written_by_a_newer_ticketd_is_never_downgraded() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join(SKILL_FILE);
        let marker = dir.path().join(MARKER_FILE);
        std::fs::write(&skill, "newer ticketd skill").unwrap();
        let written_by = |version: &str| {
            std::fs::write(
                &marker,
                format!("{}\n{version}\n", hash(b"newer ticketd skill")),
            )
            .unwrap();
        };

        written_by("999.0.0");
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Newer);
        for replace in [false, true] {
            assert_eq!(
                install_skill(dir.path(), replace).unwrap(),
                InstallOutcome::Unchanged
            );
        }
        assert_eq!(
            std::fs::read_to_string(&skill).unwrap(),
            "newer ticketd skill"
        );
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Newer);

        // The same or an older version, or none recorded, updates as before.
        for version in [VERSION, "0.0.1", "not a version"] {
            written_by(version);
            assert_eq!(
                skill_state(dir.path()).unwrap(),
                SkillState::UpdateAvailable
            );
        }

        // Installing records this build's version beside the hash.
        install_skill(dir.path(), false).unwrap();
        let marker = std::fs::read_to_string(&marker).unwrap();
        assert_eq!(
            marker.lines().collect::<Vec<_>>(),
            [hash(DISCOVERY_SKILL.as_bytes()).as_str(), VERSION]
        );
    }

    #[test]
    fn versions_compare_by_their_release_numbers() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("1.0.0-beta.1", "0.9.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.2.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn a_harness_is_detected_by_its_own_files_not_by_the_skills_folder() {
        let home = tempfile::tempdir().unwrap();
        let unset = |_: &str| None;
        let claude = Agent::find("claude-code").unwrap();
        assert!(!claude.detected(home.path(), unset));

        // Installing creates ~/.claude/skills; that alone is not Claude Code.
        install_skill(&claude.skill_directory(home.path(), unset), false).unwrap();
        assert!(!claude.detected(home.path(), unset));

        std::fs::write(home.path().join(".claude").join("settings.json"), "{}").unwrap();
        assert!(claude.detected(home.path(), unset));
    }

    #[test]
    fn a_foreign_or_unprovable_copy_needs_replacement_and_every_replacement_keeps_its_backup() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join(SKILL_FILE);
        std::fs::write(&skill, "first").unwrap();
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Other);

        // A marker that is not text is no proof of ownership, and does not block Replace.
        std::fs::write(dir.path().join(MARKER_FILE), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Other);

        // Two replacements in the same second keep both earlier copies.
        let mut backups = Vec::new();
        for content in ["first", "second"] {
            std::fs::write(&skill, content).unwrap();
            std::fs::remove_file(dir.path().join(MARKER_FILE)).unwrap();
            let InstallOutcome::Replaced { backup } = install_skill(dir.path(), true).unwrap()
            else {
                panic!("expected a replacement");
            };
            backups.push(std::fs::read_to_string(backup).unwrap());
        }
        assert_eq!(backups, ["first", "second"]);
    }

    #[test]
    fn a_folder_named_skill_md_is_reported_and_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(SKILL_FILE)).unwrap();
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::NotAFile);
        assert!(matches!(
            install_skill(dir.path(), true),
            Err(InstallError::NotAFile)
        ));
        assert!(dir.path().join(SKILL_FILE).is_dir());
    }

    #[test]
    fn claude_code_honors_its_config_folder_and_codex_uses_the_shared_folder() {
        let home = Path::new("/home/user");
        let unset = |_: &str| None;
        let config = |name: &str| (name == "CLAUDE_CONFIG_DIR").then(|| "/profile".into());
        let claude = Agent::find("claude-code").unwrap();
        assert_eq!(
            claude.skill_directory(home, unset),
            home.join(".claude").join("skills").join("ticketd")
        );
        assert_eq!(
            claude.skill_directory(home, config),
            Path::new("/profile").join("skills").join("ticketd")
        );
        let codex = Agent::find("codex").unwrap();
        assert_eq!(
            codex.skill_directory(home, config),
            home.join(".agents").join("skills").join("ticketd")
        );
    }

    #[test]
    fn refreshing_rewrites_only_copies_ticketd_wrote_and_nobody_edited() {
        let home = tempfile::tempdir().unwrap();
        let unset = |_: &str| None;
        let folder = |id: &str| Agent::find(id).unwrap().skill_directory(home.path(), unset);
        let (claude, codex, antigravity) = (
            folder("claude-code"),
            folder("codex"),
            folder("antigravity"),
        );
        for directory in [&claude, &codex, &antigravity] {
            install_skill(directory, false).unwrap();
        }
        // Claude Code: an older ticketd copy nobody touched.
        std::fs::write(claude.join(SKILL_FILE), "older ticketd skill").unwrap();
        std::fs::write(claude.join(MARKER_FILE), hash(b"older ticketd skill")).unwrap();
        // Codex: the same, then edited by hand.
        std::fs::write(codex.join(SKILL_FILE), "older ticketd skill").unwrap();
        std::fs::write(codex.join(MARKER_FILE), hash(b"older ticketd skill")).unwrap();
        std::fs::write(codex.join(SKILL_FILE), "my edit").unwrap();

        let refreshed = refresh_unedited(home.path(), unset);

        assert_eq!(refreshed.len(), 1);
        assert_eq!(refreshed[0].agent.key.as_str(), "claude-code");
        assert!(refreshed[0].result.is_ok());
        assert_eq!(skill_state(&claude).unwrap(), SkillState::Installed);
        let updated = std::fs::read_to_string(claude.join(SKILL_FILE)).unwrap();
        assert!(updated.contains("`ticketd instructions`"));
        assert!(updated.contains("`ticketd instructions <topic>`"));
        assert_eq!(
            std::fs::read_to_string(codex.join(SKILL_FILE)).unwrap(),
            "my edit"
        );
        assert_eq!(skill_state(&codex).unwrap(), SkillState::Edited);
        assert_eq!(skill_state(&antigravity).unwrap(), SkillState::Installed);
        // Nothing is left to do, and no backup was made for the unedited rewrite.
        assert!(refresh_unedited(home.path(), unset).is_empty());
        assert!(std::fs::read_dir(&claude).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("backup")
        }));
    }

    #[test]
    fn refreshing_never_installs_into_an_agent_that_has_no_copy() {
        let home = tempfile::tempdir().unwrap();
        assert!(refresh_unedited(home.path(), |_| None).is_empty());
        assert!(!home.path().join(".claude").exists());
        assert!(!home.path().join(".gemini").exists());
    }

    const LOCK_FILE_ENV: &str = "TICKETD_TEST_SKILL_LOCK_FILE";

    fn spawn_lock_holder(lock_path: &Path) -> std::process::Child {
        use std::io::BufRead;
        let exe = std::env::current_exe().unwrap();
        let mut child = std::process::Command::new(exe)
            .args([
                "--exact",
                "agent_skills::tests::lock_holder_helper",
                "--ignored",
                "--nocapture",
            ])
            .env(LOCK_FILE_ENV, lock_path)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = std::io::BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            let bytes = reader.read_line(&mut line).unwrap();
            if bytes == 0 {
                let status = child.wait().unwrap();
                panic!("child exited ({status}) before acquiring lock");
            }
            if line.trim() == "locked" {
                break;
            }
        }
        child
    }

    #[test]
    #[ignore = "helper subprocess spawned by cross-process lock tests"]
    fn lock_holder_helper() {
        use std::io::Write;
        let lock_path = std::env::var_os(LOCK_FILE_ENV).unwrap();
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .unwrap();
        fs2::FileExt::lock_exclusive(&file).unwrap();
        println!("locked");
        std::io::stdout().flush().unwrap();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    fn run_overlap_case(
        first_version: &str,
        first_skill: &str,
        second_version: &str,
        second_skill: &str,
    ) -> (InstallOutcome, InstallOutcome, String, String, SkillState) {
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            install_skill_for(dir.path(), false, "base skill 0.2.0", "0.2.0").unwrap(),
            InstallOutcome::Installed
        );

        let (first_checked_tx, first_checked_rx) = mpsc::channel();
        let (first_release_tx, first_release_rx) = mpsc::channel();
        let (second_started_tx, second_started_rx) = mpsc::channel();
        let (second_checked_tx, second_checked_rx) = mpsc::channel();
        let (second_release_tx, second_release_rx) = mpsc::channel();

        let dir1 = dir.path().to_path_buf();
        let v1 = first_version.to_owned();
        let s1 = first_skill.to_owned();
        let t1 = std::thread::spawn(move || {
            install_skill_inner(&dir1, false, &s1, &v1, || {
                let _ = first_checked_tx.send(());
                let _ = first_release_rx.recv_timeout(Duration::from_secs(5));
            })
        });

        first_checked_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();

        let dir2 = dir.path().to_path_buf();
        let v2 = second_version.to_owned();
        let s2 = second_skill.to_owned();
        let t2 = std::thread::spawn(move || {
            let _ = second_started_tx.send(());
            install_skill_inner(&dir2, false, &s2, &v2, || {
                let _ = second_checked_tx.send(());
                let _ = second_release_rx.recv_timeout(Duration::from_secs(5));
            })
        });

        second_started_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let overlapped = second_checked_rx
            .recv_timeout(Duration::from_millis(200))
            .is_ok();

        if overlapped {
            // Force the older writer to persist last whenever the check-write
            // window is unguarded.
            if is_newer(first_version, second_version) {
                first_release_tx.send(()).unwrap();
                let outcome1 = t1.join().unwrap().unwrap();
                second_release_tx.send(()).unwrap();
                let outcome2 = t2.join().unwrap().unwrap();
                let body = std::fs::read_to_string(dir.path().join(SKILL_FILE)).unwrap();
                let marker = std::fs::read_to_string(dir.path().join(MARKER_FILE)).unwrap();
                let older_state =
                    skill_state_for(dir.path(), second_skill, second_version).unwrap();
                return (outcome1, outcome2, body, marker, older_state);
            }
            second_release_tx.send(()).unwrap();
            let outcome2 = t2.join().unwrap().unwrap();
            first_release_tx.send(()).unwrap();
            let outcome1 = t1.join().unwrap().unwrap();
            let body = std::fs::read_to_string(dir.path().join(SKILL_FILE)).unwrap();
            let marker = std::fs::read_to_string(dir.path().join(MARKER_FILE)).unwrap();
            let older_state = skill_state_for(dir.path(), first_skill, first_version).unwrap();
            return (outcome1, outcome2, body, marker, older_state);
        }

        // Serialized by the lock: releasing the first lets the second proceed.
        first_release_tx.send(()).unwrap();
        let _ = second_release_tx.send(());
        let outcome1 = t1.join().unwrap().unwrap();
        let outcome2 = t2.join().unwrap().unwrap();
        let body = std::fs::read_to_string(dir.path().join(SKILL_FILE)).unwrap();
        let marker = std::fs::read_to_string(dir.path().join(MARKER_FILE)).unwrap();
        let older_state = if is_newer(first_version, second_version) {
            skill_state_for(dir.path(), second_skill, second_version).unwrap()
        } else {
            skill_state_for(dir.path(), first_skill, first_version).unwrap()
        };
        (outcome1, outcome2, body, marker, older_state)
    }

    #[test]
    fn overlapping_installs_keep_newest_copy_and_matching_marker_in_either_order() {
        let older = ("0.2.1", "skill copy 0.2.1");
        let newer = ("0.2.2", "skill copy 0.2.2");

        // Older starts first, newer overlaps.
        let (first, second, body, marker, older_state) =
            run_overlap_case(older.0, older.1, newer.0, newer.1);
        assert_eq!(body, newer.1);
        assert_eq!(
            marker.lines().collect::<Vec<_>>(),
            [hash(newer.1.as_bytes()).as_str(), newer.0]
        );
        assert_eq!(first, InstallOutcome::Updated);
        assert_eq!(second, InstallOutcome::Updated);
        assert_eq!(older_state, SkillState::Newer);

        // Newer starts first, older overlaps.
        let (first, second, body, marker, older_state) =
            run_overlap_case(newer.0, newer.1, older.0, older.1);
        assert_eq!(body, newer.1);
        assert_eq!(
            marker.lines().collect::<Vec<_>>(),
            [hash(newer.1.as_bytes()).as_str(), newer.0]
        );
        assert_eq!(first, InstallOutcome::Updated);
        assert_eq!(second, InstallOutcome::Unchanged);
        assert_eq!(older_state, SkillState::Newer);
    }

    #[test]
    fn semver_precedence_orders_prereleases_and_handles_build_metadata_and_invalid_versions() {
        let ordered = [
            "0.2.0-rc.1",
            "0.2.0-rc.2",
            "0.2.0-rc.4",
            "0.2.0-rc.10",
            "0.2.0",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for (i, lower) in ordered.iter().enumerate() {
            assert!(
                !is_newer(lower, lower),
                "{lower} must not be newer than itself"
            );
            for higher in &ordered[i + 1..] {
                assert!(
                    is_newer(higher, lower),
                    "{higher} should be newer than {lower}"
                );
                assert!(
                    !is_newer(lower, higher),
                    "{lower} must not be newer than {higher}"
                );
            }
        }

        assert!(is_newer("0.2.0-0a", "0.2.0-99"));
        assert!(is_newer("0.2.0-rc.10+build.1", "0.2.0-rc.2+build.99"));
        assert!(!is_newer("0.2.0+build.1", "0.2.0+build.2"));
        assert!(!is_newer("0.2.0+build.2", "0.2.0+build.1"));

        for invalid in [
            "",
            "garbage",
            "v0.2.0",
            "01.2.0",
            "0.2",
            "0.2.0.1",
            "0.2.0-",
            "0.2.0-rc.",
            "0.2.0-.1",
            "0.2.0-rc..1",
            "0.2.0-01",
            "0.2.0+",
            "0.2.0+build.",
            "0.2.0+a..b",
            "0.2.0-rc.1+a+b",
            "+0.2.0",
            "0.2.0-rc_1",
        ] {
            assert!(!is_newer(invalid, "0.2.0"), "{invalid:?} must not be newer");
            assert!(
                !is_newer("0.2.0", invalid),
                "0.2.0 must not beat invalid {invalid:?}"
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join(SKILL_FILE);
        let marker = dir.path().join(MARKER_FILE);
        let write_release = |body: &str, version: &str| {
            std::fs::write(&skill, body).unwrap();
            std::fs::write(&marker, format!("{}\n{version}\n", hash(body.as_bytes()))).unwrap();
        };

        write_release("rc.10 skill", "0.2.0-rc.10");
        assert_eq!(
            skill_state_for(dir.path(), "rc.2 skill", "0.2.0-rc.2").unwrap(),
            SkillState::Newer
        );
        assert_eq!(
            install_skill_for(dir.path(), true, "rc.2 skill", "0.2.0-rc.2").unwrap(),
            InstallOutcome::Unchanged
        );
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "rc.10 skill");
        assert_eq!(
            skill_state_for(dir.path(), "final skill", "0.2.0").unwrap(),
            SkillState::UpdateAvailable
        );
        assert_eq!(
            install_skill_for(dir.path(), false, "final skill", "0.2.0").unwrap(),
            InstallOutcome::Updated
        );
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "final skill");

        // Build metadata ties are not newer.
        write_release("build 1 skill", "0.2.0+build.1");
        assert_eq!(
            skill_state_for(dir.path(), "build 2 skill", "0.2.0+build.2").unwrap(),
            SkillState::UpdateAvailable
        );
        assert_eq!(
            skill_state_for(dir.path(), "build 1 skill", "0.2.0+build.2").unwrap(),
            SkillState::Installed
        );

        // Legacy unversioned and unparseable markers still update cleanly.
        for legacy in [
            hash(b"legacy skill"),
            format!("{}\nnot-a-version\n", hash(b"legacy skill")),
        ] {
            std::fs::write(&skill, "legacy skill").unwrap();
            std::fs::write(&marker, &legacy).unwrap();
            assert_eq!(
                skill_state_for(dir.path(), "new skill", "0.2.0").unwrap(),
                SkillState::UpdateAvailable
            );
        }
    }

    #[test]
    fn equal_body_copy_with_newer_marker_is_reported_newer_and_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join(SKILL_FILE);
        let marker = dir.path().join(MARKER_FILE);
        let body = "shared skill body";
        let newer_marker = format!("{}\n0.2.0-rc.10\n", hash(body.as_bytes()));
        std::fs::write(&skill, body).unwrap();
        std::fs::write(&marker, &newer_marker).unwrap();

        assert_eq!(
            skill_state_for(dir.path(), body, "0.2.0-rc.2").unwrap(),
            SkillState::Newer
        );
        for replace in [false, true] {
            assert_eq!(
                install_skill_for(dir.path(), replace, body, "0.2.0-rc.2").unwrap(),
                InstallOutcome::Unchanged
            );
        }
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), body);
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), newer_marker);

        // A mismatched hash does not prove the newer release wrote this body.
        std::fs::write(&marker, format!("{}\n999.0.0\n", hash(b"different body"))).unwrap();
        assert_eq!(
            skill_state_for(dir.path(), body, "0.2.0-rc.2").unwrap(),
            SkillState::Installed
        );

        // Missing, unversioned, or older matching markers are refreshed.
        std::fs::remove_file(&marker).unwrap();
        assert_eq!(
            skill_state_for(dir.path(), body, "0.2.0-rc.10").unwrap(),
            SkillState::Installed
        );
        assert_eq!(
            install_skill_for(dir.path(), false, body, "0.2.0-rc.10").unwrap(),
            InstallOutcome::Unchanged
        );
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), newer_marker);

        std::fs::write(&marker, format!("{}\n", hash(body.as_bytes()))).unwrap();
        install_skill_for(dir.path(), false, body, "0.2.0-rc.10").unwrap();
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), newer_marker);

        std::fs::write(&marker, format!("{}\n0.2.0-rc.2\n", hash(body.as_bytes()))).unwrap();
        install_skill_for(dir.path(), false, body, "0.2.0-rc.10").unwrap();
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), newer_marker);

        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let before_ino = std::fs::metadata(&marker).unwrap().ino();
            install_skill_for(dir.path(), false, body, "0.2.0-rc.10").unwrap();
            let after_ino = std::fs::metadata(&marker).unwrap().ino();
            assert_eq!(
                before_ino, after_ino,
                "matching marker should not be rewritten"
            );
        }
    }

    #[test]
    fn edited_and_foreign_copies_keep_file_and_marker_when_not_replacing() {
        let dir = tempfile::tempdir().unwrap();
        let skill = dir.path().join(SKILL_FILE);
        let marker = dir.path().join(MARKER_FILE);

        let original_marker = format!("{}\n0.2.0\n", hash(b"original"));
        std::fs::write(&skill, "hand edit").unwrap();
        std::fs::write(&marker, &original_marker).unwrap();
        assert!(matches!(
            install_skill_for(dir.path(), false, "new skill", "0.2.1"),
            Err(InstallError::Conflict(_))
        ));
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "hand edit");
        assert_eq!(std::fs::read_to_string(&marker).unwrap(), original_marker);

        std::fs::remove_file(&marker).unwrap();
        std::fs::write(&skill, "foreign skill").unwrap();
        assert!(matches!(
            install_skill_for(dir.path(), false, "new skill", "0.2.1"),
            Err(InstallError::Conflict(_))
        ));
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "foreign skill");
        assert!(!marker.exists());
    }

    #[test]
    fn abruptly_killed_lock_holder_does_not_block_next_install() {
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join(LOCK_FILE);
        let mut child = spawn_lock_holder(&lock_path);

        let (done_tx, done_rx) = mpsc::channel();
        let target = dir.path().to_path_buf();
        let installer = std::thread::spawn(move || {
            let result = install_skill(&target, false);
            let _ = done_tx.send(result);
        });

        let finished_while_locked = done_rx.recv_timeout(Duration::from_millis(200));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(
            finished_while_locked.is_err(),
            "installer must wait while another process holds the lock, got {finished_while_locked:?}"
        );

        let result = done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("installer should proceed once killed holder exits")
            .unwrap();
        installer.join().unwrap();
        assert_eq!(result, InstallOutcome::Installed);
        assert_eq!(skill_state(dir.path()).unwrap(), SkillState::Installed);
        assert_eq!(
            std::fs::read_to_string(dir.path().join(MARKER_FILE))
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            [hash(DISCOVERY_SKILL.as_bytes()).as_str(), VERSION]
        );
    }

    #[test]
    fn installs_into_different_folders_do_not_wait_for_each_other() {
        use std::sync::mpsc;
        use std::time::Duration;

        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let lock_a = dir_a.path().join(LOCK_FILE);
        let mut child = spawn_lock_holder(&lock_a);

        let (done_tx, done_rx) = mpsc::channel();
        let target_b = dir_b.path().to_path_buf();
        let installer = std::thread::spawn(move || {
            let _ = done_tx.send(install_skill(&target_b, false));
        });

        let result = done_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("folder B must not wait on folder A's lock")
            .unwrap();
        installer.join().unwrap();
        assert_eq!(result, InstallOutcome::Installed);
        let child_running = child.try_wait().unwrap().is_none();
        let probe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_a)
            .unwrap();
        let folder_a_locked = fs2::FileExt::try_lock_exclusive(&probe).is_err();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(
            child_running,
            "folder A lock holder should still be running"
        );
        assert!(folder_a_locked, "folder A should remain locked");
    }
}
