//! Owns the process tree, and all three pipes, on the host runtime.

use crate::keys::Redactions;

use std::{
    io,
    pin::Pin,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    time::Duration,
};

use serde_json::Value;
use ticketd_process::{Frame, FrameBuffer, Overflow, OwnedChild};
use tokio::{
    io::{AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::{ChildStdout, Command},
    sync::{Notify, mpsc, watch},
    task::JoinHandle,
    time::{Instant, Interval, interval, sleep, sleep_until, timeout},
};

use super::super::{RefreshControl, RefreshProgress, SourceError};
use super::{
    logs::ExtensionLog,
    wire::{
        CancelMethod, CancelNotification, CancelParams, Failure, JsonRpc, ProgressMethod,
        ProgressParams, REQUEST_CANCELED, Response, RpcError, RpcErrorExt, Success,
    },
};

use super::{host::Close, registry::Approval};

#[cfg(windows)]
mod windows_stdin;
#[cfg(unix)]
use tokio::process::ChildStdin as ExtensionStdin;
#[cfg(windows)]
use windows_stdin::WindowsStdin as ExtensionStdin;

pub(super) use super::wire::LINE_LIMIT;
const STDERR_LIMIT: usize = 16 * 1024;
const STDERR_QUEUE: usize = 256;
const STDERR_BATCH: usize = 16;
const EOF_GRACE: Duration = Duration::from_millis(150);
#[cfg(unix)]
const TERMINATE_GRACE: Duration = Duration::from_millis(150);
const PASSWORD_COMMAND_LIMIT: Duration = Duration::from_secs(5);
const REAP_LIMIT: Duration = Duration::from_secs(1);
pub(super) const EXIT_POLL: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error)]
pub(super) enum ShutdownError {
    #[error("the shutdown deadline elapsed")]
    Deadline,
    #[error("the host stopped before reporting process exit")]
    HostStopped,
    #[error("the process tree did not exit before the reaping deadline")]
    ReapDeadline,
    #[error("could not terminate the process tree: {0}")]
    Terminate(#[source] io::Error),
    #[error("could not reap the process tree: {0}")]
    Reap(#[source] io::Error),
}

impl ShutdownError {
    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Deadline => "shutdown_deadline",
            Self::HostStopped => "host_stopped",
            Self::ReapDeadline => "reap_deadline",
            Self::Terminate(_) => "terminate",
            Self::Reap(_) => "reap",
        }
    }
}

pub(super) enum Fault {
    Crash,
    Framing(String),
    Protocol(String),
    Timeout,
    NotSent,
    Canceled,
    Retired,
    Approval(SourceError),
}

/// A completed or cooperatively canceled RPC exchange on a healthy process.
pub(super) enum Exchange {
    Response(Result<Value, SourceError>),
    Canceled,
    TimedOut,
}

impl Fault {
    pub(super) fn counts_as_crash(&self) -> bool {
        matches!(self, Self::Crash | Self::Framing(_))
    }
}

