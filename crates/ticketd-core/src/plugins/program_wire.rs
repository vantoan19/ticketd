use std::{
    collections::{HashMap, HashSet},
    fs::File,
    future::{Future, poll_fn},
    io,
    sync::{
        Arc, Mutex, RwLock,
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
    pub sent: Arc<AtomicBool>,
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        self.gate
            .calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.id);
    }
}

impl PendingCall {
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
    sent: Arc<AtomicBool>,
    check: Option<Check>,
}

#[derive(Default)]
struct Catalogue {
    generation: u64,
    tools: Option<Vec<Tool>>,
}

pub(super) struct Wire {
    child: Mutex<Option<(OwnedChild, File)>>,
    approved: Box<dyn Fn() -> Option<File> + Send + Sync>,
    catalogue: RwLock<Catalogue>,
    calls: Mutex<HashMap<String, Admitted>>,
    pub list_changed: Notify,
    pub stopped: AtomicBool,
    pub crashed: AtomicBool,
}

impl Wire {
    pub(super) fn new(
        child: OwnedChild,
        running: File,
        approved: Box<dyn Fn() -> Option<File> + Send + Sync>,
    ) -> Self {
        Self {
            child: Mutex::new(Some((child, running))),
            approved,
            catalogue: RwLock::default(),
            calls: Mutex::default(),
            list_changed: Notify::new(),
            stopped: AtomicBool::new(false),
            crashed: AtomicBool::new(false),
        }
    }

    pub(super) fn approval_current(&self) -> bool {
        (self.approved)().is_some()
    }

    pub(super) fn alive(&self) -> bool {
        !self.stopped.load(Ordering::Acquire)
            && self
                .child
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .as_mut()
                .is_some_and(|(child, _)| matches!(child.try_wait(), Ok(None)))
    }

    fn take_child(&self) -> Option<(OwnedChild, File)> {
        self.child
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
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
        let sent = Arc::new(AtomicBool::new(false));
        self.calls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(
                id.clone(),
                Admitted {
                    tool,
                    deadline,
                    sent: Arc::clone(&sent),
                    check: Some(check),
                },
            );
        Ok(PendingCall {
            id,
            gate: Arc::clone(self),
            sent,
        })
    }

    fn authorize(&self, id: &str, mut write: impl FnMut()) -> io::Result<()> {
        let cancelled = || io::Error::other("the call was cancelled before writing");
        let (tool, check) = {
            let mut calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            let entry = calls.get_mut(id).ok_or_else(cancelled)?;
            let check = entry.check.take().ok_or_else(cancelled)?;
            (entry.tool.clone(), check)
        };
        let mut sent = false;
        // This callback encloses the first pipe poll in the caller's original
        // authorization. No Workspace or stop guard remains across an await.
        check(&tool, &mut || {
            let calls = self.calls.lock().unwrap_or_else(|error| error.into_inner());
            let Some(entry) = calls.get(id) else { return };
            let catalogue = self
                .catalogue
                .read()
                .unwrap_or_else(|error| error.into_inner());
            if !sent
                && Instant::now() < entry.deadline
                && self.alive()
                && catalogue
                    .tools
                    .as_ref()
                    .is_some_and(|tools| tools.contains(&entry.tool))
                && let Some(_approval) = (self.approved)()
            {
                sent = true;
                entry.sent.store(true, Ordering::Release);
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
                result.unwrap_or_else(|| Poll::Ready(authorized))
            })
            .await
        }
    }

    async fn receive(&mut self) -> Option<ServerJsonRpcMessage> {
        let message = self.pipes.receive().await;
        if message.is_none() && !self.gate.stopped.load(Ordering::Acquire) {
            self.gate.crashed.store(true, Ordering::Release);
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
) -> Result<Line, ClientInitializeError> {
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

pub(super) async fn shutdown(line: Option<Line>, wire: &Wire) {
    wire.stopped.store(true, Ordering::Release);
    let Some((mut child, running)) = wire.take_child() else {
        return;
    };
    let stop = async {
        if let Some(line) = line {
            let _ = tokio::time::timeout(Duration::from_millis(250), line.cancel()).await;
        }
        if tokio::time::timeout(Duration::from_millis(300), child.wait())
            .await
            .is_err()
        {
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(6), stop).await;
    drop(child);
    drop(running);
}
