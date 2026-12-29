use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use futures::stream::{BoxStream, StreamExt};
use reqwest::{
    Client,
    header::{HeaderName, HeaderValue},
};
use rmcp::{
    model::{
        ClientJsonRpcMessage, ClientRequest, ServerJsonRpcMessage, ServerNotification,
        ServerRequest,
    },
    transport::streamable_http_client::{
        SseError, StreamableHttpClient, StreamableHttpError, StreamableHttpPostResponse,
        StreamableHttpResponseLimits,
    },
};
use sse_stream::Sse;
use ticketd_core::connector_setup::ConnectorCredentials;

use super::super::{Input, ReadError, ReadPermit, changed_tool, remote::mcp::credential_error};

type Headers = HashMap<HeaderName, HeaderValue>;
type HttpError = StreamableHttpError<reqwest::Error>;

#[derive(Clone)]
pub(in crate::reads) struct GuardedClient {
    pub client: Client,
    pub permit: ReadPermit,
    pub credentials: Arc<ConnectorCredentials>,
    pub inventory_changed: Arc<AtomicBool>,
    pub write: Option<Arc<WriteDispatch>>,
    pub adapter: Arc<dyn super::RemoteConnector>,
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
        call: Option<&rmcp::model::CallToolRequestParams>,
        request: impl Future<Output = Result<T, HttpError>> + Send,
    ) -> Result<T, HttpError> {
        // Verify the approved copy before entering the Stop and Workspace
        // guards. Keep the lease only through the request's first poll.
        let mut approval = if self.adapter.folder().is_some() {
            let adapter = self.adapter.clone();
            let lease = tokio::task::spawn_blocking(move || {
                adapter
                    .folder()
                    .and_then(crate::FolderRemote::approval_lease)
            })
            .await
            .map_err(std::io::Error::other)?
            .ok_or_else(|| std::io::Error::other(changed_tool()))?;
            Some(lease)
        } else {
            None
        };
        let mut request = std::pin::pin!(request);
        let mut first_poll = true;
        poll_fn(|cx| {
            if !first_poll {
                return request.as_mut().poll(cx);
            }
            first_poll = false;
            let _approval = approval.take();
            if let Some(call) = call
                && let Some(write) = &self.write
            {
                if call.name == write.tool {
                    return write.start(call, &self.inventory_changed, || {
                        Some(request.as_mut().poll(cx))
                    });
                }
                if !write.consume_status(call) {
                    return Poll::Ready(Err(std::io::Error::other(changed_tool()).into()));
                }
            }
            // A queued request must carry the original authorization to its
            // first HTTP poll, even if Stop or Disconnect arrived meanwhile.
            match self.permit.while_current(|| {
                if call.is_some() && self.inventory_changed.load(Ordering::Acquire) {
                    return Err(changed_tool());
                }
                self.credentials.check_current().map_err(credential_error)?;
                Ok(request.as_mut().poll(cx))
            }) {
                Ok(Ok(result)) => result,
                Ok(Err(error)) | Err(error) => {
                    Poll::Ready(Err(std::io::Error::other(error).into()))
                }
            }
        })
        .await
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
        let call = match &message {
            ClientJsonRpcMessage::Request(request) => match &request.request {
                ClientRequest::CallToolRequest(call) => Some(call.params.clone()),
                _ => None,
            },
            _ => None,
        };
        let response = self
            .send(
                call.as_ref(),
                self.client.post_message_with_response_limits(
                    uri,
                    message,
                    session_id,
                    auth_header,
                    headers,
                    limits,
                ),
            )
            .await?;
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
            None,
            self.client
                .delete_session(uri, session_id, auth_header, headers),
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
        if self.write.is_some() && last_event_id.is_some() {
            return Err(std::io::Error::other(changed_tool()).into());
        }
        let stream = self
            .send(
                None,
                self.client
                    .get_stream(uri, session_id, last_event_id, auth_header, headers),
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
        if self.write.is_some() && last_event_id.is_some() {
            return Err(std::io::Error::other(changed_tool()).into());
        }
        let stream = self
            .send(
                None,
                self.client.get_stream_with_max_sse_event_size(
                    uri,
                    session_id,
                    last_event_id,
                    auth_header,
                    headers,
                    max_sse_event_size,
                ),
            )
            .await?;
        Ok(self.observe_stream(stream))
    }
}

/// The only capability for one approved tool POST. The workspace fence
/// encloses the first poll and is dropped before returning Pending.
pub(in crate::reads) type FirstEffect =
    Box<dyn FnMut(&mut dyn FnMut()) -> Result<(), ReadError> + Send>;

pub(in crate::reads) struct WriteDispatch {
    tool: String,
    input: Input,
    first_effect: Mutex<DispatchState>,
    status: Mutex<Option<(&'static str, Input)>>,
}

enum DispatchState {
    Waiting(FirstEffect),
    Started,
    Rejected(ReadError),
}

impl WriteDispatch {
    pub fn new(tool: &str, input: Input, effect: FirstEffect) -> Self {
        Self {
            tool: tool.to_owned(),
            input,
            first_effect: Mutex::new(DispatchState::Waiting(effect)),
            status: Mutex::new(None),
        }
    }

    fn start<T>(
        &self,
        call: &rmcp::model::CallToolRequestParams,
        inventory_changed: &AtomicBool,
        poll: impl FnOnce() -> Option<Poll<Result<T, HttpError>>>,
    ) -> Poll<Result<T, HttpError>> {
        let mut state = self
            .first_effect
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut effect = match std::mem::replace(&mut *state, DispatchState::Started) {
            DispatchState::Waiting(effect) => effect,
            previous => {
                *state = previous;
                return Poll::Ready(Err(std::io::Error::other(changed_tool()).into()));
            }
        };
        // The SDK supplies envelope metadata like progressToken. Its arguments
        // must still be byte-for-byte equivalent as structured JSON.
        if call.name != self.tool
            || call.arguments.as_ref() != Some(&self.input)
            || call.input_responses.is_some()
            || call.request_state.is_some()
            || inventory_changed.load(Ordering::Acquire)
        {
            let error = changed_tool();
            *state = DispatchState::Rejected(error.clone());
            return Poll::Ready(Err(std::io::Error::other(error).into()));
        }
        let mut result = None;
        let mut poll = Some(poll);
        let dispatched = effect(&mut || {
            if !inventory_changed.load(Ordering::Acquire)
                && let Some(poll) = poll.take()
            {
                result = poll();
            }
        });
        if let Some(result) = result {
            return result;
        }
        let error = dispatched.err().unwrap_or_else(changed_tool);
        *state = DispatchState::Rejected(error.clone());
        Poll::Ready(Err(std::io::Error::other(error).into()))
    }

    pub fn allow_status(&self, tool: &'static str, input: Input) -> Result<(), ReadError> {
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        if tool == self.tool || status.is_some() {
            return Err(changed_tool());
        }
        *status = Some((tool, input));
        Ok(())
    }

    fn consume_status(&self, call: &rmcp::model::CallToolRequestParams) -> bool {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some_and(|(tool, input)| {
                call.name == tool
                    && call.arguments.as_ref() == Some(&input)
                    && call.input_responses.is_none()
                    && call.request_state.is_none()
            })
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
            DispatchState::Started => (true, None),
            DispatchState::Rejected(error) => (false, Some(error.clone())),
            DispatchState::Waiting(_) => {
                *state = DispatchState::Rejected(ReadError::stopped());
                (false, None)
            }
        }
    }
}

#[cfg(test)]
mod tests;
