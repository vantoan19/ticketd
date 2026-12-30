use std::{
    collections::{HashMap, HashSet},
    fs::File,
    future::{Future, poll_fn},
    io,
    pin::Pin,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};

use rmcp::{
    model::{
        CallToolRequestParams, ClientCapabilities, ClientConfig, ClientJsonRpcMessage,
        ClientRequest, ErrorCode, Implementation, JsonObject, PaginatedRequestParams,
        ProtocolVersion, RequestMetaObject, ServerJsonRpcMessage, ServerNotification, Tool,
    },
    service::{
        ClientInitializeError, ClientLifecycleMode, ClientServiceExt, Peer, RoleClient,
        RunningService,
    },
    transport::{Transport, async_rw::AsyncRwTransport},
};
use ticketd_process::OwnedChild;
use tokio::{
    io::AsyncWrite,
    process::{ChildStdin, ChildStdout},
    sync::{Mutex as AsyncMutex, Notify, OwnedMutexGuard},
};
use uuid::Uuid;

use super::{Fault, programs::Crashes};

const DISPATCH_MARK: &str = "dev.ticketd/dispatch";

type Check = Box<dyn FnMut(&Tool, &mut dyn FnMut() -> bool) -> Result<(), String> + Send>;

pub(super) struct PendingCall {
    id: String,
    gate: Arc<Wire>,
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        self.cancel_before_write();
    }
}

impl PendingCall {
    // Remove the permit and observe whether the first write began under the
    // same lock. A cancelled caller cannot report "not sent" while a writer
    // still has a permit to start sending.
    pub(super) fn cancel_before_write(&self) -> bool {
        let removed = self
            .gate
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.id);
        removed.is_some_and(|mut call| {
            if let Some(waiter) = call.waiter.take() {
                waiter.wake();
            }
            !call.sent
        })
    }

    pub(super) fn params(&self, name: String, input: JsonObject) -> CallToolRequestParams {
        let mut params = CallToolRequestParams::new(name).with_arguments(input);
        let mut meta = RequestMetaObject::default();
        meta.0
            .0
            .insert(DISPATCH_MARK.into(), self.id.clone().into());
        params.meta = Some(meta);
        params
    }
}

struct Admitted {
    tool: Tool,
    deadline: Instant,
    sent: bool,
    check: Option<Check>,
    waiter: Option<Waker>,
}

#[derive(Default)]
struct Catalogue {
    generation: u64,
    tools: Option<Vec<Tool>>,
}

// Keep the lease with the owned child even if startup is cancelled before
// a Session exists or a bounded shutdown cannot confirm the exit.
pub(super) struct RunningChild(Option<(OwnedChild, File, Option<File>)>);

impl RunningChild {
    pub(super) fn new(child: OwnedChild, lease: File, connection_lease: Option<File>) -> Self {
        Self(Some((child, lease, connection_lease)))
    }

    pub(super) fn child(&mut self) -> Option<&mut OwnedChild> {
        self.0.as_mut().map(|(child, _, _)| child)
    }
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        if let Some((mut child, lease, connection_lease)) = self.0.take() {
            super::programs::reap_program(async move {
                let mut failure = None;
                loop {
                    match confirm_exit(&mut child, Duration::ZERO, Duration::from_secs(6)).await {
                        Ok(()) => break,
                        Err(error) => {
                            if failure != Some(error.kind()) {
                                tracing::warn!(error_kind = ?error.kind(), "plugin program exit unconfirmed");
                                failure = Some(error.kind());
                            }
                            tokio::time::sleep(Duration::from_millis(500)).await;
                        }
                    }
                }
                drop(child);
                drop(lease);
                drop(connection_lease);
            });
        }
    }
}

pub(super) struct Wire {
    child: Mutex<RunningChild>,
    approved: Box<dyn Fn() -> Option<File> + Send + Sync>,
    current: Option<Box<dyn Fn(bool) -> bool + Send + Sync>>,
    catalogue: RwLock<Catalogue>,
    calls: Mutex<HashMap<String, Admitted>>,
    pub list_changed: Notify,
    pub stopped: AtomicBool,
    crashed_at: OnceLock<Instant>,
    crashes: Arc<Crashes>,
}

