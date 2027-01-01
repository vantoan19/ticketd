//! The only way from the agent's browser to the network: an HTTP proxy that knows one site, and
//! decides for every request whether it may change something and whether it left. A tunnel leads
//! nowhere but to a socket of the site that only listens.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http_body_util::{Either, Full};
use hyper::body::Incoming;
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::service::service_fn;
use hyper::upgrade::Upgraded;
use hyper::{Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{
    Message,
    protocol::{Role, WebSocketConfig},
};
use url::Url;

use crate::contract;
use crate::site::{Server, Still};

const HEAD_LIMIT: usize = 64 * 1024;
/// How old the answer to "is it still the same program" may be for a request that only reads.
const CHECK_AGE: Duration = Duration::from_millis(250);
/// Of each kind, so that many addresses don't hide that a socket was refused.
const KEPT_REFUSALS: usize = 20;
// ponytail: a page that posts in a loop pushes out older changes. Keep a step's own if that happens.
const KEPT_CHANGES: usize = 500;
/// One message of a socket. A development server may send a whole module in one, and a page has nothing to say.
const SITE_SAYS: usize = 16 * 1024 * 1024;
const PAGE_SAYS: usize = 1024 * 1024;

const RECORD: HeaderName = HeaderName::from_static("ticketd-record");
const RECORD_VERSION: HeaderName = HeaderName::from_static("ticketd-record-version");

/// What a changing request (all but GET, HEAD and OPTIONS) may do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Writes {
    #[default]
    Nothing,
    /// A site with a contract while only reading: the site refuses every change to a record.
    ReadOnly,
    /// One record. `path` is where its version is read, see `Contract::record_path`.
    Record { id: String, path: String },
    /// A throwaway site.
    Anything,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Not decided yet. Nothing has left.
    Waiting,
    /// ticketd didn't let it go.
    Refused,
    /// Connecting failed, or the job ended first.
    NotSent,
    /// It left, or is about to.
    Sent,
    Answered(u16),
    /// It left, and no answer came.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    pub(crate) number: u64,
    pub(crate) outcome: Outcome,
}

/// What a page doesn't get, or not in full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Blocked {
    OtherAddress,
    /// Anything but a plain socket through a tunnel to the site itself.
    Encrypted,
    /// A change that ticketd didn't let go, with its method and path.
    Change,
    /// A socket is open, and what the page says over it stays here.
    OnlyListens,
    /// The site itself refused a socket, with its path and the answer.
    NoSocket,
    ServiceWorker,
}

/// What happened so far. A step notes `last`, and later looks for changes with a higher number.
#[derive(Clone, Debug)]
pub(crate) struct Report {
    /// The changing requests, oldest first.
    pub(crate) changes: VecDeque<Change>,
    pub(crate) last: u64,
    /// The first ones of each kind with what they were for, mostly a host. Each once.
    pub(crate) refused: Vec<(Blocked, String)>,
    pub(crate) refused_count: u64,
    /// Anything but `Same` means a request found another program, and sent nothing.
    pub(crate) server: Still,
}

/// One job's proxy. Dropping it cuts it.
pub(crate) struct Proxy {
    address: SocketAddr,
    shared: Arc<Shared>,
}

struct Shared {
    server: Server,
    state: Mutex<State>,
    report: watch::Sender<Report>,
    checked: tokio::sync::Mutex<Option<(Instant, Still)>>,
    /// See [`Proxy::hold`].
    holds: watch::Sender<bool>,
}

#[derive(Default)]
struct State {
    cut: bool,
    writes: Writes,
    /// Counts changes of `writes`, so that a request admitted before one doesn't leave after it.
    permit: u64,
    /// An answer to a change was lost and the job hasn't settled it.
    lost: bool,
    record: Option<Loaded>,
    tasks: JoinSet<()>,
}

/// The record's version as the loaded page knows it.
struct Loaded {
    path: String,
    version: Option<String>,
}

type Body = Either<Incoming, Full<Bytes>>;

impl Proxy {
    /// Listens on a free port of this computer. Nothing may be changed until [`Proxy::allow`].
    pub(crate) async fn start(server: Server) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            server,
            state: Mutex::default(),
            report: watch::Sender::new(Report {
                changes: VecDeque::new(),
                last: 0,
                refused: Vec::new(),
                refused_count: 0,
                server: Still::Same,
            }),
            checked: tokio::sync::Mutex::default(),
            holds: watch::Sender::default(),
        });
        shared.spawn(accept(listener, Arc::clone(&shared)));
        Ok(Self { address, shared })
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    pub(crate) fn report(&self) -> watch::Receiver<Report> {
        self.shared.report.subscribe()
    }

    pub(crate) fn allow(&self, writes: Writes) {
        let mut state = self.shared.state();
        if state.writes == writes {
            return;
        }
        // The record stays known while nothing may be changed, so a pause doesn't lose it.
        if let Writes::Record { path, .. } = &writes
            && state.record.as_ref().is_none_or(|it| it.path != *path)
        {
            state.record = Some(Loaded {
                path: path.clone(),
                version: None,
            });
        }
        state.writes = writes;
        state.permit += 1;
    }

    /// The job found out what happened to a lost save.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "a lost save is settled with it, T-AX809")
    )]
    pub(crate) fn settle(&self) {
        self.shared.state().lost = false;
    }

    /// Forgets what was held back so far, so that it counts as new when it happens again.
    pub(crate) fn forget_refused(&self) {
        self.shared
            .report
            .send_modify(|report| report.refused.clear());
    }

    /// While the page shows a dialog, the next page waits here. Once that one begins to arrive, Chromium takes
    /// no answer any more.
    pub(crate) fn hold(&self, on: bool) {
        self.shared.holds.send_replace(on);
    }

    /// Ends everything and waits for nothing: after this returns, no byte more goes to the site.
    pub(crate) fn cut(&self) {
        let mut state = self.shared.state();
        state.cut = true;
        state.tasks.abort_all();
        self.shared.report.send_modify(|report| {
            for change in &mut report.changes {
                if change.outcome == Outcome::Waiting {
                    change.outcome = Outcome::NotSent;
                }
            }
        });
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.cut();
    }
}

