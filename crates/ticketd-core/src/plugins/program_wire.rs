use std::{
    collections::{HashMap, HashSet},
    fs::File,
    future::{Future, poll_fn},
    io,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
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
    process::{ChildStdin, ChildStdout},
    sync::{Mutex as AsyncMutex, Notify},
};
use uuid::Uuid;

use super::Fault;

const DISPATCH_MARK: &str = "dev.ticketd/dispatch";

type Check = Box<dyn FnOnce(&Tool, &mut dyn FnMut()) -> Result<(), String> + Send>;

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
        self.gate
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.id)
            .is_some_and(|call| !call.sent)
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
    pub(super) fn new(child: OwnedChild, lease: File, source_lease: Option<File>) -> Self {
        Self(Some((child, lease, source_lease)))
    }

    pub(super) fn child(&mut self) -> Option<&mut OwnedChild> {
        self.0.as_mut().map(|(child, _, _)| child)
    }
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        if let Some((mut child, lease, source_lease)) = self.0.take() {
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
                drop(source_lease);
            });
        }
    }
}

pub(super) struct Wire {
    child: Mutex<RunningChild>,
    approved: Box<dyn Fn() -> Option<File> + Send + Sync>,
    catalogue: RwLock<Catalogue>,
    calls: Mutex<HashMap<String, Admitted>>,
    pub list_changed: Notify,
    pub stopped: AtomicBool,
    crashed_at: OnceLock<Instant>,
}

impl Wire {
    pub(super) fn new(
        child: RunningChild,
        approved: Box<dyn Fn() -> Option<File> + Send + Sync>,
    ) -> Self {
        Self {
            child: Mutex::new(child),
            approved,
            catalogue: RwLock::default(),
            calls: Mutex::default(),
            list_changed: Notify::new(),
            stopped: AtomicBool::new(false),
            crashed_at: OnceLock::new(),
        }
    }

    pub(super) fn approval_current(&self) -> bool {
        (self.approved)().is_some()
    }

    pub(super) fn mark_crashed(&self) {
        if !self.stopped.load(Ordering::Acquire) {
            self.crashed_at.get_or_init(Instant::now);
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
                },
            );
        Ok(PendingCall {
            id,
            gate: Arc::clone(self),
        })
    }

    fn authorize(&self, id: &str, mut write: impl FnMut()) -> io::Result<()> {
        let cancelled = || io::Error::other("the call was cancelled before writing");
        let (tool, check, deadline) = {
            let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            let entry = calls.get_mut(id).ok_or_else(cancelled)?;
            let check = entry.check.take().ok_or_else(cancelled)?;
            (entry.tool.clone(), check, entry.deadline)
        };
        // Scanning the approved package can take time. Keep the shared
        // approval lease through the first poll, but take it before entering
        // the caller's permission guards.
        let _approval = (Instant::now() < deadline)
            .then(|| (self.approved)())
            .flatten()
            .ok_or_else(cancelled)?;
        let mut sent = false;
        // This callback encloses the first pipe poll in the caller's original
        // authorization. No Workspace or stop guard remains across an await.
        check(&tool, &mut || {
            if sent || Instant::now() >= deadline {
                return;
            }
            let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            let Some(entry) = calls.get_mut(id) else {
                return;
            };
            let catalogue = self
                .catalogue
                .read()
                .unwrap_or_else(|error| error.into_inner());
            if self.alive()
                && catalogue
                    .tools
                    .as_ref()
                    .is_some_and(|tools| tools.contains(&entry.tool))
                && Instant::now() < deadline
            {
                sent = true;
                entry.sent = true;
                write();
            }
        })
        .map_err(io::Error::other)?;
        if sent { Ok(()) } else { Err(cancelled()) }
    }
}

struct CheckedPipes {
    pipes: AsyncRwTransport<RoleClient, ChildStdout, ChildStdin>,
    gate: Arc<Wire>,
    order: Arc<AsyncMutex<()>>,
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
        // AsyncRwTransport obtains the pipe on first poll, so no content has
        // been written while the per-call permit is checked.
        let write = self.pipes.send(item);
        let gate = Arc::clone(&self.gate);
        let order = Arc::clone(&self.order);
        async move {
            let _order = order.lock().await;
            let Some(tool_id) = tool_id else {
                return write.await;
            };
            let tool_id = tool_id.ok_or_else(|| io::Error::other("missing tool call permit"))?;
            let mut write = std::pin::pin!(write);
            let mut first = true;
            poll_fn(|cx| {
                if !first {
                    return write.as_mut().poll(cx);
                }
                first = false;
                let mut result = None;
                let authorized = tokio::task::block_in_place(|| {
                    gate.authorize(&tool_id, || {
                        result = Some(write.as_mut().poll(cx));
                    })
                });
                result.unwrap_or(Poll::Ready(authorized))
            })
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
    client
        .serve_with_lifecycle(
            CheckedPipes {
                pipes: AsyncRwTransport::new(stdout, stdin),
                gate,
                order: Arc::default(),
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
        let result = wire.authorize(&pending.id, || wrote = true);

        assert!(approval_started.load(Ordering::Acquire));
        assert!(result.is_err());
        assert!(!wrote);
    }
}
