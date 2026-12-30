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
    done: watch::Receiver<Shutdown>,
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
        mut check: impl FnMut(&Tool) -> Result<(), String> + Send + 'static,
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
        check: impl FnMut(&Tool, &mut dyn FnMut() -> bool) -> Result<(), String> + Send + 'static,
    ) -> Result<Answer, Fault> {
        self.call_guarded_with_evidence(name, input, deadline, check, |_| true)
            .await
    }

    /// When the answer contains a key, keep only whether it provides the
    /// caller's required evidence. No response data can leave via the result.
    pub(crate) async fn call_guarded_with_evidence(
        &self,
        name: impl Into<String>,
        input: JsonObject,
        deadline: Instant,
        check: impl FnMut(&Tool, &mut dyn FnMut() -> bool) -> Result<(), String> + Send + 'static,
        evidence: impl FnOnce(&CallToolResult) -> bool + Send,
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
            Ok(Ok(CallToolResponse::Complete(result))) => Ok(self.project(result, evidence)),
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
        check: impl FnMut(&Tool) -> Result<(), String> + Send + 'static,
    ) -> Result<Answer, Fault> {
        let program = self.clone();
        let name = name.into();
        wait(async move { program.call_checked(name, input, deadline, check).await })
            .map_err(|_| Fault::NotSent("The program runtime is unavailable.".into()))?
    }

    fn project(
        &self,
        result: CallToolResult,
        evidence: impl FnOnce(&CallToolResult) -> bool,
    ) -> Answer {
        match serde_json::to_value(&result) {
            Ok(value) if !self.0.redactions.contains_secret(&value) => Answer::Result(result),
            _ => Answer::Withheld {
                succeeded: result.is_error != Some(true)
                    && !reports_failure(&result)
                    && evidence(&result),
                reason: HIDDEN,
            },
        }
    }
}

