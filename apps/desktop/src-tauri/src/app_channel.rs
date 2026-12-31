//! Desktop loopback channel. Resolve the caller before dispatching an agent command.

use std::collections::HashMap;
use std::future::Future;
use std::net::{Ipv4Addr, TcpListener as StdTcpListener};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ticketd_chat_host::{CallerAdmission, CallerError};
use ticketd_core::app_channel::{
    Acknowledgement, AppCommand, AppReply, AppRequest, CallerClaims, SessionSecret,
    TRANSFER_TIMEOUT, encode_frame,
};
use ticketd_core::terminal_ipc::{
    ExtensionIpcRequest, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, PROTOCOL_VERSION,
    PluginFolderIpcRequest, TerminalEndpointMetadata, endpoint_path_for_workspace, generate_token,
    remove_endpoint_metadata_if_matches, tokens_equal, write_endpoint_metadata,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tracing::Instrument;

use crate::extension_requests::ExtensionDialogs;
use crate::terminal::registry::OpenWorkspaceFn;

type PartAnswer = Pin<Box<dyn Future<Output = PartReply> + Send>>;

pub(crate) struct PartReply {
    pub(crate) reply: AppReply,
    pub(crate) printed: Option<Box<dyn FnOnce() + Send>>,
}

impl From<AppReply> for PartReply {
    fn from(reply: AppReply) -> Self {
        Self {
            reply,
            printed: None,
        }
    }
}

pub(crate) struct AppPart {
    name: &'static str,
    answers: Box<dyn Fn(CallerAdmission, AppCommand) -> PartAnswer + Send + Sync>,
    person: Option<Box<dyn Fn(AppCommand) -> PartAnswer + Send + Sync>>,
}

impl AppPart {
    pub(crate) fn new<F, R>(
        name: &'static str,
        answers: impl Fn(CallerAdmission, AppCommand) -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = R> + Send + 'static,
        R: Into<PartReply>,
    {
        Self {
            name,
            person: None,
            answers: Box::new(move |caller, command| {
                let answer = answers(caller, command);
                Box::pin(async { answer.await.into() })
            }),
        }
    }

    /// Add a local person-facing route to an otherwise authenticated part.
    pub(crate) fn with_person<F, R>(
        mut self,
        answers: impl Fn(AppCommand) -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: Future<Output = R> + Send + 'static,
        R: Into<PartReply>,
    {
        self.person = Some(Box::new(move |command| {
            let answer = answers(command);
            Box::pin(async { answer.await.into() })
        }));
        self
    }
}

pub(crate) type AuthenticateCaller = dyn Fn(Option<SessionSecret>, &CallerClaims) -> Result<CallerAdmission, CallerError>
    + Send
    + Sync;

struct Channel {
    token: String,
    serving: AtomicBool,
    open_workspace: OpenWorkspaceFn,
    dialogs: ExtensionDialogs,
    callers: Arc<AuthenticateCaller>,
    parts: HashMap<&'static str, AppPart>,
}

struct RunningServer {
    endpoint_path: PathBuf,
    metadata: TerminalEndpointMetadata,
    channel: Arc<Channel>,
    accept_task: tokio::task::JoinHandle<()>,
}

impl RunningServer {
    fn stop(self) {
        self.channel.serving.store(false, Ordering::SeqCst);
        self.accept_task.abort();
        remove_endpoint_metadata_if_matches(&self.endpoint_path, &self.metadata);
        tracing::info!(port = self.metadata.port, "stopped app channel");
    }
}

pub(crate) struct AppChannelServer {
    running: Mutex<Option<RunningServer>>,
}

impl AppChannelServer {
    pub(crate) fn start(
        handle: &tokio::runtime::Handle,
        workspace_path: &Path,
        open_workspace: OpenWorkspaceFn,
        dialogs: ExtensionDialogs,
        callers: Arc<AuthenticateCaller>,
        parts: Vec<AppPart>,
    ) -> Result<Self, String> {
        let mut registered = HashMap::new();
        for part in parts {
            let name = part.name;
            if registered.insert(name, part).is_some() {
                return Err(format!("App channel part {name} is already registered."));
            }
        }
        let listener = StdTcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|error| format!("binding app channel: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("configuring app channel: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| format!("reading app channel port: {error}"))?
            .port();

        let _runtime_guard = handle.enter();
        let listener = TcpListener::from_std(listener)
            .map_err(|error| format!("adopting app channel listener: {error}"))?;
        let metadata = TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port,
            token: generate_token(),
            pid: std::process::id(),
        };
        let endpoint_path = endpoint_path_for_workspace(workspace_path);
        write_endpoint_metadata(&endpoint_path, &metadata).map_err(|error| error.to_string())?;
        let channel = Arc::new(Channel {
            token: metadata.token.clone(),
            serving: AtomicBool::new(true),
            open_workspace,
            dialogs,
            callers,
            parts: registered,
        });
        let service = channel.clone();
        let accept_task = handle.spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let service = service.clone();
                        tokio::spawn(async move { service.handle(stream).await });
                    }
                    Err(error) => {
                        tracing::debug!(%error, "app channel accept failed");
                        break;
                    }
                }
            }
        });
        tracing::info!(port, "started app channel");
        Ok(Self {
            running: Mutex::new(Some(RunningServer {
                endpoint_path,
                metadata,
                channel,
                accept_task,
            })),
        })
    }

    pub(crate) fn shutdown(&self) {
        if let Some(running) = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            running.stop();
        }
    }
}

