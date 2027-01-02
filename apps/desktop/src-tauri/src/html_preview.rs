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
use tauri_plugin_opener::OpenerExt;
use ticketd_core::{
    ArtifactAttemptHtmlSession, ArtifactDesignStatus, ArtifactHtmlSession, AttachmentHtmlBundle,
    AttachmentHtmlEntry, AttachmentHtmlPreview, DesignVersionChanges, Error, Workspace,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore, watch},
    task::{JoinHandle, JoinSet},
    time::{Instant, sleep_until, timeout},
};

use crate::{
    BridgeFailure, attachment_media::byte_range, command_dispatch::blocking, open_workspace,
};

mod html_response;
pub(crate) use html_response::ANCHOR;
mod link;
use html_response::HtmlResponse;
use link::preview_link;

const MAX_SESSIONS: usize = 16;
const MAX_CONNECTIONS: usize = 32;
const MAX_CONNECTIONS_PER_ORIGIN: usize = 8;
const MAX_READS: usize = 4;
const MAX_HEADER_BYTES: usize = 8192;
const MAX_HEADERS: usize = 48;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const RETIRED_TIMEOUT: Duration = Duration::from_secs(60);

const EXTERNAL_LINK_INTERVAL: Duration = Duration::from_secs(1);
/// Non-blocking write burst cap when SQLite `BEGIN IMMEDIATE` is dropped before `write_ready`.
const ATTACHMENT_DELIVERY_BURST_BYTES: usize = 1024 * 1024;
/// Non-blocking write burst cap when SQLite `BEGIN IMMEDIATE` stays held across `write_ready`.
const ATTEMPT_DELIVERY_BURST_BYTES: usize = 256 * 1024;

type EntryReader = Arc<dyn Fn(&str) -> Result<CheckedEntry, Error> + Send + Sync>;
type Availability = Arc<dyn Fn() -> Result<(), Error> + Send + Sync>;
/// Whether a preview has seen that it may serve nothing more.
type Ended = Arc<dyn Fn() -> bool + Send + Sync>;
type PreviewAuthorization = AttachmentHtmlPreview<(AttachmentHtmlBundle, PreviewSource)>;
type DeliveryGuard =
    dyn Fn(&mut dyn FnMut() -> io::Result<usize>) -> Result<io::Result<usize>, Error> + Send + Sync;

struct Delivery {
    guard: Arc<DeliveryGuard>,
    max_burst_bytes: usize,
}

/// How a session reads its pages, and whether it still may.
#[derive(Clone)]
struct PreviewSource {
    read: EntryReader,
    available: Availability,
    ended: Ended,
}

struct CheckedEntry {
    entry: AttachmentHtmlEntry,
    delivery: Option<Delivery>,
    /// The page shows a fixed version, so it may be used again while the preview is open.
    reusable: bool,
}

/// What a preview's pages may load from beyond their own origin.
#[derive(Clone, Copy)]
enum Network {
    /// Attachment reports may use hosted fonts and libraries (ADR 0040).
    Https,
    /// A Design is its version's files and nothing else (ADR 0066).
    None,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PreviewSession {
    pub(crate) url: String,
    pub(crate) origin: String,
    pub(crate) token: String,
    nonce: String,
    link_nonce: String,
    pages: Vec<String>,
}

#[derive(Default)]
struct Registry {
    closed: bool,
    listeners: Vec<RegisteredListener>,
    last_external_link: Option<Instant>,
    // A reused port would reuse the browser origin and its state. The set has at most
    // one item per TCP port, irrespective of how many previews the process opens.
    used_ports: HashSet<u16>,
}

struct RegisteredListener {
    server: std::sync::Weak<Server>,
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
    /// Whether a page may be the whole document, as in the window that takes
    /// pictures. In the app itself a preview is only ever an iframe.
    top_level: bool,
}

/// How far the picture being drawn has got.
#[derive(Default)]
enum Draw {
    #[default]
    Idle,
    /// Its first document has not been asked for.
    Fresh,
    Asked,
    Served,
    /// One of its documents was not answered with its page, or a request was too large
    /// to read, so what the window shows is not the screen.
    Refused,
}

const CLEAR_SITE_DATA: &[u8] = b"Clear-Site-Data: \"cookies\", \"storage\"\r\n\r\n";

/// Adds the header that clears the origin's data to a finished head.
fn clear_site_data(headers: &mut Vec<u8>) {
    headers.truncate(headers.len().saturating_sub(2));
    headers.extend_from_slice(CLEAR_SITE_DATA);
}

/// How many files a page asked for in vain are remembered for one preview.
const MISSING: usize = 20;

impl Default for PreviewHost {
    fn default() -> Self {
        Self {
            registry: Mutex::default(),
            connections: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            reads: Arc::new(Semaphore::new(MAX_READS)),
            top_level: false,
        }
    }
}

impl PreviewHost {
    /// The host of the window that takes pictures. Its own sessions leave the
    /// ones people look at alone.
    pub(crate) fn for_pictures() -> Self {
        Self {
            top_level: true,
            ..Self::default()
        }
    }

