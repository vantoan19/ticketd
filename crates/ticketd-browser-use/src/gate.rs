//! The only way from the driver to the browser: a WebSocket on this computer that takes one
//! connection, ever, and passes commands on only while ticketd holds it open.

use std::{
    collections::HashSet,
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http_body_util::Empty;
use hyper::{
    Method, Request, Response, StatusCode, body::Incoming, header, server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::{mpsc, watch},
    task::{AbortHandle, JoinSet},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, handshake::server::create_response, protocol::Role},
};

use crate::line::{Line, LineError};

/// Chromium's own words for a session that it no longer has.
const NO_SESSION: &str = "Session with given id not found.";

/// Held answers beyond this are lost. A driver has a handful of commands under way.
const HELD: usize = 256;

/// What agent-browser asks for while it opens, reads, waits, clicks, fills, selects, presses and
/// scrolls. Everything else is refused: closing the browser, new contexts, downloads, cookies,
/// interception, and `Target.sendMessageToTarget`, which would carry any of them past this list.
const ALLOWED: &[&str] = &[
    "Accessibility.enable",
    "Accessibility.getFullAXTree",
    "Browser.getVersion",
    "DOM.describeNode",
    "DOM.enable",
    "DOM.getContentQuads",
    "DOM.getNodeForLocation",
    "DOM.resolveNode",
    "Input.dispatchKeyEvent",
    "Input.dispatchMouseEvent",
    "Input.insertText",
    "Network.enable",
    "Page.createIsolatedWorld",
    "Page.enable",
    "Page.getFrameTree",
    "Page.getLayoutMetrics",
    "Page.navigate",
    "Runtime.callFunctionOn",
    "Runtime.enable",
    "Runtime.evaluate",
    "Runtime.releaseObject",
    "Runtime.releaseObjectGroup",
    "Runtime.runIfWaitingForDebugger",
    "Target.attachToTarget",
    "Target.getTargets",
    "Target.setAutoAttach",
    "Target.setDiscoverTargets",
];

pub struct Gate {
    shared: Arc<Shared>,
    address: SocketAddr,
    path: String,
    listener: u64,
    server: AbortHandle,
}

struct Shared {
    line: Line,
    /// ticketd attaches a browser session of its own for the driver, so that nothing the driver
    /// does mixes with what ticketd does.
    root: String,
    state: Mutex<State>,
    /// The driver's connection ended although ticketd had not closed the gate.
    lost: watch::Sender<bool>,
}

type Hears = Box<dyn Fn(&Value) + Send>;

#[derive(Default)]
struct State {
    open: bool,
    /// ticketd closed the gate to take the driver's access away, so its end is nothing to tell.
    closed: bool,
    /// The latest page load that was passed on and not yet answered: its number and its session.
    navigating: Option<(u64, String)>,
    /// How many page loads were passed on.
    navigations: u64,
    /// The latest page load since the gate opened brought its page.
    arrived: bool,
    /// Only an empty page is there: in a fresh browser, and on the way to an address with a part after #.
    empty: bool,
    /// See [`Gate::on_load`].
    hears: Option<Hears>,
    /// The sessions that belong to the driver.
    sessions: HashSet<String>,
    /// Answers that came while the gate was closed.
    held: Vec<Value>,
    driver: Option<mpsc::UnboundedSender<Value>>,
    taken: bool,
}

/// The gate is open for as long as this lives.
pub struct Open(Arc<Shared>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.state().open = false;
    }
}

impl Gate {
    pub async fn new(line: &Line) -> Result<Self, GateError> {
        let attached = line
            .call(None, "Target.attachToBrowserTarget", json!({}))
            .await
            .map_err(GateError::Line)?;
        let root = attached["sessionId"]
            .as_str()
            .ok_or(GateError::Line(LineError::Gone))?
            .to_owned();
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(GateError::Io)?;
        let address = tcp.local_addr().map_err(GateError::Io)?;
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|error| GateError::Io(io::Error::other(error)))?;
        let path: String = std::iter::once("/".to_owned())
            .chain(secret.iter().map(|byte| format!("{byte:02x}")))
            .collect();

