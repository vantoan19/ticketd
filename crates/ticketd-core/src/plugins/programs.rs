//! Authorized MCP subprocesses shared by connector and ticket-source callers.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use rmcp::{
    model::{CallToolResponse, CallToolResult, JsonObject, Tool},
    service::{Peer, RoleClient, ServiceError},
};
use tokio::{
    runtime::{Builder, Runtime},
    sync::{Mutex as AsyncMutex, Notify, watch},
};

use super::{
    PluginRegistry,
    program_launch::{self, Launch},
    program_wire::{self, Handshake, Line, Wire},
    store::Store,
};
use crate::keys::Redactions;

const START_LIMIT: Duration = Duration::from_secs(60);
const APPROVAL_POLL: Duration = Duration::from_millis(500);
const IDLE_LIMIT: Duration = Duration::from_secs(5 * 60);
const CRASH_LIMIT: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(3 * 60);
const HIDDEN: &str = "The program included a key in its answer, so ticketd withheld the answer.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    Tools,
    Tickets,
}

#[derive(Clone, Copy)]
pub struct Given<'a> {
    pub settings: &'a BTreeMap<String, String>,
    pub secrets: &'a BTreeMap<String, String>,
}

impl Default for Given<'_> {
    fn default() -> Self {
        static EMPTY: BTreeMap<String, String> = BTreeMap::new();
        Self {
            settings: &EMPTY,
            secrets: &EMPTY,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("This program revision is no longer approved. Choose the plugin folder again.")]
    NotApproved,
    #[error("The plugin has no program with this server name.")]
    MissingServer,
    #[error("The program has stopped five times in three minutes. Choose Try again to restart it.")]
    Crashed,
    #[error("The program did not finish starting before the deadline.")]
    Timeout,
    #[error("The program could not start: {0}")]
    NotStarted(String),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Fault {
    #[error("{0}")]
    NotSent(String),
    #[error("The program did not return an answer. The result could not be confirmed.")]
    NoAnswer,
    #[error("{said}")]
    Error {
        code: i32,
        said: String,
        wait: Option<Duration>,
    },
}

#[derive(Debug)]
pub enum Answer {
    Result(CallToolResult),
    Withheld {
        succeeded: bool,
        reason: &'static str,
    },
}

#[derive(Clone)]
pub struct Program(Arc<Session>);

struct Session {
    peer: Peer<RoleClient>,
    wire: Arc<Wire>,
    redactions: Redactions,
    active: AtomicUsize,
    used: Mutex<Instant>,
    stop: Notify,
    done: watch::Receiver<bool>,
}

impl Program {
    pub fn tools(&self) -> Vec<Tool> {
        self.0.wire.tools()
    }

    pub async fn call(
        &self,
        name: impl Into<String>,
        input: JsonObject,
        timeout: Duration,
    ) -> Result<Answer, Fault> {
        self.call_checked(name, input, Instant::now() + timeout, |_| Ok(()))
            .await
    }

    /// Send one call. Run the caller's permission check with the live tool shape
    /// immediately before transport dispatch, and do not repeat the request.
    pub async fn call_checked(
        &self,
        name: impl Into<String>,
        input: JsonObject,
        deadline: Instant,
        check: impl FnOnce(&Tool) -> Result<(), String> + Send + 'static,
    ) -> Result<Answer, Fault> {
        let _activity = Activity::begin(&self.0);
        if !self.0.wire.alive() || Instant::now() >= deadline {
            return Err(Fault::NotSent(
                "The program stopped or the deadline passed before sending.".into(),
            ));
        }
        if self
            .0
            .redactions
            .contains_secret(&serde_json::Value::Object(input.clone()))
        {
            return Err(Fault::NotSent(
                "Keys can only be sent through the plugin's sign-in fields.".into(),
            ));
        }
        let name = name.into();
        let pending = self.0.wire.admit(&name, deadline, Box::new(check))?;
        let result = tokio::time::timeout_at(
            deadline.into(),
            self.0.peer.call_tool_once(pending.params(name, input)),
        )
        .await;
        match result {
            Ok(Ok(CallToolResponse::Complete(result))) => Ok(self.project(result)),
            Ok(Err(ServiceError::McpError(error))) => {
                let said = if serde_json::to_value(&error)
                    .is_ok_and(|value| self.0.redactions.contains_secret(&value))
                {
                    HIDDEN.to_owned()
                } else {
                    self.0.redactions.text(&error.message)
                };
                let wait = error
                    .data
                    .as_ref()
                    .and_then(|data| data.get("retryAfter"))
                    .and_then(serde_json::Value::as_u64)
                    .map(Duration::from_secs);
                Err(Fault::Error {
                    code: error.code.0,
                    said,
                    wait,
                })
            }
            _ if !pending.sent.load(Ordering::Acquire) => Err(Fault::NotSent(
                "The program or call permission changed before sending.".into(),
            )),
            _ => Err(Fault::NoAnswer),
        }
    }

    pub fn call_wait(
        &self,
        name: impl Into<String>,
        input: JsonObject,
        timeout: Duration,
    ) -> Result<Answer, Fault> {
        self.call_checked_wait(name, input, Instant::now() + timeout, |_| Ok(()))
    }

    pub fn call_checked_wait(
        &self,
        name: impl Into<String>,
        input: JsonObject,
        deadline: Instant,
        check: impl FnOnce(&Tool) -> Result<(), String> + Send + 'static,
    ) -> Result<Answer, Fault> {
        let program = self.clone();
        let name = name.into();
        wait(async move { program.call_checked(name, input, deadline, check).await })
            .map_err(|_| Fault::NotSent("The program runtime is unavailable.".into()))?
    }

    fn project(&self, result: CallToolResult) -> Answer {
        match serde_json::to_value(&result) {
            Ok(value) if !self.0.redactions.contains_secret(&value) => Answer::Result(result),
            _ => Answer::Withheld {
                succeeded: result.is_error != Some(true),
                reason: HIDDEN,
            },
        }
    }
}

struct Activity<'a>(&'a Session);