    /// A preview of one version's pages to take pictures of, with no network. The
    /// Artifact session says afterwards whether a picture may still be kept.
    pub(crate) async fn open_for_pictures<W: std::ops::Deref<Target = Workspace>>(
        &self,
        open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
        artifact: String,
        version: String,
    ) -> Result<(PreviewSession, Arc<ArtifactHtmlSession>), BridgeFailure> {
        let slot = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&slot);
        let authorize = move || -> Result<PreviewAuthorization, Error> {
            let (pages, session) = open()?.open_artifact_html_preview(&artifact, &version)?;
            let session = Arc::new(session);
            if let Ok(mut kept) = kept.lock() {
                *kept = Some(Arc::clone(&session));
            }
            Ok(version_source(pages, session, open))
        };
        self.opened_for_pictures(authorize, slot).await
    }

    /// The same of an unfinished Design, over the version it started from.
    pub(crate) async fn open_attempt_for_pictures<W: std::ops::Deref<Target = Workspace>>(
        &self,
        open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
        attempt: String,
    ) -> Result<(PreviewSession, Arc<ArtifactAttemptHtmlSession>), BridgeFailure> {
        let slot = Arc::new(Mutex::new(None));
        let kept = Arc::clone(&slot);
        let authorize = move || -> Result<PreviewAuthorization, Error> {
            let (pages, session) = open()?.open_design_look_preview(&attempt)?;
            let session = Arc::new(session);
            if let Ok(mut kept) = kept.lock() {
                *kept = Some(Arc::clone(&session));
            }
            Ok(attempt_source(pages, session, open))
        };
        self.opened_for_pictures(authorize, slot).await
    }

    async fn opened_for_pictures<S>(
        &self,
        authorize: impl FnOnce() -> Result<PreviewAuthorization, Error> + Send + 'static,
        slot: Arc<Mutex<Option<Arc<S>>>>,
    ) -> Result<(PreviewSession, Arc<S>), BridgeFailure> {
        let preview = self
            .open_with_network(authorize, "tauri://localhost".to_owned(), Network::None)
            .await?;
        let session = slot.lock().ok().and_then(|mut slot| slot.take());
        match (preview, session) {
            (AttachmentHtmlPreview::Session(preview), Some(session)) => Ok((preview, session)),
            _ => Err(BridgeFailure::plain(
                "This version has no HTML pages to preview.",
            )),
        }
    }

    /// A live preview session whose pages are never read, for tests that need
    /// one of this host's loopback origins.
    #[cfg(test)]
    #[allow(clippy::panic)]
    pub(crate) async fn open_unread_for_test(&self) -> PreviewSession {
        let opened = self
            .open(
                || {
                    let read: EntryReader = Arc::new(|_| unreachable!());
                    Ok(AttachmentHtmlPreview::Session((
                        AttachmentHtmlBundle {
                            default_entry: "index.html".into(),
                            pages: Vec::new(),
                        },
                        PreviewSource {
                            read,
                            available: Arc::new(|| Ok(())),
                            ended: Arc::new(|| false),
                        },
                    )))
                },
                "tauri://localhost".into(),
            )
            .await;
        match opened {
            Ok(AttachmentHtmlPreview::Session(session)) => session,
            _ => panic!("expected a live preview"),
        }
    }

    async fn open(
        &self,
        authorize: impl FnOnce() -> Result<PreviewAuthorization, Error> + Send + 'static,
        parent_origin: String,
    ) -> Result<AttachmentHtmlPreview<PreviewSession>, BridgeFailure> {
        self.open_with_network(authorize, parent_origin, Network::Https)
            .await
    }

