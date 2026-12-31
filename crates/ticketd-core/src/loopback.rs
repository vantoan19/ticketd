//! The loopback receiver shared by desktop authorization flows.

use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use url::Url;

pub struct Loopback {
    listener: TcpListener,
    redirect_uri: Url,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoopbackError {
    Unavailable,
    Cancelled,
    Timeout,
}

impl Loopback {
    pub fn bind() -> Result<Self, LoopbackError> {
        let unavailable = |_| LoopbackError::Unavailable;
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(unavailable)?;
        listener.set_nonblocking(true).map_err(unavailable)?;
        let port = listener.local_addr().map_err(unavailable)?.port();
        let redirect_uri = Url::parse(&format!("http://127.0.0.1:{port}/oauth2callback"))
            .map_err(|_| LoopbackError::Unavailable)?;
        Ok(Self {
            listener,
            redirect_uri,
        })
    }

    pub fn redirect_uri(&self) -> &str {
        self.redirect_uri.as_str()
    }

    /// Wait for one matching callback. Malformed requests and other states do
    /// not use up the callback. Response bodies are caller-provided static text.
    pub fn wait(
        self,
        state: &str,
        timeout: Duration,
        cancelled: &AtomicBool,
        acknowledged: &'static str,
        rejected: &'static str,
    ) -> Result<BTreeMap<String, String>, LoopbackError> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if cancelled.load(Ordering::SeqCst) {
                return Err(LoopbackError::Cancelled);
            }
            let (mut socket, peer) = match self.listener.accept() {
                Ok(value) => value,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                Err(_) => return Err(LoopbackError::Unavailable),
            };
            if !peer.ip().is_loopback() {
                continue;
            }
            // Windows accept inherits the listener's nonblocking mode. The
            // callback request may arrive in fragments, so restore blocking I/O
            // before reading it and then apply the bounded socket timeouts.
            socket
                .set_nonblocking(false)
                .map_err(|_| LoopbackError::Unavailable)?;
            socket
                .set_read_timeout(Some(Duration::from_millis(500)))
                .map_err(|_| LoopbackError::Unavailable)?;
            socket
                .set_write_timeout(Some(Duration::from_millis(500)))
                .map_err(|_| LoopbackError::Unavailable)?;
            let mut request = Vec::new();
            let read_deadline = Instant::now() + Duration::from_secs(1);
            let mut buffer = [0; 1024];
            while request.len() < 16 * 1024
                && Instant::now() < read_deadline
                && !request.ends_with(b"\r\n\r\n")
            {
                let Ok(count) = socket.read(&mut buffer) else {
                    break;
                };
                if count == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..count]);
            }
            let callback = self.parse_callback(&request, state);
            let valid = callback.is_some();
            let page = if valid { acknowledged } else { rejected };
            let _ = write!(
                socket,
                "HTTP/1.1 {}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
                if valid { "200 OK" } else { "400 Bad Request" },
                page.len()
            );
            drop(socket);
            if let Some(fields) = callback {
                if cancelled.load(Ordering::SeqCst) {
                    return Err(LoopbackError::Cancelled);
                }
                return Ok(fields);
            }
        }
        Err(LoopbackError::Timeout)
    }

    fn parse_callback(&self, bytes: &[u8], state: &str) -> Option<BTreeMap<String, String>> {
        let text = std::str::from_utf8(bytes).ok()?;
        if !text.ends_with("\r\n\r\n") {
            return None;
        }
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split_whitespace();
        if first.next()? != "GET" {
            return None;
        }
        let target = first.next()?;
        if !target.starts_with("/oauth2callback?")
            || first.next()? != "HTTP/1.1"
            || first.next().is_some()
        {
            return None;
        }
        let url = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
        let redirect = &self.redirect_uri;
        let hosts: Vec<_> = lines
            .filter_map(|line| line.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case("host"))
            .collect();
        if hosts.len() != 1
            || hosts[0].1.trim() != redirect.authority()
            || url.path() != "/oauth2callback"
        {
            return None;
        }
        let mut fields = BTreeMap::new();
        for (key, value) in url.query_pairs() {
            if fields
                .insert(key.into_owned(), value.into_owned())
                .is_some()
            {
                return None;
            }
        }
        if fields.get("state")? != state {
            return None;
        }
        Some(fields)
    }
}
