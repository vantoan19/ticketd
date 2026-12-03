//! The live HTML origin is ordinary HTTP, outside Tauri's custom protocols and IPC.
use std::{
    collections::HashSet,
    io,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Duration,
};

use percent_encoding::percent_decode_str;
use serde::Serialize;
use tauri::http::StatusCode;
use ticketd_core::{AttachmentHtmlEntry, Error, HTML_PREVIEW_ENTRY, Workspace};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
    task::{JoinHandle, JoinSet},
    time::{Instant, sleep_until, timeout},
};

use crate::{BridgeFailure, open_workspace};

const MAX_SESSIONS: usize = 16;
const MAX_CONNECTIONS: usize = 32;
const MAX_READS: usize = 4;
const MAX_HEADER_BYTES: usize = 8192;
const MAX_HEADERS: usize = 48;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const RETIRED_TIMEOUT: Duration = Duration::from_secs(60);

const HTML_CSP: &str = concat!(
    "default-src 'self' https: data: blob:; ",
    "script-src 'self' https: data: blob: 'unsafe-inline' 'unsafe-eval'; ",
    "style-src 'self' https: data: blob: 'unsafe-inline'; ",
    "frame-src 'self' https: data: blob: about:; ",
    "worker-src blob:; ",
    "object-src 'none'; base-uri 'self'; form-action 'self' https:; ",
    "sandbox allow-scripts allow-same-origin allow-forms allow-modals; ",
);

type EntryReader =
    Arc<dyn Fn(&str) -> Result<AttachmentHtmlEntry, ticketd_core::Error> + Send + Sync>;

#[derive(Serialize)]
pub(crate) struct PreviewSession {
    url: String,
    origin: String,
    token: String,
    nonce: String,
    pages: Vec<String>,
}

#[derive(Default)]
struct Registry {
    closed: bool,
    listeners: Vec<RegisteredListener>,
    // A reused port would reuse the browser origin and its state. The set has at most
    // one item per TCP port, irrespective of how many previews the process opens.
    used_ports: HashSet<u16>,
}

struct RegisteredListener {
    token: String,
    lease: watch::Sender<Option<Instant>>,
    task: JoinHandle<()>,
}

impl Drop for RegisteredListener {
    fn drop(&mut self) {
        self.lease.send_replace(None);
        self.task.abort();
    }
}

pub(crate) struct PreviewHost {
    registry: Mutex<Registry>,
    connections: Arc<Semaphore>,
    reads: Arc<Semaphore>,
}

impl Default for PreviewHost {
    fn default() -> Self {
        Self {
            registry: Mutex::default(),
            connections: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            reads: Arc::new(Semaphore::new(MAX_READS)),
        }
    }
}

