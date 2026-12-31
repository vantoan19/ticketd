//! Which address an agent's browser may reach, and which program answers there.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::net::TcpStream;
use url::{Host, Url};

const CONNECT_LIMIT: Duration = Duration::from_secs(5);

/// One exact origin: `http` on this computer, with its port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    origin: String,
    host: SiteHost,
    port: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SiteHost {
    Localhost,
    V4,
    V6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SiteRefused {
    NotAnAddress,
    UserName,
    Scheme,
    Host,
}

impl fmt::Display for SiteRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAnAddress => "That isn't a web address",
            Self::UserName => "An address with a user name isn't allowed",
            Self::Scheme => "Only http addresses are allowed",
            Self::Host => "Only localhost, 127.0.0.1 and [::1] are allowed",
        })
    }
}

impl std::error::Error for SiteRefused {}

impl Site {
    /// The origin of `address`.
    pub(crate) fn parse(address: &str) -> Result<Self, SiteRefused> {
        let url = Url::parse(address).map_err(|_| SiteRefused::NotAnAddress)?;
        if url.scheme() != "http" {
            return Err(SiteRefused::Scheme);
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(SiteRefused::UserName);
        }
        let host = match url.host() {
            Some(Host::Domain("localhost")) => SiteHost::Localhost,
            Some(Host::Ipv4(Ipv4Addr::LOCALHOST)) => SiteHost::V4,
            Some(Host::Ipv6(Ipv6Addr::LOCALHOST)) => SiteHost::V6,
            _ => return Err(SiteRefused::Host),
        };
        let port = url
            .port_or_known_default()
            .filter(|port| *port != 0)
            .ok_or(SiteRefused::NotAnAddress)?;
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            host,
            port,
        })
    }

    /// Such as `http://localhost:5173`.
    pub(crate) fn origin(&self) -> &str {
        &self.origin
    }

    /// The value of the `Host` header.
    pub(crate) fn authority(&self) -> &str {
        self.origin.trim_start_matches("http://")
    }

    pub(crate) fn covers(&self, url: &Url) -> bool {
        url.username().is_empty()
            && url.password().is_none()
            && url.origin().ascii_serialization() == self.origin
    }

    /// The one program that listens on the site's port. Reads the system's tables, so it blocks.
    /// `localhost` is never looked up: it is whichever of the two loopback addresses is listened on.
    pub(crate) fn find_server(&self) -> Result<Server, NoServer> {
        let listeners = listeners::get_all().map_err(|_| NoServer::Unknown)?;
        let on = |one: IpAddr, any: IpAddr| -> Vec<u32> {
            listeners
                .iter()
                .filter(|it| {
                    it.protocol == listeners::Protocol::TCP
                        && it.state == listeners::SocketState::Listen
                        && it.socket.port() == self.port
                        && (it.socket.ip() == one || it.socket.ip() == any)
                })
                .map(|it| it.process.pid)
                .collect()
        };
        let v4 = on(Ipv4Addr::LOCALHOST.into(), Ipv4Addr::UNSPECIFIED.into());
        let v6 = on(Ipv6Addr::LOCALHOST.into(), Ipv6Addr::UNSPECIFIED.into());
        let (ip, mut pids): (IpAddr, _) = match self.host {
            // A listener on `[::]` can answer 127.0.0.1 too.
            SiteHost::V4 if v4.is_empty() => (
                Ipv4Addr::LOCALHOST.into(),
                on(Ipv6Addr::UNSPECIFIED.into(), Ipv6Addr::UNSPECIFIED.into()),
            ),
            SiteHost::V4 => (Ipv4Addr::LOCALHOST.into(), v4),
            SiteHost::V6 => (Ipv6Addr::LOCALHOST.into(), v6),
            SiteHost::Localhost if v4.is_empty() => (Ipv6Addr::LOCALHOST.into(), v6),
            SiteHost::Localhost => (Ipv4Addr::LOCALHOST.into(), [v4, v6].concat()),
        };
        pids.sort_unstable();
        pids.dedup();
        let pid = match pids[..] {
            [] => return Err(NoServer::Nothing),
            [pid] => pid,
            _ => return Err(NoServer::TwoPrograms),
        };
        Ok(Server {
            site: self.clone(),
            address: SocketAddr::new(ip, self.port),
            pid,
            started: started(pid)?,
        })
    }
}

fn started(pid: u32) -> Result<u64, NoServer> {
    let pid = Pid::from_u32(pid);
    let mut system = System::new().map_err(|_| NoServer::Unknown)?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system
        .process(pid)
        .map(sysinfo::Process::start_time)
        .ok_or(NoServer::Nothing)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoServer {
    Nothing,
    TwoPrograms,
    /// The system didn't say.
    Unknown,
}

impl fmt::Display for NoServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Nothing => "Nothing answers on this port",
            Self::TwoPrograms => "Two different programs listen on this port",
            Self::Unknown => "ticketd can't see which program answers on this port",
        })
    }
}

impl std::error::Error for NoServer {}

