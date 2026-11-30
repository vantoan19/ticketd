//! The HTTP seam under the GitHub connector. Tests substitute fixtures here;
//! nothing above this file knows which transport is in use.

use std::{collections::BTreeMap, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    /// Used by the publication workflow, not by discovery.
    Post,
}

#[derive(Clone)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

// Headers may carry a credential, so they are deliberately left out.
#[cfg(test)]
impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default)]
pub struct HttpResponse {
    pub status: u16,
    /// Header names are lower-cased.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

/// Why no HTTP response was obtained.
#[derive(Debug, Clone)]
pub struct TransportError {
    pub message: String,
    /// True when the failure happened before any request bytes could have
    /// reached the server (DNS, refused connection, no route), so the request
    /// was certainly not processed. A timeout or a dropped connection after the
    /// request went out is not: the server may have acted on it.
    pub before_send: bool,
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[cfg(test)]
impl From<String> for TransportError {
    fn from(message: String) -> Self {
        Self {
            message,
            before_send: false,
        }
    }
}

#[cfg(test)]
impl From<&str> for TransportError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// Sends one request. A complete HTTP response, including 3xx, 4xx, and 5xx,
/// is returned as `Ok` for the caller to classify.
pub trait HttpTransport: Send + Sync {
    fn send(
        &self,
        request: &HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError>;
}

/// The real network, over blocking HTTPS.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .http_status_as_error(false)
            // Only the connector can follow a redirect after validating the target.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .into();
        Self { agent }
    }
}

// The end-to-end CLI fixtures run the debug binary against an explicitly
// configured local server. Release builds require TLS on every API request.
pub(super) fn is_debug_loopback(url: &url::Url) -> bool {
    cfg!(debug_assertions) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
}

/// Describe the failure without rendering a URL or the response body.
fn describe_transport_error(error: &ureq::Error) -> &'static str {
    use std::io::ErrorKind;
    match error {
        ureq::Error::HostNotFound => "the server's address could not be found",
        ureq::Error::ConnectionFailed => "the connection could not be made",
        ureq::Error::Timeout(_) => "the request timed out",
        ureq::Error::Io(io) => match io.kind() {
            ErrorKind::ConnectionRefused => "the connection was refused",
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe => {
                "the connection was dropped"
            }
            ErrorKind::TimedOut => "the request timed out",
            ErrorKind::NotConnected | ErrorKind::AddrNotAvailable => {
                "there is no network connection"
            }
            _ => "the network request failed",
        },
        _ => "the network request failed",
    }
}

impl HttpTransport for UreqTransport {
    fn send(
        &self,
        request: &HttpRequest,
        timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        let loopback = url::Url::parse(&request.url).is_ok_and(|url| is_debug_loopback(&url));
        let result = match request.method {
            Method::Get => {
                let mut config = self
                    .agent
                    .get(&request.url)
                    .config()
                    .timeout_global(Some(timeout));
                if loopback {
                    config = config.https_only(false).proxy(None);
                }
                let mut builder = config.build();
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                builder.call()
            }
            Method::Post => {
                let mut config = self
                    .agent
                    .post(&request.url)
                    .config()
                    .timeout_global(Some(timeout));
                if loopback {
                    config = config.https_only(false).proxy(None);
                }
                let mut builder = config.build();
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                builder.send(request.body.as_deref().unwrap_or_default())
            }
        };
        let mut response = result.map_err(|error| TransportError {
            before_send: matches!(
                error,
                ureq::Error::HostNotFound
                    | ureq::Error::ConnectionFailed
                    | ureq::Error::BadUri(_)
                    | ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect)
            ),
            message: describe_transport_error(&error).into(),
        })?;
        let status = response.status().as_u16();
        let mut headers = BTreeMap::<String, String>::new();
        for (name, value) in response.headers() {
            let Ok(value) = value.to_str() else { continue };
            if name.as_str() == "cache-control"
                && let Some(previous) = headers.get_mut(name.as_str())
            {
                previous.push_str(", ");
                previous.push_str(value);
            } else {
                headers.insert(name.as_str().to_owned(), value.to_owned());
            }
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|error| TransportError {
                message: describe_transport_error(&error).into(),
                before_send: false,
            })?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

#[cfg(any(test, feature = "test-schema"))]
impl<F> HttpTransport for F
where
    F: Fn(&HttpRequest) -> Result<HttpResponse, TransportError> + Send + Sync,
{
    fn send(
        &self,
        request: &HttpRequest,
        _timeout: Duration,
    ) -> Result<HttpResponse, TransportError> {
        self(request)
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, ErrorKind, Read, Write},
        net::{Ipv4Addr, TcpListener},
        time::Instant,
    };

    #[test]
    fn the_http_adapter_returns_the_first_publication_response() {
        let transport = UreqTransport::new();
        assert!(transport.agent.config().https_only());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/issues", listener.local_addr().unwrap());
        let response = std::thread::scope(|scope| {
            scope.spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(5);
                let stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(error) => panic!("fixture did not accept the GitHub request: {error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line, "POST /issues HTTP/1.1\r\n");
                while line != "\r\n" {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    assert!(!line.is_empty());
                }
                let mut body = [0; 2];
                reader.read_exact(&mut body).unwrap();
                assert_eq!(&body, b"{}");
                reader.get_mut().write_all(
                    b"HTTP/1.1 302 Found\r\nLocation: /moved\r\nCache-Control: private\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ).unwrap();
            });
            transport.send(&HttpRequest {
                method: Method::Post,
                url,
                headers: Vec::new(),
                body: Some(b"{}".to_vec()),
            }, Duration::from_secs(3))
        }).unwrap();
        assert_eq!(response.status, 302);
        assert_eq!(response.header("location"), Some("/moved"));
        assert_eq!(response.header("cache-control"), Some("private, no-store"));
    }
}