impl<'a> Activity<'a> {
    fn begin(session: &'a Session) -> Self {
        session.active.fetch_add(1, Ordering::AcqRel);
        Self(session)
    }
}

impl Drop for Activity<'_> {
    fn drop(&mut self) {
        *self
            .0
            .used
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Instant::now();
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct Key {
    store: Store,
    plugin: String,
    server: String,
    purpose: Purpose,
}

#[derive(Default)]
struct Slot {
    crashes: VecDeque<Instant>,
    running: Option<Running>,
}

struct Running {
    binding: Binding,
    program: Program,
}

#[derive(PartialEq, Eq)]
struct Binding {
    revision: String,
    values: BTreeMap<String, String>,
}

type Slots = Mutex<HashMap<Key, Arc<AsyncMutex<Slot>>>>;
static PROGRAMS: OnceLock<Slots> = OnceLock::new();

fn slots() -> &'static Slots {
    PROGRAMS.get_or_init(Mutex::default)
}

impl Key {
    fn slot(&self) -> Arc<AsyncMutex<Slot>> {
        Arc::clone(
            slots()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .entry(self.clone())
                .or_default(),
        )
    }
}

fn runtime() -> io::Result<&'static Runtime> {
    static RUNTIME: OnceLock<io::Result<Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("ticketd-plugin")
                .enable_all()
                .build()
        })
        .as_ref()
        .map_err(|error| io::Error::new(error.kind(), error.to_string()))
}

fn wait<T: Send + 'static>(future: impl Future<Output = T> + Send + 'static) -> io::Result<T> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    runtime()?.spawn(async move {
        let _ = sender.send(future.await);
    });
    receiver.recv().map_err(io::Error::other)
}

impl PluginRegistry {
    pub async fn program(
        &self,
        name: &str,
        server: &str,
        revision: &str,
        purpose: Purpose,
        given: Given<'_>,
    ) -> Result<Program, StartError> {
        self.program_until(
            name,
            server,
            revision,
            purpose,
            given,
            Instant::now() + START_LIMIT,
        )
        .await
    }