async fn accept(listener: TcpListener, shared: Arc<Shared>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // Out of handles or the like. Don't spin.
            tokio::time::sleep(CHECK_AGE).await;
            continue;
        };
        let requests = Arc::clone(&shared);
        shared.spawn(async move {
            let service = service_fn(move |request: Request<Incoming>| {
                let shared = Arc::clone(&requests);
                // Chromium doesn't say what it wants from an address that isn't the site's.
                let is_page =
                    (request.headers().get("sec-fetch-dest")).is_none_or(|it| it == "document");
                let mut holds = shared.holds.subscribe();
                async move {
                    let response = shared.handle(request).await;
                    if is_page {
                        let _ = holds.wait_for(|holds| !holds).await;
                    }
                    Ok::<_, Infallible>(response)
                }
            });
            // A broken connection from the browser needs no answer and no record.
            let _ = hyper::server::conn::http1::Builder::new()
                .max_buf_size(HEAD_LIMIT)
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades()
                .await;
        });
    }
}

/// Passes on what the site says over a socket. What the page says stays here.
async fn listen(page: Upgraded, site: Upgraded) {
    let speaks = |stream, role, most| {
        let limits = WebSocketConfig::default()
            .read_buffer_size(16 * 1024)
            .max_message_size(Some(most))
            .max_frame_size(Some(most));
        WebSocketStream::from_raw_socket(TokioIo::new(stream), role, Some(limits))
    };
    let mut page = speaks(page, Role::Server, PAGE_SAYS).await;
    let mut site = speaks(site, Role::Client, SITE_SAYS).await;
    let why = loop {
        tokio::select! {
            // It answers the site's pings by itself.
            message = site.next() => match message {
                Some(Ok(message @ (Message::Text(_) | Message::Binary(_)))) => {
                    if page.send(message).await.is_err() {
                        break None;
                    }
                }
                Some(Ok(Message::Close(why))) => break why,
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break None,
            },
            message = page.next() => match message {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break None,
                Some(Ok(_)) => {}
            },
        }
    };
    // The site hears no code and no words that the page closed with.
    let _ = tokio::join!(page.close(why), site.close(None));
}

