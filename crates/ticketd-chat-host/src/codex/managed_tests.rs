#![allow(clippy::unwrap_used, clippy::panic)] // Disposable installer and app-server fixtures.

use super::managed::{InstallError, InstallStage, ManagedCodex, Release};
use super::*;
use crate::{
    DispatchOutcome, EventKind, RuntimeGeneration, SessionStart, StartSettings, Submission,
    SubmissionId, SubmissionKind, TurnOutcome,
};
use std::io::{Read, Write};
use std::net::TcpListener;
use uuid::Uuid;

#[tokio::test]
async fn an_older_system_codex_never_starts_named_oauth_and_can_use_a_managed_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let accounts = CodexAccounts::at(temp.path().join("accounts"));
    let system = fixture_codex(temp.path(), "0.168.0");
    let mut adapter = CodexAdapter::with_executable(&system);

    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        adapter.sign_in(cancellation, |_| true).await,
        CodexSignIn::SignedIn
    );
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .add(&adapter, "Work", cancellation, |_| panic!(
                "must check the version first"
            ))
            .await
            .unwrap(),
        CodexSignIn::UpdateRequired
    );
    assert!(accounts.list().unwrap().is_empty());
    let managed = ManagedCodex::at(temp.path().join("managed"));
    let (url, digest) = release_server(&system);
    managed
        .install(&Release::fixture_version(url, digest, "0.168.0"), |_| true)
        .await
        .unwrap();
    let stale = managed.active().unwrap();
    adapter.managed = Some(managed.clone());
    adapter.accounts = Some(accounts.clone());
    assert!(matches!(
        adapter.named_executable().await,
        Err(CodexSignIn::UpdateRequired)
    ));

    let (url, digest) = release_server(&fixture_codex(temp.path(), "0.169.0"));
    adapter
        .update(&Release::fixture(url, digest), |_| true)
        .await
        .unwrap();
    let active = managed.active().unwrap();
    assert_ne!(active, stale);
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .add(&adapter, "Work", cancellation, |_| true)
            .await
            .unwrap(),
        CodexSignIn::SignedIn
    );
    let work = accounts.list().unwrap().remove(0);
    assert_eq!(adapter.executable().await, Some(system));
    assert_eq!(
        adapter
            .clone()
            .for_account(work.id)
            .unwrap()
            .executable()
            .await,
        Some(active)
    );
    assert_eq!(adapter.account_ready(work.id).await, Some(true));
}

#[tokio::test]
async fn an_incompatible_codex_reports_each_login_version_floor() {
    let temp = tempfile::tempdir().unwrap();
    let system = fixture_codex(temp.path(), "0.162.0");
    let adapter = CodexAdapter::with_executable(&system);
    let installations = adapter.installations().await;
    assert!(matches!(installations.system,
        Inspection::Incompatible { executable, requirement, .. }
            if executable == system && requirement == "Codex 0.163.0 or newer (run `codex update`)"));
    assert!(matches!(installations.named,
        Inspection::Incompatible { executable, requirement, .. }
            if executable == system && requirement == "Codex 0.169.0 or newer for named accounts"));
}

#[tokio::test]
async fn cancellation_closes_the_named_login_and_recovery_probe_processes() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let accounts = CodexAccounts::at(dir.join("accounts"));
    let adapter = CodexAdapter::with_executable(fixture_codex(dir, "0.169.0"));
    let stop_probe = |stop: tokio::sync::oneshot::Sender<()>| async move {
        tokio::time::timeout(std::time::Duration::from_secs(15), async {
            while !dir.join("probe-waiting").exists() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        stop.send(()).unwrap();
    };
    std::fs::write(dir.join("block-probe"), []).unwrap();
    let (stop, cancel) = tokio::sync::oneshot::channel();
    let (result, ()) = tokio::join!(
        accounts.add(&adapter, "Work", cancel, |_| true),
        stop_probe(stop)
    );
    assert_eq!(result.unwrap(), CodexSignIn::Canceled);
    assert!(dir.join("probe-closed").exists());
    assert!(accounts.list().unwrap().is_empty());
    for marker in ["block-probe", "probe-waiting", "probe-closed"] {
        std::fs::remove_file(dir.join(marker)).unwrap();
    }
    let (_stop, cancel) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .add(&adapter, "Work", cancel, |_| true)
            .await
            .unwrap(),
        CodexSignIn::SignedIn
    );
    let saved = accounts.list().unwrap().pop().unwrap();
    std::fs::write(dir.join("block-probe"), []).unwrap();
    let (stop, cancel) = tokio::sync::oneshot::channel();
    let (result, ()) = tokio::join!(
        accounts.sign_in_again(adapter.clone(), saved.id, cancel, |_| panic!(
            "unexpected browser"
        )),
        stop_probe(stop)
    );
    assert_eq!(result, CodexSignIn::Canceled);
    assert!(dir.join("probe-closed").exists());
    let home = accounts.home(saved.id).unwrap();
    std::fs::write(home.join("fixture-replacement"), []).unwrap();
    std::fs::remove_file(dir.join("block-probe")).unwrap();
    std::fs::remove_file(home.join("fixture-signed-in")).unwrap();
    for (preexisting, logout_fails) in [(false, false), (true, false), (false, true)] {
        for marker in ["probe-waiting", "probe-closed"] {
            std::fs::remove_file(dir.join(marker)).unwrap();
        }
        if preexisting {
            std::fs::write(home.join("fixture-signed-in"), []).unwrap();
        }
        if logout_fails {
            std::fs::write(home.join("fixture-logout-failure"), []).unwrap();
        }
        let (stop, cancel) = tokio::sync::oneshot::channel();
        let (result, ()) = tokio::join!(
            accounts.sign_in_again(adapter.clone(), saved.id, cancel, |_| {
                std::fs::write(dir.join("block-probe"), []).unwrap();
                true
            }),
            async {
                stop_probe(stop).await;
                std::fs::remove_file(dir.join("block-probe")).unwrap();
            }
        );
        assert!(dir.join("probe-closed").exists());
        if preexisting || logout_fails {
            assert_eq!(result, CodexSignIn::CleanupFailed);
            std::fs::remove_file(home.join("fixture-signed-in")).unwrap();
        } else {
            assert_eq!(result, CodexSignIn::Canceled);
            assert!(!home.join("fixture-signed-in").exists());
        }
    }
    assert_eq!(accounts.get(saved.id).unwrap(), Some(saved));
}

