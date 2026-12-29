use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::task::{Context, Poll, ready};

use futures::stream::{BoxStream, StreamExt};
use reqwest::{
    Client,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use rmcp::{
    model::{
        CallToolRequestParams, ClientJsonRpcMessage, ClientRequest, ServerJsonRpcMessage,
        ServerNotification, ServerRequest,
    },
    transport::streamable_http_client::{
        SseError, StreamableHttpClient, StreamableHttpError, StreamableHttpPostResponse,
        StreamableHttpResponseLimits,
    },
};
use sse_stream::Sse;
use ticketd_core::{connector_setup::ConnectorCredentials, plugins::ApprovalLease};
use tokio::{task::JoinHandle, time::Instant};

mod http;
use http::ToolPost;
pub(super) use http::{ToolConnector, platform_connector};

use super::super::{Input, ReadError, ReadPermit, changed_tool};

type Headers = HashMap<HeaderName, HeaderValue>;
type HttpError = StreamableHttpError<reqwest::Error>;

#[derive(Clone)]
pub(in crate::reads) struct GuardedClient {
    pub client: Client,
    pub tool_connector: ToolConnector,
    pub default_headers: HeaderMap,
    pub startup: Arc<Mutex<Option<ReadPermit>>>,
    pub credentials: Arc<ConnectorCredentials>,
    pub inventory_changed: Arc<AtomicBool>,
    pub adapter: Arc<dyn super::RemoteConnector>,
}

/// Attached to one outbound request in rmcp's local, non-serialized extensions.
#[derive(Clone)]
pub(super) struct RequestPermit {
    pub read: ReadPermit,
    pub write: Option<Arc<WriteDispatch>>,
    pub active: Arc<AtomicBool>,
}

impl RequestPermit {
    fn check_active(&self) -> Result<(), ReadError> {
        if self.active.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(ReadError::stopped())
        }
    }
}

impl GuardedClient {
    // Observe notifications and unsupported callbacks before rmcp can deliver
    // a following Complete result to the caller on a different task.
    fn observe_stream(
        &self,
        stream: BoxStream<'static, Result<Sse, SseError>>,
    ) -> BoxStream<'static, Result<Sse, SseError>> {
        #[derive(serde::Deserialize)]
        struct RpcEnvelope<'a> {
            #[serde(borrow)]
            method: Option<std::borrow::Cow<'a, str>>,
            id: Option<serde::de::IgnoredAny>,
        }
        let changed = self.inventory_changed.clone();
        stream
            .inspect(move |event| {
                if let Ok(event) = event
                    && let Some(data) = &event.data
                    && let Ok(message) = serde_json::from_str::<RpcEnvelope<'_>>(data)
                    && let Some(method) = message.method
                    && (method == "notifications/tools/list_changed"
                        || (message.id.is_some() && method != "ping"))
                {
                    changed.store(true, Ordering::Release);
                }
            })
            .boxed()
    }

    async fn send<T>(
        &self,
        request: impl Future<Output = Result<T, HttpError>> + Send,
        permit: Option<&RequestPermit>,
    ) -> Result<T, HttpError> {
        // Lifecycle traffic uses reqwest. Tool POSTs have a separate fence at
        // the accepted write because polling reqwest can still be connecting.
        let mut approval = match self.approval() {
            Some(approval) => Some(
                approval
                    .await?
                    .ok_or_else(|| io::Error::other(changed_tool()))?,
            ),
            None => None,
        };
        let mut request = std::pin::pin!(request);
        let mut first_poll = true;
        poll_fn(|cx| {
            if !std::mem::take(&mut first_poll) {
                return request.as_mut().poll(cx);
            }
            let _approval = approval.take();
            let poll = || request.as_mut().poll(cx);
            let guarded = match permit {
                Some(permit) => permit
                    .check_active()
                    .and_then(|()| permit.read.while_connected(&self.credentials, poll)),
                None => match self
                    .startup
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                {
                    Some(startup) => startup.while_connected(&self.credentials, poll),
                    None => self
                        .credentials
                        .dispatch_current(poll)
                        .map_err(super::credential_error),
                },
            };
            match guarded {
                Ok(result) => result,
                Err(error) => Poll::Ready(Err(io::Error::other(error).into())),
            }
        })
        .await
    }

    fn approval(&self) -> Option<JoinHandle<Option<ApprovalLease>>> {
        self.adapter.folder()?;
        let adapter = self.adapter.clone();
        Some(tokio::task::spawn_blocking(move || {
            adapter
                .folder()
                .and_then(crate::FolderRemote::approval_lease)
        }))
    }

    fn tool_fence(
        &self,
        call: CallToolRequestParams,
        permit: RequestPermit,
    ) -> Result<ToolFence, HttpError> {
        permit.check_active().map_err(io::Error::other)?;
        let dispatch = match &permit.write {
            Some(write) if call.name == write.tool => ToolDispatch::Change(write.clone()),
            Some(write) => ToolDispatch::Status(
                write.clone(),
                write
                    .consume_status(&call)
                    .ok_or_else(|| io::Error::other(changed_tool()))?,
            ),
            None => ToolDispatch::Read,
        };
        Ok(ToolFence {
            client: self.clone(),
            call,
            permit,
            dispatch,
            approval: None,
        })
    }
}