/// A change that may go.
struct Admitted {
    number: u64,
    permit: u64,
    /// The record it is limited to.
    record: Option<String>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut state = self.state();
        while state.tasks.try_join_next().is_some() {}
        if !state.cut {
            state.tasks.spawn(task);
        }
    }

    async fn handle(self: Arc<Self>, mut request: Request<Incoming>) -> Response<Body> {
        let site = self.server.site();
        if request.method() == Method::CONNECT {
            let host = request.uri().to_string();
            if !Url::parse(&format!("http://{host}")).is_ok_and(|url| site.covers(&url)) {
                return self.refuse(Blocked::OtherAddress, host);
            }
            let shared = Arc::clone(&self);
            self.spawn(async move { shared.tunnel(request).await });
            return own(StatusCode::OK, "");
        }
        let url = Url::parse(&request.uri().to_string()).ok();
        let Some(url) = url.as_ref().filter(|url| site.covers(url)) else {
            let host = url
                .as_ref()
                .and_then(|url| Some((url.host_str()?, url.port_or_known_default()?)))
                .map_or_else(String::new, |(host, port)| format!("{host}:{port}"));
            return self.refuse(Blocked::OtherAddress, host);
        };
        if request
            .headers()
            .get("service-worker")
            .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"script"))
        {
            return self.refuse(Blocked::ServiceWorker, site.authority().to_owned());
        }
        let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let (Ok(uri), Ok(host)) = (path.parse::<Uri>(), HeaderValue::from_str(site.authority()))
        else {
            return own(
                StatusCode::BAD_REQUEST,
                "ticketd: this address can't be read",
            );
        };
        *request.uri_mut() = uri;
        self.address_to_site(request.headers_mut(), host, "close");

        if matches!(
            *request.method(),
            Method::GET | Method::HEAD | Method::OPTIONS
        ) {
            self.read(request).await
        } else {
            let mut response = self.change(request).await;
            // Chromium sends a POST again when a kept-open connection closes without an answer.
            response
                .headers_mut()
                .insert(header::CONNECTION, HeaderValue::from_static("close"));
            response
        }
    }

    /// Leaves only what may reach the site, over a connection of its own.
    fn address_to_site(
        &self,
        headers: &mut HeaderMap,
        host: HeaderValue,
        connection: &'static str,
    ) {
        strip(headers);
        headers.insert(header::HOST, host);
        headers.insert(header::CONNECTION, HeaderValue::from_static(connection));
    }

    /// What Chromium puts into a tunnel to the site. Anything but the handshake of a plain socket is refused.
    async fn tunnel(self: Arc<Self>, request: Request<Incoming>) {
        let Ok(stream) = hyper::upgrade::on(request).await else {
            return;
        };
        let service = service_fn(|request| {
            let shared = Arc::clone(&self);
            async move { Ok::<_, Infallible>(shared.socket(request).await) }
        });
        let served = hyper::server::conn::http1::Builder::new()
            .max_buf_size(HEAD_LIMIT)
            .serve_connection(stream, service)
            .with_upgrades()
            .await;
        if served.is_err_and(|error| error.is_parse()) {
            // No HTTP at all, so it was encrypted.
            self.note(
                Blocked::Encrypted,
                self.server.site().authority().to_owned(),
            );
        }
    }

    /// The handshake goes on to the site like a request that reads. Afterwards the page only listens.
    async fn socket(self: Arc<Self>, mut request: Request<Incoming>) -> Response<Body> {
        let site = self.server.site().authority();
        let upgrades = (request.headers().get(header::UPGRADE))
            .is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"websocket"));
        let Some(host) = HeaderValue::from_str(site)
            .ok()
            .filter(|_| upgrades && request.method() == Method::GET)
        else {
            return self.refuse(Blocked::Encrypted, site.to_owned());
        };
        let path = request.uri().path().to_owned();
        let page = hyper::upgrade::on(&mut request);
        let headers = request.headers_mut();
        self.address_to_site(headers, host, "upgrade");
        headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        // Compressed words can't be read here.
        headers.remove(header::SEC_WEBSOCKET_EXTENSIONS);
        let mut response = match self.send(request, None).await {
            Ok(response) if response.status() == StatusCode::SWITCHING_PROTOCOLS => response,
            refused => {
                let answer = refused.map_or("no answer".to_owned(), |it| {
                    format!("status {}", it.status().as_u16())
                });
                self.note(Blocked::NoSocket, format!("{path} ({answer})"));
                return own(
                    StatusCode::BAD_GATEWAY,
                    "ticketd: the site refused the socket",
                );
            }
        };
        self.note(Blocked::OnlyListens, site.to_owned());
        let site = hyper::upgrade::on(&mut response);
        self.spawn(async move {
            if let (Ok(page), Ok(site)) = tokio::join!(page, site) {
                listen(page, site).await;
            }
        });
        let headers = response.headers_mut();
        headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        response.map(Either::Left)
    }

    async fn read(self: &Arc<Self>, mut request: Request<Incoming>) -> Response<Body> {
        // Sites compare it in whole seconds, and call a file unchanged when an older copy was put back.
        request.headers_mut().remove(header::IF_MODIFIED_SINCE);
        let loads = |what: &str| {
            let loaded = request.headers().get("sec-fetch-dest");
            request.method() == Method::GET && loaded.is_some_and(|loaded| loaded == what)
        };
        let frame = loads("iframe");
        // Before the page is asked for, so it can't show something older than this version.
        let loading = if frame || loads("document") {
            self.record_version().await
        } else {
            None
        };
        let Ok(mut response) = self.send(request, None).await else {
            return own(StatusCode::BAD_GATEWAY, "ticketd: the site didn't answer");
        };
        // An agent changes a file and looks again. Chromium would show its own copy as long as that counts as
        // fresh, which it also guesses where the site says nothing.
        let says = |word: &str| {
            (response.headers().get_all(header::CACHE_CONTROL).iter())
                .filter_map(|value| value.to_str().ok())
                .any(|value| value.to_ascii_lowercase().contains(word))
        };
        if !says("no-store") && !says("immutable") {
            let ask_again = HeaderValue::from_static("no-cache");
            (response.headers_mut()).insert(header::CACHE_CONTROL, ask_again);
        }
        // Only an answer that replaces the page: after a 204 or a download the old one stays.
        let replaces = response.status().is_success()
            && response.status() != StatusCode::NO_CONTENT
            && !response
                .headers()
                .get(header::CONTENT_DISPOSITION)
                .is_some_and(|value| value.as_bytes().starts_with(b"attachment"));
        if replaces && let Some((path, version)) = loading {
            // A newer frame doesn't make the page around it newer. Saving then needs a fresh page.
            let version = if frame && self.known_version(&path) != version {
                None
            } else {
                version
            };
            self.keep_version(&path, version);
        }
        response.map(Either::Left)
    }

    /// The record's address and its version now, when this job has a record.
    async fn record_version(self: &Arc<Self>) -> Option<(String, Option<String>)> {
        let path = self.state().record.as_ref()?.path.clone();
        let version = async {
            let io = self.connect(None).await.ok()?;
            let record = contract::record_over(io, self.server.site().authority(), &path)
                .await
                .ok()?;
            let other =
                matches!(&self.state().writes, Writes::Record { id, .. } if *id != record.id);
            (!other).then_some(record.version)
        }
        .await;
        Some((path, version))
    }

    fn known_version(&self, path: &str) -> Option<String> {
        let state = self.state();
        let record = state.record.as_ref().filter(|record| record.path == path)?;
        record.version.clone()
    }

    fn keep_version(&self, path: &str, version: Option<String>) {
        if let Some(record) = self.state().record.as_mut()
            && record.path == path
        {
            record.version = version;
        }
    }

    /// Numbers a changing request and adds what limits it, or refuses it.
    fn admit(&self, headers: &mut HeaderMap) -> Result<Admitted, &'static str> {
        let state = self.state();
        let mut number = 0;
        self.report.send_modify(|report| {
            report.last += 1;
            number = report.last;
            // A change on its way stays: its first byte asks whether it may still leave.
            let over = |it: &Change| !matches!(it.outcome, Outcome::Waiting | Outcome::Sent);
            if report.changes.len() >= KEPT_CHANGES
                && let Some(oldest) = report.changes.iter().position(over)
            {
                report.changes.remove(oldest);
            }
            report.changes.push_back(Change {
                number,
                outcome: Outcome::Waiting,
            });
        });
        let allowed = if state.cut {
            Err("ticketd: this browser has ended")
        } else if state.lost {
            Err(
                "ticketd: an earlier save got no answer, nothing else is changed until that is clear",
            )
        } else {
            match &state.writes {
                Writes::Nothing => Err("ticketd: nothing may be changed now"),
                Writes::ReadOnly => {
                    headers.insert(RECORD, HeaderValue::from_static("none"));
                    Ok(None)
                }
                Writes::Anything => Ok(None),
                Writes::Record { id, path } => {
                    let version = state
                        .record
                        .as_ref()
                        .filter(|record| record.path == *path)
                        .and_then(|record| record.version.as_deref());
                    match (
                        HeaderValue::from_str(id),
                        version.map(HeaderValue::from_str),
                    ) {
                        (Ok(id), Some(Ok(version))) => {
                            headers.insert(RECORD, id);
                            headers.insert(RECORD_VERSION, version);
                            Ok(Some(path.clone()))
                        }
                        _ => Err("ticketd: load the page again before saving"),
                    }
                }
            }
        };
        match allowed {
            Ok(record) => Ok(Admitted {
                number,
                permit: state.permit,
                record,
            }),
            Err(why) => {
                self.outcome(number, Outcome::Refused);
                Err(why)
            }
        }
    }

    fn outcome(&self, number: u64, outcome: Outcome) {
        self.report.send_modify(|report| {
            if let Some(change) = report.changes.iter_mut().find(|it| it.number == number) {
                change.outcome = outcome;
            }
        });
    }

    fn outcome_of(&self, number: u64) -> Option<Outcome> {
        let report = self.report.borrow();
        let change = report.changes.iter().find(|it| it.number == number)?;
        Some(change.outcome)
    }

    async fn change(self: &Arc<Self>, mut request: Request<Incoming>) -> Response<Body> {
        let admitted = match self.admit(request.headers_mut()) {
            Ok(admitted) => admitted,
            Err(why) => {
                let change = format!("{} {}", request.method(), request.uri().path());
                self.note(Blocked::Change, change);
                return own(StatusCode::FORBIDDEN, why);
            }
        };
        // A task of its own: what happens to the save is noted even when the page stops waiting.
        let (answer, answered) = oneshot::channel();
        let shared = Arc::clone(self);
        self.spawn(async move {
            let response = shared.save(request, admitted).await;
            let _ = answer.send(response);
        });
        answered
            .await
            .unwrap_or_else(|_| own(StatusCode::BAD_GATEWAY, "ticketd: this browser has ended"))
    }

    async fn save(
        self: &Arc<Self>,
        request: Request<Incoming>,
        admitted: Admitted,
    ) -> Response<Body> {
        let number = admitted.number;
        let Ok(mut response) = self.send(request, Some((number, admitted.permit))).await else {
            match self.outcome_of(number) {
                Some(Outcome::Sent) => {
                    self.state().lost = true;
                    self.outcome(number, Outcome::Lost);
                }
                Some(Outcome::Waiting) => self.outcome(number, Outcome::NotSent),
                _ => {}
            }
            return own(StatusCode::BAD_GATEWAY, "ticketd: the site didn't answer");
        };
        let status = response.status();
        if let Some(path) = &admitted.record
            && (status.is_success() || status.is_redirection())
            && let Some(version) = response.headers().get(RECORD_VERSION)
            && let Ok(version) = version.to_str()
        {
            self.keep_version(path, Some(version.to_owned()));
        }
        self.outcome(number, Outcome::Answered(status.as_u16()));
        // Chromium repeats a request by itself after this status.
        if status == StatusCode::REQUEST_TIMEOUT {
            *response.status_mut() = StatusCode::BAD_GATEWAY;
        }
        response.map(Either::Left)
    }

    /// One request over its own connection, never repeated.
    async fn send(
        self: &Arc<Self>,
        request: Request<Incoming>,
        change: Option<(u64, u64)>,
    ) -> Result<Response<Incoming>, ()> {
        let io = self.connect(change).await.map_err(drop)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(io))
            .await
            .map_err(drop)?;
        self.spawn(async move {
            // Its errors reach the request or the body that is being read.
            let _ = connection.with_upgrades().await;
        });
        let mut response = sender.send_request(request).await.map_err(drop)?;
        let version = response.headers().get(RECORD_VERSION).cloned();
        strip(response.headers_mut());
        if let Some(version) = version {
            response.headers_mut().insert(RECORD_VERSION, version);
        }
        Ok(response)
    }

    /// A connection to the site, once it is clear that the same program still answers.
    async fn connect(self: &Arc<Self>, change: Option<(u64, u64)>) -> io::Result<ToSite> {
        if self.state().cut {
            return Err(io::Error::other("cut"));
        }
        let stream = self.server.connect().await;
        let still = self.still(change.is_some()).await;
        if still != Still::Same {
            self.report.send_modify(|report| report.server = still);
            return Err(io::Error::other("another program answers"));
        }
        Ok(ToSite {
            stream: stream?,
            shared: Arc::clone(self),
            change,
        })
    }

    async fn still(&self, ask_again: bool) -> Still {
        let mut checked = self.checked.lock().await;
        if !ask_again
            && let Some((at, still)) = *checked
            && at.elapsed() < CHECK_AGE
        {
            return still;
        }
        let at = Instant::now();
        let server = self.server.clone();
        let still = tokio::task::spawn_blocking(move || server.check())
            .await
            .unwrap_or(Still::Gone);
        *checked = Some((at, still));
        still
    }

    fn refuse(&self, kind: Blocked, what: String) -> Response<Body> {
        self.note(kind, what);
        own(StatusCode::FORBIDDEN, "ticketd: this address isn't allowed")
    }

    fn note(&self, kind: Blocked, what: String) {
        // Only a new entry wakes whoever watches: a page can ask a thousand times.
        self.report.send_if_modified(|report| {
            report.refused_count += 1;
            let of_this_kind = report.refused.iter().filter(|(it, _)| *it == kind);
            let new = !what.is_empty()
                && of_this_kind.clone().count() < KEPT_REFUSALS
                && of_this_kind.clone().all(|(_, known)| *known != what);
            if new {
                report.refused.push((kind, what));
            }
            new
        });
    }
}

