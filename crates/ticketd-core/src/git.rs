//! Process policy shared by ticketd's Git callers.

use std::{
    collections::BTreeSet,
    io,
    path::Path,
    process::{Command, Stdio},
};

/// Whether Git may run hooks in the selected checkout.
#[derive(Clone, Copy)]
pub enum Hooks {
    On,
    Off,
}

/// Build a quiet, noninteractive Git command in the selected checkout.
pub fn command(folder: &Path, hooks: Hooks) -> io::Result<Command> {
    command_with_environment(folder, hooks, |_| {})
}

fn command_with_environment(
    folder: &Path,
    hooks: Hooks,
    configure: impl Fn(&mut Command),
) -> io::Result<Command> {
    let mut command = base_command(folder);
    configure(&mut command);
    if matches!(hooks, Hooks::Off) {
        let null = if cfg!(windows) {
            "//./NUL"
        } else {
            "/dev/null"
        };
        command.args([
            "-c",
            &format!("core.hooksPath={null}"),
            "-c",
            "core.fsmonitor=false",
        ]);
        for event in HOOK_EVENTS {
            command.args(["-c", &format!("hook.{event}.enabled=false")]);
        }
        // Git 2.54 supports hooks defined in configuration but predates the
        // event-wide switch. Clear their event lists at command scope as well.
        for key in configured_hook_events(folder, &configure)? {
            // A Git configuration subsection may contain equals signs.
            command
                .arg(format!("--config-env={key}=TICKETD_EMPTY_HOOK_EVENT"))
                .env("TICKETD_EMPTY_HOOK_EVENT", "");
        }
    }
    Ok(command)
}

fn base_command(folder: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(folder)
        .stdin(Stdio::null())
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .env("GCM_INTERACTIVE", "Never")
        .args(["-c", "credential.interactive=false"]);

    // A caller can inherit repository-local variables from another checkout's hook.
    for key in [
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_OBJECT_DIRECTORY",
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_GRAFT_FILE",
        "GIT_INDEX_FILE",
        "GIT_NO_REPLACE_OBJECTS",
        "GIT_REPLACE_REF_BASE",
        "GIT_PREFIX",
        "GIT_SHALLOW_FILE",
        "GIT_COMMON_DIR",
    ] {
        command.env_remove(key);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW.0);
    }
    command
}

