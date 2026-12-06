//! Finding the user's installed Codex and judging what its version supports.
//! Nothing here reads Codex's configuration or credentials.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use crate::install::Version;
pub(super) use crate::install::{LaunchEnvironment, Os, parse_version};
use crate::{Capabilities, Capability, SteeringBehavior};

/// The oldest Codex this adapter supports. 0.162.x cannot start its Windows sandbox
/// whenever another Codex process holds a runtime file open (fixed in 0.163.0, PR
/// #51822), which would fail every unattended command there. The app-server methods
/// ticketd uses are unchanged through 0.169.0 (#387).
pub(super) const MINIMUM_VERSION: Version = (0, 163, 0);

/// Where Codex may be, most specific first: `PATH` in order, then known locations.
pub(super) fn candidates(os: Os, environment: &LaunchEnvironment) -> Vec<PathBuf> {
    let names: &[&str] = match os {
        // The npm package installs a `.cmd` shim.
        Os::Windows => &["codex.exe", "codex.cmd"],
        Os::Mac | Os::Linux => &["codex"],
    };
    let home = |relative: &str| environment.home.as_ref().map(|home| home.join(relative));
    // ponytail: version-manager folders (nvm, fnm, volta) are not searched; a user
    // with such a setup selects the executable explicitly. Add them on demand.
    let known: Vec<Option<PathBuf>> = match os {
        Os::Windows => vec![
            environment
                .local_app_data
                .as_ref()
                .map(|data| data.join("Programs/OpenAI/Codex/bin")),
            environment
                .roaming_app_data
                .as_ref()
                .map(|data| data.join("npm")),
        ],
        Os::Mac => vec![
            Some(PathBuf::from("/opt/homebrew/bin")),
            Some(PathBuf::from("/usr/local/bin")),
            home(".local/bin"),
            home(".npm-global/bin"),
        ],
        Os::Linux => vec![
            home(".local/bin"),
            home(".npm-global/bin"),
            Some(PathBuf::from("/usr/local/bin")),
            Some(PathBuf::from("/usr/bin")),
            Some(PathBuf::from("/home/linuxbrew/.linuxbrew/bin")),
        ],
    };
    environment.candidates(names, known)
}

pub(super) fn locate(
    os: Os,
    environment: &LaunchEnvironment,
    is_file: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    candidates(os, environment)
        .into_iter()
        .find(|candidate| is_file(candidate))
}

/// An npm launcher can outlive or be killed separately from its app-server.
/// Supervise the package's native executable for worktree sessions.
pub(super) fn worktree_executable(
    launcher: PathBuf,
    os: Os,
    arch: &str,
) -> Result<(PathBuf, Option<PathBuf>), &'static str> {
    let canonical = launcher.canonicalize().ok();
    let windows_script = |path: &Path| {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    };
    let indirect_windows = os == Os::Windows
        && (windows_script(&launcher) || canonical.as_deref().is_some_and(windows_script));
    let package = if indirect_windows {
        windows_npm_package(&launcher)
    } else {
        canonical
            .as_deref()
            .filter(|path| path.ends_with("node_modules/@openai/codex/bin/codex.js"))
            .and_then(|path| path.parent()?.parent())
            .map(Path::to_owned)
    };
    let Some(package) = package else {
        let native = match os {
            Os::Windows if !indirect_windows => Some(launcher),
            Os::Windows => None,
            _ => canonical.filter(|path| native_unix_binary(path, os)),
        };
        return native.map(|path| (path, None)).ok_or(
            "Choose Codex’s native executable to start in a worktree. ticketd cannot track the app-server through this launcher.",
        );
    };
    let (platform, triple) = match (os, arch) {
        (Os::Windows, "x86_64") => ("win32-x64", "x86_64-pc-windows-msvc"),
        (Os::Windows, "aarch64") => ("win32-arm64", "aarch64-pc-windows-msvc"),
        (Os::Mac, "x86_64") => ("darwin-x64", "x86_64-apple-darwin"),
        (Os::Mac, "aarch64") => ("darwin-arm64", "aarch64-apple-darwin"),
        (Os::Linux, "x86_64") => ("linux-x64", "x86_64-unknown-linux-musl"),
        (Os::Linux, "aarch64") => ("linux-arm64", "aarch64-unknown-linux-musl"),
        _ => return Err("Choose a native Codex executable for this platform."),
    };
    let platform_package = format!("codex-{platform}");
    let bundled = package.join(triple_path(os, triple));
    let native = [
        package.join("node_modules/@openai").join(&platform_package),
        package.with_file_name(platform_package),
    ]
    .into_iter()
    .map(|dependency| dependency.join(triple_path(os, triple)))
    .chain(std::iter::once(bundled))
    .find(|path| path.is_file() && (os == Os::Windows || native_unix_binary(path, os)))
    .ok_or("Could not find Codex’s app-server in this installation. Reinstall Codex or choose its native executable, then retry.")?;
    Ok((native, Some(package)))
}