#[test]
fn retry_cleanup_preserves_a_restored_profile_and_default() {
    let root = tempfile::tempdir().unwrap();
    let accounts = CodexAccounts::at(root.path().to_owned());
    let id = Uuid::new_v4();
    let marker = root.path().join(format!("removed-{id}"));
    std::fs::write(&marker, []).unwrap();
    let pending = accounts.pending_cleanup().unwrap();
    assert_eq!(pending, [id]);
    accounts.retry_cleanup(id).unwrap();
    let profile = root.path().join(id.to_string());
    std::fs::create_dir_all(profile.join("home")).unwrap();
    std::fs::write(profile.join("name"), "Restored").unwrap();
    std::fs::write(profile.join("home/session"), []).unwrap();
    accounts.set_default(Some(id)).unwrap();
    accounts.retry_cleanup(pending[0]).unwrap();
    assert!(profile.join("home/session").exists());
    assert_eq!(accounts.default_account().unwrap(), Some(id));
    assert!(accounts.pending_cleanup().unwrap().is_empty());
}

#[test]
fn retry_cleanup_finds_an_interrupted_add_only_after_the_catalog_is_released() {
    let root = tempfile::tempdir().unwrap();
    let accounts = CodexAccounts::at(root.path().to_owned());
    let id = Uuid::new_v4();
    let lease = std::fs::File::create(root.path().join("catalog.lock")).unwrap();
    lease.try_lock().unwrap();
    let profile = root.path().join(id.to_string());
    std::fs::create_dir_all(profile.join("home")).unwrap();
    std::fs::write(profile.join("home/fixture-signed-in"), []).unwrap();
    assert!(accounts.list().unwrap().is_empty());
    assert!(accounts.pending_cleanup().unwrap().is_empty());
    assert!(accounts.retry_cleanup(id).is_err());
    assert!(profile.exists());
    drop(lease);
    assert_eq!(accounts.pending_cleanup().unwrap(), [id]);
    accounts.retry_cleanup(id).unwrap();
    assert!(!profile.exists());
    assert!(accounts.pending_cleanup().unwrap().is_empty());
}