        let shared = Arc::new(Shared {
            line: line.clone(),
            state: Mutex::new(State {
                sessions: HashSet::from([root.clone()]),
                ..State::default()
            }),
            root,
            lost: watch::Sender::new(false),
        });
        let events = shared.clone();
        let listener = line.listen(move |event| events.event(event));
        let server = tokio::spawn(serve(tcp, shared.clone(), path.clone())).abort_handle();
        Ok(Self {
            shared,
            address,
            path,
            listener,
            server,
        })
    }

    /// The driver's address. It contains the secret, so it goes nowhere but to the driver.
    pub fn url(&self) -> String {
        format!("ws://{}{}", self.address, self.path)
    }

    pub fn open(&self) -> Open {
        let mut state = self.shared.state();
        state.open = true;
        state.arrived = false;
        for answer in std::mem::take(&mut state.held) {
            state.deliver(answer);
        }
        Open(self.shared.clone())
    }

    /// Finishes when the driver's background program is gone and ticketd didn't end it.
    pub(crate) async fn lost(&self) {
        let _ = self.shared.lost.subscribe().wait_for(|lost| *lost).await;
    }

    pub(crate) fn is_lost(&self) -> bool {
        *self.shared.lost.borrow()
    }

    /// Whether a page load is still on its way.
    pub(crate) fn navigating(&self) -> bool {
        self.shared.state().navigating.is_some()
    }

    /// What became of the latest page load since the gate opened, whether or not the driver heard it.
    pub(crate) fn arrived(&self) -> bool {
        self.shared.state().arrived
    }

    /// The browser shows no page yet.
    pub(crate) fn starts_empty(&self) {
        self.shared.state().empty = true;
    }

    /// `hears` gets Chromium's answer to the driver's latest page load. It comes before anything of that page.
    pub(crate) fn on_load(&self, hears: impl Fn(&Value) + Send + 'static) {
        self.shared.state().hears = Some(Box::new(hears));
    }

    /// Never waits: Stop calls this. Once it returns, no further command reaches the browser.
    pub fn close(&self) {
        let mut state = self.shared.state();
        state.open = false;
        state.closed = true;
        // A page that is still on its way would land under whoever holds it next. One that has begun to
        // show is answered already, and loads on. So does one that only an empty page waits for.
        if let Some((_, session)) = state.navigating.take().filter(|_| !state.empty) {
            let line = &self.shared.line;
            let _ = line.send(Some(&session), "Page.stopLoading", json!({}), |_| {});
        }
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.close();
        // Ends the connections with it.
        self.server.abort();
        self.shared.line.forget(self.listener);
        let session = json!({"sessionId": self.shared.root});
        let _ = self
            .shared
            .line
            .send(None, "Target.detachFromTarget", session, |_| {});
    }
}

#[derive(Debug)]
pub enum GateError {
    Io(io::Error),
    Line(LineError),
}

impl std::fmt::Display for GateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the way to the browser could not be set up")
    }
}

impl std::error::Error for GateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Line(error) => Some(error),
        }
    }
}