/// The program that answered the site's port when the job started.
#[derive(Clone, Debug)]
pub(crate) struct Server {
    site: Site,
    address: SocketAddr,
    pid: u32,
    started: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Still {
    Same,
    /// Restarted, or another program took the port.
    Replaced,
    Gone,
}

impl Server {
    pub(crate) fn site(&self) -> &Site {
        &self.site
    }

    pub(crate) fn process(&self) -> u32 {
        self.pid
    }

    /// Blocks, like [`Site::find_server`].
    pub(crate) fn check(&self) -> Still {
        match self.site.find_server() {
            Ok(now)
                if (now.address, now.pid, now.started)
                    == (self.address, self.pid, self.started) =>
            {
                Still::Same
            }
            Ok(_) | Err(NoServer::TwoPrograms) => Still::Replaced,
            Err(NoServer::Nothing | NoServer::Unknown) => Still::Gone,
        }
    }

    /// A new connection. Ask [`Server::check`] before the first byte.
    pub(crate) async fn connect(&self) -> io::Result<TcpStream> {
        tokio::time::timeout(CONNECT_LIMIT, TcpStream::connect(self.address)).await?
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::process::{Child, Command, Stdio};

    use super::*;

    const LISTEN: &str = "TICKETD_TEST_LISTEN";

    /// Another program that listens, for as long as the value lives. It is this test program again.
    pub(crate) struct OtherProgram {
        child: Child,
        pub(crate) port: u16,
    }

    impl OtherProgram {
        pub(crate) fn listen(port: u16) -> Self {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "site::tests::stand_in_server",
                    "--ignored",
                    "--nocapture",
                ])
                .env(LISTEN, port.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let port = loop {
                let line = lines.next().unwrap().unwrap();
                if let Some((_, port)) = line.split_once("listening on ") {
                    break port.parse().unwrap();
                }
            };
            Self { child, port }
        }
    }

    impl Drop for OtherProgram {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    #[ignore = "started by other tests as a program of its own"]
    fn stand_in_server() {
        let Ok(port) = std::env::var(LISTEN) else {
            return;
        };
        let listener = TcpListener::bind(("127.0.0.1", port.parse().unwrap())).unwrap();
        let port = listener.local_addr().unwrap().port();
        writeln!(std::io::stdout(), "\nlistening on {port}").unwrap();
        // Ends when the test that started it is gone.
        let _ = std::io::stdin().read(&mut [0]);
    }

    fn site(address: &str) -> Site {
        Site::parse(address).unwrap()
    }

    #[test]
    fn only_http_on_this_computer_is_a_site() {
        for (address, authority) in [
            ("http://localhost:3000/issues/42?x=1", "localhost:3000"),
            ("HTTP://LocalHost:3000", "localhost:3000"),
            ("http://127.0.0.1:3000", "127.0.0.1:3000"),
            ("http://[::1]:3000/", "[::1]:3000"),
        ] {
            assert_eq!(site(address).authority(), authority, "{address}");
        }
        for (address, reason) in [
            ("localhost", SiteRefused::NotAnAddress),
            ("http://localhost:0", SiteRefused::NotAnAddress),
            ("https://localhost:3000", SiteRefused::Scheme),
            ("file:///C:/x", SiteRefused::Scheme),
            ("http://me@localhost:3000", SiteRefused::UserName),
            ("http://:pw@localhost:3000", SiteRefused::UserName),
            ("http://127.0.0.2:3000", SiteRefused::Host),
            ("http://example.com:3000", SiteRefused::Host),
            ("http://localhost.example.com:3000", SiteRefused::Host),
            ("http://0.0.0.0:3000", SiteRefused::Host),
        ] {
            assert_eq!(Site::parse(address), Err(reason), "{address}");
        }
    }

    #[test]
    fn localhost_is_the_loopback_address_that_is_listened_on() {
        for ip in ["127.0.0.1", "::1"] {
            let listener = TcpListener::bind((ip, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = site(&format!("http://localhost:{port}"))
                .find_server()
                .unwrap();
            assert_eq!(server.address, listener.local_addr().unwrap());
            assert_eq!(server.pid, std::process::id());
            assert_eq!(server.check(), Still::Same);
        }
    }

    #[test]
    fn two_programs_on_one_port_are_refused() {
        let other = OtherProgram::listen(0);
        let _own = TcpListener::bind(("::1", other.port)).unwrap();
        let both = site(&format!("http://localhost:{}", other.port));
        assert_eq!(both.find_server().unwrap_err(), NoServer::TwoPrograms);
        let one = site(&format!("http://127.0.0.1:{}", other.port));
        assert!(one.find_server().is_ok());
    }

    #[test]
    fn a_restarted_server_and_a_stopped_one_are_noticed() {
        let first = OtherProgram::listen(0);
        let port = first.port;
        let server = site(&format!("http://127.0.0.1:{port}"))
            .find_server()
            .unwrap();
        assert_eq!(server.check(), Still::Same);
        drop(first);
        assert_eq!(server.check(), Still::Gone);
        let _second = OtherProgram::listen(port);
        assert_eq!(server.check(), Still::Replaced);
    }
}