impl Wire {
    pub(super) fn new(
        child: RunningChild,
        crashes: Arc<Crashes>,
        approved: Box<dyn Fn() -> Option<File> + Send + Sync>,
    ) -> Self {
        Self {
            child: Mutex::new(child),
            approved,
            current: None,
            catalogue: RwLock::default(),
            calls: Mutex::default(),
            list_changed: Notify::new(),
            stopped: AtomicBool::new(false),
            crashed_at: OnceLock::new(),
            crashes,
        }
    }

    pub(super) fn with_monitor(mut self, current: Box<dyn Fn(bool) -> bool + Send + Sync>) -> Self {
        self.current = Some(current);
        self
    }

    pub(super) fn approval_current(&self) -> bool {
        !self.crashes.paused() && (self.approved)().is_some()
    }

    pub(super) fn watch_current(&self) -> bool {
        self.current_state(true)
    }

    pub(super) fn approval_generation_current(&self) -> bool {
        self.current_state(false)
    }

    fn current_state(&self, verify_files: bool) -> bool {
        !self.crashes.paused()
            && self
                .current
                .as_ref()
                .map_or_else(|| (self.approved)().is_some(), |check| check(verify_files))
    }

    pub(super) fn mark_crashed(&self) {
        if !self.stopped.load(Ordering::Acquire) {
            self.crashed_at.get_or_init(|| {
                let now = Instant::now();
                self.crashes.record(now);
                now
            });
        }
    }

    pub(super) fn crashed_at(&self) -> Option<Instant> {
        self.crashed_at.get().copied()
    }

    pub(super) fn alive(&self) -> bool {
        !self.stopped.load(Ordering::Acquire)
            && self
                .child
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .child()
                .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    fn take_child(&self) -> RunningChild {
        let mut child = self.child.lock().unwrap_or_else(|error| error.into_inner());
        RunningChild(child.0.take())
    }

    pub(super) fn tools(&self) -> Vec<Tool> {
        self.catalogue
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .tools
            .clone()
            .unwrap_or_default()
    }

    pub(super) fn inventory_generation(&self) -> u64 {
        self.catalogue
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .generation
    }

    pub(super) fn publish_tools(&self, generation: u64, tools: Vec<Tool>) -> bool {
        let mut catalogue = self
            .catalogue
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if catalogue.generation != generation {
            return false;
        }
        catalogue.tools = Some(tools);
        true
    }

    fn invalidate_tools(&self) {
        let mut catalogue = self
            .catalogue
            .write()
            .unwrap_or_else(|error| error.into_inner());
        catalogue.generation = catalogue.generation.wrapping_add(1);
        catalogue.tools = None;
    }

    pub(super) fn admit(
        self: &Arc<Self>,
        name: &str,
        deadline: Instant,
        check: Check,
    ) -> Result<PendingCall, Fault> {
        let tool = self
            .catalogue
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .tools
            .as_ref()
            .and_then(|tools| tools.iter().find(|tool| tool.name == name))
            .cloned()
            .ok_or_else(|| {
                Fault::NotSent("The program has no current listing for this tool.".into())
            })?;
        let id = Uuid::new_v4().to_string();
        self.calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                id.clone(),
                Admitted {
                    tool,
                    deadline,
                    sent: false,
                    check: Some(check),
                    waiter: None,
                },
            );
        Ok(PendingCall {
            id,
            gate: Arc::clone(self),
        })
    }

