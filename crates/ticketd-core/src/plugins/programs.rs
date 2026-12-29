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
use uuid::Uuid;

use super::{
    ApprovedPlugin, PluginRegistry, SignInField,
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    Tools,
    Tickets,
    /// A saved ticket source uses its connection ID, so separate accounts do
    /// not replace each other's program when credentials differ.
    TicketSource(String),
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

impl std::fmt::Debug for Program {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Program").finish_non_exhaustive()
    }
}

struct Session {
    peer: Peer<RoleClient>,
    wire: Arc<Wire>,
    redactions: Redactions,
    active: AtomicUsize,
    used: Mutex<Instant>,
    stop: Notify,
    done: watch::Receiver<bool>,
    generation: Uuid,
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
        self.call_guarded(name, input, deadline, move |tool, send| {
            check(tool)?;
            send();
            Ok(())
        })
        .await
    }

    /// Hold the caller's final permission guards around the first write. Call
    /// the supplied send function synchronously only while permission is valid.
    pub async fn call_guarded(
        &self,
        name: impl Into<String>,
        input: JsonObject,
        deadline: Instant,
        check: impl FnOnce(&Tool, &mut dyn FnMut()) -> Result<(), String> + Send + 'static,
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
            _ if pending.cancel_before_write() => Err(Fault::NotSent(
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
    trial: Option<Uuid>,
}

#[derive(Default)]
struct Slot {
    crashes: VecDeque<Instant>,
    paused: bool,
    running: Option<Running>,
}

impl Slot {
    fn record_crash(&mut self, at: Instant) {
        self.crashes
            .retain(|previous| at.duration_since(*previous) <= CRASH_WINDOW);
        self.crashes.push_back(at);
        self.paused |= self.crashes.len() >= CRASH_LIMIT;
    }

    fn observe_running_exit(&mut self) {
        let Some(running) = &mut self.running else {
            return;
        };
        if running.crash_recorded {
            return;
        }
        let wire = &running.program.0.wire;
        if !wire.alive() {
            wire.mark_crashed();
        }
        if let Some(at) = wire.crashed_at() {
            running.crash_recorded = true;
            self.record_crash(at);
        }
    }
}

struct Running {
    binding: Binding,
    fields: Vec<SignInField>,
    program: Program,
    crash_recorded: bool,
}

#[derive(PartialEq, Eq)]
struct ExpectedApproval {
    revision: String,
    generation: Option<Uuid>,
}

struct Binding {
    approval: ExpectedApproval,
    values: BTreeMap<String, String>,
}

#[derive(Default)]
struct ProgramSlot {
    state: AsyncMutex<Slot>,
    end: watch::Sender<u64>,
}

type Slots = Mutex<HashMap<Key, Arc<ProgramSlot>>>;
static PROGRAMS: OnceLock<Slots> = OnceLock::new();

fn slots() -> &'static Slots {
    PROGRAMS.get_or_init(Mutex::default)
}

impl Key {
    fn existing_slot(&self) -> Option<Arc<ProgramSlot>> {
        slots()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(self)
            .cloned()
    }

    fn slot(&self) -> Arc<ProgramSlot> {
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

pub(crate) fn wait<T: Send + 'static>(
    future: impl Future<Output = T> + Send + 'static,
) -> io::Result<T> {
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
        let key = self.program_key(name, server, purpose);
        self.open_program(key, (revision, None), given, deadline)
            .await
    }

    pub async fn program_at_approval(
        &self,
        plugin: &ApprovedPlugin,
        server: &str,
        purpose: Purpose,
        given: Given<'_>,
    ) -> Result<Program, StartError> {
        self.program_generation_until(
            &plugin.folder.name,
            server,
            (&plugin.revision, plugin.generation),
            purpose,
            given,
            Instant::now() + START_LIMIT,
        )
        .await
    }

    pub(crate) async fn program_generation_until(
        &self,
        name: &str,
        server: &str,
        approval: (&str, Uuid),
        purpose: Purpose,
        given: Given<'_>,
        deadline: Instant,
    ) -> Result<Program, StartError> {
        self.open_program(
            self.program_key(name, server, purpose),
            (approval.0, Some(approval.1)),
            given,
            deadline,
        )
        .await
    }

    /// Sign-in and author checks have their own process. Dropping the trial
    /// shuts it down without replacing an admitted connector or ticket source.
    pub async fn try_program(
        &self,
        name: &str,
        server: &str,
        revision: &str,
        purpose: Purpose,
        given: Given<'_>,
    ) -> Result<ProgramTrial, StartError> {
        self.trial(
            self.program_key(name, server, purpose),
            (revision, None),
            given,
        )
        .await
    }

    pub async fn try_program_at_approval(
        &self,
        plugin: &ApprovedPlugin,
        server: &str,
        purpose: Purpose,
        given: Given<'_>,
    ) -> Result<ProgramTrial, StartError> {
        self.trial(
            self.program_key(&plugin.folder.name, server, purpose),
            (&plugin.revision, Some(plugin.generation)),
            given,
        )
        .await
    }

    async fn trial(
        &self,
        mut key: Key,
        approval: (&str, Option<Uuid>),
        given: Given<'_>,
    ) -> Result<ProgramTrial, StartError> {
        key.trial = Some(Uuid::new_v4());
        let slot = TrialSlot(key.clone());
        let program = self
            .open_program(key, approval, given, Instant::now() + START_LIMIT)
            .await?;
        Ok(ProgramTrial {
            program,
            _slot: slot,
        })
    }

    async fn open_program(
        &self,
        key: Key,
        approval: (&str, Option<Uuid>),
        given: Given<'_>,
        deadline: Instant,
    ) -> Result<Program, StartError> {
        let runtime = runtime().map_err(start_error)?;
        let registry = self.clone();
        let approval = ExpectedApproval {
            revision: approval.0.into(),
            generation: approval.1,
        };
        let settings = given.settings.clone();
        let secrets = given.secrets.clone();
        let deadline = deadline.min(Instant::now() + START_LIMIT);
        let task = runtime.spawn(async move {
            start_cached(
                registry,
                key,
                approval,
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
        let approval = ExpectedApproval {
            revision: revision.into(),
            generation: None,
        };
        let settings = given.settings.clone();
        let secrets = given.secrets.clone();
        let deadline = deadline.min(Instant::now() + START_LIMIT);
        wait(async move {
            start_cached(
                registry,
                key,
                approval,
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
        end_matching(|candidate| candidate == &key, true).await;
    }

    /// The explicit Try again action for a blocking caller.
    pub(crate) fn retry_wait(&self, name: &str, server: &str, purpose: Purpose) {
        let key = self.program_key(name, server, purpose);
        let _ = wait(async move { end_matching(|candidate| candidate == &key, true).await });
    }

    pub fn program_stopped(&self, name: &str, server: &str, purpose: Purpose) -> bool {
        let key = self.program_key(name, server, purpose);
        let Some(slot) = key.existing_slot() else {
            return false;
        };
        let Ok(mut slot) = slot.state.try_lock() else {
            return false;
        };
        slot.observe_running_exit();
        slot.paused
    }

    pub fn end_wait(&self, name: &str, server: &str, purpose: Purpose) {
        let key = self.program_key(name, server, purpose);
        let _ = wait(async move { end_matching(|candidate| candidate == &key, false).await });
    }

    pub async fn end_all(&self) {
        end_matching(|candidate| candidate.store == self.approved, false).await;
    }

    pub async fn end_plugin(&self, name: &str) {
        end_matching(
            |candidate| candidate.store == self.approved && candidate.plugin == name,
            false,
        )
        .await;
    }

    pub fn end_all_wait(&self) {
        let registry = self.clone();
        let _ = wait(async move { registry.end_all().await });
    }

    pub fn end_plugin_wait(&self, name: &str) {
        let registry = self.clone();
        let name = name.to_owned();
        let _ = wait(async move { registry.end_plugin(&name).await });
    }

    pub(super) fn end_for_removal(&self, name: &str) -> io::Result<()> {
        let registry = self.clone();
        let name = name.to_owned();
        let stopped = wait(async move {
            end_matching(
                |key| key.store == registry.approved && key.plugin == name,
                true,
            )
            .await
        })?;
        if stopped {
            Ok(())
        } else {
            Err(io::Error::other(
                "The plugin's programs are still stopping. Try removing it again.",
            ))
        }
    }

    fn program_key(&self, name: &str, server: &str, purpose: Purpose) -> Key {
        Key {
            store: self.approved.clone(),
            plugin: name.to_owned(),
            server: server.to_owned(),
            purpose,
            trial: None,
        }
    }
}

pub struct ProgramTrial {
    program: Program,
    _slot: TrialSlot,
}

impl ProgramTrial {
    pub fn program(&self) -> &Program {
        &self.program
    }

    pub async fn end(self) {
        stop(&self.program).await;
    }
}

impl Drop for ProgramTrial {
    fn drop(&mut self) {
        request_stop(&self.program);
    }
}

struct TrialSlot(Key);

impl Drop for TrialSlot {
    fn drop(&mut self) {
        if let Some(slot) = slots()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.0)
            && let Ok(slot) = slot.state.try_lock()
            && let Some(running) = &slot.running
        {
            request_stop(&running.program);
        }
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn end_matching(matches: impl Fn(&Key) -> bool, reset_crashes: bool) -> bool {
    let matched: Vec<_> = slots()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .filter(|(key, _)| matches(key))
        .map(|(_, slot)| Arc::clone(slot))
        .collect();
    for slot in &matched {
        slot.end.send_modify(|epoch| *epoch = epoch.wrapping_add(1));
    }
    let mut ending = tokio::task::JoinSet::new();
    for slot in matched {
        ending.spawn(async move {
            let mut slot = slot.state.lock().await;
            slot.observe_running_exit();
            if let Some(running) = &slot.running {
                if !stop(&running.program).await {
                    return false;
                }
                slot.running = None;
            }
            if reset_crashes {
                slot.crashes.clear();
                slot.paused = false;
            }
            true
        });
    }
    let mut stopped = true;
    while let Some(result) = ending.join_next().await {
        stopped &= matches!(result, Ok(true));
    }
    stopped
}

fn request_stop(program: &Program) {
    program.0.wire.stopped.store(true, Ordering::Release);
    program.0.stop.notify_one();
}

async fn stop(program: &Program) -> bool {
    request_stop(program);
    let mut done = program.0.done.clone();
    matches!(
        tokio::time::timeout(Duration::from_secs(7), done.wait_for(|done| *done)).await,
        Ok(Ok(_))
    )
}

async fn start_cached(
    registry: PluginRegistry,
    key: Key,
    approval: ExpectedApproval,
    given: Given<'_>,
    deadline: Instant,
) -> Result<Program, StartError> {
    let slot = key.slot();
    let mut ended = slot.end.subscribe();
    let work = start_slot(&registry, &key, approval, given, deadline, &slot);
    tokio::select! {
        biased;
        _ = ended.changed() => Err(StartError::NotStarted("The program was stopped before it started.".into())),
        result = work => result,
    }
}

async fn start_slot(
    registry: &PluginRegistry,
    key: &Key,
    approval: ExpectedApproval,
    given: Given<'_>,
    deadline: Instant,
    slot: &ProgramSlot,
) -> Result<Program, StartError> {
    let mut slot = tokio::time::timeout_at(deadline.into(), slot.state.lock())
        .await
        .map_err(|_| StartError::Timeout)?;
    if approval.generation.is_some_and(|generation| {
        !registry.program_approval_current(&key.plugin, &approval.revision, generation)
    }) {
        return Err(StartError::NotApproved);
    }
    slot.observe_running_exit();
    if slot.paused {
        return Err(StartError::Crashed);
    }
    if let Some(running) = &slot.running
        && running.binding.approval.revision == approval.revision
        && approval
            .generation
            .is_none_or(|generation| generation == running.program.0.generation)
        && running.binding.values == program_launch::values(&running.fields, given)
        && running.program.0.wire.crashed_at().is_none()
        && running.program.0.wire.alive()
        && registry.program_approval_current(
            &key.plugin,
            &approval.revision,
            running.program.0.generation,
        )
    {
        drop(Activity::begin(&running.program.0));
        return Ok(running.program.clone());
    }
    let lookup = registry.clone();
    let plugin = key.plugin.clone();
    let lookup_revision = approval.revision.clone();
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
        approval,
        values: program_launch::values(&entry.sign_in_fields, given),
    };
    if let Some(running) = slot.running.take() {
        stop(&running.program).await;
        if !running.crash_recorded
            && let Some(at) = running.program.0.wire.crashed_at()
        {
            slot.record_crash(at);
        }
    }
    if slot.paused {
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
    let attempt = start(registry, key, &binding, redactions, deadline).await;
    match attempt {
        Ok(program) => {
            slot.running = Some(Running {
                binding,
                fields: entry.sign_in_fields,
                program: program.clone(),
                crash_recorded: false,
            });
            Ok(program)
        }
        Err((error, crashed_at)) => {
            if let Some(at) = crashed_at {
                slot.record_crash(at);
            }
            Err(error)
        }
    }
}

type StartFailure = (StartError, Option<Instant>);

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
        revision: binding.approval.revision.clone(),
    };
    let choice = handshakes
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&preference)
        .copied()
        .unwrap_or_default();
    let attempt = connect(registry, key, binding, &redactions, deadline, choice).await;
    let (handshake, line, wire, generation, development) = match attempt {
        Ok((line, wire, generation, development)) => (choice, line, wire, generation, development),
        Err(AttemptError::Handshake { refusal: true, .. })
            if matches!(choice, Handshake::Initialize) =>
        {
            let (line, wire, generation, development) = connect(
                registry,
                key,
                binding,
                &redactions,
                deadline,
                Handshake::Discover,
            )
            .await
            .map_err(AttemptError::failure)?;
            (Handshake::Discover, line, wire, generation, development)
        }
        Err(error) => return Err(error.failure()),
    };
    let inventory_generation = wire.inventory_generation();
    let tools =
        tokio::time::timeout_at(deadline.into(), program_wire::list_tools(line.peer())).await;
    let tools = match tools {
        Ok(Ok(tools)) => tools,
        result => {
            if !wire.alive() {
                wire.mark_crashed();
            }
            program_wire::shutdown(Some(line), &wire).await;
            let error = match result {
                Ok(Err(error)) => start_error(error),
                _ => StartError::Timeout,
            };
            return Err((error, wire.crashed_at()));
        }
    };
    if serde_json::to_value(&tools).is_ok_and(|value| redactions.contains_secret(&value)) {
        program_wire::shutdown(Some(line), &wire).await;
        return Err((StartError::NotStarted(HIDDEN.into()), None));
    }
    let run = ApprovedRun {
        registry: registry.clone(),
        plugin: key.plugin.clone(),
        server: key.server.clone(),
        revision: binding.approval.revision.clone(),
        generation,
        cache: key.trial.is_none(),
        idle: if development {
            Duration::from_secs(5)
        } else {
            IDLE_LIMIT
        },
    };
    if !run.current() {
        program_wire::shutdown(Some(line), &wire).await;
        return Err((StartError::NotApproved, None));
    }
    if !wire.publish_tools(inventory_generation, tools.clone()) {
        program_wire::shutdown(Some(line), &wire).await;
        return Err((
            StartError::NotStarted(
                "The program changed its tools during startup. Try again.".into(),
            ),
            None,
        ));
    }
    run.cache_tools(&tools);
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
        generation,
    });
    tokio::spawn(monitor(Arc::clone(&session), line, run, done));
    Ok(Program(session))
}

enum AttemptError {
    Start(StartError),
    Handshake {
        refusal: bool,
        crashed_at: Option<Instant>,
    },
}

impl AttemptError {
    fn failure(self) -> StartFailure {
        match self {
            Self::Start(error) => (error, None),
            Self::Handshake { crashed_at, .. } => (
                StartError::NotStarted("The program did not establish an MCP connection.".into()),
                crashed_at,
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
) -> Result<(Line, Arc<Wire>, Uuid, bool), AttemptError> {
    let registry = registry.clone();
    let approval_registry = registry.clone();
    let plugin = key.plugin.clone();
    let approved_plugin = plugin.clone();
    let approved_revision = binding.approval.revision.clone();
    let server = key.server.clone();
    let revision = binding.approval.revision.clone();
    let generation = binding.approval.generation;
    let values = binding.values.clone();
    let redactions = redactions.clone();
    let (mut child, running, generation, development) = tokio::time::timeout_at(
        deadline.into(),
        tokio::task::spawn_blocking(move || {
            // Hold the approval lock across validation and OS process creation only.
            // An unrelated install or removal must not wait for the handshake.
            let path = program_launch::terminal_path();
            let (approved, descriptor, _approval, running, data) =
                registry.approved_program(&plugin, &server, &revision)?;
            if generation.is_some_and(|generation| generation != approved.generation) {
                return Err(StartError::NotApproved);
            }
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
            Ok((
                launch.spawn().map_err(start_error)?,
                running,
                approved.generation,
                approved.development,
            ))
        }),
    )
    .await
    .map_err(|_| AttemptError::Start(StartError::Timeout))?
    .map_err(|_| AttemptError::Start(StartError::NotApproved))?
    .map_err(AttemptError::Start)?;
    let (Some(stdout), Some(stdin)) = (child.stdout(), child.stdin()) else {
        return Err(AttemptError::Start(StartError::NotStarted(
            "The program's pipes are unavailable.".into(),
        )));
    };
    let wire = Arc::new(Wire::new(
        child,
        running,
        Box::new(move || {
            approval_registry.lock_current_program(&approved_plugin, &approved_revision, generation)
        }),
    ));
    let mut polling = tokio::time::interval(APPROVAL_POLL);
    let handshake = program_wire::connect(handshake, stdout, stdin, Arc::clone(&wire));
    let connection = tokio::time::timeout_at(deadline.into(), handshake);
    tokio::pin!(connection);
    let attempt = loop {
        tokio::select! {
            result = &mut connection => break result,
            _ = polling.tick() => {
                if !wire.approval_current() {
                    program_wire::shutdown(None, &wire).await;
                    return Err(AttemptError::Start(StartError::NotApproved));
                }
            }
        }
    };
    match attempt {
        Ok(Ok(line)) => Ok((line, wire, generation, development)),
        result => {
            if !wire.alive() {
                wire.mark_crashed();
            }
            program_wire::shutdown(None, &wire).await;
            Err(match result {
                Ok(Err(error)) => AttemptError::Handshake {
                    refusal: program_wire::protocol_refusal(&error),
                    crashed_at: wire.crashed_at(),
                },
                _ => AttemptError::Start(StartError::Timeout),
            })
        }
    }
}

#[derive(Clone)]
struct ApprovedRun {
    registry: PluginRegistry,
    plugin: String,
    server: String,
    revision: String,
    generation: Uuid,
    cache: bool,
    idle: Duration,
}

impl ApprovedRun {
    fn current(&self) -> bool {
        self.registry
            .program_approval_current(&self.plugin, &self.revision, self.generation)
    }

    fn cache_tools(&self, tools: &[Tool]) {
        if self.cache {
            self.registry
                .save_program_tools(self.generation, &self.server, tools);
        }
    }
}

async fn monitor(session: Arc<Session>, line: Line, run: ApprovedRun, done: watch::Sender<bool>) {
    let mut polls = tokio::time::interval(APPROVAL_POLL);
    polls.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut refresh = None;
    loop {
        tokio::select! {
            () = session.stop.notified() => break,
            _ = polls.tick() => {
                if !session.wire.alive() || line.is_closed() {
                    session.wire.mark_crashed();
                    break;
                }
                let check = run.clone();
                let current = tokio::task::spawn_blocking(move || check.current()).await.unwrap_or(false);
                if !current
                    || (session.active.load(Ordering::Acquire) == 0
                        && session.used.lock().unwrap_or_else(|error| error.into_inner()).elapsed() >= run.idle)
                {
                    break;
                }
            }
            () = session.wire.list_changed.notified() => {
                if let Some(previous) = refresh.take() {
                    tokio::task::JoinHandle::<()>::abort(&previous);
                }
                let session = Arc::clone(&session);
                let run = run.clone();
                let generation = session.wire.inventory_generation();
                refresh = Some(tokio::spawn(async move {
                    if let Ok(Ok(tools)) = tokio::time::timeout(START_LIMIT, program_wire::list_tools(&session.peer)).await
                        && serde_json::to_value(&tools).is_ok_and(|value| !session.redactions.contains_secret(&value))
                    {
                        if session.wire.publish_tools(generation, tools.clone()) {
                            run.cache_tools(&tools);
                        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crashes_pause_only_within_the_window_and_expiry_does_not_reset_the_pause() {
        let first = Instant::now();
        let later = first + CRASH_WINDOW * 2;
        let mut slot = Slot::default();
        for _ in 0..(CRASH_LIMIT - 1) {
            slot.record_crash(first);
        }
        slot.record_crash(later);
        assert!(!slot.paused);
        for _ in 0..(CRASH_LIMIT - 1) {
            slot.record_crash(later);
        }
        assert!(slot.paused);
        slot.record_crash(later + CRASH_WINDOW * 2);
        assert!(slot.paused);
    }
}