impl State {
    fn deliver(&self, message: Value) {
        if let Some(driver) = &self.driver {
            let _ = driver.send(message);
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn event(&self, event: &Value) {
        let Some(session) = event["sessionId"].as_str() else {
            return;
        };
        let mut state = self.state();
        if !state.sessions.contains(session) {
            return;
        }
        // Kept up to date while closed too.
        if let Some(child) = event["params"]["sessionId"].as_str() {
            match event["method"].as_str() {
                Some("Target.attachedToTarget") => {
                    state.sessions.insert(child.to_owned());
                }
                Some("Target.detachedFromTarget") => {
                    state.sessions.remove(child);
                }
                _ => {}
            }
        }
        if state.open && !unread(event["method"].as_str().unwrap_or_default()) {
            let mut event = event.clone();
            if session == self.root
                && let Some(object) = event.as_object_mut()
            {
                object.remove("sessionId");
            }
            state.deliver(event);
        }
    }

    /// Passes one command of the driver on, or answers it with why not.
    async fn command(self: &Arc<Self>, command: Value) {
        let id = command["id"].clone();
        let session = command["sessionId"].as_str().map(str::to_owned);
        let method = command["method"].as_str().unwrap_or_default();
        let mut params = command.get("params").cloned().unwrap_or_else(|| json!({}));

        let allowed = match self.allowed(method, &params, session.as_deref()) {
            Ok(()) => self.last_look(method, &params, session.as_deref()).await,
            refused => refused,
        };

        // The driver lets a new worker or frame run only when it hears of it, and between two steps it
        // hears nothing: the page would wait for good.
        if method == "Target.setAutoAttach" {
            params["waitForDebuggerOnStart"] = false.into();
        }
        let target = session.clone().unwrap_or_else(|| self.root.clone());

        let mut state = self.state();
        // Checked and sent under one lock: a Stop during the last look still counts.
        let passed = allowed.and_then(|()| {
            if !state.open {
                return Err("the gate is closed");
            }
            let shared = Arc::downgrade(self);
            let (id, session) = (id.clone(), session.clone());
            let navigation = (method == "Page.navigate").then(|| state.navigations + 1);
            let empty = params["url"] == "about:blank";
            self.line
                .send(Some(&target), method, params, move |answer| {
                    let Some(shared) = shared.upgrade() else {
                        return;
                    };
                    let mut answer = answer.unwrap_or_else(|| refusal("the browser is gone"));
                    answer["id"] = id;
                    if let Some(object) = answer.as_object_mut() {
                        object.remove("sessionId");
                    }
                    if let Some(session) = session {
                        answer["sessionId"] = session.into();
                    }
                    let mut state = shared.state();
                    // Chromium answers a load that the next one replaced, and that one is still on its way.
                    if navigation.is_some()
                        && state.navigating.as_ref().map(|it| it.0) == navigation
                    {
                        state.navigating = None;
                        let arrived =
                            answer["error"].is_null() && answer["result"]["errorText"].is_null();
                        state.arrived = arrived && !empty;
                        state.empty = arrived && empty;
                        if let Some(hears) = &state.hears {
                            hears(&answer);
                        }
                    }
                    if state.open {
                        state.deliver(answer);
                    } else if state.held.len() < HELD {
                        state.held.push(answer);
                    }
                })
                .map_err(|_| "the browser is gone")
        });
        if passed.is_ok() && method == "Page.navigate" {
            state.navigations += 1;
            state.navigating = Some((state.navigations, target));
        }
        if let Err(why) = passed {
            tracing::debug!(method, why, "the gate refused a command");
            let mut answer = refusal(why);
            answer["id"] = id;
            if let Some(session) = session {
                answer["sessionId"] = session.into();
            }
            state.deliver(answer);
        }
    }

    fn allowed(
        &self,
        method: &str,
        params: &Value,
        session: Option<&str>,
    ) -> Result<(), &'static str> {
        let state = self.state();
        if !state.open {
            return Err("the gate is closed");
        }
        if session.is_some_and(|session| !state.sessions.contains(session)) {
            // A frame or worker that just ended, mostly: the driver hears of it later than the gate.
            // Any other words than Chromium's make it print a warning, and that costs it the answer to
            // the command it is running (its error output is a pipe that nobody reads).
            return Err(NO_SESSION);
        }
        if !ALLOWED.contains(&method) {
            return Err("this command is not allowed");
        }
        // An address can name a file of this computer.
        if method == "Page.navigate" {
            let url = params["url"].as_str().unwrap_or_default();
            let web = url == "about:blank"
                || url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
            if !web {
                return Err("only web pages can be opened");
            }
        }
        Ok(())
    }

    /// The last look at a command before it is passed on. A check of what a press or a key is
    /// about to hit (`Input.dispatchMouseEvent` with `mousePressed`, `Input.dispatchKeyEvent`,
    /// `Input.insertText`) belongs here: it may ask the browser over `self.line` first.
    async fn last_look(
        &self,
        _method: &str,
        _params: &Value,
        _session: Option<&str>,
    ) -> Result<(), &'static str> {
        Ok(())
    }
}