impl PreviewHost {
    async fn open(
        &self,
        authorize: impl FnOnce() -> Result<(String, Vec<String>), Error> + Send + 'static,
        read: EntryReader,
        ancestors: String,
    ) -> Result<PreviewSession, BridgeFailure> {
        let permit = Arc::clone(&self.reads)
            .acquire_owned()
            .await
            .map_err(|_| BridgeFailure::plain("HTML previews are unavailable."))?;
        let (default_entry, pages) = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            authorize()
        })
        .await
        .map_err(|_| BridgeFailure::plain("Could not check the HTML preview."))?
        .map_err(BridgeFailure::from)?;

        let token = capability()?;
        let nonce = capability()?;
        let (listener, host) = self.bind().await?;
        let origin = format!("http://{host}");
        let invalid_url = |_| BridgeFailure::plain("Could not address the HTML preview.");
        let mut url = tauri::Url::parse(&origin).map_err(invalid_url)?;
        url.path_segments_mut()
            .map_err(|()| BridgeFailure::plain("Could not address the HTML preview."))?
            .clear()
            .push("p")
            .push(&token)
            .extend(default_entry.split('/'));
        let (lease, _) = watch::channel(Some(Instant::now()));
        let server = Server {
            host,
            token: token.clone(),
            csp: format!("{HTML_CSP}frame-ancestors 'self' {ancestors};"),
            lease: lease.clone(),
            read,
            connections: Arc::clone(&self.connections),
            reads: Arc::clone(&self.reads),
        };

        let mut registry = self
            .registry
            .lock()
            .map_err(|_| BridgeFailure::plain("HTML previews are unavailable."))?;
        if registry.closed {
            return Err(BridgeFailure::plain("HTML previews are unavailable."));
        }
        registry.listeners.retain(|entry| !entry.task.is_finished());
        if registry.listeners.len() == MAX_SESSIONS {
            // Retired listeners rank first. Among active ones, evict the least recently used.
            if let Some(index) = registry
                .listeners
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| *entry.lease.borrow())
                .map(|(index, _)| index)
            {
                registry.listeners.swap_remove(index);
            }
        }
        registry.listeners.push(RegisteredListener {
            token: token.clone(),
            lease,
            task: tokio::spawn(Arc::new(server).serve(listener)),
        });
        Ok(PreviewSession {
            url: url.into(),
            origin,
            token,
            nonce,
            pages,
        })
    }

    async fn bind(&self) -> Result<(TcpListener, String), BridgeFailure> {
        for _ in 0..32 {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .map_err(|_| BridgeFailure::plain("Could not start the local HTML preview."))?;
            let address = listener
                .local_addr()
                .map_err(|_| BridgeFailure::plain("Could not locate the local HTML preview."))?;
            let mut registry = self
                .registry
                .lock()
                .map_err(|_| BridgeFailure::plain("HTML previews are unavailable."))?;
            if registry.used_ports.insert(address.port()) {
                return Ok((listener, address.to_string()));
            }
        }
        Err(BridgeFailure::plain(
            "Could not allocate a new local HTML preview origin.",
        ))
    }

    fn close(&self, token: &str) {
        if let Ok(registry) = self.registry.lock()
            && let Some(entry) = registry.listeners.iter().find(|entry| entry.token == token)
        {
            // Retain a short-lived listener so a request to a closed preview gets 404.
            entry
                .lease
                .send_if_modified(|activity| activity.take().is_some());
        }
    }

    pub(crate) fn shutdown(&self) {
        if let Ok(mut registry) = self.registry.lock() {
            registry.closed = true;
            registry.listeners.clear();
        }
    }

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(crate) fn recognizes_origin(&self, url: &tauri::Url) -> bool {
        url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.port().is_some_and(|port| {
                self.registry
                    .lock()
                    .map_or(true, |registry| registry.used_ports.contains(&port))
            })
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn install_navigation_guard(webview: &webkit2gtk::WebView, app: tauri::AppHandle) {
    use gtk::glib::object::Cast;
    use tauri::Manager;
    use webkit2gtk::{
        PolicyDecisionExt, PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt,
        URIRequestExt, WebViewExt,
    };

    webview.connect_decide_policy(move |_, decision, kind| {
        if kind != PolicyDecisionType::Response {
            return false;
        }
        let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() else {
            return false;
        };
        if response.is_main_frame_main_resource()
            && response
                .request()
                .and_then(|request| request.uri())
                .and_then(|uri| tauri::Url::parse(&uri).ok())
                .is_some_and(|url| app.state::<PreviewHost>().recognizes_origin(&url))
        {
            decision.ignore();
            true
        } else {
            false
        }
    });
}

fn capability() -> Result<String, BridgeFailure> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| BridgeFailure::plain("Could not secure the local HTML preview."))?;
    Ok(hex::encode(bytes))
}

struct Server {
    host: String,
    token: String,
    csp: String,
    lease: watch::Sender<Option<Instant>>,
    read: EntryReader,
    connections: Arc<Semaphore>,
    reads: Arc<Semaphore>,
}