// Keep in step with githooks(5). Command-scope settings also reach Git subprocesses.
const HOOK_EVENTS: &[&str] = &[
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "receive-report",
    "push-to-checkout",
    "pre-auto-gc",
    "post-rewrite",
    "sendemail-validate",
    "fsmonitor-watchman",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

fn configured_hook_events(
    folder: &Path,
    configure: impl Fn(&mut Command),
) -> io::Result<BTreeSet<String>> {
    let mut command = base_command(folder);
    configure(&mut command);
    let output = command
        .args([
            "config",
            "--includes",
            "--null",
            "--name-only",
            "--get-regexp",
            r"^hook\..*\.event$",
        ])
        .output()?;
    // No matching keys exits 1. A configuration read error must fail closed.
    match output.status.code() {
        Some(0) => Ok(String::from_utf8(output.stdout)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
            .split_terminator('\0')
            .map(str::to_owned)
            .collect()),
        Some(1) => Ok(BTreeSet::new()),
        _ => Err(io::Error::other(format!(
            "could not read Git hook settings: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn isolated_command(folder: &Path, hooks: Hooks) -> Command {
        command_with_environment(folder, hooks, |command| {
            command
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", folder.join(".test-global-git-config"));
        })
        .unwrap()
    }

    fn git(folder: &Path, hooks: Hooks, args: &[&str]) {
        let output = isolated_command(folder, hooks).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn commit(folder: &Path, hooks: Hooks) {
        git(
            folder,
            hooks,
            &[
                "-c",
                "user.name=Ticketd Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                "Hook test",
            ],
        );
    }

    fn hook(path: &Path, marker: &str) {
        fs::write(path, format!("#!/bin/sh\nprintf ran > {marker}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn hooks_follow_policy_for_repository_and_configured_hooks_paths() {
        let repo = tempfile::tempdir().unwrap();
        let repo = repo.path();
        git(repo, Hooks::On, &["init", "--template="]);
        fs::create_dir(repo.join(".git/hooks")).unwrap();
        hook(&repo.join(".git/hooks/pre-commit"), "repository-ran");
        git(
            repo,
            Hooks::On,
            &["config", "--local", "core.hooksPath", ".git/hooks"],
        );

        commit(repo, Hooks::Off);
        assert!(!repo.join("repository-ran").exists());
        commit(repo, Hooks::On);
        assert!(repo.join("repository-ran").exists());

        fs::create_dir(repo.join("other-hooks")).unwrap();
        hook(&repo.join("other-hooks/pre-commit"), "other-ran");
        git(
            repo,
            Hooks::On,
            &["config", "core.hooksPath", "other-hooks"],
        );

        commit(repo, Hooks::Off);
        assert!(!repo.join("other-ran").exists());
        commit(repo, Hooks::On);
        assert!(repo.join("other-ran").exists());
    }

    #[test]
    fn hooks_follow_policy_for_git_config_events() {
        let repo = tempfile::tempdir().unwrap();
        let repo = repo.path();
        git(repo, Hooks::On, &["init", "--template="]);
        let supports_configured_hooks = isolated_command(repo, Hooks::On)
            .args(["hook", "list", "pre-commit"])
            .output()
            .unwrap();
        // Git added both "hook list" and configuration-backed hooks in 2.54.
        // A supported Git returns 1 when there are no hooks for this event.
        if !matches!(supports_configured_hooks.status.code(), Some(0 | 1)) {
            return;
        }

        git(
            repo,
            Hooks::On,
            &["config", "hook.test=marker.event", "pre-commit"],
        );
        git(
            repo,
            Hooks::On,
            &[
                "config",
                "hook.test=marker.command",
                "printf ran > configured-ran",
            ],
        );

        commit(repo, Hooks::Off);
        assert!(!repo.join("configured-ran").exists());
        commit(repo, Hooks::On);
        assert!(repo.join("configured-ran").exists());
    }

    #[test]
    fn worktree_creation_respects_the_hook_policy() {
        let scratch = tempfile::tempdir().unwrap();
        let repo = scratch.path().join("source");
        fs::create_dir(&repo).unwrap();
        git(&repo, Hooks::On, &["init", "--template="]);
        commit(&repo, Hooks::On);
        fs::create_dir(repo.join(".git/hooks")).unwrap();
        hook(&repo.join(".git/hooks/post-checkout"), "checkout-ran");
        git(
            &repo,
            Hooks::On,
            &["config", "core.hooksPath", ".git/hooks"],
        );

        git(
            &repo,
            Hooks::Off,
            &["worktree", "add", "-b", "ticket", "../ticket"],
        );
        assert!(!scratch.path().join("ticket/checkout-ran").exists());

        git(
            &repo,
            Hooks::On,
            &["worktree", "add", "-b", "chat", "../chat"],
        );
        assert!(scratch.path().join("chat/checkout-ran").exists());
    }

    #[test]
    fn git_password_requests_do_not_launch_askpass() {
        use std::io::Write;

        let repo = tempfile::tempdir().unwrap();
        let repo = repo.path();
        git(repo, Hooks::On, &["init", "--template="]);
        hook(&repo.join("askpass"), "askpass-ran");

        let mut attempt = isolated_command(repo, Hooks::On)
            .args([
                "-c",
                "core.askPass=./askpass",
                "-c",
                "credential.helper=",
                "credential",
                "fill",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        attempt
            .stdin
            .take()
            .unwrap()
            .write_all(b"protocol=https\nhost=example.invalid\n\n")
            .unwrap();
        assert!(!attempt.wait_with_output().unwrap().status.success());
        assert!(!repo.join("askpass-ran").exists());
    }
}