impl StreamableHttpClient for GuardedClient {
    type Error = reqwest::Error;

    async fn post_message(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        headers: Headers,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        self.post_message_with_response_limits(
            uri,
            message,
            session_id,
            auth_header,
            headers,
            StreamableHttpResponseLimits::default(),
        )
        .await
    }

    async fn post_message_with_response_limits(
        &self,
        uri: Arc<str>,
        message: ClientJsonRpcMessage,
        session_id: Option<Arc<str>>,
        auth_header: Option<String>,
        headers: Headers,
        limits: StreamableHttpResponseLimits,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        let request_permit = |extensions: &rmcp::model::Extensions| {
            extensions
                .get::<RequestPermit>()
                .cloned()
                .ok_or_else(|| io::Error::other(ReadError::stopped()))
        };
        let mut list_permit = None;
        let tool = match &message {
            ClientJsonRpcMessage::Request(request) => match &request.request {
                ClientRequest::CallToolRequest(call) => {
                    Some((call.params.clone(), request_permit(&call.extensions)?))
                }
                ClientRequest::ListToolsRequest(list) => {
                    list_permit = Some(request_permit(&list.extensions)?);
                    None
                }
                _ => None,
            },
            _ => None,
        };
        let response = if let Some((call, permit)) = tool {
            ToolPost {
                uri,
                message,
                session: session_id,
                auth: auth_header,
                headers,
                limits,
            }
            .send(
                self.tool_connector.clone(),
                &self.default_headers,
                self.tool_fence(call, permit)?,
            )
            .await?
        } else {
            self.send(
                self.client.post_message_with_response_limits(
                    uri,
                    message,
                    session_id,
                    auth_header,
                    headers,
                    limits,
                ),
                list_permit.as_ref(),
            )
            .await?
        };
        match response {
            StreamableHttpPostResponse::Sse(stream, session) => Ok(
                StreamableHttpPostResponse::Sse(self.observe_stream(stream), session),
            ),
            StreamableHttpPostResponse::Json(ref message, _) => {
                match message {
                    ServerJsonRpcMessage::Request(request)
                        if !matches!(&request.request, ServerRequest::PingRequest(_)) =>
                    {
                        self.inventory_changed.store(true, Ordering::Release);
                    }
                    ServerJsonRpcMessage::Notification(notification)
                        if matches!(
                            &notification.notification,
                            ServerNotification::ToolListChangedNotification(_)
                        ) =>
                    {
                        self.inventory_changed.store(true, Ordering::Release);
                    }
                    _ => {}
                }
                Ok(response)
            }
            StreamableHttpPostResponse::Accepted => Ok(response),
            _ => Err(std::io::Error::other(changed_tool()).into()),
        }
    }