/// Removes what belongs to one connection, and every `ticketd-` header of the page.
fn strip(headers: &mut HeaderMap) {
    let named: Vec<String> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .collect();
    let gone: Vec<HeaderName> = headers
        .keys()
        .filter(|name| {
            let name = name.as_str();
            name.starts_with("ticketd-")
                || named.iter().any(|it| it == name)
                || matches!(
                    name,
                    "connection"
                        | "keep-alive"
                        | "proxy-authenticate"
                        | "proxy-authorization"
                        | "proxy-connection"
                        | "te"
                        | "trailer"
                        | "transfer-encoding"
                        | "upgrade"
                )
        })
        .cloned()
        .collect();
    for name in gone {
        headers.remove(name);
    }
}

/// An answer that ticketd gives itself.
fn own(status: StatusCode, text: &'static str) -> Response<Body> {
    let mut response = Response::new(Either::Right(Full::from(text)));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}

/// The connection to the site. Every write asks first, under the lock that [`Proxy::cut`] takes.
struct ToSite {
    stream: TcpStream,
    shared: Arc<Shared>,
    /// Number and permit of the change that this connection carries.
    change: Option<(u64, u64)>,
}

impl AsyncWrite for ToSite {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let state = this.shared.state();
        if state.cut {
            return Poll::Ready(Err(io::Error::other("cut")));
        }
        if let Some((number, permit)) = this.change
            && this.shared.outcome_of(number) == Some(Outcome::Waiting)
        {
            if state.lost || state.permit != permit {
                this.shared.outcome(number, Outcome::Refused);
                return Poll::Ready(Err(io::Error::other("no longer allowed")));
            }
            // Noted before the first byte can leave.
            this.shared.outcome(number, Outcome::Sent);
        }
        Pin::new(&mut this.stream).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

impl AsyncRead for ToSite {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use std::sync::atomic::{AtomicU64, Ordering};