// Once the reply is withheld, callers cannot examine its structured finish
// status. Keep explicit failure evidence without making any of the reply public.
pub(crate) fn reports_failure(result: &CallToolResult) -> bool {
    fn failed(value: &serde_json::Value) -> bool {
        ["ok", "success", "complete"]
            .into_iter()
            .any(|field| value.get(field).and_then(serde_json::Value::as_bool) == Some(false))
            || ["isError", "partial", "partialSuccess", "partial_success"]
                .into_iter()
                .any(|field| value.get(field).and_then(serde_json::Value::as_bool) == Some(true))
            || ["error", "errors", "errorMessages", "warnings"]
                .into_iter()
                .filter_map(|field| value.get(field))
                .any(|value| match value {
                    serde_json::Value::Null | serde_json::Value::Bool(false) => false,
                    serde_json::Value::String(value) => !value.is_empty(),
                    serde_json::Value::Array(items) => !items.is_empty(),
                    serde_json::Value::Object(fields) => !fields.is_empty(),
                    _ => true,
                })
            || matches!(
                value.get("status").and_then(serde_json::Value::as_str),
                Some("error" | "failed" | "partial" | "partial_success" | "cancelled" | "canceled")
            )
    }
    result.structured_content.as_ref().is_some_and(failed)
        || result
            .content
            .iter()
            .filter_map(|part| part.as_text())
            .any(|part| serde_json::from_str(&part.text).is_ok_and(|value| failed(&value)))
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

type SourceCurrent = Arc<dyn Fn() -> bool + Send + Sync>;

struct ExpectedApproval {
    revision: String,
    generation: Option<Uuid>,
    source_current: Option<SourceCurrent>,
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

pub(super) fn reap_program(future: impl Future<Output = ()> + Send + 'static) {
    // All launches happen on this process-wide runtime. Keep reaping even if
    // the caller's temporary runtime or future is gone.
    if let Ok(runtime) = runtime() {
        runtime.spawn(future);
    }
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
        self.open_program(key, (revision, None), given, deadline, None)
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
            None,
        )
        .await
    }

    pub(crate) async fn ticket_source_program_until(
        &self,
        server: (&str, &str),
        approval: (&str, Uuid),
        connection: String,
        given: Given<'_>,
        deadline: Instant,
        source_current: Option<SourceCurrent>,
    ) -> Result<Program, StartError> {
        self.open_program(
            self.program_key(server.0, server.1, Purpose::TicketSource(connection)),
            (approval.0, Some(approval.1)),
            given,
            deadline,
            source_current,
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
            .open_program(key, approval, given, Instant::now() + START_LIMIT, None)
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
        source_current: Option<SourceCurrent>,
    ) -> Result<Program, StartError> {
        let runtime = runtime().map_err(start_error)?;
        let registry = self.clone();
        let approval = ExpectedApproval {
            revision: approval.0.into(),
            generation: approval.1,
            source_current,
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
            source_current: None,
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
        let _ = end_matching(|candidate| candidate == &key, true).await;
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

    pub fn end_wait(&self, name: &str, server: &str, purpose: Purpose) -> io::Result<()> {
        let key = self.program_key(name, server, purpose);
        wait(async move { end_matching(|candidate| candidate == &key, false).await })?
    }

    pub async fn end_all(&self) {
        let _ = end_matching(|candidate| candidate.store == self.approved, false).await;
    }

    pub async fn end_plugin(&self, name: &str) {
        let _ = end_matching(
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
        wait(async move {
            end_matching(
                |key| key.store == registry.approved && key.plugin == name,
                true,
            )
            .await
        })?
    }

    pub(crate) fn retire_ticket_programs(
        &self,
        connection: &str,
    ) -> io::Result<Option<TicketProgramRetirement>> {
        // A registry that was never created cannot own a running source program.
        if !self.approved.exists()? {
            return Ok(None);
        }
        let gate = self.approved.ticket_program_gate(connection, true)?;
        let registry = self.clone();
        let purpose = Purpose::TicketSource(connection.to_owned());
        wait(async move {
            end_matching(
                |key| key.store == registry.approved && key.purpose == purpose,
                false,
            )
            .await
        })??;
        let stopped = self
            .approved
            .ticket_program_lease(connection, true)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::TimedOut {
                    io::Error::new(
                        error.kind(),
                        "The ticket source program is still stopping. Try again.",
                    )
                } else {
                    error
                }
            })?;
        Ok(Some(TicketProgramRetirement {
            _gate: gate,
            _stopped: stopped,
        }))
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

pub(crate) struct TicketProgramRetirement {
    _gate: std::fs::File,
    _stopped: std::fs::File,
}

pub struct ProgramTrial {
    program: Program,
    _slot: TrialSlot,
}

impl ProgramTrial {
    pub fn program(&self) -> &Program {
        &self.program
    }

    pub async fn end(self) -> io::Result<()> {
        stop(&self.program).await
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

async fn end_matching(matches: impl Fn(&Key) -> bool, reset_crashes: bool) -> io::Result<()> {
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
                stop(&running.program).await?;
                slot.running = None;
            }
            if reset_crashes {
                slot.crashes.clear();
                slot.paused = false;
            }
            Ok(())
        });
    }
    let mut stopped = Ok(());
    while let Some(result) = ending.join_next().await {
        stopped = stopped.and(
            result
                .map_err(io::Error::other)
                .and_then(std::convert::identity),
        );
    }
    stopped
}

fn request_stop(program: &Program) {
    program.0.wire.stopped.store(true, Ordering::Release);
    program.0.stop.notify_one();
}

async fn stop(program: &Program) -> io::Result<()> {
    request_stop(program);
    let mut done = program.0.done.clone();
    let result = tokio::time::timeout(Duration::from_secs(7), done.wait_for(Option::is_some))
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "The plugin program is still stopping. Try again.",
            )
        })?
        .map_err(io::Error::other)?;
    match result.as_ref() {
        Some(Ok(())) => Ok(()),
        Some(Err(error)) => Err(io::Error::other(Arc::clone(error))),
        None => Err(io::Error::other(
            "The plugin program's exit is unconfirmed.",
        )),
    }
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
    slot.observe_running_exit();
    // The wire validates the running revision and generation under the approval
    // lock. A matching warm request needs only that one verification.
    if !slot.paused
        && let Some(running) = &slot.running
        && running.binding.approval.revision == approval.revision
        && approval
            .generation
            .is_none_or(|generation| generation == running.program.0.generation)
        && running.binding.values == program_launch::values(&running.fields, given)
        && running.binding.approval.source_current.is_some() == approval.source_current.is_some()
        && running.program.0.wire.crashed_at().is_none()
        && running.program.0.wire.alive()
        && running.program.0.wire.approval_current()
        && approval
            .source_current
            .as_ref()
            .is_none_or(|current| current())
    {
        drop(Activity::begin(&running.program.0));
        return Ok(running.program.clone());
    }
    // A stale request must not stop a program belonging to a newer approval.
    if approval.generation.is_some_and(|generation| {
        !registry.program_approval_current(&key.plugin, &approval.revision, generation)
    }) {
        return Err(StartError::NotApproved);
    }
    if slot.paused {
        return Err(StartError::Crashed);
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
    if let Some(running) = &slot.running {
        stop(&running.program).await.map_err(start_error)?;
    }
    if let Some(running) = slot.running.take() {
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
            shutdown_startup(Some(line), &wire)
                .await
                .map_err(|error| (error, wire.crashed_at()))?;
            let error = match result {
                Ok(Err(error)) => start_error(error),
                _ => StartError::Timeout,
            };
            return Err((error, wire.crashed_at()));
        }
    };
    if serde_json::to_value(&tools).is_ok_and(|value| redactions.contains_secret(&value)) {
        shutdown_startup(Some(line), &wire)
            .await
            .map_err(|error| (error, wire.crashed_at()))?;
        return Err((StartError::NotStarted(HIDDEN.into()), None));
    }
    let run = ApprovedRun {
        registry: registry.clone(),
        server: key.server.clone(),
        generation,
        cache: key.trial.is_none(),
        idle: if development {
            Duration::from_secs(5)
        } else {
            IDLE_LIMIT
        },
    };
    if !wire.approval_current() {
        shutdown_startup(Some(line), &wire)
            .await
            .map_err(|error| (error, wire.crashed_at()))?;
        return Err((StartError::NotApproved, None));
    }
    if !wire.publish_tools(inventory_generation, tools.clone()) {
        shutdown_startup(Some(line), &wire)
            .await
            .map_err(|error| (error, wire.crashed_at()))?;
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
    let (done, receiver) = watch::channel(None);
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
    let source_current = binding.approval.source_current.clone();
    let source_id = match &key.purpose {
        Purpose::TicketSource(id) if !id.is_empty() => Some(id.clone()),
        Purpose::TicketSource(_) | Purpose::Tools | Purpose::Tickets => None,
    };
    let watch_source = source_id.clone();
    let watch_binding = source_current.clone();
    let (mut running, generation, development) = tokio::time::timeout_at(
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
            let _gate = source_id
                .as_deref()
                .map(|id| registry.approved.ticket_program_gate(id, false))
                .transpose()
                .map_err(start_error)?;
            if !source_current.as_ref().is_none_or(|current| current()) {
                return Err(StartError::NotStarted(
                    "The saved ticket source changed or was removed.".into(),
                ));
            }
            let source_lease = source_id
                .as_deref()
                .map(|id| registry.approved.ticket_program_lease(id, false))
                .transpose()
                .map_err(start_error)?;
            if Instant::now() >= deadline {
                return Err(StartError::Timeout);
            }
            Ok((
                program_wire::RunningChild::new(
                    launch.spawn().map_err(start_error)?,
                    running,
                    source_lease,
                ),
                approved.generation,
                approved.development,
            ))
        }),
    )
    .await
    .map_err(|_| AttemptError::Start(StartError::Timeout))?
    .map_err(|_| AttemptError::Start(StartError::NotApproved))?
    .map_err(AttemptError::Start)?;
    let Some((Some(stdout), Some(stdin))) =
        running.child().map(|child| (child.stdout(), child.stdin()))
    else {
        return Err(AttemptError::Start(StartError::NotStarted(
            "The program's pipes are unavailable.".into(),
        )));
    };
    let wire = Arc::new(Wire::new(
        running,
        Box::new(move || {
            let _gate = watch_source
                .as_deref()
                .map(|id| approval_registry.approved.ticket_program_gate(id, false))
                .transpose()
                .ok()?;
            if !watch_binding.as_ref().is_none_or(|current| current()) {
                return None;
            }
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
                    shutdown_startup(None, &wire).await.map_err(AttemptError::Start)?;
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
            shutdown_startup(None, &wire)
                .await
                .map_err(AttemptError::Start)?;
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
    server: String,
    generation: Uuid,
    cache: bool,
    idle: Duration,
}

impl ApprovedRun {
    fn cache_tools(&self, tools: &[Tool]) {
        if self.cache {
            self.registry
                .save_program_tools(self.generation, &self.server, tools);
        }
    }
}

type Shutdown = Option<Result<(), Arc<io::Error>>>;

async fn shutdown_startup(line: Option<Line>, wire: &Wire) -> Result<(), StartError> {
    program_wire::shutdown(line, wire)
        .await
        .map_err(start_error)
}

async fn monitor(
    session: Arc<Session>,
    line: Line,
    run: ApprovedRun,
    done: watch::Sender<Shutdown>,
) {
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
                let wire = Arc::clone(&session.wire);
                let current = tokio::task::spawn_blocking(move || wire.approval_current()).await.unwrap_or(false);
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
                        && session.wire.publish_tools(generation, tools.clone())
                    {
                        run.cache_tools(&tools);
                    }
                }));
            }
        }
    }
    if let Some(refresh) = refresh {
        refresh.abort();
    }
    let mut line = Some(line);
    loop {
        match program_wire::shutdown(line.take(), &session.wire).await {
            Ok(()) => {
                drop(done.send_replace(Some(Ok(()))));
                break;
            }
            Err(error) => {
                drop(done.send_replace(Some(Err(Arc::new(error)))));
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }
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
