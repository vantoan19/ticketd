use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::sync::Arc;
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
use ticketd_core::connector_setup::LinearCredentials;

use super::{ReadError, ReadPermit, changed, credential_error};

type Headers = HashMap<HeaderName, HeaderValue>;
type HttpError = StreamableHttpError<reqwest::Error>;

#[derive(Clone)]
pub(super) struct GuardedClient {
    pub client: Client,
    pub permit: ReadPermit,
    pub credentials: Arc<LinearCredentials>,
    pub inventory_changed: Arc<AtomicBool>,
}

impl GuardedClient {
    async fn send<T>(
        &self,
        checks_inventory: bool,
        request: impl Future<Output = Result<T, HttpError>> + Send,
    ) -> Result<T, HttpError> {
        let mut request = std::pin::pin!(request);
        let mut first_poll = true;
        poll_fn(|cx| {
            if !first_poll {
                return request.as_mut().poll(cx);
            }
            first_poll = false;
            // The worker can run after the caller requested Stop or after someone
            // disconnected. Check again as the HTTP client begins the request.
            match self.permit.while_current(|| {
                if checks_inventory && self.inventory_changed.load(Ordering::Acquire) {
                    return Err(changed());
                }
                self.credentials.check_current().map_err(|error| match error {
                    ticketd_core::connector_setup::ConnectorCredentialError::SignInAgain => {
                        ReadError {
                            code: "connection_changed",
                            why: "The Linear connection changed before the request was sent.".into(),
                            next: "Check the Plugins page and use --again to request another read.",
                        }
                    }
                    other => credential_error(other),
                })?;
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
        let is_call = matches!(&message, ClientJsonRpcMessage::Request(request)
            if matches!(request.request, ClientRequest::CallToolRequest(_)));
        self.send(
            is_call,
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
            false,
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
            false,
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
            false,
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