    pub async fn program_until(
        &self,
        name: &str,
        server: &str,
        revision: &str,
        purpose: Purpose,
        given: Given<'_>,
        deadline: Instant,
    ) -> Result<Program, StartError> {
        let runtime = runtime().map_err(start_error)?;
        let registry = self.clone();
        let key = registry.program_key(name, server, purpose);
        let revision = revision.to_owned();
        let settings = given.settings.clone();
        let secrets = given.secrets.clone();
        let deadline = deadline.min(Instant::now() + START_LIMIT);
        let task = runtime.spawn(async move {
            start_cached(
                registry,
                key,
                revision,
                Given {
                    settings: &settings,
                    secrets: &secrets,
                },
                deadline,
            )
            .await
        });
        // A dropped caller must cancel startup too, rather than leave a
        // candidate alive until the idle timer.
        let _abort = AbortOnDrop(task.abort_handle());
        task.await
            .map_err(|_| StartError::NotStarted("The program runtime stopped.".into()))?
    }

    pub fn program_wait(
        &self,
        name: &str,
        server: &str,
        revision: &str,
        purpose: Purpose,
        given: Given<'_>,
    ) -> Result<Program, StartError> {
        self.program_wait_until(
            name,
            server,
            revision,
            purpose,
            given,
            Instant::now() + START_LIMIT,
        )
    }

    pub fn program_wait_until(
        &self,
        name: &str,
        server: &str,
        revision: &str,
        purpose: Purpose,
        given: Given<'_>,
        deadline: Instant,
    ) -> Result<Program, StartError> {
        let registry = self.clone();
        let key = self.program_key(name, server, purpose);
        let revision = revision.to_owned();
        let settings = given.settings.clone();
        let secrets = given.secrets.clone();
        let deadline = deadline.min(Instant::now() + START_LIMIT);
        wait(async move {
            start_cached(
                registry,
                key,
                revision,
                Given {
                    settings: &settings,
                    secrets: &secrets,
                },
                deadline,
            )
            .await
        })
        .map_err(start_error)?
    }

    /// End one program and clear its crash history for Try again.
    pub async fn end(&self, name: &str, server: &str, purpose: Purpose) {
        let key = self.program_key(name, server, purpose);
        end_matching(|candidate| candidate == &key).await;
    }

    pub async fn end_all(&self) {
        end_matching(|candidate| candidate.store == self.approved).await;
    }

    pub(super) async fn end_plugin(&self, name: &str) {
        end_matching(|candidate| candidate.store == self.approved && candidate.plugin == name)
            .await;
    }