/// Events that no command of ticketd reads. A busy page sends thousands of them, more than the
/// driver's buffer holds. It then prints a warning, which costs it the answer to the command it is
/// running (its error output is a pipe that nobody reads). Its `wait --load networkidle` would see no
/// request at all: ticketd never sends it.
///
/// Dialogs are ticketd's to answer. The gate is shut between two steps, so the driver would miss that one
/// is gone, and refuse every later step because of it.
fn unread(method: &str) -> bool {
    method.starts_with("Network.")
        || matches!(
            method,
            "Runtime.consoleAPICalled"
                | "Runtime.exceptionThrown"
                | "Page.javascriptDialogOpening"
                | "Page.javascriptDialogClosed"
        )
}

fn refusal(why: &str) -> Value {
    if why == NO_SESSION {
        return json!({"error": {"code": -32001, "message": why}});
    }
    json!({"error": {"code": -32000, "message": format!("ticketd refused: {why}")}})
}

async fn serve(tcp: TcpListener, shared: Arc<Shared>, path: String) {
    let mut connections = JoinSet::new();
    loop {
        let stream = tokio::select! {
            accepted = tcp.accept() => match accepted {
                Ok((stream, _)) => stream,
                Err(error) => {
                    tracing::warn!(%error, "the gate stopped taking connections");
                    break;
                }
            },
            Some(_) = connections.join_next() => continue,
        };
        let shared = shared.clone();
        let path = path.clone();
        connections.spawn(async move {
            let driver = Mutex::new(None);
            let service = service_fn(|request| {
                let answer = admit(&shared, &path, request, &driver);
                async move { Ok::<_, std::convert::Infallible>(answer) }
            });
            let served = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades()
                .await;
            // Only an admitted connection has something to do after its one request.
            if served.is_ok()
                && let Some(upgrade) = driver.into_inner().unwrap_or_else(PoisonError::into_inner)
                && let Ok(upgraded) = upgrade.await
            {
                let socket =
                    WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, None)
                        .await;
                talk(&shared, socket).await;
            }
        });
    }
}

/// The right path, no web page behind it, and nobody before.
fn admit(
    shared: &Shared,
    path: &str,
    mut request: Request<Incoming>,
    driver: &Mutex<Option<hyper::upgrade::OnUpgrade>>,
) -> Response<Empty<Bytes>> {
    let mut refused = Response::new(Empty::new());
    *refused.status_mut() = StatusCode::FORBIDDEN;
    if request.method() != Method::GET
        || request.uri() != path
        || request.headers().contains_key(header::ORIGIN)
    {
        return refused;
    }
    let mut handshake = Request::new(());
    *handshake.version_mut() = request.version();
    *handshake.headers_mut() = request.headers().clone();
    let Ok(response) = create_response(&handshake) else {
        return refused;
    };
    if std::mem::replace(&mut shared.state().taken, true) {
        return refused;
    }
    *driver.lock().unwrap_or_else(PoisonError::into_inner) = Some(hyper::upgrade::on(&mut request));
    response.map(|()| Empty::new())
}

async fn talk<S>(shared: &Arc<Shared>, socket: WebSocketStream<S>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut to_driver, mut from_driver) = socket.split();
    let (driver, mut messages) = mpsc::unbounded_channel::<Value>();
    shared.state().driver = Some(driver);
    let write = async {
        while let Some(message) = messages.recv().await {
            if to_driver
                .send(Message::text(message.to_string()))
                .await
                .is_err()
            {
                break;
            }
        }
    };
    let read = async {
        while let Some(Ok(message)) = from_driver.next().await {
            if let Message::Text(text) = message {
                let Ok(command) = serde_json::from_str(&text) else {
                    break;
                };
                shared.command(command).await;
            }
        }
    };
    // Whichever ends first ends the connection. A lost browser does too.
    tokio::select! {
        () = write => {}
        () = read => {}
        () = shared.line.gone() => {}
    }
    let mut state = shared.state();
    state.driver = None;
    if !state.closed {
        shared.lost.send_replace(true);
    }
}
