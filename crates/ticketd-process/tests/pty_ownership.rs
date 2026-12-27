#![allow(clippy::unwrap_used, clippy::panic)]

use std::{
    ffi::OsString,
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};

use ticketd_process::{OwnedPty, PtyCommand, PtySize, PtySpawnOptions};

const FIXTURE_ROLE: &str = "TICKETD_PTY_FIXTURE_ROLE";
const FIXTURE_LISTENER: &str = "TICKETD_PTY_FIXTURE_LISTENER";
const WAIT: Duration = Duration::from_secs(10);

fn fixture_options(role: &str, listener: &str, cwd: PathBuf) -> PtySpawnOptions {
    PtySpawnOptions {
        command: PtyCommand::Command {
            program: std::env::current_exe().unwrap().into_os_string(),
            args: vec![
                OsString::from("--exact"),
                OsString::from("pty_fixture_process"),
                OsString::from("--nocapture"),
            ],
        },
        cwd,
        size: PtySize { cols: 80, rows: 24 },
        env_overrides: vec![
            (OsString::from(FIXTURE_ROLE), OsString::from(role)),
            (OsString::from(FIXTURE_LISTENER), OsString::from(listener)),
        ],
        env_remove: Vec::new(),
    }
}

/// ConPTY holds the shell back until its output is read and its opening
/// cursor query answered (the reader answers it), as the terminal view does.
/// On Unix the tests leave the output unread so a closed PTY is not held open.
fn drain_output(pty: &OwnedPty) {
    #[cfg(windows)]
    {
        let mut reader = pty.try_clone_reader().unwrap();
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        });
    }
    #[cfg(not(windows))]
    let _ = pty;
}

fn spawn_child_fixture(role: &str, listener: &str) -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pty_fixture_process", "--nocapture"])
        .env(FIXTURE_ROLE, role)
        .env(FIXTURE_LISTENER, listener)
        .spawn()
        .unwrap()
}

#[test]
fn pty_fixture_process() {
    let Ok(role) = std::env::var(FIXTURE_ROLE) else {
        return;
    };
    let listener = std::env::var(FIXTURE_LISTENER).unwrap();
    if role == "host" {
        let cwd = std::env::temp_dir();
        let pty = OwnedPty::spawn(fixture_options("parent_setsid", &listener, cwd)).unwrap();
        drain_output(&pty);
        let mut lease = TcpStream::connect(listener).unwrap();
        lease.set_read_timeout(Some(WAIT)).unwrap();
        let _ = lease.write_all(b"H");
        let _ = lease.read(&mut [0]);
        return;
    }

    if role == "child_setsid" {
        #[cfg(unix)]
        {
            let _ = rustix::process::setsid();
        }
    }

    let (next, name) = match role.as_str() {
        "parent" => (Some("child"), b'P'),
        "parent_setsid" => (Some("child_setsid"), b'P'),
        "child" | "child_setsid" => (Some("grandchild"), b'C'),
        "grandchild" => (None, b'G'),
        _ => panic!("unknown pty fixture role: {role}"),
    };

    let _descendant = next.map(|next_role| spawn_child_fixture(next_role, &listener));
    let mut socket = TcpStream::connect(listener).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    socket.write_all(&[name]).unwrap();
    let _ = socket.read(&mut [0]);
}

fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap().to_string();
    (listener, address)
}

