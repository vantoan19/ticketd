#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Stdio;
use std::time::{Duration, Instant};

use ticketd_process::OwnedChild;
use tokio::process::Command;

const FIXTURE_ROLE: &str = "TICKETD_PROCESS_FIXTURE_ROLE";
const FIXTURE_LISTENER: &str = "TICKETD_PROCESS_FIXTURE_LISTENER";
const WAIT: Duration = Duration::from_secs(10);

fn fixture(role: &str, listener: &str) -> std::process::Command {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "fixture_process", "--nocapture"])
        .env(FIXTURE_ROLE, role)
        .env(FIXTURE_LISTENER, listener)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[test]
fn fixture_process() {
    let Ok(role) = std::env::var(FIXTURE_ROLE) else {
        return;
    };
    let listener = std::env::var(FIXTURE_LISTENER).unwrap();
    if role == "host" {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let _child = OwnedChild::spawn(fixture("parent", &listener).into()).unwrap();
                let mut lease = TcpStream::connect(listener).unwrap();
                lease.set_read_timeout(Some(WAIT)).unwrap();
                let _ = lease.write_all(b"H");
                let _ = lease.read(&mut [0]);
            });
        return;
    }
    let (next, name) = match role.as_str() {
        "parent" => (Some("child"), b'P'),
        "child" => (Some("grandchild"), b'C'),
        "grandchild" => (None, b'G'),
        _ => panic!("unknown fixture role"),
    };
    let _descendant = next.map(|role| fixture(role, &listener).spawn().unwrap());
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
                assert!(started.elapsed() < WAIT, "the fixture tree did not start");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(error) => panic!("could not accept fixture connection: {error}"),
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
    for (role, mut socket) in sockets {
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        match socket.read(&mut [0]) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            outcome => panic!(
                "fixture {} still held its socket: {outcome:?}",
                char::from(role)
            ),
        }
    }
}

#[tokio::test]
async fn termination_closes_every_process_in_the_tree() {
    let (listener, address) = listener();
    let mut child = OwnedChild::spawn(fixture("parent", &address).into()).unwrap();
    let sockets = ready(&listener, b"CGP").await;
    child.start_kill().unwrap();
    tokio::time::timeout(WAIT, child.wait())
        .await
        .unwrap()
        .unwrap();
    assert_tree_closed(sockets);
}

#[tokio::test]
async fn an_exited_parent_cannot_leave_descendants_running() {
    let (listener, address) = listener();
    let mut child = OwnedChild::spawn(fixture("parent", &address).into()).unwrap();
    let mut sockets = ready(&listener, b"CGP").await;
    let (_, parent) = sockets.pop().unwrap();
    drop(parent);
    let status = tokio::time::timeout(WAIT, child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());
    assert_tree_closed(sockets);
}

#[cfg(windows)]
#[tokio::test]
async fn polling_the_root_does_not_consume_evidence_needed_to_wait_for_exit() {
    let (listener, address) = listener();
    let mut child = OwnedChild::spawn(fixture("grandchild", &address).into()).unwrap();
    drop(ready(&listener, b"G").await);
    let status = tokio::time::timeout(WAIT, async {
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    for _ in 0..16 {
        assert_eq!(child.try_wait().unwrap(), Some(status));
    }
    assert_eq!(
        tokio::time::timeout(WAIT, child.wait())
            .await
            .unwrap()
            .unwrap(),
        status
    );
}

#[tokio::test]
async fn force_quitting_the_host_closes_every_process_in_the_tree() {
    let (listener, address) = listener();
    let mut host = Command::from(fixture("host", &address))
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let sockets = ready(&listener, b"CGHP").await;
    // Killing the host skips Rust drops and exercises OS-level ownership.
    host.kill().await.unwrap();
    assert_tree_closed(sockets);
}

#[cfg(unix)]
#[tokio::test]
async fn a_wait_returns_only_when_nothing_is_left_in_the_programs_group() {
    use std::os::unix::process::CommandExt;

    let mut command = Command::new("/bin/sleep");
    command.arg("30");
    let mut child = OwnedChild::spawn(command).unwrap();
    let program = i32::try_from(child.id().unwrap()).unwrap();
    let group = rustix::process::getpgid(rustix::process::Pid::from_raw(program)).unwrap();
    // A member this test has not reaped yet: killed, and still in the group.
    let mut member = std::process::Command::new("/bin/sleep")
        .arg("30")
        .process_group(group.as_raw_pid())
        .spawn()
        .unwrap();

    child.start_kill().unwrap();
    for _ in 0..2 {
        assert!(
            tokio::time::timeout(Duration::from_millis(300), child.wait())
                .await
                .is_err()
        );
    }
    member.wait().unwrap();

    tokio::time::timeout(WAIT, child.wait())
        .await
        .unwrap()
        .unwrap();
}