impl Drop for AppChannelServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Channel {
    async fn handle(&self, stream: TcpStream) {
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let request = match read_frame(&mut reader, MAX_REQUEST_BYTES).await {
            Ok(frame) => frame,
            Err(message) => {
                let _ =
                    write_reply(&mut writer, &AppReply::error("invalid_request", message)).await;
                return;
            }
        };

        // This separate person-facing flow can ask the window to review an extension.
        // There is no operation on the channel that answers the window's decision.
        if let Ok(request) = serde_json::from_slice::<ExtensionIpcRequest>(&request) {
            if self.serving.load(Ordering::SeqCst) && tokens_equal(&request.token, &self.token) {
                let result = self
                    .dialogs
                    .request(request, self.open_workspace.clone(), reader.into_inner())
                    .await;
                let _ = write_reply(&mut writer, &result).await;
            }
            return;
        }

        if let Ok(request) = serde_json::from_slice::<PluginFolderIpcRequest>(&request) {
            if self.serving.load(Ordering::SeqCst) && tokens_equal(&request.token, &self.token) {
                let result = (self.dialogs.open_plugin)(request.plugin_folder);
                let _ = write_reply(&mut writer, &result).await;
            }
            return;
        }

        let Ok(request) = serde_json::from_slice::<AppRequest>(&request) else {
            let reply = AppReply::error("invalid_request", "Malformed app channel request.");
            let _ = write_reply(&mut writer, &reply).await;
            return;
        };
        let id = request.command.id;
        // Dispatch belongs to this task, independently of whether the client still waits.
        let PartReply { reply, printed } = self
            .answer(request)
            .instrument(tracing::debug_span!("app_channel.request", request_id = %id))
            .await;
        if write_reply(&mut writer, &reply).await
            && read_frame(&mut reader, 128)
                .await
                .ok()
                .and_then(|frame| serde_json::from_slice::<Acknowledgement>(&frame).ok())
                .is_some_and(|receipt| receipt.got == id)
            && let Some(printed) = printed
        {
            printed();
        }
    }

    async fn answer(&self, request: AppRequest) -> PartReply {
        if request.version != PROTOCOL_VERSION {
            return AppReply::error(
                "version_mismatch",
                "Update the ticketd CLI and desktop app to the same version.",
            )
            .into();
        }
        if !self.serving.load(Ordering::SeqCst) || !tokens_equal(&request.token, &self.token) {
            return AppReply::error("unauthorized", "Unauthorized app channel request.").into();
        }
        if request.proof.is_none()
            && request.claims == CallerClaims::default()
            && let Some(answer) = self
                .parts
                .get(request.command.part.as_str())
                .and_then(|part| part.person.as_ref())
        {
            return answer(request.command).await;
        }
        let proof = request.proof.as_deref().and_then(SessionSecret::parse);
        let caller = match (self.callers)(proof, &request.claims) {
            Ok(caller) => caller,
            Err(error) => return AppReply::error(error.code(), error.to_string()).into(),
        };
        let Some(part) = self.parts.get(request.command.part.as_str()) else {
            return AppReply::error("unknown_part", "That app channel command is unavailable.")
                .into();
        };
        if let Err(error) = caller.check() {
            return AppReply::error(error.code(), error.to_string()).into();
        }
        (part.answers)(caller, request.command).await
    }
}

async fn read_frame(
    reader: &mut BufReader<impl AsyncRead + Unpin>,
    limit: usize,
) -> Result<Vec<u8>, &'static str> {
    let mut frame = Vec::new();
    let mut bounded = reader.take((limit + 1) as u64);
    let read = tokio::time::timeout(TRANSFER_TIMEOUT, bounded.read_until(b'\n', &mut frame)).await;
    match read {
        Ok(Ok(size)) if size <= limit && frame.ends_with(b"\n") => Ok(frame),
        Ok(Ok(size)) if size > limit => Err("App channel frame exceeded size limit."),
        _ => Err("Incomplete app channel frame."),
    }
}

async fn write_reply(
    writer: &mut (impl tokio::io::AsyncWrite + Unpin),
    reply: &impl serde::Serialize,
) -> bool {
    let (encoded, original) = match encode_frame(reply, MAX_RESPONSE_BYTES) {
        Ok(frame) => (frame, true),
        Err(_) => (b"{\"kind\":\"error\",\"code\":\"response_too_large\",\"message\":\"App channel response exceeded size limit.\"}\n".to_vec(), false),
    };
    let sent = tokio::time::timeout(TRANSFER_TIMEOUT, async {
        writer.write_all(&encoded).await?;
        writer.flush().await
    })
    .await;
    original && matches!(sent, Ok(Ok(())))
}