async fn ready(listener: &TcpListener, roles: &[u8]) -> Vec<(u8, TcpStream)> {
    let started = Instant::now();
    let mut sockets = Vec::new();
    while sockets.len() < roles.len() {
        match listener.accept() {
            Ok((mut socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                let mut role = [0];
                socket.set_read_timeout(Some(WAIT)).unwrap();
                socket.read_exact(&mut role).unwrap();
                sockets.push((role[0], socket));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                assert!(
                    started.elapsed() < WAIT,
                    "the pty fixture tree did not start"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(error) => panic!("could not accept pty fixture connection: {error}"),
        }
    }
    sockets.sort_unstable_by_key(|(role, _)| *role);
    assert_eq!(
        sockets.iter().map(|(role, _)| *role).collect::<Vec<_>>(),
        roles
    );
    sockets
}

fn assert_tree_closed(sockets: Vec<(u8, TcpStream)>) {
    let mut alive = Vec::new();
    for (role, mut socket) in sockets {
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        match socket.read(&mut [0]) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            outcome => alive.push((char::from(role), format!("{outcome:?}"))),
        }
    }
    assert!(alive.is_empty(), "fixtures still held sockets: {alive:?}");
}

fn read_until_contains(
    mut reader: Box<dyn Read + Send>,
    needle: &str,
    timeout: Duration,
) -> String {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let started = Instant::now();
    let mut collected = String::new();
    while !collected.contains(needle) {
        let remaining = timeout.saturating_sub(started.elapsed());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for {needle:?}; got {collected:?}"
        );
        match rx.recv_timeout(remaining) {
            Ok(chunk) => collected.push_str(&String::from_utf8_lossy(&chunk)),
            Err(_) => {
                assert!(
                    collected.contains(needle),
                    "reader ended before {needle:?}; got {collected:?}"
                );
                break;
            }
        }
    }
    collected
}

#[tokio::test]
async fn login_shell_spawns_reads_writes_resizes_and_exits_cleanly() {
    let dir = std::env::temp_dir();
    let pty = OwnedPty::spawn_login_shell(&dir, PtySize { cols: 80, rows: 24 }).unwrap();
    assert!(pty.child_pid().is_some());
    assert!(!pty.shell_name().is_empty());

    let reader = pty.try_clone_reader().unwrap();
    pty.resize(104, 33).unwrap();

    #[cfg(unix)]
    let command = b"stty size; printf '__PTY_%s__\\n' 'OK'; exit 0\n";
    #[cfg(windows)]
    let command = b"echo __PTY_^OK__ & exit 0\r\n";

    pty.write_all(command).unwrap();
    pty.flush().unwrap();

    let output = read_until_contains(reader, "__PTY_OK__", WAIT);
    assert!(output.contains("__PTY_OK__"));
    #[cfg(unix)]
    assert!(
        output.contains("33 104"),
        "expected resized stty dimensions '33 104' in {output:?}"
    );

    let code = tokio::time::timeout(WAIT, pty.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(code, 0);
    assert_eq!(pty.try_wait().unwrap(), Some(0));
}

#[tokio::test]
async fn nonzero_exit_preserves_exit_code() {
    let dir = std::env::temp_dir();
    #[cfg(unix)]
    let options = PtySpawnOptions {
        command: PtyCommand::Command {
            program: OsString::from("/bin/sh"),
            args: vec![
                OsString::from("-c"),
                OsString::from("printf '__FAIL_MSG__\\n'; exit 7"),
            ],
        },
        cwd: dir,
        size: PtySize { cols: 80, rows: 24 },
        env_overrides: Vec::new(),
        env_remove: Vec::new(),
    };
    #[cfg(windows)]
    let options = PtySpawnOptions {
        command: PtyCommand::Command {
            program: OsString::from("cmd.exe"),
            args: vec![
                OsString::from("/C"),
                OsString::from("echo __FAIL_MSG__ & exit 7"),
            ],
        },
        cwd: dir,
        size: PtySize { cols: 80, rows: 24 },
        env_overrides: Vec::new(),
        env_remove: Vec::new(),
    };

    let pty = OwnedPty::spawn(options).unwrap();
    let reader = pty.try_clone_reader().unwrap();
    let output = read_until_contains(reader, "__FAIL_MSG__", WAIT);
    assert!(output.contains("__FAIL_MSG__"));

    let code = tokio::time::timeout(WAIT, pty.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(code, 7);
}

#[tokio::test]
async fn termination_and_drop_close_every_process_including_setsid() {
    let (listener1, address1) = listener();
    let pty = OwnedPty::spawn(fixture_options(
        "parent_setsid",
        &address1,
        std::env::temp_dir(),
    ))
    .unwrap();
    drain_output(&pty);
    let sockets = ready(&listener1, b"CGP").await;
    let _ = pty.terminate();
    pty.kill().unwrap();
    let _ = tokio::time::timeout(WAIT, pty.wait()).await.unwrap();
    assert_tree_closed(sockets);

    let (listener2, address2) = listener();
    let pty2 = OwnedPty::spawn(fixture_options(
        "parent_setsid",
        &address2,
        std::env::temp_dir(),
    ))
    .unwrap();
    drain_output(&pty2);
    let sockets2 = ready(&listener2, b"CGP").await;
    drop(pty2);
    assert_tree_closed(sockets2);
}

#[tokio::test]
async fn an_exited_shell_cannot_leave_descendants_running() {
    let (listener, address) = listener();
    let pty = OwnedPty::spawn(fixture_options("parent", &address, std::env::temp_dir())).unwrap();
    drain_output(&pty);
    let mut sockets = ready(&listener, b"CGP").await;
    let (_, parent) = sockets.pop().unwrap();
    drop(parent);
    let code = tokio::time::timeout(WAIT, pty.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(code, 0);
    assert_tree_closed(sockets);
}

#[cfg(windows)]
#[tokio::test]
async fn polling_pty_try_wait_does_not_lose_exit_status() {
    let pty = OwnedPty::spawn(PtySpawnOptions {
        command: PtyCommand::Command {
            program: OsString::from("cmd.exe"),
            args: vec![OsString::from("/C"), OsString::from("exit 3")],
        },
        cwd: std::env::temp_dir(),
        size: PtySize { cols: 80, rows: 24 },
        env_overrides: Vec::new(),
        env_remove: Vec::new(),
    })
    .unwrap();
    drain_output(&pty);
    let code = tokio::time::timeout(WAIT, async {
        loop {
            if let Some(code) = pty.try_wait().unwrap() {
                return code;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(code, 3);
    for _ in 0..8 {
        assert_eq!(pty.try_wait().unwrap(), Some(3));
    }
    assert_eq!(
        tokio::time::timeout(WAIT, pty.wait())
            .await
            .unwrap()
            .unwrap(),
        3
    );
}

#[tokio::test]
async fn force_quitting_the_host_closes_shell_and_nested_setsid_descendants() {
    let (listener, address) = listener();
    let mut host = tokio::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "pty_fixture_process", "--nocapture"])
        .env(FIXTURE_ROLE, "host")
        .env(FIXTURE_LISTENER, &address)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let sockets = ready(&listener, b"CGHP").await;
    host.kill().await.unwrap();
    assert_tree_closed(sockets);
}
