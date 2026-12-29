use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::sync::{Arc, Mutex, PoisonError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use futures::stream::BoxStream;
use reqwest::{
    Client,
    header::{HeaderName, HeaderValue},
};
use rmcp::{
    model::{ClientJsonRpcMessage, ClientRequest},
    transport::streamable_http_client::{
        SseError, StreamableHttpClient, StreamableHttpError, StreamableHttpPostResponse,
        StreamableHttpResponseLimits,
    },
};
use sse_stream::Sse;
use ticketd_core::connector_setup::ConnectorCredentials;

use super::super::{Input, ReadError, ReadPermit, changed_tool, linear::credential_error};

type Headers = HashMap<HeaderName, HeaderValue>;
type HttpError = StreamableHttpError<reqwest::Error>;

#[derive(Clone)]
pub(in crate::reads) struct GuardedClient {
    pub client: Client,
    pub permit: ReadPermit,
    pub credentials: Arc<ConnectorCredentials>,
    pub inventory_changed: Arc<AtomicBool>,
    pub write: Option<Arc<WriteDispatch>>,
}

impl GuardedClient {
    async fn send<T>(
        &self,
        call: Option<&rmcp::model::CallToolRequestParams>,
        request: impl Future<Output = Result<T, HttpError>> + Send,
    ) -> Result<T, HttpError> {
        let mut request = std::pin::pin!(request);
        let mut first_poll = true;
        poll_fn(|cx| {
            if !first_poll {
                return request.as_mut().poll(cx);
            }
            first_poll = false;
            if let Some(call) = call
                && let Some(write) = &self.write
            {
                return write.start(call, &self.inventory_changed, || request.as_mut().poll(cx));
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
                Ok(Err(error)) | Err(error) => Poll::Ready(Err(std::io::Error::other(error).into())),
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
        self.send(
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
        .await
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
        self.send(
            None,
            self.client
                .get_stream(uri, session_id, last_event_id, auth_header, headers),
        )
        .await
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
        self.send(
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
        .await
    }
}

/// The only capability for one approved tool POST. The workspace fence
/// encloses the first poll and is dropped before returning Pending.
pub(in crate::reads) type FirstEffect =
    Box<dyn FnOnce(&mut dyn FnMut()) -> Result<(), ReadError> + Send>;

pub(in crate::reads) struct WriteDispatch {
    tool: &'static str,
    input: Input,
    first_effect: Mutex<DispatchState>,
}

pub(in crate::reads) enum DispatchState {
    Waiting(FirstEffect),
    Started,
    Rejected(ReadError),
}

impl WriteDispatch {
    pub fn new(tool: &'static str, input: Input, effect: FirstEffect) -> Self {
        Self { tool, input, first_effect: Mutex::new(DispatchState::Waiting(effect)) }
    }

    fn start<T>(
        &self,
        call: &rmcp::model::CallToolRequestParams,
        inventory_changed: &AtomicBool,
        poll: impl FnOnce() -> Poll<Result<T, HttpError>>,
    ) -> Poll<Result<T, HttpError>> {
        let mut state = self.first_effect.lock().unwrap_or_else(PoisonError::into_inner);
        let DispatchState::Waiting(effect) = std::mem::replace(&mut *state, DispatchState::Started) else {
            return Poll::Ready(Err(std::io::Error::other(changed_tool()).into()));
        };
        if call.name != self.tool || call.arguments.as_ref() != Some(&self.input)
            || call.meta.is_some() || call.input_responses.is_some() || call.request_state.is_some()
            || inventory_changed.load(Ordering::Acquire)
        {
            let error = changed_tool();
            *state = DispatchState::Rejected(error.clone());
            return Poll::Ready(Err(std::io::Error::other(error).into()));
        }
        let mut result = None;
        let mut poll = Some(poll);
        let dispatched = effect(&mut || {
            if !inventory_changed.load(Ordering::Acquire) && let Some(poll) = poll.take() {
                result = Some(poll());
            }
        });
        if let Some(result) = result {
            return result;
        }
        let error = dispatched.err().unwrap_or_else(changed_tool);
        *state = DispatchState::Rejected(error.clone());
        Poll::Ready(Err(std::io::Error::other(error).into()))
    }

    pub fn started(&self) -> bool {
        matches!(*self.first_effect.lock().unwrap_or_else(PoisonError::into_inner), DispatchState::Started)
    }

    pub fn rejection(&self) -> Option<ReadError> {
        match &*self.first_effect.lock().unwrap_or_else(PoisonError::into_inner) {
            DispatchState::Rejected(error) => Some(error.clone()),
            _ => None,
        }
    }
}