    fn poll_first_write(
        &self,
        id: &str,
        cx: &mut Context<'_>,
        write: impl FnOnce(&mut Context<'_>) -> Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        let cancelled = || io::Error::other("the call was cancelled before writing");
        let (tool, mut check, deadline) = {
            let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            let entry = calls.get_mut(id).ok_or_else(cancelled)?;
            let check = entry.check.take().ok_or_else(cancelled)?;
            (entry.tool.clone(), check, entry.deadline)
        };
        // Check package approval before entering the caller's permission guards.
        let _approval = (Instant::now() < deadline)
            .then(|| (self.approved)())
            .flatten()
            .ok_or_else(cancelled)?;
        let mut write = Some(write);
        let mut result = None;
        let checked = check(&tool, &mut || {
            let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            let Some(entry) = calls.get_mut(id) else {
                return false;
            };
            let catalogue = self
                .catalogue
                .read()
                .unwrap_or_else(|error| error.into_inner());
            if !self.alive()
                || self.crashes.paused()
                || !catalogue
                    .tools
                    .as_ref()
                    .is_some_and(|tools| tools.contains(&entry.tool))
                || Instant::now() >= deadline
            {
                return false;
            }
            let Some(write) = write.take() else {
                return entry.sent;
            };
            let written = write(cx);
            entry.sent = matches!(written, Poll::Ready(Ok(count)) if count > 0);
            if written.is_pending() {
                entry.waiter = Some(cx.waker().clone());
            }
            result = Some(written);
            entry.sent
        });
        // Preserve progress even if the caller reports a concurrent stop.
        if let Some(Poll::Ready(Ok(count))) = &result
            && *count > 0
        {
            return Poll::Ready(Ok(*count));
        }
        checked.map_err(io::Error::other)?;
        match result {
            Some(Poll::Pending) => {
                let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
                if let Some(entry) = calls.get_mut(id) {
                    entry.check = Some(check);
                    Poll::Pending
                } else {
                    Poll::Ready(Err(cancelled()))
                }
            }
            Some(Poll::Ready(Ok(0))) => Poll::Ready(Err(write_zero())),
            Some(Poll::Ready(result)) => Poll::Ready(result),
            None => Poll::Ready(Err(cancelled())),
        }
    }
}

fn write_zero() -> io::Error {
    io::Error::new(
        io::ErrorKind::WriteZero,
        "the program pipe accepted no bytes",
    )
}

fn disconnected() -> io::Error {
    io::Error::new(io::ErrorKind::NotConnected, "the program pipe is closed")
}

type SharedStdin = Arc<AsyncMutex<Option<ChildStdin>>>;
type StdinGuard = OwnedMutexGuard<Option<ChildStdin>>;

// The SDK uses this writer for protocol error replies emitted by receive().
// Share stdin with ordinary senders so the two cannot interleave frames.
struct ErrorWriter {
    stdin: SharedStdin,
    acquiring: Option<Pin<Box<dyn Future<Output = StdinGuard> + Send>>>,
    frame: Option<StdinGuard>,
}

impl ErrorWriter {
    fn writer(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<&mut Option<ChildStdin>>> {
        if self.frame.is_none() {
            let acquiring = self
                .acquiring
                .get_or_insert_with(|| Box::pin(Arc::clone(&self.stdin).lock_owned()));
            self.frame = Some(std::task::ready!(acquiring.as_mut().poll(cx)));
            self.acquiring = None;
        }
        Poll::Ready(self.frame.as_deref_mut().ok_or_else(disconnected))
    }
}

impl AsyncWrite for ErrorWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let writer = std::task::ready!(self.writer(cx))?;
        let result = std::task::ready!(
            Pin::new(writer.as_mut().ok_or_else(disconnected)?).poll_write(cx, bytes)
        );
        match result {
            Ok(0) if !bytes.is_empty() => {
                writer.take();
                Poll::Ready(Err(write_zero()))
            }
            Err(error) => {
                writer.take();
                Poll::Ready(Err(error))
            }
            Ok(count) => Poll::Ready(Ok(count)),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(frame) = self.frame.as_mut() {
            let stdin = frame.as_mut().ok_or_else(disconnected)?;
            std::task::ready!(Pin::new(stdin).poll_flush(cx))?;
            self.frame = None;
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        std::task::ready!(self.writer(cx))?.take();
        self.frame = None;
        Poll::Ready(Ok(()))
    }
}

struct Frame<W> {
    stdin: OwnedMutexGuard<Option<W>>,
    bytes: Vec<u8>,
    offset: usize,
}

impl<W> Drop for Frame<W> {
    fn drop(&mut self) {
        if self.offset != 0 && self.offset != self.bytes.len() {
            // Never append an unrelated frame after an abandoned prefix.
            self.stdin.take();
        }
    }
}

impl<W: AsyncWrite + Unpin> Frame<W> {
    async fn send(mut self, gate: &Wire, tool_id: Option<&str>) -> io::Result<()> {
        poll_fn(|cx| {
            while self.offset < self.bytes.len() {
                let stdin = self.stdin.as_mut().ok_or_else(disconnected)?;
                let bytes = &self.bytes[self.offset..];
                let mut write = |cx: &mut Context<'_>| Pin::new(&mut *stdin).poll_write(cx, bytes);
                let written = match (self.offset, tool_id) {
                    (0, Some(id)) => {
                        tokio::task::block_in_place(|| gate.poll_first_write(id, cx, write))
                    }
                    _ => write(cx),
                };
                let count = std::task::ready!(written)?;
                if count == 0 {
                    return Poll::Ready(Err(write_zero()));
                }
                self.offset += count;
            }
            Pin::new(self.stdin.as_mut().ok_or_else(disconnected)?).poll_flush(cx)
        })
        .await
    }
}

struct CheckedPipes {
    pipes: AsyncRwTransport<RoleClient, ChildStdout, ErrorWriter>,
    gate: Arc<Wire>,
    stdin: SharedStdin,
}

impl Transport<RoleClient> for CheckedPipes {
    type Error = io::Error;