    async fn open_with_network(
        &self,
        authorize: impl FnOnce() -> Result<PreviewAuthorization, Error> + Send + 'static,
        parent_origin: String,
        network: Network,
    ) -> Result<AttachmentHtmlPreview<PreviewSession>, BridgeFailure> {
        let permit = Arc::clone(&self.reads)
            .acquire_owned()
            .await
            .map_err(|_| BridgeFailure::plain("HTML previews are unavailable."))?;
        let preview = blocking(move || {
            let _permit = permit;
            authorize()
        })
        .await
        .map_err(|_| BridgeFailure::plain("Could not check the HTML preview."))?
        .map_err(BridgeFailure::from)?;

        let (manifest, source) = match preview {
            AttachmentHtmlPreview::Session(authorized) => authorized,
            AttachmentHtmlPreview::Archive {
                archive_status,
                message,
            } => {
                return Ok(AttachmentHtmlPreview::Archive {
                    archive_status,
                    message,
                });
            }
        };
        let AttachmentHtmlBundle {
            default_entry,
            pages,
        } = manifest;

        let token = capability()?;
        let nonce = capability()?;
        let link_nonce = capability()?;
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
        let server = Arc::new(Server {
            host,
            token: token.clone(),
            page_response: match network {
                Network::Https => HtmlResponse::new(&parent_origin, &token, &nonce, &link_nonce),
                Network::None => HtmlResponse::design(&parent_origin, &token, &nonce),
            },
            pages: pages.clone(),
            lease: lease.clone(),
            source: Mutex::new(Some(source)),
            connections: Arc::clone(&self.connections),
            reads: Arc::clone(&self.reads),
            top_level: self.top_level,
            missing: Mutex::default(),
            draw: Mutex::default(),
        });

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
            server: Arc::downgrade(&server),
            token: token.clone(),
            lease,
            task: tokio::spawn(server.serve(listener)),
        });
        Ok(AttachmentHtmlPreview::Session(PreviewSession {
            url: url.into(),
            origin,
            token,
            nonce,
            link_nonce,
            pages,
        }))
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

    pub(crate) fn close(&self, token: &str) {
        if let Ok(registry) = self.registry.lock()
            && let Some(entry) = registry.listeners.iter().find(|entry| entry.token == token)
        {
            // Retain a short-lived listener so a request to a closed preview gets 404.
            entry
                .lease
                .send_if_modified(|activity| activity.take().is_some());
        }
    }

    fn server(&self, token: &str) -> Option<Arc<Server>> {
        self.registry.lock().ok().and_then(|registry| {
            registry
                .listeners
                .iter()
                .find(|entry| entry.token == token)
                .and_then(|entry| entry.server.upgrade())
        })
    }

    /// A picture is about to be drawn: its first document clears the cookies and storage
    /// that an earlier picture left, of this Design or another.
    pub(crate) fn begin_draw(&self, token: &str) {
        if let Some(server) = self.server(token) {
            if let Ok(mut draw) = server.draw.lock() {
                *draw = Draw::Fresh;
            }
            if let Ok(mut missing) = server.missing.lock() {
                missing.clear();
            }
        }
    }

    /// Whether the document of this draw was answered with its page.
    pub(crate) fn document_served(&self, token: &str) -> bool {
        self.server(token).is_some_and(|server| server.served())
    }

    /// [`Self::document_served`] for the window, which asks once the page has drawn.
    pub(crate) fn served_check(&self, token: &str) -> Box<dyn Fn() -> bool + Send + Sync> {
        let server = self.server(token);
        Box::new(move || server.as_ref().is_some_and(|server| server.served()))
    }

    /// The files the preview's pages asked for and it did not give, since last asked.
    /// Only the window that takes pictures remembers them.
    pub(crate) fn take_missing(&self, token: &str) -> Vec<String> {
        self.server(token)
            .and_then(|server| {
                server
                    .missing
                    .lock()
                    .ok()
                    .map(|mut missing| std::mem::take(&mut *missing))
            })
            .unwrap_or_default()
    }

    /// Keep the preview a viewer still shows, unless it has ended or what it shows was
    /// removed. `false` asks the viewer to open a new one.
    async fn renew(&self, token: &str) -> bool {
        let server = self.registry.lock().ok().and_then(|registry| {
            registry
                .listeners
                .iter()
                .find(|entry| entry.token == token)
                .and_then(|entry| entry.server.upgrade())
        });
        let Some((server, source)) = server.and_then(|server| {
            let source = server.source()?;
            Some((server, source))
        }) else {
            return false;
        };
        let Ok(permit) = Arc::clone(&self.reads).acquire_owned().await else {
            return false;
        };
        let checked = blocking(move || {
            let _permit = permit;
            (source.available)()
        })
        .await;
        let served = matches!(checked, Ok(Ok(()))) && server.touch();
        if !served {
            self.close(token);
        }
        served
    }

    fn authorize_external_link(&self, token: &str) -> Result<(), BridgeFailure> {
        let mut registry = self
            .registry
            .lock()
            .map_err(|_| BridgeFailure::plain("HTML previews are unavailable."))?;
        let now = Instant::now();
        if !registry.listeners.iter().any(|entry| {
            entry.token == token
                && !entry.task.is_finished()
                && entry
                    .lease
                    .borrow()
                    .is_some_and(|last| now < last + SESSION_IDLE_TIMEOUT)
        }) {
            return Err(BridgeFailure::plain("This HTML preview has expired."));
        }
        if registry
            .last_external_link
            .is_some_and(|previous| now - previous < EXTERNAL_LINK_INTERVAL)
        {
            return Err(BridgeFailure::coded(
                "rate_limited",
                "Wait a moment before opening another preview link.".into(),
            ));
        }
        registry.last_external_link = Some(now);
        Ok(())
    }

    /// Windows cannot move the attachment directory while a report pins a File.
    /// Release idle readers synchronously and keep the listeners to reject old URLs.
    pub(crate) fn retire_for_restore(&self) {
        let registry = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        for entry in &registry.listeners {
            entry.lease.send_replace(None);
            if let Some(server) = entry.server.upgrade() {
                server
                    .source
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
            }
        }
    }

    pub(crate) fn shutdown(&self) {
        if let Ok(mut registry) = self.registry.lock() {
            registry.closed = true;
            registry.listeners.clear();
        }
    }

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
    page_response: HtmlResponse,
    pages: Vec<String>,
    lease: watch::Sender<Option<Instant>>,
    source: Mutex<Option<PreviewSource>>,
    connections: Arc<Semaphore>,
    reads: Arc<Semaphore>,
    top_level: bool,
    missing: Mutex<Vec<String>>,
    draw: Mutex<Draw>,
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
                    let last = *activity.borrow_and_update();
                    if last.is_none()
                        && let Ok(mut source) = self.source.lock()
                    {
                        source.take();
                    }
                    deadline = Self::deadline(last);
                }
                _ = sleep_until(deadline) => {
                    // A request may renew the lease after the watch arm was polled.
                    let Some(last) = *activity.borrow_and_update() else { break };
                    deadline = Self::deadline(Some(last));
                    if deadline <= Instant::now() { break; }
                }
                _ = requests.join_next(), if !requests.is_empty() => {}
                next = listener.accept() => {
                    let Ok((stream, _)) = next else { break };
                    if let Some(permit) = connection_permit(&self.connections, requests.len()) {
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

    fn served(&self) -> bool {
        self.draw
            .lock()
            .is_ok_and(|draw| matches!(*draw, Draw::Served))
    }

    /// The picture being drawn, if one is, is not of its screen.
    fn refuse_draw(&self) {
        if let Ok(mut draw) = self.draw.lock()
            && !matches!(*draw, Draw::Idle)
        {
            *draw = Draw::Refused;
        }
    }

    /// Restart the idle time of a preview that has not ended.
    fn touch(&self) -> bool {
        self.lease.send_if_modified(|activity| {
            if activity.is_some_and(|last| Instant::now() < Self::deadline(Some(last))) {
                *activity = Some(Instant::now());
                true
            } else {
                false
            }
        })
    }

    fn source(&self) -> Option<PreviewSource> {
        self.source.lock().ok().and_then(|source| source.clone())
    }

    fn deadline(activity: Option<Instant>) -> Instant {
        match activity {
            Some(last) => last + SESSION_IDLE_TIMEOUT,
            None => Instant::now() + RETIRED_TIMEOUT,
        }
    }

    async fn respond(&self, mut stream: TcpStream) -> io::Result<()> {
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let head = match read_head(&mut stream).await {
            Ok(Some(head)) => head,
            Err(error) if error.kind() != io::ErrorKind::FileTooLarge => return Err(error),
            unread => {
                // Cookies make every request of a page too large, its document's too.
                if unread.is_err() {
                    self.refuse_draw();
                }
                return response(
                    &mut stream,
                    StatusCode::BAD_REQUEST,
                    ResponseBody::Empty,
                    false,
                )
                .await;
            }
        };
        let request = match parse_request(&head, &self.host, &self.token) {
            Ok(request) => request,
            Err(status) => return response(&mut stream, status, ResponseBody::Empty, true).await,
        };
        if !self.touch() {
            if request.document {
                self.refuse_draw();
            }
            return response(
                &mut stream,
                StatusCode::NOT_FOUND,
                ResponseBody::Empty,
                request.head,
            )
            .await;
        }

        if request.document && !self.top_level {
            // A 204 aborts the navigation without replacing the trusted app document.
            return response(
                &mut stream,
                StatusCode::NO_CONTENT,
                ResponseBody::Empty,
                request.head,
            )
            .await;
        }

        let mut lease = self.lease.subscribe();
        let read_response = async {
            let Ok(permit) = Arc::clone(&self.reads).acquire_owned().await else {
                return Ok(());
            };
            let Some(PreviewSource { read, ended, .. }) = self.source() else {
                return Ok(());
            };
            let known_page = self.pages.contains(&request.path);
            // The first document a draw asks for; the window never keeps it for the next.
            let drawn = self.top_level && request.document;
            let clear = drawn
                && self.draw.lock().is_ok_and(|mut draw| {
                    let fresh = matches!(*draw, Draw::Fresh);
                    if fresh {
                        *draw = Draw::Asked;
                    }
                    fresh
                });
            // What was asked for before this document was for the page before it.
            if drawn && let Ok(mut missing) = self.missing.lock() {
                missing.clear();
            }
            let asked = self.top_level.then(|| request.path.clone());
            let result = blocking(move || (read(&request.path), permit)).await;
            if let Ok((Ok(checked), _permit)) = result {
                if clear
                    && let Ok(mut draw) = self.draw.lock()
                    && matches!(*draw, Draw::Asked)
                {
                    *draw = Draw::Served;
                }
                if let Some(delivery) = checked.delivery {
                    let mut segments = ResponseSegments::from_entry(
                        checked.entry,
                        &self.page_response,
                        request.range,
                        request.iframe_navigation,
                        request.head,
                        checked.reusable && !drawn,
                    );
                    if clear {
                        clear_site_data(&mut segments.headers);
                    }
                    response_with_lease(
                        stream,
                        segments,
                        request.head,
                        self.lease.subscribe(),
                        deadline,
                        delivery,
                    )
                    .await
                } else {
                    let body = ResponseBody::Entry {
                        entry: &checked.entry,
                        page: &self.page_response,
                        range: request.range,
                        iframe_navigation: request.iframe_navigation,
                    };
                    let (headers, parts) = response_parts(StatusCode::OK, body, request.head);
                    let mut headers = headers.into_bytes();
                    if clear {
                        clear_site_data(&mut headers);
                    }
                    send(&mut stream, &headers, parts).await
                }
            } else if known_page && !ended() {
                if drawn {
                    self.refuse_draw();
                }
                response(
                    &mut stream,
                    StatusCode::UNPROCESSABLE_ENTITY,
                    ResponseBody::PageUnavailable(&self.page_response),
                    request.head,
                )
                .await
            } else {
                if drawn {
                    self.refuse_draw();
                }
                if let Some(asked) = asked
                    && let Ok(mut missing) = self.missing.lock()
                    && missing.len() < MISSING
                    && !missing.contains(&asked)
                {
                    missing.push(asked);
                }
                response(
                    &mut stream,
                    StatusCode::NOT_FOUND,
                    ResponseBody::Empty,
                    request.head,
                )
                .await
            }
        };
        tokio::select! {
            biased;
            _ = lease.wait_for(Option::is_none) => Ok(()),
            result = read_response => result,
        }
    }
}

fn connection_permit(
    shared: &Arc<Semaphore>,
    active_on_origin: usize,
) -> Option<OwnedSemaphorePermit> {
    if active_on_origin >= MAX_CONNECTIONS_PER_ORIGIN {
        return None;
    }
    Arc::clone(shared).try_acquire_owned().ok()
}

pub(crate) async fn read_head(stream: &mut TcpStream) -> io::Result<Option<Vec<u8>>> {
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
    Err(io::ErrorKind::FileTooLarge.into())
}

struct Request<'a> {
    head: bool,
    document: bool,
    iframe_navigation: bool,
    path: String,
    range: Option<&'a str>,
}