impl Server {
    async fn serve(self: Arc<Self>, listener: TcpListener) {
        let mut activity = self.lease.subscribe();
        let mut deadline = Self::deadline(*activity.borrow());
        let mut requests = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = activity.changed() => {
                    deadline = Self::deadline(*activity.borrow_and_update());
                }
                _ = sleep_until(deadline) => break,
                _ = requests.join_next(), if !requests.is_empty() => {}
                next = listener.accept() => {
                    let Ok((stream, _)) = next else { break };
                    if let Ok(permit) = self.connections.clone().try_acquire_owned() {
                        let server = Arc::clone(&self);
                        requests.spawn(async move {
                            let _permit = permit;
                            let _ = timeout(REQUEST_TIMEOUT, server.respond(stream)).await;
                        });
                    }
                }
            }
        }
    }

    fn deadline(activity: Option<Instant>) -> Instant {
        match activity {
            Some(last) => last + SESSION_IDLE_TIMEOUT,
            None => Instant::now() + RETIRED_TIMEOUT,
        }
    }

    async fn respond(&self, mut stream: TcpStream) -> io::Result<()> {
        let Some(head) = read_head(&mut stream).await? else {
            return response(&mut stream, StatusCode::BAD_REQUEST, None, false, None).await;
        };
        let request = match parse_request(&head, &self.host, &self.token) {
            Ok(request) => request,
            Err(status) => return response(&mut stream, status, None, true, None).await,
        };
        if !self.lease.send_if_modified(|activity| {
            if activity.is_some_and(|last| Instant::now() < Self::deadline(Some(last))) {
                *activity = Some(Instant::now());
                true
            } else {
                false
            }
        }) {
            return response(&mut stream, StatusCode::NOT_FOUND, None, request.head, None).await;
        }

        if request.document {
            // A 204 aborts the navigation without replacing the trusted app document.
            return response(
                &mut stream,
                StatusCode::NO_CONTENT,
                None,
                request.head,
                None,
            )
            .await;
        }

        let mut lease = self.lease.subscribe();
        let read_response = async {
            let Ok(permit) = Arc::clone(&self.reads).acquire_owned().await else {
                return Ok(());
            };
            let read = Arc::clone(&self.read);
            let result = tokio::task::spawn_blocking(move || (read(&request.path), permit)).await;
            if let Ok((Ok(entry), _permit)) = result {
                let csp = entry
                    .media_type
                    .starts_with("text/html")
                    .then_some(self.csp.as_str());
                response(&mut stream, StatusCode::OK, Some(&entry), request.head, csp).await
            } else {
                response(&mut stream, StatusCode::NOT_FOUND, None, request.head, None).await
            }
        };
        tokio::select! {
            biased;
            _ = lease.wait_for(Option::is_none) => Ok(()),
            result = read_response => result,
        }
    }
}

async fn read_head(stream: &mut TcpStream) -> io::Result<Option<Vec<u8>>> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    while head.len() < MAX_HEADER_BYTES {
        let room = (MAX_HEADER_BYTES - head.len()).min(chunk.len());
        let read = stream.read(&mut chunk[..room]).await?;
        if read == 0 {
            return Ok(None);
        }
        let previous = head.len();
        head.extend_from_slice(&chunk[..read]);
        if head[previous.saturating_sub(3)..]
            .windows(4)
            .any(|bytes| bytes == b"\r\n\r\n")
        {
            return Ok(Some(head));
        }
    }
    Ok(None)
}

struct Request {
    head: bool,
    document: bool,
    path: String,
}