    async fn delete_session(
        &self,
        uri: Arc<str>,
        session_id: Arc<str>,
        auth_header: Option<String>,
        headers: Headers,
    ) -> Result<(), HttpError> {
        self.send(
            self.client
                .delete_session(uri, session_id, auth_header, headers),
            None,
        )
        .await
    }

    async fn get_stream(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        headers: Headers,
    ) -> Result<BoxStream<'static, Result<Sse, SseError>>, HttpError> {
        if last_event_id.is_some() {
            return Err(std::io::Error::other(changed_tool()).into());
        }
        let stream = self
            .send(
                self.client
                    .get_stream(uri, session_id, last_event_id, auth_header, headers),
                None,
            )
            .await?;
        Ok(self.observe_stream(stream))
    }

    async fn get_stream_with_max_sse_event_size(
        &self,
        uri: Arc<str>,
        session_id: Option<Arc<str>>,
        last_event_id: Option<String>,
        auth_header: Option<String>,
        headers: Headers,
        max_sse_event_size: usize,
    ) -> Result<BoxStream<'static, Result<Sse, SseError>>, HttpError> {
        if last_event_id.is_some() {
            return Err(std::io::Error::other(changed_tool()).into());
        }
        let stream = self
            .send(
                self.client.get_stream_with_max_sse_event_size(
                    uri,
                    session_id,
                    last_event_id,
                    auth_header,
                    headers,
                    max_sse_event_size,
                ),
                None,
            )
            .await?;
        Ok(self.observe_stream(stream))
    }
}

enum ToolDispatch {
    Read,
    Change(Arc<WriteDispatch>),
    Status(Arc<WriteDispatch>, StatusPermit),
}

struct ToolFence {
    client: GuardedClient,
    call: CallToolRequestParams,
    dispatch: ToolDispatch,
    permit: RequestPermit,
    approval: Option<JoinHandle<Option<ApprovalLease>>>,
}

impl ToolFence {
    fn poll_write(
        &mut self,
        cx: &mut Context<'_>,
        send: impl FnOnce(&mut Context<'_>) -> Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        if self.approval.is_none() {
            self.approval = self.client.approval();
        }
        let _approval = if let Some(approval) = &mut self.approval {
            let lease = ready!(Pin::new(approval).poll(cx)).map_err(io::Error::other)?;
            self.approval = None;
            Some(lease.ok_or_else(|| io::Error::other(changed_tool()))?)
        } else {
            None
        };
        if self.client.inventory_changed.load(Ordering::Acquire) {
            return Poll::Ready(Err(io::Error::other(changed_tool())));
        }
        let check_and_send = |deadline: Option<Instant>| {
            self.permit.check_active().map_err(io::Error::other)?;
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
            }
            if self.client.inventory_changed.load(Ordering::Acquire) {
                return Poll::Ready(Err(io::Error::other(changed_tool())));
            }
            send(cx).map_err(|error| io::Error::other(TransportWriteError(error)))
        };
        if let ToolDispatch::Change(write) = &self.dispatch {
            return write.poll_write(&self.call, check_and_send);
        }
        let send_read = |deadline| {
            self.permit
                .read
                .while_connected(&self.client.credentials, || check_and_send(deadline))
                .unwrap_or_else(|error| Poll::Ready(Err(io::Error::other(error))))
        };
        if let ToolDispatch::Status(write, permit) = &self.dispatch {
            write.with_status(permit, send_read)
        } else {
            send_read(None)
        }
    }
}

/// The final check runs on each attempt to write until the transport accepts
/// bytes. An exact change is claimed only once by the owner of this capability.
pub(in crate::reads) type FirstEffect =
    Box<dyn FnMut(&mut dyn FnMut()) -> Result<(), ReadError> + Send>;

pub(in crate::reads) struct WriteDispatch {
    tool: String,
    input: Input,
    first_effect: Mutex<DispatchState>,
    deadline: OnceLock<Instant>,
    status: Mutex<Option<AllowedStatus>>,
}

enum DispatchState {
    Waiting(FirstEffect),
    Started,
    Uncertain,
    Rejected(ReadError),
}

#[derive(Debug, thiserror::Error)]
#[error(transparent)]
struct TransportWriteError(io::Error);