    use http_body_util::BodyExt;
    use hyper::client::conn::http1::SendRequest;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::{Notify, mpsc};
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;

    use super::*;
    use crate::site::Site;
    use crate::site::tests::OtherProgram;

    /// A site that keeps what reached it. `/api/1` is a record, `/drop` cuts the connection after
    /// reading the request, `/hold` answers when released, `/saved` names the next version.
    #[derive(Default)]
    struct Seen {
        requests: Mutex<Vec<(String, HeaderMap, Bytes)>>,
        version: AtomicU64,
        release: Notify,
        held: watch::Sender<usize>,
    }

    impl Seen {
        fn lines(&self) -> Vec<String> {
            let requests = self.requests.lock().unwrap();
            requests.iter().map(|it| it.0.clone()).collect()
        }

        /// Waits until this many requests are held.
        async fn held(&self, count: usize) {
            let mut held = self.held.subscribe();
            held.wait_for(|held| *held == count).await.unwrap();
        }

        /// The headers of the last request for `line`.
        fn headers(&self, line: &str) -> HeaderMap {
            let requests = self.requests.lock().unwrap();
            requests
                .iter()
                .rev()
                .find(|it| it.0 == line)
                .unwrap()
                .1
                .clone()
        }

        async fn answer(
            &self,
            request: Request<Incoming>,
        ) -> Result<Response<Full<Bytes>>, io::Error> {
            let (head, body) = request.into_parts();
            let body = body.collect().await.map_err(io::Error::other)?.to_bytes();
            let path = head.uri.to_string();
            let line = format!("{} {path}", head.method);
            self.requests
                .lock()
                .unwrap()
                .push((line, head.headers, body));
            let version = self.version.load(Ordering::SeqCst);
            let mut response = Response::builder();
            let mut text = String::from("ok");
            match path.as_str() {
                "/api/1" => {
                    response = response.header("content-type", "application/json");
                    text = format!(r#"{{"id":1,"version":{version},"saves":0}}"#);
                }
                "/drop" => return Err(io::Error::other("cut")),
                "/hold" => {
                    self.held.send_modify(|held| *held += 1);
                    self.release.notified().await;
                }
                "/saved" => response = response.header(RECORD_VERSION, version + 1),
                "/file" => response = response.header("content-disposition", "attachment"),
                path => {
                    if let Some(how) = path.strip_prefix("/kept/") {
                        response = response.header("cache-control", how);
                    }
                }
            }
            Ok(response.body(Full::from(text)).unwrap())
        }
    }

    struct Job {
        seen: Arc<Seen>,
        proxy: Proxy,
        origin: String,
    }

