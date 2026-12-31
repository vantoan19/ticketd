//! Synchronous adapter calls backed by asynchronous, connection-scoped pipes.
//! A single runtime thread serves the whole registry and owns no Workspace.

use crate::keys::Redactions;

use std::{
    collections::{HashMap, HashSet, VecDeque},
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
    task::{JoinHandle, JoinSet},
    time::{Instant, interval, sleep_until, timeout},
};

use super::{
    super::{ExtensionLifecycleFailure, contract::check_publication_deadline},
    CONTRACT_VERSION, Launch, RefreshControl, SourceError,
    logs::ExtensionLog,
    process::{
        CallBudget, CallControl, EXIT_POLL, Exchange, Fault, LINE_LIMIT, Process, ShutdownError,
    },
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
    #[cfg(test)]
    pub observe_approvals: bool,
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
            #[cfg(test)]
            observe_approvals: true,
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
    shutdown_notices_changed: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    runtime: Option<Runtime>,
    stopped: bool,
    connections: HashMap<ConnectionKey, Session>,
    reported_shutdowns: HashSet<Approval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ConnectionKey {
    program: SessionProgram,
    id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SessionProgram {
    Approved(Approval),
    Unregistered(Arc<Launch>),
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
    closing: watch::Sender<Close>,
    running: Arc<AtomicBool>,
    task: Option<JoinHandle<()>>,
    local_retirement: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Close {
    Open,
    Shutdown,
    Retired,
}

#[derive(Clone)]
enum ExitConfirmation {
    Pending,
    Exited,
    Unconfirmed(Arc<ShutdownError>),
}

struct Endpoint {
    serial: Arc<AsyncMutex<()>>,
    runtime: Handle,
    closing: watch::Receiver<Close>,
    stopped: watch::Receiver<ExitConfirmation>,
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
        // The caller owns a blocking adapter interface and may already be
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
        let host = Self::default();
        host.set_limits(limits);
        host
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
        let program = match &definition.approval {
            Some(approval) => SessionProgram::Approved(approval.clone()),
            None => SessionProgram::Unregistered(definition.launch.clone()),
        };
        let key = ConnectionKey {
            program,
            id: id.map(str::to_owned),
        };
        if let Some(approval) = &definition.approval
            && approval.status()? == ApprovalStatus::Retired
        {
            let endpoint = {
                let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                state.connections.get(&key).map(|session| {
                    session.closing.send_replace(Close::Retired);
                    session.endpoint.clone()
                })
            };
            return Err(endpoint.map_or_else(
                || approval.retired_error(),
                |endpoint| self.retirement_result(&endpoint, approval),
            ));
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.stopped {
            return Err(SourceError::NotSent(
                "the source extension host is shutting down".into(),
            ));
        }
        state.connections.retain(|_, session| {
            !matches!(*session.endpoint.stopped.borrow(), ExitConfirmation::Exited)
        });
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
                self.start_approval_monitor(&runtime.handle);
                state.runtime.insert(runtime)
            }
        };
        let (close, closing) = watch::channel(Close::Open);
        let (exited, stopped) = watch::channel(ExitConfirmation::Pending);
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
            let approval = definition.approval.clone();
            let shutdown_notices_changed = self.shutdown_notices_changed.clone();
            async move {
                session(
                    SessionProcess {
                        id,
                        close,
                        approval,
                        running,
                        exited,
                        active: None,
                        shutdown_failure: None,
                        shutdown_notices_changed,
                    },
                    limits,
                    messages,
                    redactions,
                    log,
                )
                .await;
            }
        });
        let endpoint = Arc::new(Endpoint {
            serial: Arc::default(),
            runtime: runtime.handle.clone(),
            closing,
            stopped,
            sender,
            redactions,
        });
        state.connections.insert(
            key,
            Session {
                endpoint: endpoint.clone(),
                closing: close,
                running,
                task: Some(task),
                local_retirement: false,
            },
        );
        Ok(endpoint)
    }

    fn start_approval_monitor(&self, runtime: &Handle) {
        // The receipt test exercises commit-time approval independently of polling.
        #[cfg(test)]
        if !self
            .limits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .observe_approvals
        {
            return;
        }
        runtime.spawn(monitor_approvals(Arc::downgrade(&self.state)));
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
        send: Option<super::super::publication::PublicationSend>,
    ) -> Result<T, SourceError> {
        let (deadline, fence) = send.map_or((None, None), |send| (send.deadline, send.fence));
        if let Some(refresh) = refresh {
            refresh.check()?;
        }
        let mut request = self.encode(call, deadline)?;
        request.fence = fence;
        let publishing = request.publishing;
        let endpoint = self.endpoint(definition, id)?;
        let explain_close = |fallback| {
            let retired = *endpoint.closing.borrow() == Close::Retired;
            if let Some(approval) = &definition.approval
                && retired
            {
                self.retirement_result(&endpoint, approval)
            } else {
                fallback
            }
        };
        let _serial = endpoint.acquire(refresh, deadline).map_err(explain_close)?;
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
            .map_err(|_| explain_close(closed_error()))?;
        let value = result.recv().map_err(|_| {
            let error = explain_close(disconnected());
            if publishing {
                SourceError::PublicationUnconfirmed(Box::new(error))
            } else {
                error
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
            fence: None,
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

    pub(super) async fn next_shutdown_notices(&self) -> Option<Vec<SourceError>> {
        let mut changes = self.shutdown_notices_changed.subscribe();
        loop {
            {
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                if state.stopped {
                    return None;
                }
                let State {
                    connections,
                    reported_shutdowns,
                    ..
                } = &mut *state;
                let mut notices = Vec::new();
                for (key, session) in connections {
                    if let SessionProgram::Approved(approval) = &key.program
                        && !session.local_retirement
                        && let ExitConfirmation::Unconfirmed(error) =
                            &*session.endpoint.stopped.borrow()
                        && !reported_shutdowns.contains(approval)
                    {
                        reported_shutdowns.insert(approval.clone());
                        notices.push(approval.shutdown_notice(error.clone()));
                    }
                }
                if !notices.is_empty() {
                    return Some(notices);
                }
            }
            changes.changed().await.ok()?;
        }
    }

    pub(super) fn commit_registration_change(
        &self,
        previous: Option<&Approval>,
        commit: impl FnOnce() -> Result<(), SourceError>,
    ) -> Result<(), SourceError> {
        let Some(previous) = previous else {
            return commit();
        };
        // A local registration change returns an action-specific result. Mark
        // its sessions before a background observer can publish the same failure.
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        commit()?;
        for (key, session) in &mut state.connections {
            if matches!(&key.program, SessionProgram::Approved(approval) if approval == previous) {
                session.local_retirement = true;
            }
        }
        Ok(())
    }

    fn retire_limit(&self) -> Duration {
        self.limits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retire
    }

    fn retirement_result(&self, endpoint: &Endpoint, approval: &Approval) -> SourceError {
        match wait_for_exit_confirmation(
            &endpoint.runtime,
            vec![endpoint.stopped.clone()],
            self.retire_limit(),
        ) {
            Ok(()) => approval.retired_error(),
            Err(error) => approval.shutdown_error(error),
        }
    }

    pub(super) fn recorded_shutdown_error(
        &self,
        approval: &Approval,
        id: Option<&str>,
    ) -> Option<SourceError> {
        let key = ConnectionKey {
            program: SessionProgram::Approved(approval.clone()),
            id: id.map(str::to_owned),
        };
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if let ExitConfirmation::Unconfirmed(error) =
            &*state.connections.get(&key)?.endpoint.stopped.borrow()
        {
            return Some(approval.shutdown_error(error.clone()));
        }
        None
    }

    pub(super) fn retire(&self, approval: &Approval) -> Result<(), Arc<ShutdownError>> {
        let (runtime, retired) = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let mut runtime = None;
            let retired: Vec<_> = state
                .connections
                .iter()
                .filter(|(key, _)| matches!(&key.program, SessionProgram::Approved(current) if current == approval))
                .map(|(_, session)| {
                    session.closing.send_replace(Close::Retired);
                    runtime.get_or_insert_with(|| session.endpoint.runtime.clone());
                    session.endpoint.stopped.clone()
                })
                .collect();
            (runtime, retired)
        };
        match runtime {
            Some(runtime) => wait_for_exit_confirmation(&runtime, retired, self.retire_limit()),
            None => Ok(()),
        }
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
        self.shutdown_notices_changed.send_replace(());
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
    fence: Option<super::super::publication::PublicationFence>,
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

struct SessionProcess {
    id: Option<String>,
    close: watch::Sender<Close>,
    approval: Option<Approval>,
    running: Arc<AtomicBool>,
    exited: watch::Sender<ExitConfirmation>,
    active: Option<Process>,
    shutdown_failure: Option<Arc<ShutdownError>>,
    shutdown_notices_changed: watch::Sender<()>,
}

impl SessionProcess {
    async fn stop(&mut self, retire_limit: Duration) {
        let Some(process) = self.active.take() else {
            return;
        };
        if let Err(error) = timeout(retire_limit, process.shutdown())
            .await
            .unwrap_or(Err(ShutdownError::Deadline))
        {
            let error = Arc::new(error);
            let explanation = self.approval.as_ref().and_then(|approval| {
                (*self.close.borrow() == Close::Retired)
                    .then(|| approval.shutdown_error(error.clone()))
            });
            tracing::error!(
                source_id = self.id.as_deref().unwrap_or_default(),
                error_kind = error.kind(),
                error = %error,
                recovery = explanation.as_ref().map(tracing::field::display),
                "could not confirm source extension shutdown"
            );
            self.shutdown_failure.get_or_insert(error);
            self.report_exit();
            self.shutdown_notices_changed.send_replace(());
        } else {
            self.running.store(false, Ordering::Relaxed);
        }
    }

    fn report_exit(&self) {
        let confirmation = self
            .shutdown_failure
            .as_ref()
            .map_or(ExitConfirmation::Exited, |error| {
                ExitConfirmation::Unconfirmed(error.clone())
            });
        self.exited.send_replace(confirmation);
    }

    async fn finish_retirement(&mut self, limit: Duration) -> Option<SourceError> {
        let retired = *self.close.borrow() == Close::Retired;
        if !retired {
            return None;
        }
        self.stop(limit).await;
        // The batch consuming this reply can now read the same outcome.
        self.report_exit();
        let approval = self.approval.as_ref()?;
        Some(self.shutdown_failure.as_ref().map_or_else(
            || approval.retired_error(),
            |error| approval.shutdown_error(error.clone()),
        ))
    }
}

async fn session(
    mut child: SessionProcess,
    limits: Arc<Mutex<Limits>>,
    mut messages: mpsc::Receiver<Message>,
    redactions: Redactions,
    log: Option<Arc<ExtensionLog>>,
) {
    let mut closing = child.close.subscribe();
    let read_limits = || *limits.lock().unwrap_or_else(|error| error.into_inner());
    let diagnostics = SessionDiagnostics { redactions, log };
    let mut idle_at = Instant::now() + read_limits().idle;
    let mut poll = interval(EXIT_POLL);
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut crashes = VecDeque::new();
    let mut consecutive_timeouts: usize = 0;
    loop {
        tokio::select! {
            biased;
            _ = wait_for_close(&mut closing) => break,
            fault = idle_stdout(&mut child.active), if child.active.is_some() => {
                if fault.counts_as_crash() {
                    record_crash(&mut crashes);
                }
                if matches!(fault, Fault::Framing(_)) {
                    tracing::debug!(
                        source_id = child.id.as_deref().unwrap_or_default(),
                        error_kind = SourceError::from(fault).code(),
                        "source extension closed after unexpected idle output"
                    );
                }
                child.stop(read_limits().retire).await;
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
                        _ = wait_for_close(&mut closing) => Err(Fault::Approval(closed_error())),
                        verified = verify_launch(&definition, child.active.is_none()) => verified,
                    };
                    let admission = match admission {
                        Ok(admission) => admission,
                        Err(fault) => {
                            if matches!(fault, Fault::Retired) {
                                child.close.send_replace(Close::Retired);
                            }
                            child.stop(read_limits().retire).await;
                            let error = child.finish_retirement(read_limits().retire).await
                                .unwrap_or_else(|| fault.into());
                            let error = if request.publishing && !error.ruled_out_creation() {
                                SourceError::NotSent(error.to_string())
                            } else {
                                error
                            };
                            let _ = reply.send(Err(error));
                            continue;
                        }
                    };
                    if let Some(error) = &child.shutdown_failure {
                        let _ = reply.send(Err(SourceError::shutdown_unconfirmed(
                            ExtensionLifecycleFailure::ShutdownUnconfirmed,
                            "ticketd could not confirm that the previous source extension process stopped",
                            error.clone(),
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
                        source_id: child.id.as_deref(),
                        approval: definition.approval.as_ref(),
                        fence: request.fence.as_ref(),
                        sent: false,
                    };
                    let session_limits = read_limits();
                    let result = serve(
                        &mut child.active,
                        &definition,
                        &request,
                        session_limits,
                        &mut control,
                        &diagnostics,
                        (admission, &child.running),
                    ).await;
                    let sent = control.sent;
                    // Approval can be retired between two writes of the same
                    // frame. A late refusal is not proof that nothing escaped.
                    let incomplete = request.publishing && sent && result.is_err();
                    let result = match result {
                        Err(Fault::Retired) => {
                            child.close.send_replace(Close::Retired);
                            Err(Fault::Retired.into())
                        }
                        Ok(CallOutcome::Completed(result)) => {
                            consecutive_timeouts = 0;
                            result
                        }
                        Ok(CallOutcome::NotSent(error)) => Err(error),
                        Ok(CallOutcome::InvalidHandshake(error)) => {
                            child.stop(read_limits().retire).await;
                            Err(error)
                        }
                        Ok(CallOutcome::Canceled) => Err(Fault::Canceled.into()),
                        Ok(CallOutcome::TimedOut) => {
                            consecutive_timeouts += 1;
                            if consecutive_timeouts >= TIMEOUT_LIMIT {
                                child.stop(read_limits().retire).await;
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
                            child.stop(read_limits().retire).await;
                            Err(fault.into())
                        }
                    };
                    idle_at = Instant::now() + session_limits.idle;
                    let result = if let Some(error) = child.finish_retirement(read_limits().retire).await
                        && (!request.publishing
                            || !sent
                            || matches!(result, Err(SourceError::RefreshCanceled)))
                    {
                        Err(if request.publishing && sent {
                            SourceError::PublicationUnconfirmed(Box::new(error))
                        } else {
                            error
                        })
                    } else {
                        result.map_err(|error| {
                            if incomplete && error.ruled_out_creation() {
                                SourceError::PublicationUnconfirmed(Box::new(error))
                            } else if request.publishing && !sent && !error.ruled_out_creation() {
                                SourceError::NotSent(error.to_string())
                            } else {
                                error
                            }
                        })
                    };
                    let _ = reply.send(result);
                }
                None => break,
            },
            _ = sleep_until(idle_at), if child.active.is_some() => child.stop(read_limits().retire).await,
            _ = poll.tick(), if child.active.is_some() => {
                if child.active.as_mut().is_some_and(|process| process.child.try_wait().is_ok_and(|exit| exit.is_some())) {
                    record_crash(&mut crashes);
                    child.stop(read_limits().retire).await;
                }
            }
        }
    }
    child.stop(read_limits().retire).await;
    child.report_exit();
}

fn wait_for_exit_confirmation(
    runtime: &Handle,
    sessions: Vec<watch::Receiver<ExitConfirmation>>,
    limit: Duration,
) -> Result<(), Arc<ShutdownError>> {
    if sessions
        .iter()
        .all(|session| matches!(*session.borrow(), ExitConfirmation::Exited))
    {
        return Ok(());
    }
    let deadline = std::time::Instant::now() + limit;
    let count = sessions.len();
    let (done, result) = blocking::channel();
    let waiting = runtime.spawn(async move {
        let mut children = JoinSet::new();
        for mut stopped in sessions {
            children.spawn(async move {
                let confirmation = stopped
                    .wait_for(|state| !matches!(state, ExitConfirmation::Pending))
                    .await;
                match confirmation.as_deref() {
                    Ok(ExitConfirmation::Exited) => Ok(()),
                    Ok(ExitConfirmation::Unconfirmed(error)) => Err(error.clone()),
                    Ok(ExitConfirmation::Pending) | Err(_) => {
                        Err(Arc::new(ShutdownError::HostStopped))
                    }
                }
            });
        }
        while let Some(report) = children.join_next().await {
            if done
                .send(report.unwrap_or_else(|_| Err(Arc::new(ShutdownError::HostStopped))))
                .is_err()
            {
                break;
            }
        }
    });
    let mut failure = None;
    for _ in 0..count {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        match result.recv_timeout(remaining) {
            Ok(Ok(())) => (),
            Ok(Err(error)) => {
                failure.get_or_insert(error);
            }
            Err(error) => {
                failure.get_or_insert_with(|| {
                    Arc::new(match error {
                        blocking::RecvTimeoutError::Timeout => ShutdownError::Deadline,
                        blocking::RecvTimeoutError::Disconnected => ShutdownError::HostStopped,
                    })
                });
                break;
            }
        }
    }
    waiting.abort();
    failure.map_or(Ok(()), Err)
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
            if let SessionProgram::Approved(approval) = &key.program
                && *session.closing.borrow() == Close::Open
                && (!running_only || session.running.load(Ordering::Relaxed))
            {
                approvals
                    .entry(approval.clone())
                    .or_insert_with(Vec::new)
                    .push(session.closing.clone());
            }
        }
    }
    for (approval, sessions) in approvals {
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

async fn verify_launch(definition: &Definition, cold: bool) -> Result<Option<File>, Fault> {
    if !definition.launch.is_installed() && definition.approval.is_none() {
        return Ok(None);
    }
    let definition = definition.clone();
    tokio::task::spawn_blocking(move || {
        definition.launch.verify_trust().map_err(Fault::Approval)?;
        match definition.approval {
            Some(approval) if cold => approval
                .lock_current()
                .map_err(Fault::Approval)?
                .map(Some)
                .ok_or(Fault::Retired),
            _ => Ok(None),
        }
    })
    .await
    .map_err(|_| {
        Fault::Approval(SourceError::NotSent(
            "could not verify the source extension".into(),
        ))
    })?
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
            // Only the work request can consume its transport authorization.
            let fence = control.fence.take();
            let response = process
                .exchange(hello.id, &frame, limits.budget(true), control, false)
                .await;
            control.fence = fence;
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
            request.publishing,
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
    fn exit_confirmation_waits_for_other_children_after_a_shutdown_failure() {
        let runtime = Runtime::start().unwrap();
        let handle = &runtime.handle;
        let cause = Arc::new(ShutdownError::ReapDeadline);
        let (_failed, failed) = watch::channel(ExitConfirmation::Unconfirmed(cause.clone()));
        let (exit, pending) = watch::channel(ExitConfirmation::Pending);
        thread::scope(|scope| {
            let (done, result) = blocking::sync_channel(1);
            scope.spawn(move || {
                done.send(wait_for_exit_confirmation(
                    handle,
                    vec![failed, pending],
                    Duration::from_secs(3),
                ))
                .unwrap();
            });

            let premature = result.recv_timeout(Duration::from_millis(500));
            exit.send_replace(ExitConfirmation::Exited);
            assert!(
                matches!(premature, Err(blocking::RecvTimeoutError::Timeout)),
                "{premature:?}"
            );
            let error = result
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap_err();
            assert!(Arc::ptr_eq(&error, &cause), "{error}");
        });
        runtime.sessions.send(Vec::new()).unwrap();
        runtime.thread.join().unwrap();
    }

    #[test]
    fn exit_confirmation_keeps_a_shutdown_failure_if_another_child_remains_pending() {
        let runtime = Runtime::start().unwrap();
        let cause = Arc::new(ShutdownError::ReapDeadline);
        let (_running, pending) = watch::channel(ExitConfirmation::Pending);
        let (_failed, failed) = watch::channel(ExitConfirmation::Unconfirmed(cause.clone()));
        let limit = Duration::from_millis(500);
        let started = std::time::Instant::now();
        let error =
            wait_for_exit_confirmation(&runtime.handle, vec![pending, failed], limit).unwrap_err();
        assert!(started.elapsed() >= limit);
        assert!(Arc::ptr_eq(&error, &cause), "{error}");
        runtime.sessions.send(Vec::new()).unwrap();
        runtime.thread.join().unwrap();
    }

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
        let (_exit, stopped) = watch::channel(ExitConfirmation::Pending);
        let endpoint = Endpoint {
            serial: Arc::default(),
            runtime: runtime.handle.clone(),
            closing,
            stopped,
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
