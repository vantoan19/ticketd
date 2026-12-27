//! Synchronous connector calls backed by asynchronous, connection-scoped pipes.
//! A single runtime thread serves the whole registry and owns no Workspace.

use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc as blocking,
    },
    thread,
    time::Duration,
};

use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::{
    runtime::{Builder, Handle},
    sync::{Mutex as AsyncMutex, OwnedMutexGuard, mpsc, oneshot, watch},
    task::JoinHandle,
    time::{Instant, interval, sleep_until},
};

use super::{
    super::contract::check_publication_deadline,
    CONTRACT_VERSION, Launch, RefreshControl, SourceError,
    logs::ExtensionLog,
    process::{CallBudget, CallControl, EXIT_POLL, Exchange, Fault, LINE_LIMIT, Process},
    redaction::Redactions,
    registry::{Approval, ApprovalStatus},
    wire::{Call, Description, JsonRpc, Request},
};

const CONTRACT_VERSIONS: &[u32] = &[CONTRACT_VERSION];
const CRASH_LIMIT: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(3 * 60);
const TIMEOUT_LIMIT: usize = 3;
const APPROVAL_POLL: Duration = Duration::from_millis(500);
// Includes protocol cancellation, child reaping and bounded pipe cleanup.
const RETIRE_LIMIT: Duration = Duration::from_secs(6);

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub handshake: Duration,
    pub request: Duration,
    pub hard: Duration,
    pub grace: Duration,
    pub idle: Duration,
    pub retire: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            // The handshake includes the process's cold start. Five seconds was
            // too little for Node with TypeScript stripping on a busy Windows machine.
            handshake: Duration::from_secs(15),
            request: Duration::from_secs(30),
            hard: Duration::from_secs(5 * 60),
            grace: Duration::from_secs(2),
            idle: Duration::from_secs(5 * 60),
            retire: RETIRE_LIMIT,
        }
    }
}