impl From<Fault> for SourceError {
    fn from(fault: Fault) -> Self {
        match fault {
            Fault::Crash => Self::Unavailable("the source extension process exited".into()),
            Fault::Framing(message) => Self::Unavailable(message),
            Fault::Protocol(message) => Self::Protocol(message),
            Fault::Timeout => Self::Unavailable("the source extension request timed out".into()),
            Fault::NotSent => {
                Self::NotSent("the source extension request expired before sending".into())
            }
            Fault::Retired | Fault::Canceled => Self::RefreshCanceled,
            Fault::Approval(error) => error,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CallBudget {
    pub soft: Duration,
    pub hard: Duration,
    pub grace: Duration,
}

pub(super) struct CallControl<'a> {
    pub refresh: Option<&'a RefreshControl>,
    pub closing: &'a mut watch::Receiver<Close>,
    pub deadline: Option<Instant>,
    pub source_id: Option<&'a str>,
    pub approval: Option<&'a Approval>,
    pub fence: Option<&'a super::super::publication::PublicationFence>,
    pub sent: bool,
}

impl CallControl<'_> {
    async fn canceled(&mut self, publishing: bool) -> Fault {
        tokio::select! {
            closed = self.closing.wait_for(|closed| *closed != Close::Open) => {
                if publishing && closed.is_ok_and(|closed| *closed == Close::Retired) {
                    Fault::Retired
                } else {
                    Fault::Canceled
                }
            },
            _ = async {
                if let Some(refresh) = self.refresh {
                    refresh.canceled().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => Fault::Canceled,
        }
    }
}

enum Inbound {
    Progress(RefreshProgress),
    Reply(Response<Value>),
}

#[derive(Default)]
enum Present<T> {
    #[default]
    Absent,
    Value(T),
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Present<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::Value)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct InboundEnvelope {
    jsonrpc: JsonRpc,
    #[serde(default)]
    id: Present<u64>,
    #[serde(default)]
    result: Present<Value>,
    #[serde(default)]
    error: Present<RpcError>,
    #[serde(default)]
    method: Present<ProgressMethod>,
    #[serde(default)]
    params: Present<ProgressParams>,
}

pub(super) struct Process<Stdin = ExtensionStdin> {
    pub child: OwnedChild,
    stdin: Option<Stdin>,
    pub stdout: Lines,
    redactions: Redactions,
    stderr_bytes: Arc<AtomicUsize>,
    drain: JoinHandle<()>,
    log_writer: Option<JoinHandle<()>>,
}

impl Process {
    pub(super) fn spawn(
        mut command: Command,
        redactions: Redactions,
        log: Option<Arc<ExtensionLog>>,
    ) -> Result<Self, SourceError> {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        command.stdin(Stdio::piped());
        #[cfg(windows)]
        let stdin = {
            let (reader, writer) =
                ExtensionStdin::pipe().map_err(|source| SourceError::ExtensionStart {
                    context: "could not open the extension stdin pipe",
                    source,
                })?;
            command.stdin(Stdio::from(reader));
            writer
        };
        let mut child =
            OwnedChild::spawn(command).map_err(|source| SourceError::ExtensionStart {
                context: "could not start the source extension",
                source,
            })?;
        let missing_pipe = || SourceError::NotSent("could not open the extension pipes".into());
        #[cfg(unix)]
        let stdin = child.stdin().ok_or_else(missing_pipe)?;
        let stdout = child.stdout().ok_or_else(missing_pipe)?;
        let mut reader = child.stderr().ok_or_else(missing_pipe)?;
        let stderr_bytes = Arc::new(AtomicUsize::new(0));
        let captured = stderr_bytes.clone();
        let stderr_redactions = redactions.clone();
        let (log_tx, log_writer) = log.map_or((None, None), |sink| {
            let (tx, mut rx) = mpsc::channel::<Vec<u8>>(STDERR_QUEUE);
            let writer = tokio::spawn(async move {
                let mut write_failed = false;
                let mut batch = Vec::new();
                while rx.recv_many(&mut batch, STDERR_BATCH).await != 0 {
                    let bytes = batch.concat();
                    batch.clear();
                    let sink = sink.clone();
                    let failed = !tokio::task::spawn_blocking(move || sink.append(&bytes))
                        .await
                        .is_ok_and(|result| result.is_ok());
                    if failed && !write_failed {
                        tracing::warn!("could not write source extension stderr");
                    }
                    write_failed = failed;
                }
            });
            (Some(tx), Some(writer))
        });
        let drain = tokio::spawn(async move {
            let mut stream = stderr_redactions.stream();
            let mut buffer = [0; 4096];
            loop {
                let (bytes, finished) = match reader.read(&mut buffer).await {
                    Ok(length @ 1..) => (stream.push(&buffer[..length]), false),
                    _ => (stream.finish(), true),
                };
                let count = (captured.load(Ordering::Relaxed) + bytes.len()).min(STDERR_LIMIT);
                captured.store(count, Ordering::Relaxed);
                if let Some(log) = &log_tx
                    && !bytes.is_empty()
                {
                    // The extension must be able to write stderr even while
                    // diagnostic storage is contended or temporarily stalled.
                    let _ = log.try_send(bytes);
                }
                if finished {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            stdin: Some(stdin),
            stdout: Lines {
                reader: BufReader::new(stdout),
                frame: FrameBuffer::default(),
            },
            redactions,
            stderr_bytes,
            drain,
            log_writer,
        })
    }

    #[cfg(test)]
    pub(super) fn with_stdin<Stdin: AsyncWrite + Unpin>(self, stdin: Stdin) -> Process<Stdin> {
        Process {
            child: self.child,
            stdin: Some(stdin),
            stdout: self.stdout,
            redactions: self.redactions,
            stderr_bytes: self.stderr_bytes,
            drain: self.drain,
            log_writer: self.log_writer,
        }
    }
}

impl<Stdin: AsyncWrite + Unpin> Process<Stdin> {
    /// Both deadlines cover writing the request and reading its response.
    pub(super) async fn exchange(
        &mut self,
        id: u64,
        frame: &[u8],
        limits: CallBudget,
        control: &mut CallControl<'_>,
        publishing: bool,
    ) -> Result<Exchange, Fault> {
        if let Some(refresh) = control.refresh {
            refresh.begin_call();
        }
        let started = Instant::now();
        let hard = started + limits.hard;
        let hard = control.deadline.map_or(hard, |deadline| hard.min(deadline));
        let mut deadline = hard.min(started + limits.soft);
        if Instant::now() >= deadline {
            return Err(Fault::NotSent);
        }
        let mut polls = interval(EXIT_POLL);
        let stdin = self.stdin.as_mut().ok_or(Fault::Crash)?;
        let mut sent = 0;
        let approval = control.approval;
        let fence = control.fence;
        while sent < frame.len() {
            // write is cancellation-safe: a deadline before its first
            // successful write proves that this request was never sent.
            let committed = publishing && sent > 0;
            let written = tokio::select! {
                biased;
                fault = control.canceled(false), if !committed => return Err(fault),
                _ = sleep_until(deadline) => Err(Fault::Timeout),
                written = write_request(
                    stdin,
                    &frame[sent..],
                    approval,
                    deadline,
                    fence,
                    sent,
                ) => written,
                _ = watch_for_exit(&mut self.child, &mut polls) => return Err(Fault::Crash),
            };
            let length = match written {
                Err(Fault::Timeout) if sent == 0 => return Err(Fault::NotSent),
                written => written?,
            };
            if length == 0 {
                return Err(Fault::Crash);
            }
            sent += length;
            control.sent = true;
        }
        loop {
            let inbound = tokio::select! {
                biased;
                fault = control.canceled(publishing) => Err(fault),
                _ = sleep_until(deadline) => Err(Fault::Timeout),
                received = self.receive(id, &mut polls) => received,
            };
            match inbound {
                Ok(Inbound::Progress(progress)) => {
                    deadline = hard.min(Instant::now() + limits.soft);
                    if let Some(refresh) = control.refresh {
                        refresh.report(progress);
                    }
                }
                Ok(Inbound::Reply(Response::Success(response))) => {
                    return self.accept_result(response.result);
                }
                Ok(Inbound::Reply(Response::Failure(response))) => {
                    return Ok(Exchange::Response(Err(response
                        .error
                        .into_source_error(&self.redactions, control.source_id))));
                }
                Err(fault @ (Fault::Canceled | Fault::Timeout | Fault::Retired)) => {
                    let retired = matches!(fault, Fault::Retired);
                    let reply = self
                        .cancel_request(id, limits.grace, control.refresh, retired)
                        .await;
                    return match reply {
                        Some(Response::Success(response)) if retired => {
                            self.accept_result(response.result)
                        }
                        Some(_) if matches!(fault, Fault::Timeout) => Ok(Exchange::TimedOut),
                        Some(_) => Ok(Exchange::Canceled),
                        None => Err(fault),
                    };
                }
                Err(fault) => return Err(fault),
            }
        }
    }

    fn accept_result(&self, result: Value) -> Result<Exchange, Fault> {
        if self.redactions.contains_secret(&result) {
            return Err(Fault::Protocol(
                "source extension returned a credential in its result".into(),
            ));
        }
        Ok(Exchange::Response(Ok(result)))
    }

    async fn receive(&mut self, id: u64, polls: &mut Interval) -> Result<Inbound, Fault> {
        let line = tokio::select! {
            biased;
            line = self.stdout.read() => line?,
            _ = watch_for_exit(&mut self.child, polls) => return Err(Fault::Crash),
        };
        let envelope: InboundEnvelope = serde_json::from_slice(&line)
            .map_err(|_| Fault::Framing("unexpected source extension stdout".into()))?;
        match (
            envelope.id,
            envelope.result,
            envelope.error,
            envelope.method,
            envelope.params,
        ) {
            (
                Present::Absent,
                Present::Absent,
                Present::Absent,
                Present::Value(method),
                Present::Value(params),
            ) if params.id == id && params.total.is_none_or(|total| params.completed <= total) => {
                let _ = (envelope.jsonrpc, method);
                Ok(Inbound::Progress(RefreshProgress {
                    completed: params.completed,
                    total: params.total,
                }))
            }
            (
                Present::Value(reply_id),
                Present::Value(result),
                Present::Absent,
                Present::Absent,
                Present::Absent,
            ) if reply_id == id => Ok(Inbound::Reply(Response::Success(Success {
                jsonrpc: envelope.jsonrpc,
                id: reply_id,
                result,
            }))),
            (
                Present::Value(reply_id),
                Present::Absent,
                Present::Value(error),
                Present::Absent,
                Present::Absent,
            ) if reply_id == id => Ok(Inbound::Reply(Response::Failure(Failure {
                jsonrpc: envelope.jsonrpc,
                id: reply_id,
                error,
            }))),
            _ => Err(Fault::Framing("unexpected source extension stdout".into())),
        }
    }

    /// A terminal response means the process has finished the canceled call.
    async fn cancel_request(
        &mut self,
        id: u64,
        grace: Duration,
        control: Option<&RefreshControl>,
        retired_publication: bool,
    ) -> Option<Response<Value>> {
        let stdin = self.stdin.as_mut()?;
        let mut frame = serde_json::to_vec(&CancelNotification {
            jsonrpc: JsonRpc::V2,
            method: CancelMethod::Cancel,
            params: CancelParams { id },
        })
        .ok()?;
        frame.push(b'\n');
        let deadline = Instant::now() + grace;
        let mut polls = interval(EXIT_POLL);
        let written = tokio::select! {
            biased;
            _ = sleep_until(deadline) => return None,
            written = stdin.write_all(&frame) => written,
        };
        // A retiring extension may have sent a receipt before closing stdin.
        if written.is_err() && !retired_publication {
            return None;
        }
        loop {
            let received = tokio::select! {
                biased;
                _ = sleep_until(deadline) => return None,
                received = self.receive(id, &mut polls) => received,
            };
            match received {
                Ok(Inbound::Progress(_)) => continue,
                Ok(Inbound::Reply(response)) => {
                    if let Response::Failure(response) = &response
                        && response.error.code == REQUEST_CANCELED
                        && let Some(control) = control
                    {
                        control.acknowledge();
                    }
                    return Some(response);
                }
                Err(_) => return None,
            }
        }
    }

    pub(super) async fn shutdown(mut self) -> Result<(), ShutdownError> {
        self.stdin.take();
        // Continue draining both pipes while EOF and termination take effect.
        // Output produced during shutdown is never reused by another session.
        let drain_stdout = async {
            let _ = tokio::io::copy(&mut self.stdout.reader, &mut tokio::io::sink()).await;
        };
        let (_, stopped) = tokio::join!(
            timeout(EOF_GRACE + REAP_LIMIT, drain_stdout),
            shutdown_child(&mut self.child),
        );
        if timeout(REAP_LIMIT, &mut self.drain).await.is_err() {
            self.drain.abort();
            let _ = self.drain.await;
        }
        if let Some(mut writer) = self.log_writer.take()
            && timeout(REAP_LIMIT, &mut writer).await.is_err()
        {
            writer.abort();
            let _ = writer.await;
        }
        let captured = self.stderr_bytes.load(Ordering::Relaxed);
        tracing::debug!(
            captured_stderr_bytes = captured,
            confirmed = stopped.is_ok(),
            "source extension shutdown"
        );
        stopped
    }
}

struct WriteReady(Notify);

impl Wake for WriteReady {
    fn wake(self: Arc<Self>) {
        self.0.notify_one();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.notify_one();
    }
}

pub(super) async fn write_request(
    stdin: &mut (impl AsyncWrite + Unpin),
    bytes: &[u8],
    approval: Option<&Approval>,
    deadline: Instant,
    fence: Option<&super::super::publication::PublicationFence>,
    sent: usize,
) -> Result<usize, Fault> {
    let fence = fence.filter(|_| sent == 0);
    if approval.is_none() && fence.is_none() {
        return stdin.write(bytes).await.map_err(|_| Fault::Crash);
    }
    let ready = Arc::new(WriteReady(Notify::new()));
    let waker = Waker::from(ready.clone());
    loop {
        let lock = match approval {
            Some(approval) => {
                let approval = approval.clone();
                Some(
                    tokio::task::spawn_blocking(move || approval.lock_current())
                        .await
                        .map_err(|_| {
                            Fault::Approval(SourceError::Unavailable(
                                "could not check the source extension’s approval".into(),
                            ))
                        })?
                        .map_err(Fault::Approval)?
                        .ok_or(Fault::Retired)?,
                )
            }
            None => None,
        };
        if Instant::now() >= deadline {
            return Err(Fault::Timeout);
        }

        // A single poll hands off only what stdin can accept now. Give up the
        // approval lock before waiting for readiness or a response.
        let mut written = None;
        let mut write = || {
            if Instant::now() >= deadline {
                return false;
            }
            let result = Pin::new(&mut *stdin).poll_write(&mut Context::from_waker(&waker), bytes);
            let accepted = matches!(result, Poll::Ready(Ok(count)) if count > 0);
            written = Some(result);
            accepted
        };
        match fence {
            Some(fence) => fence(None, &mut write).map_err(Fault::Approval)?,
            None => {
                write();
            }
        }
        let written = written.ok_or(Fault::NotSent)?;
        drop(lock);
        match written {
            Poll::Ready(written) => return written.map_err(|_| Fault::Crash),
            Poll::Pending => ready.0.notified().await,
        }
    }
}

async fn watch_for_exit(child: &mut OwnedChild, polls: &mut Interval) {
    loop {
        polls.tick().await;
        if child.try_wait().is_ok_and(|exit| exit.is_some()) {
            return;
        }
    }
}

/// A partial frame survives cancellation of an idle read. Never allocate for
/// the rest of an oversized line, even if it has no newline.
pub(super) struct Lines {
    reader: BufReader<ChildStdout>,
    frame: FrameBuffer,
}

impl Lines {
    pub(super) async fn read(&mut self) -> Result<Vec<u8>, Fault> {
        match self
            .frame
            .read(&mut self.reader, LINE_LIMIT, Overflow::Reject)
            .await
            .map_err(|_| Fault::Crash)?
        {
            Frame::Line(line) => Ok(line),
            Frame::End => Err(Fault::Crash),
            Frame::Incomplete => Err(Fault::Framing(
                "incomplete source extension stdout frame".into(),
            )),
            Frame::Oversized { .. } => Err(Fault::Framing(format!(
                "stdout line exceeds the {LINE_LIMIT}-byte limit"
            ))),
        }
    }
}

pub(in crate::source) fn password_output(args: Vec<String>) -> Result<String, ()> {
    // Keep the blocking adapter interface callable regardless of whether its
    // caller already runs on a Tokio runtime.
    std::thread::Builder::new()
        .name("source-password-command".into())
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| ())?
                .block_on(run_password_command(&args))
        })
        .map_err(|_| ())?
        .join()
        .map_err(|_| ())?
}

async fn run_password_command(args: &[String]) -> Result<String, ()> {
    let (program, arguments) = args.split_first().ok_or(())?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("TICKETD_")
        {
            command.env_remove(key);
        }
    }
    let mut child = OwnedChild::spawn(command).map_err(|_| ())?;
    let stdout = child.stdout().ok_or(())?;
    let mut bytes = Vec::new();
    let result = timeout(PASSWORD_COMMAND_LIMIT, async {
        let mut stdout = stdout.take((super::super::credentials::VALUE_LIMIT + 3) as u64);
        stdout.read_to_end(&mut bytes).await.map_err(|_| ())?;
        if bytes.len() > super::super::credentials::VALUE_LIMIT + 2 {
            return Err(());
        }
        let mut polls = interval(Duration::from_millis(10));
        loop {
            polls.tick().await;
            if let Some(status) = child.try_wait().map_err(|_| ())? {
                return status.success().then_some(()).ok_or(());
            }
        }
    })
    .await;
    if let Err(error) = shutdown_child(&mut child).await {
        tracing::warn!(error_kind = error.kind(), %error, "could not confirm credential command shutdown");
    }
    result.map_err(|_| ())??;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    String::from_utf8(bytes).map_err(|_| ())
}

async fn shutdown_child(child: &mut OwnedChild) -> Result<(), ShutdownError> {
    sleep(EOF_GRACE).await;
    #[cfg(unix)]
    if child.terminate().is_ok() {
        sleep(TERMINATE_GRACE).await;
    }
    let termination = child.start_kill().err();
    match timeout(REAP_LIMIT, child.wait()).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(ShutdownError::Reap(error)),
        Err(_) => Err(termination.map_or(ShutdownError::ReapDeadline, ShutdownError::Terminate)),
    }
}