    async fn site() -> (Arc<Seen>, Server) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Seen::default());
        let requests = Arc::clone(&seen);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let seen = Arc::clone(&requests);
                tokio::spawn(async move {
                    let service = service_fn(|request| seen.answer(request));
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        (seen, find(port))
    }

    fn find(port: u16) -> Server {
        let site = Site::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        site.find_server().unwrap()
    }

    async fn job(writes: Writes) -> Job {
        let (seen, server) = site().await;
        let origin = format!("http://{}", server.site().authority());
        let proxy = Proxy::start(server).await.unwrap();
        proxy.allow(writes);
        Job {
            seen,
            proxy,
            origin,
        }
    }

    fn record() -> Writes {
        Writes::Record {
            id: "1".into(),
            path: "/api/1".into(),
        }
    }

    type Browser = SendRequest<Full<Bytes>>;

    /// One connection to the proxy, kept open between requests like the browser does.
    async fn browser(proxy: &Proxy) -> Browser {
        let stream = TcpStream::connect(proxy.address()).await.unwrap();
        let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(connection);
        sender
    }

    fn request(method: &str, address: &str, headers: &[(&str, &str)]) -> Request<Full<Bytes>> {
        let mut request = Request::builder().method(method).uri(address);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.body(Full::from("title")).unwrap()
    }

    impl Job {
        async fn ask(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> StatusCode {
            let address = format!("{}{path}", self.origin);
            let mut browser = browser(&self.proxy).await;
            let request = request(method, &address, headers);
            browser.send_request(request).await.unwrap().status()
        }

        async fn load(&self, path: &str) {
            let page = [("sec-fetch-dest", "document")];
            assert_eq!(self.ask("GET", path, &page).await, StatusCode::OK);
        }

        /// A request that runs while the test does something else.
        async fn start(&self, path: &str) -> tokio::task::JoinHandle<Option<StatusCode>> {
            let mut browser = browser(&self.proxy).await;
            let request = request("POST", &format!("{}{path}", self.origin), &[]);
            tokio::spawn(async move {
                let response = browser.send_request(request).await.ok()?;
                Some(response.status())
            })
        }

        fn outcomes(&self) -> Vec<Outcome> {
            let report = self.proxy.report();
            let report = report.borrow();
            report.changes.iter().map(|it| it.outcome).collect()
        }

        async fn until(&self, outcomes: &[Outcome]) {
            let mut report = self.proxy.report();
            report
                .wait_for(|report| report.changes.iter().map(|it| &it.outcome).eq(outcomes))
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn only_the_site_is_reached_and_the_rest_is_remembered() {
        let job = job(Writes::Anything).await;
        assert_eq!(job.ask("GET", "/", &[]).await, StatusCode::OK);
        let port = job.origin.rsplit_once(':').unwrap().1;
        let mut browser = browser(&job.proxy).await;
        for address in [
            "http://127.0.0.1:1/".to_owned(),
            "http://example.com/".to_owned(),
            format!("http://localhost:{port}/"),
            format!("https://127.0.0.1:{port}/"),
            format!("http://me@127.0.0.1:{port}/"),
            "/origin-form".to_owned(),
        ] {
            let response = browser.send_request(request("GET", &address, &[])).await;
            assert_eq!(
                response.unwrap().status(),
                StatusCode::FORBIDDEN,
                "{address}"
            );
        }
        let worker = [("service-worker", "script")];
        assert_eq!(
            job.ask("GET", "/sw.js", &worker).await,
            StatusCode::FORBIDDEN
        );
        for _ in 0..20 {
            let tunnel = request("CONNECT", "sealed.invalid:443", &[]);
            let mut browser = self::browser(&job.proxy).await;
            let response = browser.send_request(tunnel).await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
        }
        let report = job.proxy.report().borrow().clone();
        // Each address once. The one without a host is only counted.
        assert_eq!((report.refused.len(), report.refused_count), (6, 27));
        assert_eq!(
            report.refused[0],
            (Blocked::OtherAddress, "127.0.0.1:1".into())
        );
        assert_eq!(report.refused[4].0, Blocked::ServiceWorker);
        assert_eq!(
            report.refused[5],
            (Blocked::OtherAddress, "sealed.invalid:443".into())
        );
        for number in 0..40 {
            let address = format!("http://made-up-{number}.invalid/");
            let other = request("GET", &address, &[]);
            let mut browser = self::browser(&job.proxy).await;
            browser.send_request(other).await.unwrap();
        }
        let report = job.proxy.report().borrow().clone();
        // Twenty other addresses at most, and the other kinds beside them.
        assert_eq!((report.refused.len(), report.refused_count), (21, 67));
        assert_eq!(job.seen.lines(), ["GET /"]);

        // hyper stops reading at the limit, give or take one read.
        let large = "x".repeat(4 * HEAD_LIMIT);
        let request = request("GET", &format!("{}/", job.origin), &[("x-large", &large)]);
        let response = self::browser(&job.proxy).await.send_request(request).await;
        // The connection can also close before the refusal is read.
        if let Ok(response) = response {
            assert_eq!(
                response.status(),
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE
            );
        }
        assert_eq!(job.seen.lines(), ["GET /"]);
    }

    /// A tunnel to `address`, as Chromium opens one for a socket.
    async fn tunnel(proxy: &Proxy, address: &str) -> TcpStream {
        let mut stream = TcpStream::connect(proxy.address()).await.unwrap();
        let ask = format!("CONNECT {address} HTTP/1.1\r\nhost: {address}\r\n\r\n");
        stream.write_all(ask.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n\r\n") {
            answer.push(stream.read_u8().await.unwrap());
        }
        assert!(answer.starts_with(b"HTTP/1.1 200 "));
        stream
    }

    #[tokio::test]
    async fn a_socket_of_the_site_only_listens_and_ends_with_the_job() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = find(listener.local_addr().unwrap().port());
        let (told, mut heard) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                socket.send(Message::text("Saved by Mara")).await.unwrap();
                // As webpack's server does, which drops whoever doesn't answer.
                for number in ["1", "2"] {
                    socket.send(Message::Ping(number.into())).await.unwrap();
                    let answer = socket.next().await.unwrap().unwrap();
                    assert_eq!(answer, Message::Pong(number.into()));
                }
                // A whole module in one message.
                let module = "x".repeat(2 * PAGE_SAYS);
                socket.send(Message::text(module)).await.unwrap();
                while let Some(Ok(message)) = socket.next().await {
                    told.send(message).unwrap();
                }
                told.send(Message::text("(gone)")).unwrap();
            }
        });
        let proxy = Proxy::start(server).await.unwrap();
        // Also when everything may be changed: nobody could tell what a message changes.
        proxy.allow(Writes::Anything);
        let open = async || {
            let stream = tunnel(&proxy, &address).await;
            let request = format!("ws://{address}/live");
            let (mut page, _) = tokio_tungstenite::client_async(request, stream)
                .await
                .unwrap();
            for size in ["Saved by Mara".len(), 2 * PAGE_SAYS] {
                assert_eq!(page.next().await.unwrap().unwrap().len(), size);
            }
            page
        };

        let mut page = open().await;
        page.send(Message::text("save this")).await.unwrap();
        page.send(Message::binary(b"and this".to_vec()))
            .await
            .unwrap();
        let why = CloseFrame {
            code: 4001.into(),
            reason: "and this too".into(),
        };
        page.close(Some(why)).await.unwrap();
        // More than a page may say at once ends its socket.
        let mut flooding = open().await;
        let _ = flooding
            .send(Message::text("x".repeat(2 * PAGE_SAYS)))
            .await;
        for _ in 0..2 {
            assert_eq!(heard.recv().await, Some(Message::Close(None)));
            assert_eq!(heard.recv().await, Some(Message::text("(gone)")));
        }
        let report = proxy.report().borrow().clone();
        assert_eq!(report.refused, [(Blocked::OnlyListens, address.clone())]);

        let mut page = open().await;
        proxy.cut();
        let gone = tokio::time::timeout(Duration::from_millis(100), async {
            (heard.recv().await, page.next().await)
        });
        let (site, page) = gone.await.unwrap();
        assert_eq!(site, Some(Message::text("(gone)")));
        assert!(page.is_none_or(|message| message.is_err()));
    }