    fn send(
        &mut self,
        mut item: ClientJsonRpcMessage,
    ) -> impl Future<Output = io::Result<()>> + Send + 'static {
        let tool_id = match &mut item {
            ClientJsonRpcMessage::Request(message) => match &mut message.request {
                ClientRequest::CallToolRequest(request) => Some(
                    request
                        .params
                        .meta
                        .as_mut()
                        .and_then(|meta| meta.0.0.remove(DISPATCH_MARK))
                        .and_then(|value| value.as_str().map(str::to_owned)),
                ),
                _ => None,
            },
            _ => None,
        };
        let stdin = Arc::clone(&self.stdin);
        let gate = Arc::clone(&self.gate);
        async move {
            let tool_id = tool_id
                .map(|id| id.ok_or_else(|| io::Error::other("missing tool call permit")))
                .transpose()?;
            let mut bytes = serde_json::to_vec(&item).map_err(io::Error::other)?;
            bytes.push(b'\n');
            Frame {
                stdin: stdin.lock_owned().await,
                bytes,
                offset: 0,
            }
            .send(&gate, tool_id.as_deref())
            .await
        }
    }

    async fn receive(&mut self) -> Option<ServerJsonRpcMessage> {
        let message = self.pipes.receive().await;
        if message.is_none() {
            self.gate.mark_crashed();
        }

        if matches!(
            &message,
            Some(ServerJsonRpcMessage::Notification(notification))
                if matches!(notification.notification, ServerNotification::ToolListChangedNotification(_))
        ) {
            self.gate.invalidate_tools();
            self.gate.list_changed.notify_one();
        }
        message
    }

    async fn close(&mut self) -> io::Result<()> {
        self.pipes.close().await
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum Handshake {
    #[default]
    Initialize,
    Discover,
}

pub(super) type Line = RunningService<RoleClient, ClientConfig>;

pub(super) async fn connect(
    handshake: Handshake,
    stdout: ChildStdout,
    stdin: ChildStdin,
    gate: Arc<Wire>,
) -> Result<Line, Box<ClientInitializeError>> {
    let client = ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("ticketd", env!("CARGO_PKG_VERSION")),
    )
    .with_protocol_version(ProtocolVersion::V_2025_11_25);
    let lifecycle = match handshake {
        Handshake::Initialize => ClientLifecycleMode::Initialize,
        Handshake::Discover => ClientLifecycleMode::Discover {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
        },
    };
    let stdin = Arc::new(AsyncMutex::new(Some(stdin)));
    client
        .serve_with_lifecycle(
            CheckedPipes {
                pipes: AsyncRwTransport::new(
                    stdout,
                    ErrorWriter {
                        stdin: Arc::clone(&stdin),
                        acquiring: None,
                        frame: None,
                    },
                ),
                gate,
                stdin,
            },
            lifecycle,
        )
        .await
        .map_err(Box::new)
}

pub(super) fn protocol_refusal(error: &ClientInitializeError) -> bool {
    match error {
        ClientInitializeError::JsonRpcError(error) => matches!(
            error.code,
            ErrorCode::METHOD_NOT_FOUND
                | ErrorCode::UNSUPPORTED_PROTOCOL_VERSION
                | ErrorCode::INVALID_REQUEST
        ),
        ClientInitializeError::NoCompatibleProtocolVersion { .. } => true,
        _ => false,
    }
}

pub(super) async fn list_tools(peer: &Peer<RoleClient>) -> io::Result<Vec<Tool>> {
    let incomplete = || io::Error::other("the program did not return a complete tool list");
    let mut cursor = None;
    let mut cursors = HashSet::new();
    let mut tools = Vec::new();
    let mut names = HashSet::new();
    let mut bytes = 0;
    for _ in 0..64 {
        let params = cursor
            .take()
            .map(|cursor| PaginatedRequestParams::default().with_cursor(Some(cursor)));
        let page = peer.list_tools(params).await.map_err(|_| incomplete())?;
        bytes += serde_json::to_vec(&page.tools)
            .map_err(|_| incomplete())?
            .len();
        if bytes > 16 * 1024 * 1024 || tools.len() + page.tools.len() > 4096 {
            return Err(incomplete());
        }
        if !page
            .tools
            .iter()
            .all(|tool| !tool.name.is_empty() && names.insert(tool.name.clone()))
        {
            return Err(io::Error::other(
                "the program listed a tool with an empty or duplicate name",
            ));
        }
        tools.extend(page.tools);
        let Some(next) = page.next_cursor else {
            return Ok(tools);
        };
        if !cursors.insert(next.clone()) {
            return Err(incomplete());
        }
        cursor = Some(next);
    }
    Err(incomplete())
}

pub(super) async fn shutdown(line: Option<Line>, wire: &Wire) -> io::Result<()> {
    wire.stopped.store(true, Ordering::Release);
    let mut running = wire.take_child();
    if let Some(line) = line {
        let _ = tokio::time::timeout(Duration::from_millis(250), line.cancel()).await;
    }
    if let Some(child) = running.child() {
        let result = confirm_exit(child, Duration::from_millis(300), Duration::from_secs(6)).await;
        if result.is_ok() {
            drop(running.0.take());
        } else {
            *wire.child.lock().unwrap_or_else(|error| error.into_inner()) = running;
        }
        result
    } else {
        Err(io::Error::other(
            "The program's exit could not be observed.",
        ))
    }
}

trait ChildExit {
    fn kill(&mut self) -> io::Result<()>;
    async fn wait(&mut self) -> io::Result<()>;
}

impl ChildExit for OwnedChild {
    fn kill(&mut self) -> io::Result<()> {
        self.start_kill()
    }