#[tokio::test]
async fn named_codex_profiles_stay_separate_and_resume_under_the_original_home() {
    let temp = tempfile::tempdir().unwrap();
    let accounts = CodexAccounts::at(temp.path().join("accounts"));
    let adapter = CodexAdapter {
        accounts: Some(accounts.clone()),
        ..CodexAdapter::with_executable(fixture_codex(temp.path(), "0.169.0"))
    };

    let (cancel, cancellation) = tokio::sync::oneshot::channel();
    cancel.send(()).unwrap();
    assert_eq!(
        accounts
            .add(&adapter, "Canceled", cancellation, |_| false)
            .await
            .unwrap(),
        CodexSignIn::Canceled
    );
    assert!(accounts.list().unwrap().is_empty());
    for name in ["Work", "Personal"] {
        let (_cancel, cancellation) = tokio::sync::oneshot::channel();
        assert_eq!(
            accounts
                .add(&adapter, name, cancellation, |_| true)
                .await
                .unwrap(),
            CodexSignIn::SignedIn
        );
    }
    let profiles = accounts.list().unwrap();
    for conflict in [
        " System   login ",
        " work ",
        "Work\u{200b}",
        "Wor\u{ad}k",
        "Wor\u{200f}k",
    ] {
        let (_cancel, cancellation) = tokio::sync::oneshot::channel();
        let outcome = accounts
            .add(&adapter, conflict, cancellation, |_| {
                panic!("opened browser")
            })
            .await
            .unwrap();
        assert_eq!(outcome, CodexSignIn::NameInUse);
    }
    assert_eq!(
        profiles.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["Personal", "Work"]
    );
    assert_ne!(profiles[0].id, profiles[1].id);
    let request = |account: &ticketd_core::CodexAccount, session| OpenRequest {
        secret: None,
        generation: RuntimeGeneration(1),
        chat_id: account.id.to_string(),
        codex_account: Some(account.clone()),
        working_directory: temp.path().to_owned(),
        session,
        unattended: None,
        ticketd_cli: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let native_id = |account: &ticketd_core::CodexAccount| format!("profile-{}", account.id);
    let (personal, work) = tokio::join!(
        adapter.open(request(&profiles[0], SessionStart::New)),
        adapter.open(request(&profiles[1], SessionStart::New))
    );
    for (result, account) in [(personal, &profiles[0]), (work, &profiles[1])] {
        let mut opened = result.unwrap();
        let event = opened.events.recv().await.unwrap();
        assert!(
            matches!(event.kind, EventKind::SessionIdentified { native_session } if native_session.0 == native_id(account))
        );
    }
    let reopened = CodexAdapter {
        accounts: Some(CodexAccounts::at(temp.path().join("accounts"))),
        ..adapter
    };
    let work = &profiles[1];
    let resume = || SessionStart::Resume(crate::NativeSessionId(native_id(work)));
    assert!(reopened.open(request(work, resume())).await.is_ok());

    let saved = accounts.binding(work.id).unwrap().unwrap();
    let fresh = CodexAccounts::at(temp.path().join("restored/accounts"));
    let restored = CodexAdapter {
        accounts: Some(fresh.clone()),
        ..reopened.clone()
    };
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        fresh
            .restore(&restored, work, cancellation, |_| panic!(
                "unverified binding"
            ))
            .await
            .unwrap(),
        CodexSignIn::VerificationFailed
    );
    let mut other = saved.clone();
    other.recovery = Some(accounts::recovery_proof(work.id, "different workspace"));
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        fresh
            .restore(&restored, &other, cancellation, |_| true)
            .await
            .unwrap(),
        CodexSignIn::DifferentAccount
    );
    assert!(fresh.list().unwrap().is_empty());
    // A different profile on the destination already owns the same display name.
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        fresh
            .add(&restored, "Work", cancellation, |_| true)
            .await
            .unwrap(),
        CodexSignIn::SignedIn
    );
    let existing = fresh.list().unwrap().pop().unwrap();
    let root = temp.path().join("restored/accounts");
    let interrupted = root.join(saved.id.to_string());
    std::fs::create_dir_all(interrupted.join("home")).unwrap();
    let marker = interrupted.join("home/previous-attempt");
    std::fs::write(&marker, []).unwrap();
    let lease = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("catalog.lock"))
        .unwrap();
    lease.try_lock().unwrap();
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert!(
        fresh
            .restore(&restored, &saved, cancellation, |_| panic!(
                "active sign-in"
            ))
            .await
            .is_err()
    );
    assert!(marker.exists());
    assert!(fresh.set_default(Some(existing.id)).is_err());
    drop(lease);
    // A removed default left behind by an older version must not be reselected.
    std::fs::write(root.join("default"), saved.id.to_string()).unwrap();
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        fresh
            .restore(&restored, &saved, cancellation, |_| true)
            .await
            .unwrap(),
        CodexSignIn::SignedIn
    );
    assert!(!marker.exists());
    assert_eq!(fresh.default_account().unwrap(), None);
    fresh.set_default(Some(existing.id)).unwrap();
    let binding = fresh.binding(work.id).unwrap().unwrap();
    assert_eq!(binding.recovery, saved.recovery);
    assert_eq!(binding.name, "Work (restored)");
    assert_eq!(fresh.get(existing.id).unwrap(), Some(existing.clone()));
    assert!(restored.open(request(&other, resume())).await.is_err());
    assert!(restored.open(request(&saved, resume())).await.is_ok());
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        fresh
            .restore(&restored, &saved, cancellation, |_| panic!(
                "profile exists"
            ))
            .await
            .unwrap(),
        CodexSignIn::Unavailable
    );

    fresh.remove(saved.id).unwrap();
    assert_eq!(fresh.default_account().unwrap(), Some(existing.id));
    accounts.set_default(Some(profiles[0].id)).unwrap();
    assert_eq!(accounts.default_account().unwrap(), Some(profiles[0].id));
    assert!(reopened.open(request(work, resume())).await.is_ok());

    let home = accounts.home(work.id).unwrap();
    let old_runtime = reopened
        .open(request(work, resume()))
        .await
        .unwrap()
        .runtime;
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .sign_in_again(reopened.clone(), work.id, cancellation, |_| panic!(
                "a verified login must not start OAuth"
            ))
            .await,
        CodexSignIn::SignedIn
    );
    std::fs::remove_file(home.join("fixture-signed-in")).unwrap();
    assert_eq!(reopened.clone().account_ready(work.id).await, Some(false));
    let (cancel, cancellation) = tokio::sync::oneshot::channel();
    cancel.send(()).unwrap();
    assert_eq!(
        accounts
            .sign_in_again(reopened.clone(), work.id, cancellation, |_| panic!(
                "canceled recovery must not open OAuth"
            ))
            .await,
        CodexSignIn::Canceled
    );
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .sign_in_again(reopened.clone(), work.id, cancellation, |_| true)
            .await,
        CodexSignIn::SignedIn
    );
    let recovered = reopened
        .open(request(work, resume()))
        .await
        .unwrap()
        .runtime;
    let submission = |kind| Submission {
        submission: SubmissionId("stale-dispatch".to_owned()),
        generation: RuntimeGeneration(1),
        kind,
        text: "must stay local".to_owned(),
        context: Vec::new(),
        attachments: vec![],
    };
    assert!(matches!(
        old_runtime
            .submit(submission(SubmissionKind::StartTurn))
            .await,
        DispatchOutcome::NotSent(crate::Refusal::CodexAccountUnavailable)
    ));

    std::fs::remove_file(home.join("fixture-signed-in")).unwrap();
    std::fs::write(home.join("fixture-replacement"), []).unwrap();
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .sign_in_again(reopened.clone(), work.id, cancellation, |_| true)
            .await,
        CodexSignIn::DifferentAccount
    );
    assert!(matches!(
        reopened.open(request(work, resume())).await,
        Err(Problem {
            kind: ProblemKind::LoginRequired,
            ..
        })
    ));
    assert!(!home.join("fixture-signed-in").exists());
    assert_eq!(
        reopened.clone().account_ready(profiles[0].id).await,
        Some(true)
    );
    std::fs::write(home.join("fixture-logout-failure"), []).unwrap();
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .sign_in_again(reopened.clone(), work.id, cancellation, |_| true)
            .await,
        CodexSignIn::CleanupFailed
    );
    assert!(home.join("fixture-signed-in").exists());
    assert!(reopened.open(request(work, resume())).await.is_err());
    std::fs::remove_file(home.join("fixture-logout-failure")).unwrap();
    std::fs::remove_file(home.join("fixture-replacement")).unwrap();
    std::fs::remove_file(home.join("fixture-signed-in")).unwrap();
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .sign_in_again(reopened.clone(), work.id, cancellation, |_| true)
            .await,
        CodexSignIn::SignedIn
    );
    let identity = home.parent().unwrap().join("identity");
    let binding = std::fs::read_to_string(&identity).unwrap();
    std::fs::remove_file(&identity).unwrap();
    assert_eq!(reopened.clone().account_ready(work.id).await, Some(false));
    assert_eq!(
        reopened.read_profile_usage(work.id).await.state,
        UsageState::IdentityUnknown
    );
    assert!(reopened.open(request(work, resume())).await.is_err());
    assert!(!identity.exists());
    std::fs::write(identity, binding).unwrap();

    accounts.set_default(Some(work.id)).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let locked = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(home.join("fixture-locked"))
            .unwrap();
        assert!(accounts.remove(work.id).is_err());
        assert!(accounts.get(work.id).unwrap().is_none());
        assert!(
            accounts
                .list()
                .unwrap()
                .iter()
                .all(|profile| profile.id != work.id)
        );
        let restarted = CodexAccounts::at(temp.path().join("accounts"));
        assert_eq!(restarted.pending_cleanup().unwrap(), [work.id]);
        assert!(reopened.open(request(work, resume())).await.is_err());
        drop(locked);
        accounts.retry_cleanup(work.id).unwrap();
    }
    #[cfg(not(windows))]
    accounts.remove(work.id).unwrap();
    assert!(accounts.pending_cleanup().unwrap().is_empty());
    assert_eq!(accounts.default_account().unwrap(), None);
    assert_eq!(
        std::fs::read_to_string(temp.path().join("accounts/default")).unwrap(),
        ""
    );
    assert!(matches!(
        recovered
            .submit(submission(SubmissionKind::Steer {
                expected_turn: crate::NativeTurnId("stale-turn".to_owned())
            }))
            .await,
        DispatchOutcome::NotSent(crate::Refusal::CodexAccountUnavailable)
    ));
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .add(&reopened, &work.name, cancellation, |_| true)
            .await
            .unwrap(),
        CodexSignIn::SignedIn
    );
    assert!(
        accounts
            .list()
            .unwrap()
            .iter()
            .all(|profile| profile.id != work.id)
    );
    assert!(matches!(
        reopened.open(request(work, resume())).await,
        Err(Problem {
            kind: ProblemKind::LoginRequired,
            ..
        })
    ));
}