struct AllowedStatus {
    request: Option<(&'static str, Input)>,
    permit: StatusPermit,
}

#[derive(Clone)]
struct StatusPermit {
    marker: Arc<()>,
    deadline: Instant,
}

impl WriteDispatch {
    pub fn new(tool: &str, input: Input, effect: FirstEffect) -> Self {
        Self {
            tool: tool.to_owned(),
            input,
            first_effect: Mutex::new(DispatchState::Waiting(effect)),
            deadline: OnceLock::new(),
            status: Mutex::new(None),
        }
    }

    pub fn set_deadline(&self, deadline: Instant) {
        let _ = self.deadline.set(deadline);
    }

    fn poll_write(
        &self,
        call: &CallToolRequestParams,
        send: impl FnOnce(Option<Instant>) -> Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        let mut state = self
            .first_effect
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let DispatchState::Waiting(effect) = &mut *state else {
            return Poll::Ready(Err(io::Error::other(changed_tool())));
        };
        // Envelope metadata like progressToken belongs to the SDK. The names
        // and arguments must still match the approved structured JSON.
        if !same_call(call, &self.tool, &self.input) {
            let error = changed_tool();
            *state = DispatchState::Rejected(error.clone());
            return Poll::Ready(Err(io::Error::other(error)));
        }
        let mut result = None;
        let mut send = Some(send);
        let checked = effect(&mut || {
            if let Some(send) = send.take() {
                result = Some(send(self.deadline.get().copied()));
            }
        });
        if let Some(result) = result {
            match &result {
                Poll::Ready(Ok(count)) if *count > 0 => *state = DispatchState::Started,
                Poll::Ready(Err(error))
                    if error
                        .get_ref()
                        .is_some_and(|cause| cause.is::<TransportWriteError>()) =>
                {
                    // A TLS write can accept application bytes and then fail
                    // while flushing encrypted records. Treat that as uncertain.
                    *state = DispatchState::Uncertain;
                }
                _ => {}
            }
            return result;
        }
        let error = checked.err().unwrap_or_else(changed_tool);
        *state = DispatchState::Rejected(error.clone());
        Poll::Ready(Err(io::Error::other(error)))
    }

    pub fn allow_status(
        &self,
        tool: &'static str,
        input: Input,
        deadline: Instant,
    ) -> Result<(), ReadError> {
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        if tool == self.tool || status.is_some() {
            return Err(changed_tool());
        }
        *status = Some(AllowedStatus {
            request: Some((tool, input)),
            permit: StatusPermit {
                marker: Arc::new(()),
                deadline,
            },
        });
        Ok(())
    }

    fn consume_status(&self, call: &CallToolRequestParams) -> Option<StatusPermit> {
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        let status = status.as_mut()?;
        let (tool, input) = status.request.take()?;
        same_call(call, tool, &input).then(|| status.permit.clone())
    }

    fn with_status(
        &self,
        permit: &StatusPermit,
        send: impl FnOnce(Option<Instant>) -> Poll<io::Result<usize>>,
    ) -> Poll<io::Result<usize>> {
        let status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        if status
            .as_ref()
            .is_some_and(|status| Arc::ptr_eq(&status.permit.marker, &permit.marker))
        {
            send(Some(permit.deadline))
        } else {
            Poll::Ready(Err(io::Error::other(changed_tool())))
        }
    }

    pub fn end_status(&self) {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    pub fn finish(&self) -> (bool, Option<ReadError>) {
        let mut state = self
            .first_effect
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match &*state {
            DispatchState::Started | DispatchState::Uncertain => (true, None),
            DispatchState::Rejected(error) => (false, Some(error.clone())),
            DispatchState::Waiting(_) => {
                *state = DispatchState::Rejected(ReadError::stopped());
                (false, None)
            }
        }
    }
}

fn same_call(call: &CallToolRequestParams, tool: &str, input: &Input) -> bool {
    call.name == tool
        && call.arguments.as_ref() == Some(input)
        && call.input_responses.is_none()
        && call.request_state.is_none()
}

#[cfg(test)]
mod tests;