    async fn wait(&mut self) -> io::Result<()> {
        OwnedChild::wait(self).await.map(|_| ())
    }
}

async fn confirm_exit(
    child: &mut impl ChildExit,
    grace: Duration,
    deadline: Duration,
) -> io::Result<()> {
    if matches!(tokio::time::timeout(grace, child.wait()).await, Ok(Ok(()))) {
        return Ok(());
    }
    let kill = child.kill();
    match tokio::time::timeout(deadline, child.wait()).await {
        Ok(exit) => exit,
        Err(_) => kill.and(Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "The program did not exit after termination. Try again.",
        ))),
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    enum WaitResult {
        Exited,
        Failed,
        Pending,
    }

    struct ExitObservation {
        waits: std::collections::VecDeque<WaitResult>,
        kills: u32,
    }

    impl ChildExit for ExitObservation {
        fn kill(&mut self) -> io::Result<()> {
            self.kills += 1;
            Ok(())
        }

        async fn wait(&mut self) -> io::Result<()> {
            match self.waits.pop_front().unwrap() {
                WaitResult::Exited => Ok(()),
                WaitResult::Failed => Err(io::Error::other("could not observe exit")),
                WaitResult::Pending => std::future::pending().await,
            }
        }
    }

    #[tokio::test]
    async fn a_wait_error_or_kill_deadline_does_not_confirm_program_exit() {
        for (failure, kind) in [
            (WaitResult::Failed, io::ErrorKind::Other),
            (WaitResult::Pending, io::ErrorKind::TimedOut),
        ] {
            let mut child = ExitObservation {
                waits: [WaitResult::Failed, failure, WaitResult::Exited].into(),
                kills: 0,
            };
            let deadline = Duration::from_millis(1);
            assert_eq!(
                confirm_exit(&mut child, deadline, deadline)
                    .await
                    .unwrap_err()
                    .kind(),
                kind
            );
            assert_eq!(child.kills, 1);
            confirm_exit(&mut child, deadline, deadline).await.unwrap();
            assert_eq!(child.kills, 1);
        }
    }

    struct Pipe {
        bytes: Arc<Mutex<Vec<u8>>>,
        writes: usize,
        first_count: usize,
    }