    #[tokio::test]
    async fn a_tunnel_carries_nothing_but_a_socket_that_the_site_wants() {
        let job = job(Writes::Anything).await;
        let address = job.origin.trim_start_matches("http://");
        for asked in [
            "GET /a HTTP/1.1\r\nhost: x\r\n\r\n",
            "POST /a HTTP/1.1\r\nhost: x\r\nupgrade: websocket\r\ncontent-length: 0\r\n\r\n",
            // The first bytes of something encrypted.
            "\u{16}\u{3}\u{1}\u{2}\u{0}\u{1}\u{0}",
        ] {
            let mut stream = tunnel(&job.proxy, address).await;
            stream.write_all(asked.as_bytes()).await.unwrap();
            let mut answer = [0; 12];
            stream.read_exact(&mut answer).await.unwrap();
            assert!(answer.starts_with(b"HTTP/1.1 40"), "{asked:?}");
        }
        assert_eq!(job.seen.lines(), [""; 0]);
        let report = job.proxy.report().borrow().clone();
        assert_eq!(report.refused, [(Blocked::Encrypted, address.to_owned())]);
        assert_eq!(report.refused_count, 3);

        let stream = tunnel(&job.proxy, address).await;
        let refused = tokio_tungstenite::client_async(format!("ws://{address}/live"), stream).await;
        assert!(refused.is_err());
        assert_eq!(job.seen.lines(), ["GET /live"]);
        let report = job.proxy.report().borrow().clone();
        assert_eq!(
            report.refused[1..],
            [(Blocked::NoSocket, "/live (status 200)".into())]
        );
    }

    #[tokio::test]
    async fn a_change_leaves_only_as_far_as_the_job_allows_it() {
        let job = job(Writes::Nothing).await;
        let own = [
            ("ticketd-record", "99"),
            ("ticketd-record-version", "99"),
            ("ticketd-anything", "1"),
            ("proxy-authorization", "x"),
            ("connection", "x-hop"),
            ("x-hop", "1"),
            ("x-kept", "1"),
            ("host", "example.com"),
        ];
        assert_eq!(job.ask("POST", "/a", &own).await, StatusCode::FORBIDDEN);
        for method in ["PUT", "PATCH", "DELETE"] {
            assert_eq!(job.ask(method, "/a", &[]).await, StatusCode::FORBIDDEN);
        }
        for method in ["GET", "HEAD", "OPTIONS"] {
            assert_eq!(job.ask(method, "/a", &own).await, StatusCode::OK);
        }
        assert_eq!(job.seen.lines(), ["GET /a", "HEAD /a", "OPTIONS /a"]);
        assert_eq!(job.outcomes(), [Outcome::Refused; 4]);
        let held_back = job.proxy.report().borrow().refused.clone();
        assert_eq!(held_back.len(), 4);
        assert_eq!(held_back[0], (Blocked::Change, "POST /a".into()));
        let read = job.seen.headers("GET /a");
        assert_eq!(read["host"], job.origin.trim_start_matches("http://"));
        assert_eq!(read["x-kept"], "1");
        assert!(read.keys().all(|name| {
            !name.as_str().starts_with("ticketd-")
                && !["proxy-authorization", "x-hop"].contains(&name.as_str())
        }));

        job.proxy.allow(Writes::ReadOnly);
        assert_eq!(job.ask("POST", "/a", &own).await, StatusCode::OK);
        let sent = job.seen.headers("POST /a");
        assert_eq!(sent["ticketd-record"], "none");
        assert!(!sent.contains_key("ticketd-record-version"));
        assert_eq!(job.seen.requests.lock().unwrap().last().unwrap().2, "title");

        job.proxy.allow(Writes::Anything);
        assert_eq!(job.ask("POST", "/a", &own).await, StatusCode::OK);
        assert!(!job.seen.headers("POST /a").contains_key("ticketd-record"));
        assert_eq!(job.outcomes()[4..], [Outcome::Answered(200); 2]);
    }

    #[tokio::test]
    async fn a_save_carries_the_version_of_the_loaded_page() {
        let job = job(record()).await;
        job.seen.version.store(7, Ordering::SeqCst);
        assert_eq!(job.ask("POST", "/a", &[]).await, StatusCode::FORBIDDEN);
        job.load("/page").await;
        job.seen.version.store(8, Ordering::SeqCst);

        // Neither a request of the page nor a download replaces what the page shows.
        job.ask("GET", "/data", &[("sec-fetch-dest", "empty")])
            .await;
        job.load("/file").await;
        job.proxy.allow(Writes::Nothing);
        job.proxy.allow(record());
        let forged = [("ticketd-record", "2"), ("ticketd-record-version", "8")];
        assert_eq!(job.ask("POST", "/a", &forged).await, StatusCode::OK);
        let sent = job.seen.headers("POST /a");
        assert_eq!(sent["ticketd-record"], "1");
        assert_eq!(sent["ticketd-record-version"], "7");

        // Only the answer to this job's own save moves it, so one save can be several requests.
        job.ask("GET", "/saved", &[]).await;
        job.ask("POST", "/saved", &[]).await;
        job.ask("POST", "/a", &[]).await;
        assert_eq!(job.seen.headers("POST /a")["ticketd-record-version"], "9");

        // A form that posts is a page load too, but it holds the values of the old page.
        job.seen.version.store(20, Ordering::SeqCst);
        job.ask("POST", "/a", &[("sec-fetch-dest", "document")])
            .await;
        assert_eq!(job.seen.headers("POST /a")["ticketd-record-version"], "9");

        // A frame with newer values doesn't make the page around it newer.
        let frame = [("sec-fetch-dest", "iframe")];
        job.ask("GET", "/frame", &frame).await;
        assert_eq!(job.ask("POST", "/a", &[]).await, StatusCode::FORBIDDEN);
        job.load("/page").await;
        job.ask("GET", "/frame", &frame).await;
        assert_eq!(job.ask("POST", "/a", &[]).await, StatusCode::OK);
        assert_eq!(job.seen.headers("POST /a")["ticketd-record-version"], "20");
    }