fn parse_request<'a>(head: &'a [u8], host: &str, token: &str) -> Result<Request<'a>, StatusCode> {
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
    // Fetch Metadata is browser-controlled. Only a frame document load can
    // receive the private link nonce, never a script's read of the response.
    let iframe_navigation = !head
        && exact_header(request.headers, "Sec-Fetch-Dest", b"iframe")
        && exact_header(request.headers, "Sec-Fetch-Mode", b"navigate");
    let mut ranges = request
        .headers
        .iter()
        .filter(|header| header.name.eq_ignore_ascii_case("Range"));
    // Only GET defines range handling. This server provides no validators for If-Range.
    let range = match (ranges.next(), ranges.next()) {
        (Some(range), None)
            if !head
                && !request
                    .headers
                    .iter()
                    .any(|header| header.name.eq_ignore_ascii_case("If-Range")) =>
        {
            std::str::from_utf8(range.value).ok()
        }
        _ => None,
    };
    Ok(Request {
        head,
        document,
        iframe_navigation,
        path,
        range,
    })
}

fn exact_header(headers: &[httparse::Header<'_>], name: &str, value: &[u8]) -> bool {
    let mut values = headers
        .iter()
        .filter(|header| header.name.eq_ignore_ascii_case(name));
    values.next().is_some_and(|header| header.value == value) && values.next().is_none()
}

enum ResponseBody<'a> {
    Empty,
    Entry {
        entry: &'a AttachmentHtmlEntry,
        page: &'a HtmlResponse,
        range: Option<&'a str>,
        iframe_navigation: bool,
    },
    PageUnavailable(&'a HtmlResponse),
}

fn format_headers(
    status: StatusCode,
    media_type: &str,
    content_length: usize,
    supports_range: bool,
    content_range: Option<&str>,
    csp: Option<&str>,
    reusable: bool,
) -> String {
    let mut headers = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {media_type}\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n",
    );
    // A preview's origin is new each time, so nothing kept outlives its use.
    if reusable && matches!(status, StatusCode::OK | StatusCode::PARTIAL_CONTENT) {
        headers.push_str(&format!(
            "Cache-Control: private, max-age={}\r\n",
            SESSION_IDLE_TIMEOUT.as_secs()
        ));
    } else {
        headers.push_str("Cache-Control: no-store\r\n");
    }
    if status != StatusCode::NO_CONTENT {
        headers.push_str(&format!("Content-Length: {content_length}\r\n"));
    }
    if supports_range {
        headers.push_str("Accept-Ranges: bytes\r\n");
    }
    if let Some(range) = content_range {
        headers.push_str(&format!("Content-Range: {range}\r\n"));
    }
    if let Some(csp) = csp {
        headers.push_str(&format!("Content-Security-Policy: {csp}\r\n"));
    }
    if status == StatusCode::METHOD_NOT_ALLOWED {
        headers.push_str("Allow: GET, HEAD\r\n");
    }
    headers.push_str("\r\n");
    headers
}

