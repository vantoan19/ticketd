#![allow(clippy::unwrap_used, clippy::panic)] // Disposable installer and app-server fixtures.

use super::managed::{InstallError, InstallStage, ManagedCodex, Release};
use super::*;
use crate::{
    DispatchOutcome, EventKind, RuntimeGeneration, SessionStart, StartSettings, Submission,
    SubmissionId, SubmissionKind, TurnOutcome,
};
use std::io::{Read, Write};
use std::net::TcpListener;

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
            generation: RuntimeGeneration(1),
            chat_id: "release-fixture".to_owned(),
            working_directory: temp.path().to_owned(),
            session: SessionStart::New,
            unattended: None,
            ticketd_cli: None,
            taken_over: false,
            recorded_settings: None,
            settings: StartSettings::default(),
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
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let Some(id) = line.split("\"id\":").nth(1).and_then(|tail| tail.split([',','}']).next()) else { continue; };
        let result = if line.contains("initialize") {
            r#"{"userAgent":"fixture"}"#
        } else if line.contains("thread/start") {
            r#"{"thread":{"id":"managed-VERSION"},"model":"fixture"}"#
        } else if line.contains("turn/start") {
            r#"{"turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}"#
        } else if line.contains("account/read") {
            r#"{"account":{"type":"chatgpt"}}"#
        } else if line.contains("model/list") {
            r#"{"data":[]}"#
        } else {
            "{}"
        };
        println!("{{\"id\":{id},\"result\":{result}}}");
        io::stdout().flush().unwrap();
        if line.contains("turn/start") {
            println!("{}", r#"{"method":"turn/started","params":{"threadId":"managed-VERSION","turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}}"#);
            io::stdout().flush().unwrap();
            while !std::path::Path::new("finish-update-turn").is_file() {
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
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  [ -n "$id" ] || continue
  case "$line" in
    *thread/start*) result='{"thread":{"id":"managed-VERSION"},"model":"fixture"}';;
    *turn/start*) result='{"turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}';;
    *account/read*) result='{"account":{"type":"chatgpt"}}';;
    *initialize*) result='{"userAgent":"fixture"}';;
    *model/list*) result='{"data":[]}';;
    *) result='{}';;
  esac
  printf '{"id":%s,"result":%s}\n' "$id" "$result"
  case "$line" in
    *turn/start*)
      printf '%s\n' '{"method":"turn/started","params":{"threadId":"managed-VERSION","turn":{"id":"fixture-turn","status":"inProgress","items":[],"error":null}}}'
      while [ ! -f finish-update-turn ]; do sleep 0.01; done
      printf '%s\n' '{"method":"turn/completed","params":{"threadId":"managed-VERSION","turn":{"id":"fixture-turn","status":"completed","items":[],"error":null}}}';;
  esac
done
"##
    .replace("VERSION", version);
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
        generation: RuntimeGeneration(1),
        chat_id: "update-fixture".to_owned(),
        working_directory: temp.path().to_owned(),
        session: SessionStart::New,
        unattended: None,
        ticketd_cli: None,
        taken_over: false,
        recorded_settings: None,
        settings: StartSettings::default(),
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