    #[tokio::test]
    async fn chromium_asks_again_for_what_may_have_changed() {
        let job = job(Writes::Nothing).await;
        let mut browser = browser(&job.proxy).await;
        for (path, passed_on) in [
            ("/", "no-cache"),
            ("/kept/max-age=3600", "no-cache"),
            ("/kept/No-Store", "No-Store"),
            ("/kept/max-age=9,immutable", "max-age=9,immutable"),
        ] {
            let copy = [
                ("if-none-match", "\"1\""),
                ("if-modified-since", "Tue, 01 Dec 2026 10:00:00 GMT"),
            ];
            let request = request("GET", &format!("{}{path}", job.origin), &copy);
            let response = browser.send_request(request).await.unwrap();
            assert_eq!(response.headers()["cache-control"], passed_on, "{path}");
            response.into_body().collect().await.unwrap();
            let asked = job.seen.headers(&format!("GET {path}"));
            assert!(asked.contains_key("if-none-match"));
            assert!(!asked.contains_key("if-modified-since"));
        }
    }

    #[tokio::test]
    async fn a_lost_answer_is_not_repeated_and_stops_further_changes() {
        let job = job(Writes::Anything).await;
        let mut kept = browser(&job.proxy).await;
        let page = request("GET", &format!("{}/", job.origin), &[]);
        let response = kept.send_request(page).await.unwrap();
        response.into_body().collect().await.unwrap();

        let save = request("POST", &format!("{}/drop", job.origin), &[]);
        let response = kept.send_request(save).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(response.headers()["connection"], "close");
        assert_eq!(job.seen.lines(), ["GET /", "POST /drop"]);

        assert_eq!(job.ask("POST", "/a", &[]).await, StatusCode::FORBIDDEN);
        assert_eq!(job.outcomes(), [Outcome::Lost, Outcome::Refused]);
        job.proxy.settle();
        assert_eq!(job.ask("POST", "/a", &[]).await, StatusCode::OK);
    }

    #[tokio::test]
    async fn the_job_sees_how_far_each_change_got() {
        let job = job(Writes::Anything).await;
        let both = [job.start("/hold").await, job.start("/hold").await];
        job.seen.held(2).await;
        assert_eq!(job.outcomes(), [Outcome::Sent; 2]);
        job.seen.release.notify_waiters();
        for one in both {
            assert_eq!(one.await.unwrap(), Some(StatusCode::OK));
        }
        assert_eq!(job.outcomes(), [Outcome::Answered(200); 2]);
        assert_eq!(job.proxy.report().borrow().last, 2);
    }

    #[tokio::test]
    async fn nothing_leaves_when_the_permission_ends_first() {
        let job = job(Writes::Anything).await;
        // Holds the requests between connecting and their first byte.
        let checking = job.proxy.shared.checked.lock().await;
        let paused = job.start("/a").await;
        job.until(&[Outcome::Waiting]).await;
        job.proxy.allow(Writes::Nothing);
        drop(checking);
        paused.await.unwrap();
        assert_eq!(job.outcomes(), [Outcome::Refused]);

        job.proxy.allow(Writes::Anything);
        let checking = job.proxy.shared.checked.lock().await;
        let _stopped = job.start("/a").await;
        job.until(&[Outcome::Refused, Outcome::Waiting]).await;
        job.proxy.cut();
        assert_eq!(job.outcomes(), [Outcome::Refused, Outcome::NotSent]);
        drop(checking);
        assert_eq!(job.seen.lines(), [""; 0]);
    }

    #[tokio::test]
    async fn a_change_that_waits_stays_known_however_many_come_after_it() {
        let job = job(Writes::Anything).await;
        let checking = job.proxy.shared.checked.lock().await;
        let waiting = job.start("/a").await;
        job.until(&[Outcome::Waiting]).await;
        job.proxy.allow(Writes::Nothing);
        for _ in 0..KEPT_CHANGES {
            job.ask("POST", "/b", &[]).await;
        }
        drop(checking);
        waiting.await.unwrap();
        assert_eq!(job.seen.lines(), [""; 0]);
    }

    #[tokio::test]
    async fn after_cut_nothing_reaches_the_site() {
        let job = job(Writes::Anything).await;
        let sent = job.start("/hold").await;
        job.seen.held(1).await;
        let mut open = browser(&job.proxy).await;
        job.proxy.cut();
        // It left before the cut, and nobody knows more than that.
        assert_eq!(job.outcomes(), [Outcome::Sent]);
        assert_eq!(sent.await.unwrap(), None);

        // A page that saves half a second after the click.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let save = request("POST", &format!("{}/late", job.origin), &[]);
        assert!(open.send_request(save).await.is_err());
        assert!(TcpStream::connect(job.proxy.address()).await.is_err());
        assert_eq!(job.seen.lines(), ["POST /hold"]);
    }

    #[tokio::test]
    async fn another_program_on_the_port_gets_not_one_byte() {
        let first = OtherProgram::listen(0);
        let port = first.port;
        let server = find(port);
        let origin = format!("http://127.0.0.1:{port}");
        let job = Job {
            seen: Arc::default(),
            proxy: Proxy::start(server).await.unwrap(),
            origin,
        };
        job.proxy.allow(Writes::Anything);
        drop(first);
        assert_eq!(job.ask("POST", "/a", &[]).await, StatusCode::BAD_GATEWAY);
        assert_eq!(job.outcomes(), [Outcome::NotSent]);
        assert_eq!(job.proxy.report().borrow().server, Still::Gone);

        let second = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let received = tokio::spawn(async move {
            let mut bytes = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = second.accept().await.unwrap();
                stream.read_to_end(&mut bytes).await.unwrap();
            }
            bytes
        });
        assert_eq!(job.ask("POST", "/a", &[]).await, StatusCode::BAD_GATEWAY);
        assert_eq!(job.ask("GET", "/a", &[]).await, StatusCode::BAD_GATEWAY);
        assert_eq!(received.await.unwrap(), b"");
        assert_eq!(job.proxy.report().borrow().server, Still::Replaced);
    }
}