fn response_parts(
    mut status: StatusCode,
    body: ResponseBody<'_>,
    head: bool,
) -> (String, [&[u8]; 3]) {
    let (media_type, csp, mut parts, range) = match body {
        ResponseBody::Entry {
            entry,
            page,
            range,
            iframe_navigation,
        } => {
            let (csp, parts) = page.prepare(entry.media_type, &entry.bytes, iframe_navigation);
            (entry.media_type, csp, parts, range)
        }
        ResponseBody::PageUnavailable(page) => {
            let (media_type, csp, parts) = page.unavailable();
            (media_type, csp, parts, None)
        }
        ResponseBody::Empty => ("text/plain; charset=utf-8", None, [&[][..], &[], &[]], None),
    };
    let supports_range = media_type.starts_with("audio/") || media_type.starts_with("video/");
    let mut content_range = None;
    if supports_range {
        // Media responses carry only the original bytes, with no injected script.
        let total = parts[0].len() as u64;
        match byte_range(range, total) {
            Ok(Some((start, end))) => {
                status = StatusCode::PARTIAL_CONTENT;
                parts[0] = &parts[0][start as usize..=end as usize];
                content_range = Some(format!("bytes {start}-{end}/{total}"));
            }
            Ok(None) => {}
            Err(()) => {
                status = StatusCode::RANGE_NOT_SATISFIABLE;
                parts[0] = &[];
                content_range = Some(format!("bytes */{total}"));
            }
        }
    }
    let content_length = parts.iter().map(|part| part.len()).sum::<usize>();
    let headers = format_headers(
        status,
        media_type,
        content_length,
        supports_range,
        content_range.as_deref(),
        csp,
        false,
    );
    if head || status == StatusCode::NO_CONTENT {
        parts = [&[], &[], &[]];
    }
    (headers, parts)
}

/// Owned response buffers shared across delivery bursts without copying `entry.bytes`.
struct ResponseSegments {
    headers: Vec<u8>,
    entry_bytes: Vec<u8>,
    first: std::ops::Range<usize>,
    script: Vec<u8>,
    third: std::ops::Range<usize>,
}