fn native_unix_binary(path: &Path, os: Os) -> bool {
    let mut magic = [0; 4];
    if !path.is_file()
        || fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut magic))
            .is_err()
    {
        return false;
    }
    match os {
        Os::Mac => matches!(
            u32::from_be_bytes(magic),
            0xfeedface
                | 0xcefaedfe
                | 0xfeedfacf
                | 0xcffaedfe
                | 0xcafebabe
                | 0xbebafeca
                | 0xcafebabf
                | 0xbfbafeca
        ),
        Os::Linux => &magic == b"\x7fELF",
        Os::Windows => false,
    }
}

fn triple_path(os: Os, triple: &str) -> PathBuf {
    let binary = if os == Os::Windows {
        "codex.exe"
    } else {
        "codex"
    };
    Path::new("vendor").join(triple).join("bin").join(binary)
}

fn windows_npm_package(launcher: &Path) -> Option<PathBuf> {
    let directory = launcher.parent()?;
    let shim = fs::read_to_string(launcher).ok()?;
    for (script, package) in [
        (
            r"\node_modules\@openai\codex\bin\codex.js",
            directory.join("node_modules/@openai/codex"),
        ),
        (
            r"\..\@openai\codex\bin\codex.js",
            directory.join("../@openai/codex"),
        ),
    ] {
        if shim.contains(script) && package.join("bin/codex.js").is_file() {
            return package.canonicalize().ok();
        }
    }
    None
}

pub(super) fn version_requirement() -> String {
    let (major, minor, patch) = MINIMUM_VERSION;
    format!("Codex {major}.{minor}.{patch} or newer (run `codex update`)")
}