impl Limits {
    fn budget(self, handshake: bool) -> CallBudget {
        if handshake {
            CallBudget {
                soft: self.handshake,
                hard: self.handshake,
                grace: self.grace,
            }
        } else {
            CallBudget {
                soft: self.request,
                hard: self.hard,
                grace: self.grace,
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Host {
    state: Arc<Mutex<State>>,
    next: AtomicU64,
    limits: Arc<Mutex<Limits>>,
    log_dir: Mutex<Option<PathBuf>>,
}

#[derive(Default)]
struct State {
    runtime: Option<Runtime>,
    stopped: bool,
    connections: HashMap<ConnectionKey, Session>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ConnectionKey {
    launch: Arc<Launch>,
    id: Option<String>,
}

struct Runtime {
    handle: Handle,
    sessions: oneshot::Sender<Vec<JoinHandle<()>>>,
    thread: thread::JoinHandle<()>,
}

impl Runtime {
    fn start() -> io::Result<Self> {
        let (sessions, finished) = oneshot::channel::<Vec<JoinHandle<()>>>();
        let (ready, started) = blocking::sync_channel(1);
        let thread = thread::Builder::new()
            .name("source-extensions".into())
            .spawn(move || {
                let runtime = match Builder::new_current_thread().enable_all().build() {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(runtime.handle().clone())).is_ok() {
                    runtime.block_on(async {
                        if let Ok(sessions) = finished.await {
                            for task in sessions {
                                let _ = task.await;
                            }
                        }
                    });
                }
                // Session tasks have stopped. The bounded stderr flush can
                // leave an uninterruptible file write in the blocking pool.
                runtime.shutdown_background();
            })?;
        let handle = started
            .recv()
            .map_err(|_| io::Error::other("source extension runtime did not start"))??;
        Ok(Self {
            handle,
            sessions,
            thread,
        })
    }
}

#[derive(Clone)]
pub(super) struct Definition {
    pub launch: Arc<Launch>,
    pub cached: Option<Arc<Description>>,
    pub approval: Option<Approval>,
}

enum Message {
    Call {
        definition: Definition,
        request: EncodedRequest,
        refresh: Option<RefreshControl>,
        reply: blocking::SyncSender<Result<Value, SourceError>>,
    },
    Retry(blocking::SyncSender<()>),
}

struct Session {
    endpoint: Arc<Endpoint>,
    approval: Option<Approval>,
    closing: watch::Sender<Close>,
    stopped: watch::Receiver<Option<bool>>,
    running: Arc<AtomicBool>,
    task: Option<JoinHandle<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Close {
    Open,
    Shutdown,
    Retired,
}

struct Endpoint {
    serial: Arc<AsyncMutex<()>>,
    runtime: Handle,
    closing: watch::Receiver<Close>,
    sender: mpsc::Sender<Message>,
    redactions: Redactions,
}

impl Endpoint {
    fn acquire(
        &self,
        refresh: Option<&RefreshControl>,
        deadline: Option<std::time::Instant>,
    ) -> Result<OwnedMutexGuard<()>, SourceError> {
        if *self.closing.borrow() != Close::Open {
            return Err(closed_error());
        }
        let serial = self.serial.clone();
        if let Ok(guard) = serial.clone().try_lock_owned() {
            return Ok(guard);
        }
        // The caller owns a blocking connector interface and may already be
        // inside another Tokio runtime. Wait on the host runtime's queue.
        let (ready, result) = blocking::sync_channel(1);
        let mut closing = self.closing.clone();
        let refresh = refresh.cloned();
        self.runtime.spawn(async move {
            let guard = tokio::select! {
                biased;
                _ = wait_for_close(&mut closing) => Err(closed_error()),
                _ = async {
                    match refresh {
                        Some(refresh) => refresh.canceled().await,
                        None => std::future::pending().await,
                    }
                } => Err(SourceError::RefreshCanceled),
                _ = async {
                    match deadline {
                        Some(deadline) => sleep_until(Instant::from_std(deadline)).await,
                        None => std::future::pending().await,
                    }
                } => Err(SourceError::NotSent("the publication's time to send expired".into())),
                guard = serial.lock_owned() => Ok(guard),
            };
            let _ = ready.send(guard);
        });
        result.recv().map_err(|_| disconnected())?
    }
}

impl Host {
    #[cfg(test)]
    pub(super) fn with_limits(limits: Limits) -> Self {
        Self {
            limits: Arc::new(Mutex::new(limits)),
            state: Arc::default(),
            next: AtomicU64::new(0),
            log_dir: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn set_limits(&self, limits: Limits) {
        *self
            .limits
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = limits;
    }

    pub(super) fn set_log_dir(&self, path: &Path) {
        let mut log_dir = self
            .log_dir
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *log_dir = (!path.as_os_str().is_empty()).then(|| path.to_path_buf());
    }

    fn endpoint(
        &self,
        definition: &Definition,
        id: Option<&str>,
    ) -> Result<Arc<Endpoint>, SourceError> {
        if let Some(approval) = &definition.approval {
            approval.check()?;
        }
        let key = ConnectionKey {
            launch: definition.launch.clone(),
            id: id.map(str::to_owned),
        };
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.stopped {
            return Err(SourceError::NotSent(
                "the source extension host is shutting down".into(),
            ));
        }
        state
            .connections
            .retain(|_, session| *session.stopped.borrow() != Some(true));
        if let Some(session) = state.connections.get(&key) {
            return Ok(session.endpoint.clone());
        }
        let runtime = match &state.runtime {
            Some(runtime) => runtime,
            None => {
                let runtime = Runtime::start().map_err(|error| {
                    SourceError::NotSent(format!(
                        "could not start the source extension host: {error}"
                    ))
                })?;
                runtime
                    .handle
                    .spawn(monitor_approvals(Arc::downgrade(&self.state)));
                state.runtime.insert(runtime)
            }
        };
        let (close, closing) = watch::channel(Close::Open);
        let (exited, stopped) = watch::channel(None);
        let (sender, messages) = mpsc::channel(1);
        let redactions = Redactions::default();
        let log = self
            .log_dir
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .zip(key.id.as_deref())
            .and_then(|(dir, id)| ExtensionLog::new(dir, id))
            .map(Arc::new);
        let running = Arc::new(AtomicBool::new(false));
        let task = runtime.handle.spawn({
            let id = key.id.clone();
            let limits = self.limits.clone();
            let close = close.clone();
            let redactions = redactions.clone();
            let running = running.clone();
            async move {
                let confirmed =
                    session(id, limits, close, messages, redactions, log, &running).await;
                if !confirmed {
                    tracing::warn!("could not confirm source extension shutdown");
                }
                exited.send_replace(Some(confirmed));
            }
        });
        let endpoint = Arc::new(Endpoint {
            serial: Arc::default(),
            runtime: runtime.handle.clone(),
            closing,
            sender,
            redactions,
        });
        state.connections.insert(
            key,
            Session {
                endpoint: endpoint.clone(),
                approval: definition.approval.clone(),
                closing: close,
                stopped,
                running,
                task: Some(task),
            },
        );
        Ok(endpoint)
    }

    pub(super) fn probe(
        &self,
        launch: Arc<Launch>,
        versions: &[u32],
    ) -> Result<Description, SourceError> {
        self.probe_with_approval(launch, versions, None)
    }

    pub(super) fn probe_registered(
        &self,
        launch: Arc<Launch>,
        approval: Approval,
        versions: &[u32],
    ) -> Result<Description, SourceError> {
        self.probe_with_approval(launch, versions, Some(approval))
    }

    fn probe_with_approval(
        &self,
        launch: Arc<Launch>,
        versions: &[u32],
        approval: Option<Approval>,
    ) -> Result<Description, SourceError> {
        let response: Value = self.call(
            &Definition {
                launch,
                approval,
                cached: None,
            },
            None,
            describe(versions),
        )?;
        check_description_fields(&response)?;
        serde_json::from_value(response)
            .map_err(|_| SourceError::Protocol("invalid source extension result".into()))
    }

    pub(super) fn call<T: DeserializeOwned>(
        &self,
        definition: &Definition,
        id: Option<&str>,
        call: Call<'_>,
    ) -> Result<T, SourceError> {
        self.call_controlled(definition, id, call, None, &[], None)
    }

    pub(super) fn call_controlled<T: DeserializeOwned>(
        &self,
        definition: &Definition,
        id: Option<&str>,
        call: Call<'_>,
        refresh: Option<&RefreshControl>,
        secrets: &[&str],
        deadline: Option<std::time::Instant>,
    ) -> Result<T, SourceError> {
        if let Some(refresh) = refresh {
            refresh.check()?;
        }
        let request = self.encode(call, deadline)?;
        let publishing = request.publishing;
        let endpoint = self.endpoint(definition, id)?;
        let _serial = endpoint.acquire(refresh, deadline).map_err(|error| {
            match (&definition.approval, *endpoint.closing.borrow()) {
                (Some(approval), Close::Retired) => approval.retired_error(),
                _ => error,
            }
        })?;
        if let Some(refresh) = refresh {
            refresh.check()?;
        }
        check_publication_deadline(deadline)?;
        endpoint.redactions.register(secrets.iter().copied());
        let (reply, result) = blocking::sync_channel(1);
        endpoint
            .sender
            .try_send(Message::Call {
                definition: definition.clone(),
                request,
                refresh: refresh.cloned(),
                reply,
            })
            .map_err(
                |_| match (&definition.approval, *endpoint.closing.borrow()) {
                    (Some(approval), Close::Retired) => approval.retired_error(),
                    _ => closed_error(),
                },
            )?;
        let value = result.recv().map_err(|_| {
            match (&definition.approval, *endpoint.closing.borrow()) {
                (Some(approval), Close::Retired) => {
                    let error = approval.retired_error();
                    if publishing {
                        SourceError::PublicationUnconfirmed(Box::new(error))
                    } else {
                        error
                    }
                }
                _ => disconnected(),
            }
        })??;
        serde_json::from_value(value)
            .map_err(|_| SourceError::Protocol("invalid source extension result".into()))
    }

    fn encode(
        &self,
        call: Call<'_>,
        deadline: Option<std::time::Instant>,
    ) -> Result<EncodedRequest, SourceError> {
        let id = (self.next.fetch_add(1, Ordering::Relaxed) % ((1 << 53) - 1)) + 1;
        let publishing = matches!(call, Call::Publish { .. });
        let request = Request {
            jsonrpc: JsonRpc::V2,
            id,
            call,
        };
        let mut frame = CappedFrame(Vec::new());
        serde_json::to_writer(&mut frame, &request).map_err(|error| {
            SourceError::NotSent(format!("could not encode source request: {error}"))
        })?;
        frame.0.push(b'\n');
        Ok(EncodedRequest {
            id,
            frame: frame.0,
            deadline,
            publishing,
        })
    }

    pub(super) fn retry(&self, connection_id: &str) {
        let endpoints: Vec<_> = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .connections
            .iter()
            .filter(|(key, _)| key.id.as_deref() == Some(connection_id))
            .map(|(_, session)| session.endpoint.clone())
            .collect();
        for endpoint in endpoints {
            let Ok(_serial) = endpoint.acquire(None, None) else {
                continue;
            };
            let (reply, received) = blocking::sync_channel(1);
            if endpoint.sender.try_send(Message::Retry(reply)).is_ok() {
                let _ = received.recv();
            }
        }
    }

    pub(super) fn observe_retirements(&self) {
        observe_retirements(&self.state, false);
    }

    pub(super) fn retire(&self, launch: &Launch) -> bool {
        let (runtime, retired) = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let mut runtime = None;
            let retired: Vec<_> = state
                .connections
                .iter()
                .filter(|(key, _)| *key.launch == *launch)
                .map(|(_, session)| {
                    session.closing.send_replace(Close::Retired);
                    runtime.get_or_insert_with(|| session.endpoint.runtime.clone());
                    session.stopped.clone()
                })
                .collect();
            (runtime, retired)
        };
        let Some(runtime) = runtime else {
            return true;
        };
        if retired.iter().all(|session| session.borrow().is_some()) {
            return retired
                .iter()
                .all(|session| *session.borrow() == Some(true));
        }
        let (done, result) = blocking::sync_channel(1);
        runtime.spawn(async move {
            let mut confirmed = true;
            for mut stopped in retired {
                confirmed &= stopped
                    .wait_for(Option::is_some)
                    .await
                    .is_ok_and(|value| *value == Some(true));
            }
            let _ = done.send(confirmed);
        });
        let limit = self
            .limits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retire;
        result.recv_timeout(limit).unwrap_or(false)
    }

    pub(super) fn shutdown(&self) {
        let (runtime, sessions) = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.stopped = true;
            let sessions = state
                .connections
                .values_mut()
                .filter_map(|session| {
                    session.closing.send_if_modified(|status| {
                        if *status == Close::Open {
                            *status = Close::Shutdown;
                            true
                        } else {
                            false
                        }
                    });
                    session.task.take()
                })
                .collect();
            (state.runtime.take(), sessions)
        };
        if let Some(runtime) = runtime {
            let _ = runtime.sessions.send(sessions);
            let _ = runtime.thread.join();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct EncodedRequest {
    id: u64,
    frame: Vec<u8>,
    deadline: Option<std::time::Instant>,
    publishing: bool,
}

struct CappedFrame(Vec<u8>);

impl Write for CappedFrame {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len() + bytes.len() > LINE_LIMIT {
            return Err(io::Error::other("request exceeds the message size limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

async fn session(
    id: Option<String>,
    limits: Arc<Mutex<Limits>>,
    close: watch::Sender<Close>,
    mut messages: mpsc::Receiver<Message>,
    redactions: Redactions,
    log: Option<Arc<ExtensionLog>>,
    running: &AtomicBool,
) -> bool {
    let mut closing = close.subscribe();
    let read_limits = || *limits.lock().unwrap_or_else(|error| error.into_inner());
    let diagnostics = SessionDiagnostics { redactions, log };
    let mut active = None;
    let mut confirmed = true;
    let mut idle_at = Instant::now() + read_limits().idle;
    let mut poll = interval(EXIT_POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut crashes = VecDeque::new();
    let mut consecutive_timeouts: usize = 0;
    loop {
        tokio::select! {
            biased;
            _ = wait_for_close(&mut closing) => break,
            fault = idle_stdout(&mut active), if active.is_some() => {
                if fault.counts_as_crash() {
                    record_crash(&mut crashes);
                }
                if matches!(fault, Fault::Framing(_)) {
                    tracing::debug!(
                        source_id = id.as_deref().unwrap_or_default(),
                        error_kind = SourceError::from(fault).code(),
                        "source extension closed after unexpected idle output"
                    );
                }
                confirmed &= stop(&mut active, running).await;
            }
            message = messages.recv() => match message {
                Some(Message::Retry(reply)) => {
                    crashes.clear();
                    consecutive_timeouts = 0;
                    let _ = reply.send(());
                }
                Some(Message::Call { definition, request, refresh, reply }) => {
                    let admission = tokio::select! {
                        biased;
                        _ = wait_for_close(&mut closing) => Err(definition.approval.as_ref()
                            .filter(|_| *closing.borrow() == Close::Retired)
                            .map_or_else(closed_error, Approval::retired_error)),
                        verified = verify_launch(&definition) => verified,
                    };
                    let admission = match admission {
                        Ok(admission) => admission,
                        Err(error) => {
                            confirmed &= stop(&mut active, running).await;
                            let _ = reply.send(Err(error));
                            continue;
                        }
                    };
                    if !confirmed {
                        let _ = reply.send(Err(SourceError::NotSent(
                            "ticketd could not confirm that the previous source extension process stopped. Quit and restart ticketd before retrying".into(),
                        )));
                        continue;
                    }
                    if crashes.len() >= CRASH_LIMIT {
                        let _ = reply.send(Err(SourceError::ExtensionCrashLimit));
                        continue;
                    }
                    if consecutive_timeouts >= TIMEOUT_LIMIT {
                        let _ = reply.send(Err(SourceError::ExtensionTimeoutLimit));
                        continue;
                    }
                    let mut control = CallControl {
                        refresh: refresh.as_ref(),
                        closing: &mut closing,
                        deadline: request.deadline.map(Instant::from_std),
                        source_id: id.as_deref(),
                        approval: definition.approval.as_ref(),
                        sent: false,
                    };
                    let session_limits = read_limits();
                    let result = serve(
                        &mut active,
                        &definition,
                        &request,
                        session_limits,
                        &mut control,
                        &diagnostics,
                        (admission, running),
                    ).await;
                    let sent = control.sent;
                    let result = match result {
                        Err(Fault::Retired) => {
                            close.send_replace(Close::Retired);
                            Err(Fault::Retired.into())
                        }
                        Ok(CallOutcome::Completed(result)) => {
                            consecutive_timeouts = 0;
                            result
                        }
                        Ok(CallOutcome::NotSent(error)) => Err(error),
                        Ok(CallOutcome::InvalidHandshake(error)) => {
                            confirmed &= stop(&mut active, running).await;
                            Err(error)
                        }
                        Ok(CallOutcome::Canceled) => Err(Fault::Canceled.into()),
                        Ok(CallOutcome::TimedOut) => {
                            consecutive_timeouts += 1;
                            if consecutive_timeouts >= TIMEOUT_LIMIT {
                                confirmed &= stop(&mut active, running).await;
                            }
                            Err(Fault::Timeout.into())
                        }
                        Err(fault) => {
                            if fault.counts_as_crash() {
                                record_crash(&mut crashes);
                            }
                            if matches!(fault, Fault::Timeout) {
                                consecutive_timeouts += 1;
                            }
                            confirmed &= stop(&mut active, running).await;
                            Err(fault.into())
                        }
                    };
                    idle_at = Instant::now() + session_limits.idle;
                    let result = match result {
                        Err(error)
                            if (!request.publishing
                                || !sent
                                || matches!(error, SourceError::RefreshCanceled))
                                && let Some(retired) =
                                    retirement_error(definition.approval.as_ref(), *closing.borrow()) =>
                        {
                            Err(if request.publishing && sent {
                                SourceError::PublicationUnconfirmed(Box::new(retired))
                            } else {
                                retired
                            })
                        }
                        Err(error) if request.publishing && !sent && !error.ruled_out_creation() => {
                            Err(SourceError::NotSent(error.to_string()))
                        }
                        result => result,
                    };
                    let _ = reply.send(result);
                }
                None => break,
            },
            _ = sleep_until(idle_at), if active.is_some() => confirmed &= stop(&mut active, running).await,
            _ = poll.tick(), if active.is_some() => {
                if active.as_mut().is_some_and(|process| process.child.try_wait().is_ok_and(|exit| exit.is_some())) {
                    record_crash(&mut crashes);
                    confirmed &= stop(&mut active, running).await;
                }
            }
        }
    }
    confirmed & stop(&mut active, running).await
}

async fn wait_for_close(closing: &mut watch::Receiver<Close>) {
    let _ = closing.wait_for(|closed| *closed != Close::Open).await;
}

async fn monitor_approvals(state: std::sync::Weak<Mutex<State>>) {
    let mut poll = interval(APPROVAL_POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        poll.tick().await;
        let Some(state) = state.upgrade() else {
            return;
        };
        let _ = tokio::task::spawn_blocking(move || observe_retirements(&state, true)).await;
    }
}

fn observe_retirements(state: &Mutex<State>, running_only: bool) {
    let mut approvals = HashMap::new();
    {
        let state = state.lock().unwrap_or_else(|error| error.into_inner());
        for (key, session) in &state.connections {
            if let Some(approval) = &session.approval
                && *session.closing.borrow() == Close::Open
                && (!running_only || session.running.load(Ordering::Relaxed))
            {
                let (_, sessions) = approvals
                    .entry(key.launch.clone())
                    .or_insert_with(|| (approval.clone(), Vec::new()));
                sessions.push(session.closing.clone());
            }
        }
    }
    for (approval, sessions) in approvals.into_values() {
        // Inspect the record for the exact approval identified above. A
        // previously read catalog snapshot could mark a newer session stale.
        if matches!(approval.status(), Ok(ApprovalStatus::Retired)) {
            for closing in sessions {
                closing.send_if_modified(|current| {
                    if *current == Close::Open {
                        *current = Close::Retired;
                        true
                    } else {
                        false
                    }
                });
            }
        }
    }
}

async fn verify_launch(definition: &Definition) -> Result<Option<File>, SourceError> {
    if !definition.launch.is_installed() && definition.approval.is_none() {
        return Ok(None);
    }
    let definition = definition.clone();
    tokio::task::spawn_blocking(move || {
        definition.launch.verify_trust()?;
        definition.approval.as_ref().map(Approval::lock).transpose()
    })
    .await
    .map_err(|_| SourceError::NotSent("could not verify the source extension".into()))?
}

async fn idle_stdout(active: &mut Option<Process>) -> Fault {
    let Some(process) = active.as_mut() else {
        return std::future::pending().await;
    };
    match process.stdout.read().await {
        Ok(_) => Fault::Framing("unexpected source extension stdout".into()),
        Err(fault) => fault,
    }
}

fn record_crash(crashes: &mut VecDeque<Instant>) {
    let now = Instant::now();
    while crashes
        .front()
        .is_some_and(|first| now.duration_since(*first) > CRASH_WINDOW)
    {
        crashes.pop_front();
    }
    crashes.push_back(now);
}

async fn stop(active: &mut Option<Process>, running: &AtomicBool) -> bool {
    running.store(false, Ordering::Relaxed);
    match active.take() {
        Some(process) => process.shutdown().await,
        None => true,
    }
}

struct SessionDiagnostics {
    redactions: Redactions,
    log: Option<Arc<ExtensionLog>>,
}

enum CallOutcome {
    Completed(Result<Value, SourceError>),
    NotSent(SourceError),
    InvalidHandshake(SourceError),
    Canceled,
    TimedOut,
}

async fn serve(
    active: &mut Option<Process>,
    definition: &Definition,
    request: &EncodedRequest,
    limits: Limits,
    control: &mut CallControl<'_>,
    diagnostics: &SessionDiagnostics,
    (admission, running): (Option<File>, &AtomicBool),
) -> Result<CallOutcome, Fault> {
    let connection = control.source_id.is_some();
    if let Err(error) = check_publication_deadline(request.deadline) {
        return Ok(CallOutcome::NotSent(error));
    }
    if *control.closing.borrow() != Close::Open {
        return Ok(CallOutcome::NotSent(closed_error()));
    }
    let cold_start = active.is_none();
    if cold_start {
        let process = match definition.launch.command().and_then(|command| {
            definition
                .launch
                .redact_environment(&command, &diagnostics.redactions);
            Process::spawn(
                command,
                diagnostics.redactions.clone(),
                diagnostics.log.clone(),
            )
        }) {
            Ok(process) => process,
            Err(error) => return Ok(CallOutcome::NotSent(error)),
        };
        *active = Some(process);
        running.store(true, Ordering::Relaxed);
    }
    // Admission covers process start only. Pipes can block, and approval writers
    // must be able to retire a session even if its program stops reading.
    drop(admission);
    if cold_start && connection {
        // Request IDs are unique within a subprocess, including this handshake.
        let hello = Request {
            jsonrpc: JsonRpc::V2,
            id: 0,
            call: describe(CONTRACT_VERSIONS),
        };
        let mut frame =
            serde_json::to_vec(&hello).map_err(|error| Fault::Protocol(error.to_string()))?;
        frame.push(b'\n');
        if let Some(process) = active.as_mut() {
            let response = process
                .exchange(hello.id, &frame, limits.budget(true), control)
                .await;
            // Sending describe says nothing about sending a later publication.
            control.sent = false;
            let response = match response? {
                Exchange::Response(response) => response,
                Exchange::Canceled => return Err(Fault::Canceled),
                Exchange::TimedOut => return Err(Fault::Timeout),
            };
            let checked = response.and_then(|value| {
                let description = parse_handshake(&definition.launch, value)?;
                if definition.cached.as_deref() != Some(&description) {
                    return Err(SourceError::Protocol(
                        "the extension description changed; link its folder again".into(),
                    ));
                }
                Ok(())
            });
            if let Err(error) = checked {
                return Ok(CallOutcome::InvalidHandshake(error));
            }
        }
    }
    if let Err(error) = check_publication_deadline(request.deadline) {
        return Ok(CallOutcome::NotSent(error));
    }
    let Some(process) = active.as_mut() else {
        return Err(Fault::Crash);
    };
    let outcome = process
        .exchange(
            request.id,
            &request.frame,
            limits.budget(!connection),
            control,
        )
        .await?;
    Ok(match outcome {
        Exchange::Response(result) => CallOutcome::Completed(result.map_err(|error| {
            // A process can make further tracker calls after creating the issue.
            // Only explicit mutation evidence can settle its attempt as failed.
            if request.publishing
                && error.ruled_out_creation()
                && !matches!(error, SourceError::NotSent(_) | SourceError::Rejected(_))
            {
                SourceError::PublicationUnconfirmed(Box::new(error))
            } else {
                error
            }
        })),
        Exchange::Canceled => CallOutcome::Canceled,
        Exchange::TimedOut => CallOutcome::TimedOut,
    })
}

fn describe(versions: &[u32]) -> Call<'_> {
    Call::Describe {
        contract_versions: versions.into(),
        pid: std::process::id(),
    }
}

fn parse_handshake(launch: &Launch, response: Value) -> Result<Description, SourceError> {
    check_description_fields(&response)?;
    let hello: Description = serde_json::from_value(response)
        .map_err(|error| SourceError::Protocol(format!("invalid description: {error}")))?;
    validate_handshake(launch, &hello)?;
    Ok(hello)
}

fn check_description_fields(response: &Value) -> Result<(), SourceError> {
    if response["description"]["schema"]["fields"]
        .as_array()
        .is_some_and(|fields| {
            fields.iter().any(|field| {
                field["type"].as_str().is_some_and(|kind| {
                    !matches!(kind, "text" | "multi_select" | "link" | "secret")
                })
            })
        })
    {
        return Err(SourceError::Protocol(
            "the source extension uses a settings field type that needs a newer ticketd".into(),
        ));
    }
    Ok(())
}

pub(super) fn validate_handshake(launch: &Launch, hello: &Description) -> Result<(), SourceError> {
    if hello.contract_version != Some(CONTRACT_VERSION)
        || !hello.contract_versions.contains(&CONTRACT_VERSION)
    {
        return Err(SourceError::Protocol(format!(
            "extension '{}' supports {:?} and selected {:?}; ticketd supports {:?}",
            launch.manifest.id, hello.contract_versions, hello.contract_version, CONTRACT_VERSIONS
        )));
    }
    let descriptor = &hello
        .description
        .as_ref()
        .ok_or_else(|| {
            SourceError::Protocol("the extension did not provide its description".into())
        })?
        .descriptor;
    if descriptor.provider != launch.manifest.id
        || descriptor.contract_version != CONTRACT_VERSION
        || hello.version != launch.manifest.version
        || descriptor.name.trim().is_empty()
    {
        return Err(SourceError::Protocol(
            "the extension description does not match its manifest and negotiated contract".into(),
        ));
    }
    Ok(())
}

fn retirement_error(approval: Option<&Approval>, close: Close) -> Option<SourceError> {
    approval
        .filter(|_| close == Close::Retired)
        .map(Approval::retired_error)
}

fn closed_error() -> SourceError {
    SourceError::NotSent("the source extension session has stopped".into())
}

fn disconnected() -> SourceError {
    SourceError::Unavailable("the source extension host stopped during the request".into())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn host_runtime_exits_while_a_blocking_worker_is_stalled() {
        let runtime = Runtime::start().unwrap();
        let (started, running) = blocking::sync_channel(1);
        let (release, blocked) = blocking::sync_channel::<()>(1);
        let worker = runtime.handle.spawn_blocking(move || {
            started.send(()).unwrap();
            let _ = blocked.recv();
        });
        running.recv_timeout(Duration::from_secs(3)).unwrap();

        runtime.sessions.send(Vec::new()).unwrap();
        let (joined, finished) = blocking::sync_channel(1);
        let join = thread::spawn(move || {
            joined.send(runtime.thread.join()).unwrap();
        });
        let exited = finished.recv_timeout(Duration::from_secs(3));
        drop(release);
        join.join().unwrap();
        exited.unwrap().unwrap();
        drop(worker);
    }

    #[test]
    fn a_waiting_refresh_can_cancel_while_the_connection_is_busy() {
        let runtime = Runtime::start().unwrap();
        let (sender, _messages) = mpsc::channel(1);
        let (_close, closing) = watch::channel(Close::Open);
        let endpoint = Endpoint {
            serial: Arc::default(),
            runtime: runtime.handle.clone(),
            closing,
            sender,
            redactions: Redactions::default(),
        };
        let active = endpoint.acquire(None, None).unwrap();
        let waiting = RefreshControl::default();
        let barrier = std::sync::Barrier::new(2);
        thread::scope(|scope| {
            let (ready, result) = blocking::sync_channel(1);
            let barrier = &barrier;
            let endpoint = &endpoint;
            let waiting = &waiting;
            scope.spawn(move || {
                barrier.wait();
                let _ = ready.send(endpoint.acquire(Some(waiting), None));
            });
            barrier.wait();
            waiting.cancel();
            let canceled = result.recv_timeout(Duration::from_secs(3));
            drop(active);
            assert!(matches!(canceled, Ok(Err(SourceError::RefreshCanceled))));
        });
        assert!(endpoint.acquire(None, None).is_ok());
        runtime.sessions.send(Vec::new()).unwrap();
        runtime.thread.join().unwrap();
    }
}