impl ResponseSegments {
    fn from_entry(
        entry: AttachmentHtmlEntry,
        page: &HtmlResponse,
        range: Option<&str>,
        iframe_navigation: bool,
        head: bool,
        reusable: bool,
    ) -> Self {
        let mut status = StatusCode::OK;
        let media_type = entry.media_type;
        let (csp, [before, script_bytes, after]) =
            page.prepare(media_type, &entry.bytes, iframe_navigation);
        let mut first = 0..before.len();
        let script_len = script_bytes.len();
        let third = if after.is_empty() {
            0..0
        } else {
            before.len()..before.len() + after.len()
        };
        let supports_range = media_type.starts_with("audio/") || media_type.starts_with("video/");
        let mut content_range = None;
        if supports_range {
            // Media responses carry only the original bytes, with no injected script.
            let total = first.len() as u64;
            match byte_range(range, total) {
                Ok(Some((start, end))) => {
                    status = StatusCode::PARTIAL_CONTENT;
                    first = start as usize..(end as usize).saturating_add(1);
                    content_range = Some(format!("bytes {start}-{end}/{total}"));
                }
                Ok(None) => {}
                Err(()) => {
                    status = StatusCode::RANGE_NOT_SATISFIABLE;
                    first = 0..0;
                    content_range = Some(format!("bytes */{total}"));
                }
            }
        }
        let content_length = first.len() + script_len + third.len();
        let headers = format_headers(
            status,
            media_type,
            content_length,
            supports_range,
            content_range.as_deref(),
            csp,
            reusable,
        );
        if head || status == StatusCode::NO_CONTENT {
            Self {
                headers: headers.into_bytes(),
                entry_bytes: Vec::new(),
                first: 0..0,
                script: Vec::new(),
                third: 0..0,
            }
        } else {
            let script = script_bytes.to_vec();
            Self {
                headers: headers.into_bytes(),
                entry_bytes: entry.bytes,
                first,
                script,
                third,
            }
        }
    }

    fn total_len(&self) -> usize {
        self.headers.len() + self.first.len() + self.script.len() + self.third.len()
    }

    fn slice_from(&self, offset: usize) -> &[u8] {
        let mut pos = offset;
        for part in [
            self.headers.as_slice(),
            &self.entry_bytes[self.first.clone()],
            self.script.as_slice(),
            &self.entry_bytes[self.third.clone()],
        ] {
            if pos < part.len() {
                return &part[pos..];
            }
            pos -= part.len();
        }
        &[]
    }
}

async fn response(
    stream: &mut TcpStream,
    status: StatusCode,
    body: ResponseBody<'_>,
    head: bool,
) -> io::Result<()> {
    let (headers, parts) = response_parts(status, body, head);
    send(stream, headers.as_bytes(), parts).await
}

async fn send(stream: &mut TcpStream, headers: &[u8], parts: [&[u8]; 3]) -> io::Result<()> {
    stream.write_all(headers).await?;
    for bytes in parts {
        stream.write_all(bytes).await?;
    }
    stream.shutdown().await
}