/// What a session on this Codex version supports. An unreadable version is unknown,
/// not unsupported.
pub(super) fn capabilities(version: Option<&str>) -> Capabilities {
    fn gate<B>(version: Option<&str>, behavior: B, method: &str) -> Capability<B> {
        match version.and_then(parse_version) {
            Some(found) if found >= MINIMUM_VERSION => Capability::Supported {
                behavior,
                evidence: format!(
                    "`{method}` is in the app-server protocol of Codex {}; a live Codex \
                     0.172.0 accepted a steer into the running turn",
                    version.unwrap_or_default()
                ),
            },
            Some(_) => Capability::Unsupported {
                reason: version_requirement(),
            },
            None => Capability::Unknown {
                reason: "Codex did not report a version ticketd can read".to_owned(),
            },
        }
    }
    Capabilities {
        // Live-checked against codex-cli 0.172.0 (T-UB725): `turn/steer` with the active
        // `expectedTurnId` replies `{turnId}` (the same turn), and the text arrives as a
        // `userMessage` item of that turn; a wrong id fails with -32600 "expected active
        // turn id ... but found ...". That turn could not run a model (the account hit its
        // spend cap), so steering a running tool, image input and permission boundaries
        // are not live-confirmed; `interrupts_tools: false` stays the documented
        // behaviour of appending input.
        steering: gate(
            version,
            SteeringBehavior {
                interrupts_tools: false,
            },
            "turn/steer",
        ),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Disposable installation fixtures.

    use std::ffi::OsString;

    use super::*;

    #[test]
    fn path_wins_over_known_locations_and_a_short_launcher_path_still_finds_codex() {
        let environment = LaunchEnvironment {
            path: Some(OsString::from("/launcher/bin")),
            home: Some(PathBuf::from("/home/sam")),
            ..LaunchEnvironment::default()
        };
        let in_home = PathBuf::from("/home/sam/.local/bin/codex");
        let on_path = PathBuf::from("/launcher/bin/codex");

        let from_known = locate(Os::Linux, &environment, |path| path == in_home);
        let from_path = locate(Os::Linux, &environment, |path| {
            path == in_home || path == on_path
        });

        assert_eq!(from_known, Some(in_home.clone()));
        assert_eq!(from_path, Some(on_path.clone()));
        assert_eq!(locate(Os::Linux, &environment, |_| false), None);
    }

    #[test]
    fn windows_checks_the_installer_and_npm_locations() {
        let environment = LaunchEnvironment {
            local_app_data: Some(PathBuf::from("L")),
            roaming_app_data: Some(PathBuf::from("R")),
            ..LaunchEnvironment::default()
        };

        let candidates = candidates(Os::Windows, &environment);

        assert_eq!(
            candidates,
            vec![
                PathBuf::from("L/Programs/OpenAI/Codex/bin/codex.exe"),
                PathBuf::from("L/Programs/OpenAI/Codex/bin/codex.cmd"),
                PathBuf::from("R/npm/codex.exe"),
                PathBuf::from("R/npm/codex.cmd"),
            ]
        );
    }

    #[test]
    fn managed_windows_launches_the_native_app_server_from_the_selected_npm_install() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("node_modules/@openai/codex");
        let native = package
            .join("node_modules/@openai/codex-win32-x64")
            .join("vendor/x86_64-pc-windows-msvc/bin/codex.exe");
        fs::create_dir_all(package.join("bin")).unwrap();
        fs::write(package.join("bin/codex.js"), "").unwrap();
        fs::create_dir_all(native.parent().unwrap()).unwrap();
        fs::write(&native, "").unwrap();
        let launcher = temp.path().join("codex.cmd");
        fs::write(
            &launcher,
            r#"node "%dp0%\node_modules\@openai\codex\bin\codex.js" %*"#,
        )
        .unwrap();

        let (found, install) =
            worktree_executable(launcher.clone(), Os::Windows, "x86_64").unwrap();
        assert_eq!(
            found.canonicalize().unwrap(),
            native.canonicalize().unwrap()
        );
        assert_eq!(install, Some(package.canonicalize().unwrap()));
        fs::remove_file(&native).unwrap();
        assert!(worktree_executable(launcher.clone(), Os::Windows, "x86_64").is_err());
        fs::write(&launcher, "custom.exe %*").unwrap();
        assert!(worktree_executable(launcher, Os::Windows, "x86_64").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn managed_unix_uses_the_selected_packages_native_binary_through_an_npm_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let scope = temp.path().join("lib/node_modules/@openai");
        let package = scope.join("codex");
        let native = scope
            .join("codex-darwin-arm64")
            .join("vendor/aarch64-apple-darwin/bin/codex");
        fs::create_dir_all(package.join("bin")).unwrap();
        fs::write(package.join("bin/codex.js"), "").unwrap();
        fs::create_dir_all(native.parent().unwrap()).unwrap();
        fs::write(&native, [0xcf, 0xfa, 0xed, 0xfe]).unwrap();
        let launcher = temp.path().join("codex");
        std::os::unix::fs::symlink(package.join("bin/codex.js"), &launcher).unwrap();

        let (found, install) = worktree_executable(launcher, Os::Mac, "aarch64").unwrap();
        assert_eq!(
            found.canonicalize().unwrap(),
            native.canonicalize().unwrap()
        );
        assert_eq!(install, Some(package.canonicalize().unwrap()));
        assert_eq!(
            worktree_executable(native.clone(), Os::Mac, "aarch64").unwrap(),
            (native.canonicalize().unwrap(), None)
        );
    }

    #[test]
    fn managed_unix_requires_a_native_executable_for_an_unrecognized_launcher() {
        let temp = tempfile::tempdir().unwrap();
        let launcher = temp.path().join("codex");
        fs::write(&launcher, "#!/bin/sh\nexit 0\n").unwrap();
        assert!(worktree_executable(launcher.clone(), Os::Mac, "aarch64").is_err());
        assert!(worktree_executable(launcher.clone(), Os::Linux, "x86_64").is_err());
        fs::write(&launcher, b"\x7fELF").unwrap();
        assert_eq!(
            worktree_executable(launcher.clone(), Os::Linux, "x86_64").unwrap(),
            (launcher.canonicalize().unwrap(), None)
        );
    }

    #[test]
    fn reads_versions_and_gates_capabilities_without_guessing() {
        assert_eq!(parse_version("codex-cli 0.162.1\n"), Some((0, 162, 1)));
        assert_eq!(parse_version("codex-cli 1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("codex-cli unknown"), None);

        assert!(capabilities(Some("0.163.0")).steering.behavior().is_some());
        // The floor is 0.163.0: the Windows sandbox of 0.162.x fails to start.
        assert!(matches!(
            capabilities(Some("0.162.1")).steering,
            Capability::Unsupported { reason } if reason == "Codex 0.163.0 or newer (run `codex update`)"
        ));
        assert!(matches!(
            capabilities(Some("0.100.0")).steering,
            Capability::Unsupported { .. }
        ));
    }
}