    impl AsyncWrite for Pipe {
        fn poll_write(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            let writes = self.writes;
            self.writes += 1;
            let amount = if writes == 0 {
                if self.first_count == 0 {
                    return Poll::Pending;
                }
                self.first_count
            } else if writes == 1 && self.first_count != 0 {
                return Poll::Pending;
            } else {
                bytes.len()
            };
            self.bytes
                .lock()
                .unwrap()
                .extend_from_slice(&bytes[..amount]);
            Poll::Ready(Ok(amount))
        }

        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    fn wire() -> Arc<Wire> {
        let mut command = tokio::process::Command::new("cat");
        command.stdin(std::process::Stdio::piped());
        let child = OwnedChild::spawn(command).unwrap();
        let wire = Arc::new(Wire::new(
            RunningChild::new(child, tempfile::tempfile().unwrap(), None),
            Arc::default(),
            Box::new(|| Some(tempfile::tempfile().unwrap())),
        ));
        let tool = Tool::new("create", "Create a record", Arc::new(JsonObject::new()));
        assert!(wire.publish_tools(wire.inventory_generation(), vec![tool]));
        wire
    }

    fn admit(wire: &Arc<Wire>, check: Check) -> PendingCall {
        wire.admit("create", Instant::now() + Duration::from_secs(10), check)
            .unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pending_program_frame_rechecks_stop_and_continues_only_after_progress() {
        for (first_count, revoke, expected_checks) in [(0, true, 2), (0, false, 2), (3, true, 1)] {
            let wire = wire();
            let stopped = Arc::new(AtomicBool::new(false));
            let check = Arc::clone(&stopped);
            let checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = Arc::clone(&checks);
            let pending = admit(
                &wire,
                Box::new(move |_, send| {
                    count.fetch_add(1, Ordering::Relaxed);
                    if check.load(Ordering::Acquire) {
                        return Err("stopped".into());
                    }
                    send();
                    Ok(())
                }),
            );
            let bytes = Arc::new(Mutex::new(Vec::new()));
            let writer = Arc::new(AsyncMutex::new(Some(Pipe {
                bytes: Arc::clone(&bytes),
                writes: 0,
                first_count,
            })));
            let frame = Frame {
                stdin: Arc::clone(&writer).lock_owned().await,
                bytes: b"tool request\n".to_vec(),
                offset: 0,
            };

            let completed = {
                let mut sending = std::pin::pin!(frame.send(&wire, Some(&pending.id)));
                let mut cx = Context::from_waker(Waker::noop());
                assert!(sending.as_mut().poll(&mut cx).is_pending());
                assert_eq!(bytes.lock().unwrap().len(), first_count);
                stopped.store(revoke, Ordering::Release);
                let result = sending.as_mut().poll(&mut cx);
                assert!(result.is_ready());
                matches!(result, Poll::Ready(Ok(())))
            };
            assert_eq!(completed, first_count != 0 || !revoke);
            assert_eq!(pending.cancel_before_write(), !completed);
            assert_eq!(checks.load(Ordering::Relaxed), expected_checks);

            // A later frame cannot flush any part of the stopped request.
            Frame {
                stdin: writer.lock_owned().await,
                bytes: b"ping\n".to_vec(),
                offset: 0,
            }
            .send(&wire, None)
            .await
            .unwrap();
            let expected: &[u8] = if completed {
                b"tool request\nping\n"
            } else {
                b"ping\n"
            };
            assert_eq!(bytes.lock().unwrap().as_slice(), expected);
        }
    }

    #[tokio::test]
    async fn approval_returning_after_the_deadline_cannot_write() {
        let mut command = tokio::process::Command::new("cat");
        command.stdin(std::process::Stdio::piped());
        let child = OwnedChild::spawn(command).unwrap();
        let running = tempfile::tempfile().unwrap();
        let approval_started = Arc::new(AtomicBool::new(false));
        let started = Arc::clone(&approval_started);
        let deadline = Instant::now() + Duration::from_millis(250);
        let wire = Arc::new(Wire::new(
            RunningChild::new(child, running, None),
            Arc::default(),
            Box::new(move || {
                started.store(true, Ordering::Release);
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
                Some(tempfile::tempfile().unwrap())
            }),
        ));
        let tool = Tool::new("create", "Create a record", Arc::new(JsonObject::new()));
        assert!(wire.publish_tools(wire.inventory_generation(), vec![tool]));
        let pending = wire
            .admit(
                "create",
                deadline,
                Box::new(|_, send| {
                    send();
                    Ok(())
                }),
            )
            .unwrap();

        let mut wrote = false;
        let result =
            wire.poll_first_write(&pending.id, &mut Context::from_waker(Waker::noop()), |_| {
                wrote = true;
                Poll::Ready(Ok(1))
            });

        assert!(approval_started.load(Ordering::Acquire));
        assert!(matches!(result, Poll::Ready(Err(_))));
        assert!(!wrote);
    }
}