async fn response_with_lease(
    stream: TcpStream,
    segments: ResponseSegments,
    head: bool,
    lease: watch::Receiver<Option<Instant>>,
    deadline: Instant,
    delivery: Delivery,
) -> io::Result<()> {
    let total = segments.total_len();
    if total == 0 {
        return Ok(());
    }
    let stream = Arc::new(stream);
    let segments = Arc::new(segments);
    let max_burst = delivery.max_burst_bytes;
    let guard = delivery.guard;
    let mut sent = 0usize;
    let mut wait_writable = false;
    while sent < total {
        if wait_writable {
            stream.writable().await?;
        }
        let result = blocking({
            let stream = Arc::clone(&stream);
            let segments = Arc::clone(&segments);
            let guard = Arc::clone(&guard);
            let lease = lease.clone();
            move || {
                let mut hit_would_block = false;
                let outcome = guard(&mut || {
                    let mut burst_written = 0usize;
                    let burst_limit = max_burst.min(total - sent);
                    while burst_written < burst_limit {
                        let now = Instant::now();
                        let lease_valid = lease
                            .borrow()
                            .is_some_and(|last| now < Server::deadline(Some(last)));
                        if now >= deadline || !lease_valid {
                            return Err(io::ErrorKind::ConnectionAborted.into());
                        }
                        let slice = segments.slice_from(sent + burst_written);
                        let cap = slice.len().min(burst_limit - burst_written);
                        match stream.try_write(&slice[..cap]) {
                            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                            Ok(count) => burst_written += count,
                            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                                hit_would_block = true;
                                return if burst_written > 0 {
                                    Ok(burst_written)
                                } else {
                                    Err(error)
                                };
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    Ok(burst_written)
                });
                (outcome, hit_would_block)
            }
        })
        .await
        .map_err(io::Error::other)?;
        match result {
            (Ok(Ok(0)), _) => return Err(io::ErrorKind::WriteZero.into()),
            (Ok(Ok(count)), hit_would_block) => {
                sent += count;
                wait_writable = hit_would_block;
            }
            (Ok(Err(error)), _) if error.kind() == io::ErrorKind::WouldBlock => {
                wait_writable = true;
            }
            (Ok(Err(error)), _) => return Err(error),
            (Err(_), _) if sent == 0 => {
                let mut stream = Arc::try_unwrap(stream)
                    .map_err(|_| io::Error::other("Could not finish the HTML preview response."))?;
                return response(
                    &mut stream,
                    StatusCode::NOT_FOUND,
                    ResponseBody::Empty,
                    head,
                )
                .await;
            }
            (Err(_), _) => return Ok(()),
        }
    }
    Ok(())
}

fn authorize_attachment<W: std::ops::Deref<Target = Workspace>>(
    open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
    identity: &str,
    id: &str,
) -> Result<PreviewAuthorization, Error> {
    let (pages, session) = match open()?.open_attachment_html_preview(identity, id)? {
        AttachmentHtmlPreview::Session(authorized) => authorized,
        AttachmentHtmlPreview::Archive {
            archive_status,
            message,
        } => {
            return Ok(AttachmentHtmlPreview::Archive {
                archive_status,
                message,
            });
        }
    };
    let session = Arc::new(session);
    let open = Arc::new(open);
    let delivery: Arc<DeliveryGuard> = {
        let session = Arc::clone(&session);
        let open = Arc::clone(&open);
        Arc::new(move |write| session.with_delivery(&*open()?, write))
    };
    let available: Availability = {
        let session = Arc::clone(&session);
        let open = Arc::clone(&open);
        Arc::new(move || session.ensure_available(&*open()?))
    };
    let read: EntryReader = Arc::new(move |path| {
        Ok(CheckedEntry {
            entry: session.read(&*open()?, path)?,
            delivery: Some(Delivery {
                guard: Arc::clone(&delivery),
                max_burst_bytes: ATTACHMENT_DELIVERY_BURST_BYTES,
            }),
            reusable: false,
        })
    });
    Ok(AttachmentHtmlPreview::Session((
        pages,
        PreviewSource {
            read,
            available,
            ended: Arc::new(|| false),
        },
    )))
}

/// A version's pages come from what was checked when it opened, and reach no database.
fn version_source<W: std::ops::Deref<Target = Workspace>>(
    pages: AttachmentHtmlBundle,
    session: Arc<ArtifactHtmlSession>,
    open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
) -> PreviewAuthorization {
    let available: Availability = {
        let session = Arc::clone(&session);
        Arc::new(move || session.ensure_available(&*open()?))
    };
    let ended: Ended = {
        let session = Arc::clone(&session);
        Arc::new(move || session.ended())
    };
    let read: EntryReader = Arc::new(move |path| {
        let entry = session.read(path)?;
        let delivery: Arc<DeliveryGuard> = {
            let session = Arc::clone(&session);
            let path = path.to_owned();
            Arc::new(move |write| session.with_delivery(&path, write))
        };
        Ok(CheckedEntry {
            entry,
            delivery: Some(Delivery {
                guard: delivery,
                max_burst_bytes: ATTACHMENT_DELIVERY_BURST_BYTES,
            }),
            reusable: true,
        })
    });
    AttachmentHtmlPreview::Session((
        pages,
        PreviewSource {
            read,
            available,
            ended,
        },
    ))
}

fn authorize_artifact<W: std::ops::Deref<Target = Workspace>>(
    open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
    artifact: &str,
    version: &str,
) -> Result<PreviewAuthorization, Error> {
    let (pages, session) = open()?.open_artifact_html_preview(artifact, version)?;
    Ok(version_source(pages, Arc::new(session), open))
}

/// An attempt's screens change while they are written, so each read and delivery is
/// checked against the Workspace again.
fn authorize_artifact_attempt<W: std::ops::Deref<Target = Workspace>>(
    open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
    attempt: &str,
    candidate: Option<&str>,
) -> Result<PreviewAuthorization, Error> {
    let (pages, session) = if let Some(expected) = candidate {
        open()?.open_artifact_combined_html_preview(attempt, expected)?
    } else {
        open()?.open_artifact_attempt_html_preview(attempt)?
    };
    Ok(attempt_source(pages, Arc::new(session), open))
}

fn authorize_play_attempt<W: std::ops::Deref<Target = Workspace>>(
    open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
    attempt: &str,
) -> Result<PreviewAuthorization, Error> {
    let (pages, session) = open()?.open_design_look_preview(attempt)?;
    Ok(attempt_source(pages, Arc::new(session), open))
}

fn attempt_source<W: std::ops::Deref<Target = Workspace>>(
    pages: AttachmentHtmlBundle,
    session: Arc<ArtifactAttemptHtmlSession>,
    open: impl Fn() -> Result<W, Error> + Send + Sync + 'static,
) -> PreviewAuthorization {
    let open = Arc::new(open);
    let available: Availability = {
        let session = Arc::clone(&session);
        let open = Arc::clone(&open);
        Arc::new(move || session.ensure_available(&*open()?))
    };
    let read: EntryReader = Arc::new(move |path| {
        let entry = session.read(&*open()?, path)?;
        let delivery: Arc<DeliveryGuard> = {
            let session = Arc::clone(&session);
            let open = Arc::clone(&open);
            let path = path.to_owned();
            Arc::new(move |write| session.with_delivery(&*open()?, &path, write))
        };
        Ok(CheckedEntry {
            entry,
            delivery: Some(Delivery {
                guard: delivery,
                max_burst_bytes: ATTEMPT_DELIVERY_BURST_BYTES,
            }),
            reusable: false,
        })
    });
    AttachmentHtmlPreview::Session((
        pages,
        PreviewSource {
            read,
            available,
            ended: Arc::new(|| false),
        },
    ))
}

pub(crate) fn parent_origin(webview: &tauri::WebviewWindow) -> Result<String, BridgeFailure> {
    let failure = || BridgeFailure::plain("Could not locate the desktop viewer.");
    let url = webview.url().map_err(|_| failure())?;
    match url.scheme() {
        // WebKit gives the Tauri custom scheme this origin for postMessage.
        "tauri" if url.host_str() == Some("localhost") => Ok("tauri://localhost".to_owned()),
        "http" | "https" => Ok(url.origin().ascii_serialization()),
        _ => Err(failure()),
    }
}

/// The destinations one Artifact version declares, or why it has none to use.
#[tauri::command]
pub(crate) async fn artifact_design(
    artifact_id: String,
    version_id: String,
) -> Result<ArtifactDesignStatus, BridgeFailure> {
    blocking(move || open_workspace()?.artifact_design(&artifact_id, Some(&version_id)))
        .await
        .map_err(|_| BridgeFailure::plain("Could not read the Design."))?
        .map_err(BridgeFailure::from)
}

/// What one version of a Design changed from the one before it.
#[tauri::command]
pub(crate) async fn design_changes(
    artifact_id: String,
    version_id: String,
) -> Result<Option<DesignVersionChanges>, BridgeFailure> {
    blocking(move || open_workspace()?.design_changes(&artifact_id, &version_id))
        .await
        .map_err(|_| BridgeFailure::plain("Could not read the Design."))?
        .map_err(BridgeFailure::from)
}

/// A live preview of one exact Artifact version, with no network.
#[tauri::command]
pub(crate) async fn open_artifact_preview(
    webview: tauri::WebviewWindow,
    host: tauri::State<'_, PreviewHost>,
    artifact_id: String,
    version_id: String,
) -> Result<PreviewSession, BridgeFailure> {
    let preview = host
        .open_with_network(
            move || authorize_artifact(open_workspace, &artifact_id, &version_id),
            parent_origin(&webview)?,
            Network::None,
        )
        .await?;
    match preview {
        AttachmentHtmlPreview::Session(session) => Ok(session),
        AttachmentHtmlPreview::Archive { .. } => Err(BridgeFailure::plain(
            "This version has no HTML pages to preview.",
        )),
    }
}

/// A live preview with no network. Play can also follow links to starting-version pages.
#[tauri::command]
pub(crate) async fn open_artifact_attempt_preview(
    webview: tauri::WebviewWindow,
    host: tauri::State<'_, PreviewHost>,
    attempt_id: String,
    for_play: Option<bool>,
) -> Result<PreviewSession, BridgeFailure> {
    let preview = host
        .open_with_network(
            move || {
                if for_play == Some(true) {
                    authorize_play_attempt(open_workspace, &attempt_id)
                } else {
                    authorize_artifact_attempt(open_workspace, &attempt_id, None)
                }
            },
            parent_origin(&webview)?,
            Network::None,
        )
        .await?;
    match preview {
        AttachmentHtmlPreview::Session(session) => Ok(session),
        AttachmentHtmlPreview::Archive { .. } => Err(BridgeFailure::plain(
            "This version has no HTML pages to preview.",
        )),
    }
}

/// A live preview of one exact combination of an attempt and a saved version.
#[tauri::command]
pub(crate) async fn open_artifact_combined_preview(
    webview: tauri::WebviewWindow,
    host: tauri::State<'_, PreviewHost>,
    attempt_id: String,
    candidate: String,
) -> Result<PreviewSession, BridgeFailure> {
    let preview = host
        .open_with_network(
            move || authorize_artifact_attempt(open_workspace, &attempt_id, Some(&candidate)),
            parent_origin(&webview)?,
            Network::None,
        )
        .await?;
    match preview {
        AttachmentHtmlPreview::Session(session) => Ok(session),
        AttachmentHtmlPreview::Archive { .. } => Err(BridgeFailure::plain(
            "This version has no HTML pages to preview.",
        )),
    }
}

#[tauri::command]
pub(crate) async fn open_html_preview(
    webview: tauri::WebviewWindow,
    host: tauri::State<'_, PreviewHost>,
    workspace: String,
    id: String,
) -> Result<AttachmentHtmlPreview<PreviewSession>, BridgeFailure> {
    let parent_origin = parent_origin(&webview)?;
    host.open(
        move || authorize_attachment(open_workspace, &workspace, &id),
        parent_origin,
    )
    .await
}

/// Keep a preview whose viewer is still open.
#[tauri::command]
pub(crate) async fn renew_html_preview(
    host: tauri::State<'_, PreviewHost>,
    token: String,
) -> Result<bool, BridgeFailure> {
    Ok(host.renew(&token).await)
}

#[tauri::command]
pub(crate) fn close_html_preview(host: tauri::State<'_, PreviewHost>, token: String) {
    host.close(&token);
}

#[tauri::command]
pub(crate) fn open_html_preview_link(
    app: tauri::AppHandle,
    host: tauri::State<'_, PreviewHost>,
    token: String,
    url: String,
) -> Result<(), BridgeFailure> {
    let target = preview_link(&url)
        .ok_or_else(|| BridgeFailure::plain("This HTML preview link is invalid."))?;
    host.authorize_external_link(&token)?;
    app.opener()
        .open_url(target.as_str(), None::<&str>)
        .map_err(|_| BridgeFailure::plain("Could not open the HTML preview link."))
}

#[cfg(test)]
mod tests;

command_family![
    open_html_preview,
    close_html_preview,
    renew_html_preview,
    open_html_preview_link: blocking,
    artifact_design,
    design_changes,
    open_artifact_preview,
    open_artifact_attempt_preview,
    open_artifact_combined_preview,
];