#[tokio::test]
async fn a_downloaded_release_becomes_the_executable_of_the_next_chat() {
    let temp = tempfile::tempdir().unwrap();
    let managed = ManagedCodex::at(temp.path().join("managed"));
    let system = fixture_codex(temp.path(), "0.162.1");
    let mut adapter = CodexAdapter::with_executable(&system);
    adapter.managed = Some(managed.clone());
    assert!(matches!(
        adapter.inspect().await,
        Inspection::Incompatible { .. }
    ));

    let executable = fixture_codex(temp.path(), "0.169.0");
    let (url, digest) = release_server(&executable);
    let release = Release::fixture(url, digest);
    let stages = std::sync::Mutex::new(Vec::new());
    managed
        .install(&release, |stage| {
            stages.lock().unwrap().push(stage);
            true
        })
        .await
        .unwrap_or_else(|error| {
            panic!(
                "installation failed after {:?}: {error:?}",
                stages.lock().unwrap()
            );
        });
    assert_eq!(
        *stages.lock().unwrap(),
        [
            InstallStage::Downloading,
            InstallStage::Verifying,
            InstallStage::Activating,
        ]
    );

    #[cfg(windows)]
    {
        let verified = std::fs::read_to_string(temp.path().join("verified-0.169.0")).unwrap();
        assert_eq!(
            managed.active().unwrap().canonicalize().unwrap(),
            Path::new(&verified),
            "activation must keep the verified executable at its original path"
        );
    }

    let Inspection::Installed {
        executable: selected,
        version,
        ..
    } = adapter.inspect().await
    else {
        panic!("expected the installed release");
    };
    assert_ne!(selected, system);
    assert!(selected.starts_with(temp.path().join("managed/releases")));
    assert_eq!(version.as_deref(), Some("codex-cli 0.169.0"));

    let mut runtime = adapter
        .open(OpenRequest {
            secret: None,
            generation: RuntimeGeneration(1),
            chat_id: "release-fixture".to_owned(),
            working_directory: temp.path().to_owned(),
            session: SessionStart::New,
            unattended: None,
            ticketd_cli: None,
            codex_account: None,
            taken_over: false,
            isolate_memory: false,
            scratchpad: None,
            recorded_settings: None,
            settings: StartSettings::default(),
            design_tool: false,
            draft_only: false,
        })
        .await
        .unwrap();
    let event = runtime.events.recv().await.unwrap();
    assert!(
        matches!(event.kind, EventKind::SessionIdentified { native_session } if native_session.0 == "managed-0.169.0")
    );

    // A compatible system CLI still wins while the managed fallback exists.
    adapter.selected = Some(executable.clone());
    assert!(
        matches!(adapter.inspect().await, Inspection::Installed { executable: found, .. } if found == executable)
    );

    // Neither a bad artifact nor a canceled replacement can change selection.
    for canceled in [false, true] {
        let (url, digest) = release_server(&executable);
        let release = Release::fixture(url, if canceled { digest } else { "0".repeat(64) });
        let result = managed
            .install(&release, |stage| {
                !canceled || stage != InstallStage::Activating
            })
            .await;
        if canceled {
            assert!(matches!(result, Err(InstallError::Canceled)));
        } else {
            assert!(matches!(result, Err(InstallError::Digest)));
        }
        assert_eq!(managed.active().as_deref(), Some(selected.as_path()));
    }

    let (url, digest) = release_server(&system);
    let release = Release::fixture(url, digest);
    assert!(matches!(
        managed.install(&release, |_| true).await,
        Err(InstallError::Version)
    ));
    assert_eq!(managed.active().as_deref(), Some(selected.as_path()));
}