fn parse_request(head: &[u8], host: &str, token: &str) -> Result<Request, StatusCode> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    if !request.parse(head).is_ok_and(|status| status.is_complete()) || request.version != Some(1) {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut hosts = request
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("Host"));
    if !hosts
        .next()
        .is_some_and(|header| header.value == host.as_bytes())
        || hosts.next().is_some()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let head = match request.method {
        Some("GET") => false,
        Some("HEAD") => true,
        _ => return Err(StatusCode::METHOD_NOT_ALLOWED),
    };
    if request.headers.iter().any(|h| {
        h.name.eq_ignore_ascii_case("Transfer-Encoding")
            || (h.name.eq_ignore_ascii_case("Content-Length") && h.value != b"0")
    }) {
        return Err(StatusCode::BAD_REQUEST);
    }

    // Native navigation callbacks cannot distinguish subframes on all platforms.
    // Browsers identify top-level navigations and service-worker scripts at the request.
    if request.headers.iter().any(|h| {
        (h.name.eq_ignore_ascii_case("Sec-Fetch-Dest") && matches!(h.value, b"object" | b"embed"))
            || h.name.eq_ignore_ascii_case("Service-Worker")
    }) {
        return Err(StatusCode::NOT_FOUND);
    }

    let target = request.path.ok_or(StatusCode::BAD_REQUEST)?;
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    let (supplied_token, path) = path
        .strip_prefix("/p/")
        .and_then(|rest| rest.split_once('/'))
        .ok_or(StatusCode::NOT_FOUND)?;
    if supplied_token != token {
        return Err(StatusCode::NOT_FOUND);
    }
    let segments: Option<Vec<_>> = path
        .split('/')
        .map(|segment| {
            let decoded = percent_decode_str(segment).decode_utf8().ok()?;
            if matches!(decoded.as_ref(), "" | "." | "..")
                || decoded.contains(['/', '\\', ':'])
                || decoded.chars().any(char::is_control)
            {
                return None;
            }
            Some(decoded)
        })
        .collect();
    let path = segments.ok_or(StatusCode::NOT_FOUND)?.join("/");
    let document = request
        .headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("Sec-Fetch-Dest") && h.value == b"document");
    Ok(Request {
        head,
        document,
        path,
    })
}

async fn response(
    stream: &mut TcpStream,
    status: StatusCode,
    entry: Option<&AttachmentHtmlEntry>,
    head: bool,
    csp: Option<&str>,
) -> io::Result<()> {
    let (media_type, bytes) = entry.map_or(("text/plain; charset=utf-8", &[][..]), |entry| {
        (entry.media_type, entry.bytes.as_slice())
    });
    let mut headers = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {media_type}\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n",
    );
    if status != StatusCode::NO_CONTENT {
        headers.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
    }
    if let Some(csp) = csp {
        headers.push_str(&format!("Content-Security-Policy: {csp}\r\n"));
    }
    if status == StatusCode::METHOD_NOT_ALLOWED {
        headers.push_str("Allow: GET, HEAD\r\n");
    }
    headers.push_str("\r\n");
    stream.write_all(headers.as_bytes()).await?;
    if !head && status != StatusCode::NO_CONTENT {
        stream.write_all(bytes).await?;
    }
    stream.shutdown().await
}

fn authorize_attachment(
    workspace: &Workspace,
    identity: &str,
    id: &str,
) -> Result<(String, Vec<String>), Error> {
    let preview = workspace.attachment_preview(identity, id)?;
    let (default_entry, pages) = preview.html_bundle.map_or_else(
        || (HTML_PREVIEW_ENTRY.to_owned(), Vec::new()),
        |bundle| (bundle.default_entry, bundle.pages),
    );
    // A standalone report has already passed its UTF-8 check. ZIP metadata
    // describes the paths and sizes, so check the initial page's actual bytes.
    if !preview.html {
        workspace.attachment_html_entry(identity, id, &default_entry)?;
    }
    Ok((default_entry, pages))
}

#[tauri::command]
pub(crate) async fn open_html_preview(
    app: tauri::AppHandle,
    host: tauri::State<'_, PreviewHost>,
    workspace: String,
    id: String,
) -> Result<PreviewSession, BridgeFailure> {
    let mut ancestors =
        "tauri://localhost http://tauri.localhost https://tauri.localhost".to_owned();
    if tauri::is_dev()
        && let Some(url) = &app.config().build.dev_url
    {
        ancestors.push(' ');
        ancestors.push_str(&url.origin().ascii_serialization());
    }
    let read_workspace = workspace.clone();
    let read_id = id.clone();
    host.open(
        move || {
            let current = open_workspace()?;
            authorize_attachment(&current, &workspace, &id)
        },
        Arc::new(move |path| {
            open_workspace()?.attachment_html_entry(&read_workspace, &read_id, path)
        }),
        ancestors,
    )
    .await
}

#[tauri::command]
pub(crate) fn close_html_preview(host: tauri::State<'_, PreviewHost>, token: String) {
    host.close(&token);
}

#[cfg(test)]
mod tests;