    fn program_key(&self, name: &str, server: &str, purpose: Purpose) -> Key {
        Key {
            store: self.approved.clone(),
            plugin: name.to_owned(),
            server: server.to_owned(),
            purpose,
        }
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn end_matching(matches: impl Fn(&Key) -> bool) {
    let matched: Vec<_> = slots()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .filter(|(key, _)| matches(key))
        .map(|(_, slot)| Arc::clone(slot))
        .collect();
    for slot in matched {
        let mut slot = slot.lock().await;
        slot.crashes.clear();
        if let Some(running) = slot.running.take() {
            stop(&running.program).await;
        }
    }
}

async fn stop(program: &Program) {
    program.0.wire.stopped.store(true, Ordering::Release);
    program.0.stop.notify_one();
    let mut done = program.0.done.clone();
    let _ = tokio::time::timeout(Duration::from_secs(6), done.wait_for(|done| *done)).await;
}

async fn start_cached(
    registry: PluginRegistry,
    key: Key,
    revision: String,
    given: Given<'_>,
    deadline: Instant,
) -> Result<Program, StartError> {
    let slot = key.slot();
    let mut slot = tokio::time::timeout_at(deadline.into(), slot.lock())
        .await
        .map_err(|_| StartError::Timeout)?;
    let lookup = registry.clone();
    let plugin = key.plugin.clone();
    let lookup_revision = revision.clone();
    let server = key.server.clone();
    let entry = tokio::time::timeout_at(
        deadline.into(),
        tokio::task::spawn_blocking(move || {
            lookup.program_entry(&plugin, &server, &lookup_revision)
        }),
    )
    .await
    .map_err(|_| StartError::Timeout)?
    .map_err(|_| StartError::NotApproved)??;
    let binding = Binding {
        revision,
        values: program_launch::values(&entry, given),
    };
    if let Some(running) = &slot.running
        && running.binding == binding
        && running.program.0.wire.alive()
    {
        drop(Activity::begin(&running.program.0));
        return Ok(running.program.clone());
    }
    if let Some(running) = slot.running.take() {
        let crashed = running.program.0.wire.crashed.load(Ordering::Acquire)
            || (!running.program.0.wire.stopped.load(Ordering::Acquire)
                && !running.program.0.wire.alive());
        stop(&running.program).await;
        if crashed {
            slot.crashes.push_back(Instant::now());
        }
    }
    slot.crashes.retain(|time| time.elapsed() <= CRASH_WINDOW);
    if slot.crashes.len() >= CRASH_LIMIT {
        return Err(StartError::Crashed);
    }
    let redactions = Redactions::default();
    redactions.register(
        entry
            .sign_in_fields
            .iter()
            .filter(|field| field.secret)
            .filter_map(|field| binding.values.get(&field.key).map(String::as_str)),
    );
    let attempt = start(&registry, &key, &binding, redactions, deadline).await;
    match attempt {
        Ok(program) => {
            slot.running = Some(Running {
                binding,
                program: program.clone(),
            });
            Ok(program)
        }
        Err((error, crashed)) => {
            if crashed {
                slot.crashes.push_back(Instant::now());
            }
            Err(error)
        }
    }
}

type StartFailure = (StartError, bool);

#[derive(Clone, PartialEq, Eq, Hash)]
struct HandshakeKey {
    store: Store,
    name: String,
    server: String,
    revision: String,
}

async fn start(
    registry: &PluginRegistry,
    key: &Key,
    binding: &Binding,
    redactions: Redactions,
    deadline: Instant,
) -> Result<Program, StartFailure> {
    static HANDSHAKES: OnceLock<Mutex<HashMap<HandshakeKey, Handshake>>> = OnceLock::new();
    let handshakes = HANDSHAKES.get_or_init(Mutex::default);
    let preference = HandshakeKey {
        store: key.store.clone(),
        name: key.plugin.clone(),
        server: key.server.clone(),
        revision: binding.revision.clone(),
    };
    let choice = handshakes
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&preference)
        .copied()
        .unwrap_or_default();
    let attempt = connect(registry, key, binding, &redactions, deadline, choice).await;
    let (handshake, line, wire) = match attempt {
        Ok((line, wire)) => (choice, line, wire),
        Err(AttemptError::Handshake { refusal: true, .. })
            if matches!(choice, Handshake::Initialize) =>
        {
            let (line, wire) = connect(
                registry,
                key,
                binding,
                &redactions,
                deadline,
                Handshake::Discover,
            )
            .await
            .map_err(AttemptError::failure)?;
            (Handshake::Discover, line, wire)
        }
        Err(error) => return Err(error.failure()),
    };
    let tools =
        tokio::time::timeout_at(deadline.into(), program_wire::list_tools(line.peer())).await;
    let tools = match tools {
        Ok(Ok(tools)) => tools,
        result => {
            let crashed = !wire.alive();
            program_wire::shutdown(Some(line), &wire).await;
            let error = match result {
                Ok(Err(error)) => start_error(error),
                _ => StartError::Timeout,
            };
            return Err((error, crashed));
        }
    };
    if serde_json::to_value(&tools).is_ok_and(|value| redactions.contains_secret(&value)) {
        program_wire::shutdown(Some(line), &wire).await;
        return Err((StartError::NotStarted(HIDDEN.into()), false));
    }
    wire.set_tools(Some(tools));
    handshakes
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(preference, handshake);
    let (done, receiver) = watch::channel(false);
    let session = Arc::new(Session {
        peer: line.peer().clone(),
        wire,
        redactions,
        active: AtomicUsize::new(0),
        used: Mutex::new(Instant::now()),
        stop: Notify::new(),
        done: receiver,
    });
    tokio::spawn(monitor(
        Arc::clone(&session),
        line,
        registry.clone(),
        key.plugin.clone(),
        binding.revision.clone(),
        done,
    ));
    Ok(Program(session))
}

enum AttemptError {
    Start(StartError),
    Handshake { refusal: bool, crashed: bool },
}

impl AttemptError {
    fn failure(self) -> StartFailure {
        match self {
            Self::Start(error) => (error, false),
            Self::Handshake { crashed, .. } => (
                StartError::NotStarted("The program did not establish an MCP connection.".into()),
                crashed,
            ),
        }
    }
}

async fn connect(
    registry: &PluginRegistry,
    key: &Key,
    binding: &Binding,
    redactions: &Redactions,
    deadline: Instant,
    handshake: Handshake,
) -> Result<(Line, Arc<Wire>), AttemptError> {
    let registry = registry.clone();
    let plugin = key.plugin.clone();
    let server = key.server.clone();
    let revision = binding.revision.clone();
    let values = binding.values.clone();
    let redactions = redactions.clone();
    let child = tokio::time::timeout_at(
        deadline.into(),
        tokio::task::spawn_blocking(move || {
            // Hold the approval lock across validation and OS process creation only.
            // An unrelated install or removal must not wait for the handshake.
            let path = program_launch::terminal_path();
            let (approved, descriptor, _approval, data) =
                registry.approved_program(&plugin, &server, &revision)?;
            let launch = Launch::resolve(
                &descriptor,
                &approved.installed,
                &data,
                &path,
                &values,
                &redactions,
            )
            .map_err(|error| StartError::NotStarted(redactions.text(&error.to_string())))?;
            if Instant::now() >= deadline {
                return Err(StartError::Timeout);
            }
            launch.spawn().map_err(start_error)
        }),
    )
    .await
    .map_err(|_| AttemptError::Start(StartError::Timeout))?
    .map_err(|_| AttemptError::Start(StartError::NotApproved))?
    .map_err(AttemptError::Start)?;
    let mut child = child;
    let (Some(stdout), Some(stdin)) = (child.stdout(), child.stdin()) else {
        return Err(AttemptError::Start(StartError::NotStarted(
            "The program's pipes are unavailable.".into(),
        )));
    };
    let wire = Arc::new(Wire::new(child));
    let attempt = tokio::time::timeout_at(
        deadline.into(),
        program_wire::connect(handshake, stdout, stdin, Arc::clone(&wire)),
    )
    .await;
    match attempt {
        Ok(Ok(line)) => Ok((line, wire)),
        result => {
            let crashed = !wire.alive();
            program_wire::shutdown(None, &wire).await;
            Err(match result {
                Ok(Err(error)) => AttemptError::Handshake {
                    refusal: program_wire::protocol_refusal(&error),
                    crashed,
                },
                _ => AttemptError::Start(StartError::Timeout),
            })
        }
    }
}

async fn monitor(
    session: Arc<Session>,
    line: Line,
    registry: PluginRegistry,
    plugin: String,
    revision: String,
    done: watch::Sender<bool>,
) {
    let mut polls = tokio::time::interval(APPROVAL_POLL);
    polls.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut refresh = None;
    loop {
        tokio::select! {
            () = session.stop.notified() => break,
            _ = polls.tick() => {
                if !session.wire.alive() || line.is_closed() {
                    if !session.wire.stopped.load(Ordering::Acquire) {
                        session.wire.crashed.store(true, Ordering::Release);
                    }
                    break;
                }
                if !registry.program_approval_current(&plugin, &revision)
                    || (session.active.load(Ordering::Acquire) == 0
                        && session.used.lock().unwrap_or_else(|error| error.into_inner()).elapsed() >= IDLE_LIMIT)
                {
                    break;
                }
            }
            () = session.wire.list_changed.notified() => {
                if let Some(previous) = refresh.take() {
                    tokio::task::JoinHandle::<()>::abort(&previous);
                }
                let session = Arc::clone(&session);
                refresh = Some(tokio::spawn(async move {
                    if let Ok(Ok(tools)) = tokio::time::timeout(START_LIMIT, program_wire::list_tools(&session.peer)).await
                        && serde_json::to_value(&tools).is_ok_and(|value| !session.redactions.contains_secret(&value))
                    {
                        session.wire.set_tools(Some(tools));
                    }
                }));
            }
        }
    }
    if let Some(refresh) = refresh {
        refresh.abort();
    }
    program_wire::shutdown(Some(line), &session.wire).await;
    let _ = done.send(true);
}

fn start_error(error: io::Error) -> StartError {
    StartError::NotStarted(error.to_string())
}