#[cfg(windows)]
fn fixture_codex(dir: &Path, version: &str) -> PathBuf {
    let source = dir.join(format!("fixture-{version}.rs"));
    let executable = dir.join(format!("fixture-{version}.exe"));
    let program = r##"
use std::io::{self, BufRead, Write};
fn main() {
    if std::env::args().any(|arg| arg == "--version") {
        let executable = std::env::current_exe().unwrap().canonicalize().unwrap();
        std::fs::write(env!("TICKETD_RELEASE_FIXTURE_WITNESS"), executable.to_string_lossy().as_bytes()).unwrap();
        println!("codex-cli VERSION");
        return;
    }
    let home = std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from);
    let profile = home.as_deref().and_then(|path| {
        let parent = path.parent()?;
        (path.file_name()? == "home" && parent.parent()?.file_name()? == "accounts")
            .then(|| parent.file_name()?.to_str()).flatten()
    });
    let thread = profile.map_or_else(|| "managed-VERSION".to_string(), |id| format!("profile-{id}"));
    let thread_reply = format!(r#"{{"thread":{{"id":"{thread}"}},"model":"fixture"}}"#);
    let mut lines = io::stdin().lock().lines().map_while(Result::ok);
    while let Some(line) = lines.next() {
        let dir = std::path::Path::new(env!("TICKETD_RELEASE_FIXTURE_WITNESS")).parent().unwrap();
        if line.contains("experimentalApi") && dir.join("block-probe").exists() {
            std::fs::write(dir.join("probe-waiting"), []).unwrap();
            for _ in lines {}
            std::fs::write(dir.join("probe-closed"), []).unwrap();
            return;
        }
        let Some(id) = line.split("\"id\":").nth(1).and_then(|tail| tail.split([',','}']).next()) else { continue; };
        let result = if line.contains("initialize") {
            r#"{"userAgent":"fixture"}"#
        } else if line.contains("account/logout") {
            let home = home.as_ref().unwrap();
            if !home.join("fixture-logout-failure").exists() {
                std::fs::remove_file(home.join("fixture-signed-in")).unwrap();
            }
            "{}"
        } else if line.contains("account/login/start") {
            if profile.is_some() {
                std::fs::write(home.as_ref().unwrap().join("fixture-signed-in"), []).unwrap();
            }
            println!(r#"{{"id":{id},"result":{{"type":"chatgpt","loginId":"synthetic","authUrl":"https://auth.openai.com/fixture"}}}}"#);
            println!(r#"{{"method":"account/login/completed","params":{{"loginId":"synthetic","success":true}}}}"#);
            io::stdout().flush().unwrap();
            continue;
        } else if line.contains("thread/start") || (line.contains("thread/resume") && line.contains(&thread)) {
            thread_reply.as_str()
        } else if line.contains("turn/start") {
            r#"{"turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}"#
        } else if line.contains("account/read") {
            if profile.is_some() && !home.as_ref().unwrap().join("fixture-signed-in").is_file() {
                r#"{"account":null,"userId":null,"requiresOpenaiAuth":true}"#
            } else if "VERSION" == "0.168.0" {
                r#"{"account":{"type":"chatgpt","email":"original@example.test","planType":"plus"},"requiresOpenaiAuth":true}"#
            } else if profile.is_some() && home.as_ref().unwrap().join("fixture-replacement").is_file() {
                r#"{"account":{"type":"chatgpt","email":null,"planType":"plus"},"userId":"fixture-other-user","requiresOpenaiAuth":true}"#
            } else {
                r#"{"account":{"type":"chatgpt","email":null,"planType":"plus"},"userId":"fixture-original-user","requiresOpenaiAuth":true}"#
            }
        } else if line.contains("model/list") {
            r#"{"data":[]}"#
        } else if line.contains("skills/list") {
            r#"{"data":[{"skills":[]}]}"#
        } else {
            "{}"
        };
        println!("{{\"id\":{id},\"result\":{result}}}");
        io::stdout().flush().unwrap();
        if line.contains("turn/start") {
            println!("{}", r#"{"method":"turn/started","params":{"threadId":"managed-VERSION","turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}}"#);
            io::stdout().flush().unwrap();
            let finish = std::path::Path::new(env!("TICKETD_RELEASE_FIXTURE_WITNESS")).with_file_name("finish-update-turn");
            while !finish.is_file() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            println!("{}", r#"{"method":"turn/completed","params":{"threadId":"managed-VERSION","turn":{"id":"fixture-turn","status":"completed","items":[],"error":null}}}"#);
            io::stdout().flush().unwrap();
        }
    }
}
"##.replace("VERSION", version);
    std::fs::write(&source, program).unwrap();
    assert!(
        std::process::Command::new("rustc")
            .arg(&source)
            .args(["--crate-name", "codex_release_fixture"])
            .env(
                "TICKETD_RELEASE_FIXTURE_WITNESS",
                dir.join(format!("verified-{version}"))
            )
            .arg("-o")
            .arg(&executable)
            .status()
            .unwrap()
            .success()
    );
    executable
}

#[cfg(unix)]
fn fixture_codex(dir: &Path, version: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let executable = dir.join(format!("fixture-{version}"));
    let program = r##"#!/bin/sh
if [ "$1" = --version ]; then printf '%s\n' "codex-cli VERSION"; exit; fi
thread=managed-VERSION
case "$CODEX_HOME" in
  */accounts/*/home) profile=$(basename "$(dirname "$CODEX_HOME")"); thread="profile-$profile";;
esac
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  [ -n "$id" ] || continue
  case "$line" in
    *account/logout*)
      [ -f "$CODEX_HOME/fixture-logout-failure" ] || rm "$CODEX_HOME/fixture-signed-in"
      result='{}';;
    *account/login/start*)
      printf '{"id":%s,"result":{"type":"chatgpt","loginId":"synthetic","authUrl":"https://auth.openai.com/fixture"}}\n' "$id"
      printf '%s\n' '{"method":"account/login/completed","params":{"loginId":"synthetic","success":true}}'
      [ -z "$profile" ] || touch "$CODEX_HOME/fixture-signed-in"
      continue;;
    *thread/start*|*thread/resume*"$thread"*)
      result=$(printf '{"thread":{"id":"%s"},"model":"fixture"}' "$thread");;
    *turn/start*) result='{"turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}';;
    *account/read*)
      if [ -n "$profile" ] && [ ! -f "$CODEX_HOME/fixture-signed-in" ]; then
        result='{"account":null,"userId":null,"requiresOpenaiAuth":true}'
      elif [ "VERSION" = "0.168.0" ]; then
        result='{"account":{"type":"chatgpt","email":"original@example.test","planType":"plus"},"requiresOpenaiAuth":true}'
      elif [ -n "$profile" ] && [ -f "$CODEX_HOME/fixture-replacement" ]; then
        result='{"account":{"type":"chatgpt","email":null,"planType":"plus"},"userId":"fixture-other-user","requiresOpenaiAuth":true}'
      else
        result='{"account":{"type":"chatgpt","email":null,"planType":"plus"},"userId":"fixture-original-user","requiresOpenaiAuth":true}'
      fi;;
    *experimentalApi*)
      dir="$CODEX_HOME/../../.."
      if [ -n "$profile" ] && [ -f "$dir/block-probe" ]; then
        touch "$dir/probe-waiting"
        cat >/dev/null
        touch "$dir/probe-closed"
        exit
      fi
      result='{"userAgent":"fixture"}';;
    *initialize*) result='{"userAgent":"fixture"}';;
    *model/list*) result='{"data":[]}';;
    *skills/list*) result='{"data":[{"skills":[]}]}';;
    *) result='{}';;
  esac
  printf '{"id":%s,"result":%s}\n' "$id" "$result"
  case "$line" in
    *turn/start*)
      printf '%s\n' '{"method":"turn/started","params":{"threadId":"managed-VERSION","turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}}'
      while [ ! -f 'FINISH_MARKER' ]; do sleep 0.01; done
      printf '%s\n' '{"method":"turn/completed","params":{"threadId":"managed-VERSION","turn":{"id":"fixture-turn","status":"completed","items":[],"error":null}}}';;
  esac
done
"##
    .replace("VERSION", version)
    .replace(
        "FINISH_MARKER",
        &dir.join("finish-update-turn")
            .to_string_lossy()
            .replace('\'', "'\\''"),
    );
    std::fs::write(&executable, program).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    executable
}

fn release_server(executable: &Path) -> (String, String) {
    use flate2::{Compression, write::GzEncoder};
    use sha2::{Digest, Sha256};

    let bin = if cfg!(windows) {
        "bin/codex.exe"
    } else {
        "bin/codex"
    };
    let contents = std::fs::read(executable).unwrap();
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(contents.len() as u64);
    header.set_mode(0o755);
    tar.append_data(&mut header, bin, contents.as_slice())
        .unwrap();
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/release.tar.gz", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0; 8192];
        let _request_size = stream.read(&mut buffer).unwrap();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        )
        .unwrap();
        stream.write_all(&bytes).unwrap();
    });
    (url, digest)
}

#[tokio::test]
async fn a_managed_update_preserves_the_old_runtime_and_can_retry() {
    let temp = tempfile::tempdir().unwrap();
    let managed = ManagedCodex::at(temp.path().join("managed"));
    let old = fixture_codex(temp.path(), "0.168.0");
    let (url, digest) = release_server(&old);
    managed
        .install(&Release::fixture_version(url, digest, "0.168.0"), |_| true)
        .await
        .unwrap();
    let old_path = managed.active().unwrap();
    let mut adapter = CodexAdapter::with_executable(temp.path().join("missing"));
    adapter.managed = Some(managed.clone());
    let request = || OpenRequest {
        secret: None,
        generation: RuntimeGeneration(1),
        chat_id: "update-fixture".to_owned(),
        codex_account: None,
        working_directory: temp.path().to_owned(),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        taken_over: false,
        isolate_memory: false,
        scratchpad: None,
        recorded_settings: None,
        settings: StartSettings::default(),
        design_tool: false,
        draft_only: false,
    };
    let mut original = adapter.open(request()).await.unwrap();
    assert!(
        matches!(original.events.recv().await.unwrap().kind, EventKind::SessionIdentified { native_session } if native_session.0 == "managed-0.168.0")
    );

    let started = original
        .runtime
        .submit(Submission {
            submission: SubmissionId::new("update-turn"),
            generation: RuntimeGeneration(1),
            kind: SubmissionKind::StartTurn,
            text: "Complete after the Codex update".to_owned(),
            context: Vec::new(),
            attachments: Vec::new(),
        })
        .await;
    assert!(matches!(
        started,
        DispatchOutcome::Written | DispatchOutcome::Acknowledged { .. }
    ));
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !matches!(
            original.events.recv().await.unwrap().kind,
            EventKind::TurnStarted { .. }
        ) {}
    })
    .await
    .unwrap();

    let next = fixture_codex(temp.path(), "0.169.0");
    for interrupted in [false, true] {
        let (url, digest) = release_server(&next);
        let release = Release::fixture(url, if interrupted { digest } else { "0".repeat(64) });
        let result = adapter
            .update(&release, |stage| {
                !interrupted || stage != InstallStage::Activating
            })
            .await;
        if interrupted {
            assert!(matches!(result, Err(InstallError::Canceled)));
        } else {
            assert!(matches!(result, Err(InstallError::Digest)));
        }
        assert_eq!(managed.active().as_deref(), Some(old_path.as_path()));
    }

    let (url, digest) = release_server(&next);
    adapter
        .update(&Release::fixture(url, digest), |_| true)
        .await
        .unwrap();
    assert!(old_path.is_file());
    std::fs::write(temp.path().join("finish-update-turn"), "").unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let EventKind::TurnEnded { outcome, .. } = original.events.recv().await.unwrap().kind
            {
                assert_eq!(outcome, TurnOutcome::Completed);
                break;
            }
        }
    })
    .await
    .unwrap();
    let mut updated = adapter.open(request()).await.unwrap();
    assert!(
        matches!(updated.events.recv().await.unwrap().kind, EventKind::SessionIdentified { native_session } if native_session.0 == "managed-0.169.0")
    );
}

#[tokio::test]
async fn version_probe_is_reused_across_installations_sign_in_and_open() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let temp = tempfile::tempdir().unwrap();
    let exe = fixture_codex(temp.path(), "0.169.0");
    let calls = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&calls);
    let locator = Arc::new(crate::cli::Locator::with_providers(
        Os::current(),
        std::env::consts::ARCH,
        Arc::new(crate::install::LaunchEnvironment::default),
        None,
        Arc::new(|| None),
        Arc::new(move |path, env| {
            count.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                let borrowed: Vec<(&str, &str)> =
                    env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                crate::stdio::version_output(&path, &borrowed).await
            })
        }),
        None,
    ));
    let adapter = CodexAdapter::with_executable(&exe).with_locator(locator);

    assert!(matches!(
        adapter.installations().await.system,
        Inspection::Installed { .. }
    ));
    let (_stop, mut cancel) = tokio::sync::oneshot::channel();
    assert_eq!(
        adapter.sign_in_at(&exe, &mut cancel, |_| true).await.0,
        CodexSignIn::SignedIn
    );
    let mut opened = adapter
        .open(crate::OpenRequest {
            secret: None,
            generation: RuntimeGeneration(1),
            chat_id: "version-cache-chat".to_owned(),
            codex_account: None,
            working_directory: temp.path().to_owned(),
            session: SessionStart::New,
            unattended: None,
            ticketd_cli: None,
            taken_over: false,
            isolate_memory: false,
            scratchpad: None,
            recorded_settings: None,
            settings: StartSettings::default(),
            design_tool: false,
            draft_only: false,
        })
        .await
        .unwrap();
    assert!(matches!(
        opened.events.recv().await.unwrap().kind,
        EventKind::SessionIdentified { .. }
    ));
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "installations(), sign_in_at(), and open() must share one cached --version probe"
    );
}

#[tokio::test]
async fn managed_install_prunes_superseded_releases() {
    let temp = tempfile::tempdir().unwrap();
    let v1 = fixture_codex(temp.path(), "0.169.0");
    let v2 = fixture_codex(temp.path(), "0.170.0");
    let v3 = fixture_codex(temp.path(), "0.171.0");
    let managed = ManagedCodex::at(temp.path().join("managed"));
    let (url1, digest1) = release_server(&v1);
    managed
        .install(&Release::fixture_version(url1, digest1, "0.169.0"), |_| {
            true
        })
        .await
        .unwrap();
    let first_release = managed
        .active()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    assert!(first_release.is_dir());

    let (url2, digest2) = release_server(&v2);
    managed
        .install(&Release::fixture_version(url2, digest2, "0.170.0"), |_| {
            true
        })
        .await
        .unwrap();
    let second_release = managed
        .active()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    assert_ne!(first_release, second_release);
    assert!(
        first_release.is_dir(),
        "immediately preceding release should be retained for running sessions"
    );
    assert!(second_release.is_dir());

    let (url3, digest3) = release_server(&v3);
    managed
        .install(&Release::fixture_version(url3, digest3, "0.171.0"), |_| {
            true
        })
        .await
        .unwrap();
    let third_release = managed
        .active()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    assert_ne!(second_release, third_release);
    assert!(
        !first_release.exists(),
        "superseded release directory older than the previous version should be pruned after activation"
    );
    assert!(second_release.is_dir());
    assert!(third_release.is_dir());
}

#[tokio::test]
async fn warm_helper_reuses_process_expires_on_idle_and_closes_on_prepare_update() {
    let temp = tempfile::tempdir().unwrap();
    let exe = fixture_codex(temp.path(), "0.169.0");
    // Long enough that the helper cannot expire between two calls on a busy machine.
    let adapter =
        CodexAdapter::with_executable(&exe).with_warm_idle_ttl(std::time::Duration::from_secs(10));
    let target = crate::HarnessTarget::system("codex");
    let key = super::warm::WarmKey {
        executable: exe.clone(),
        home: None,
        experimental: false,
    };

    let probe = adapter.probe_target(target).await;
    assert!(matches!(probe.inspection, Inspection::Installed { .. }));
    assert!(adapter.warm.has_warm_entry(&key).await);
    assert_eq!(adapter.warm.spawns(), 1);
    let _ = adapter.options_target(target).await.unwrap();
    assert!(adapter.warm.has_warm_entry(&key).await);
    assert_eq!(
        adapter.warm.spawns(),
        1,
        "options_target must reuse the warm helper started by probe_target"
    );

    // prepare_update closes the warm helper immediately.
    adapter.prepare_update().await;
    assert!(!adapter.warm.has_warm_entry(&key).await);

    // Re-warm and confirm idle TTL closes the helper automatically.
    let _ = adapter.options_target(target).await.unwrap();
    assert!(adapter.warm.has_warm_entry(&key).await);
    assert_eq!(adapter.warm.spawns(), 2);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    while adapter.warm.has_warm_entry(&key).await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "idle warm helper did not expire before deadline"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_account_operations_succeed_during_browser_oauth() {
    let temp = tempfile::tempdir().unwrap();
    let accounts = CodexAccounts::at(temp.path().join("accounts"));
    let adapter = CodexAdapter {
        accounts: Some(accounts.clone()),
        ..CodexAdapter::with_executable(fixture_codex(temp.path(), "0.169.0"))
    };
    for name in ["Existing", "ToRemove"] {
        let (_cancel, cancellation) = tokio::sync::oneshot::channel();
        assert_eq!(
            accounts
                .add(&adapter, name, cancellation, |_| true)
                .await
                .unwrap(),
            CodexSignIn::SignedIn
        );
    }
    let seeded = accounts.list().unwrap();
    let existing = seeded
        .iter()
        .find(|a| a.name == "Existing")
        .unwrap()
        .clone();
    let to_remove = seeded
        .iter()
        .find(|a| a.name == "ToRemove")
        .unwrap()
        .clone();

    let (browser_opened_tx, browser_opened_rx) = tokio::sync::oneshot::channel();
    let (release_oauth, resume_oauth) = std::sync::mpsc::channel();
    let (cancel_oauth, oauth_cancel) = tokio::sync::oneshot::channel();
    let browser_timeout = std::time::Duration::from_secs(30);
    let add_task = {
        let accounts = accounts.clone();
        let adapter = adapter.clone();
        tokio::spawn(async move {
            accounts
                .add(&adapter, "NewAccount", oauth_cancel, move |_| {
                    // Let the runtime keep processing the concurrent sign-in. If an
                    // assertion fails, dropping the sender also releases this callback.
                    tokio::task::block_in_place(|| {
                        browser_opened_tx.send(()).is_ok()
                            && resume_oauth.recv_timeout(browser_timeout).is_ok()
                    })
                })
                .await
        })
    };
    assert!(
        matches!(
            tokio::time::timeout(browser_timeout, browser_opened_rx).await,
            Ok(Ok(()))
        ),
        "the synthetic browser did not open"
    );
    // While "NewAccount" is paused inside browser OAuth, catalog.lock must NOT block these.
    accounts.set_default(Some(existing.id)).unwrap();
    assert_eq!(accounts.default_account().unwrap(), Some(existing.id));
    accounts.remove(to_remove.id).unwrap();
    assert!(accounts.get(to_remove.id).unwrap().is_none());
    let (_cancel2, cancellation2) = tokio::sync::oneshot::channel();
    let concurrent_add = accounts.add(&adapter, "ConcurrentAdd", cancellation2, |_| true);
    let added = tokio::time::timeout(browser_timeout, concurrent_add).await;
    assert!(
        matches!(added, Ok(Ok(CodexSignIn::SignedIn))),
        "the concurrent sign-in did not succeed: {added:?}"
    );
    assert!(accounts.pending_cleanup().unwrap().is_empty());
    assert!(cancel_oauth.send(()).is_ok());
    assert!(
        release_oauth.send(()).is_ok(),
        "the browser callback timed out"
    );
    assert_eq!(add_task.await.unwrap().unwrap(), CodexSignIn::Canceled);
}

#[tokio::test]
async fn skills_target_reuses_warm_helper_across_different_folders() {
    let temp = tempfile::tempdir().unwrap();
    let dir_a = temp.path().join("a");
    let dir_b = temp.path().join("b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    let exe = fixture_codex(temp.path(), "0.169.0");
    let adapter =
        CodexAdapter::with_executable(&exe).with_warm_idle_ttl(std::time::Duration::from_secs(30));
    let target = crate::HarnessTarget::system("codex");
    assert!(
        adapter
            .skills_target(target, &dir_a)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        adapter
            .skills_target(target, &dir_b)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(adapter.warm.spawns(), 1);
    adapter.prepare_update().await;
}

#[tokio::test]
async fn evict_target_closes_named_helper_before_account_removal() {
    let temp = tempfile::tempdir().unwrap();
    let accounts = CodexAccounts::at(temp.path().join("accounts"));
    let exe = fixture_codex(temp.path(), "0.169.0");
    let adapter = CodexAdapter {
        accounts: Some(accounts.clone()),
        ..CodexAdapter::with_executable(&exe)
    };
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .add(&adapter, "Removable", cancellation, |_| true)
            .await
            .unwrap(),
        CodexSignIn::SignedIn
    );
    let saved = accounts.list().unwrap().remove(0);
    let home = accounts.home(saved.id).unwrap();
    let profile = crate::HarnessTarget::profile("codex", saved.id);
    let key = super::warm::WarmKey {
        executable: exe,
        home: Some(home),
        experimental: true,
    };

    let probe = adapter.probe_target(profile).await;
    assert!(matches!(probe.inspection, Inspection::Installed { .. }));
    assert!(adapter.warm.has_warm_entry(&key).await);
    adapter.evict_target(profile).await;
    assert!(!adapter.warm.has_warm_entry(&key).await);
    accounts.remove(saved.id).unwrap();
    assert!(accounts.get(saved.id).unwrap().is_none());
}

#[tokio::test]
async fn restore_and_pending_cleanup_skip_locked_staging_directory() {
    let temp = tempfile::tempdir().unwrap();
    let accounts = CodexAccounts::at(temp.path().join("accounts"));
    let exe = fixture_codex(temp.path(), "0.169.0");
    let adapter = CodexAdapter {
        accounts: Some(accounts.clone()),
        ..CodexAdapter::with_executable(&exe)
    };
    let id = Uuid::new_v4();
    let dir = temp.path().join("accounts").join(id.to_string());
    std::fs::create_dir_all(dir.join("home")).unwrap();
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(dir.join("staging.lock"))
        .unwrap();
    lock.try_lock().unwrap();

    assert!(accounts.pending_cleanup().unwrap().is_empty());
    let saved = ticketd_core::CodexAccount {
        id,
        name: "Locked".to_owned(),
        recovery: Some("0".repeat(64)),
    };
    let (_cancel, cancellation) = tokio::sync::oneshot::channel();
    assert_eq!(
        accounts
            .restore(&adapter, &saved, cancellation, |_| panic!(
                "must not open browser"
            ))
            .await
            .unwrap(),
        CodexSignIn::Unavailable
    );
    assert!(dir.exists(), "locked staging directory must not be deleted");
    drop(lock);
    assert_eq!(accounts.pending_cleanup().unwrap(), [id]);
}
