use std::{
    future::{Future, poll_fn},
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use futures::{
    Stream, StreamExt, TryStreamExt,
    stream::{self, BoxStream},
};
use http_body_util::{BodyDataStream, Full};
use hyper::{
    Request, StatusCode, Uri,
    body::Bytes,
    client::conn::http1,
    rt::{Read, ReadBufCursor, Write},
};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::connect::HttpConnector;
use reqwest::{
    Url,
    header::{
        ACCEPT, AUTHORIZATION, CONNECTION, CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderMap,
        HeaderName, HeaderValue, RETRY_AFTER, WWW_AUTHENTICATE,
    },
};
use rmcp::{
    model::{ClientJsonRpcMessage, ServerJsonRpcMessage},
    transport::{
        common::http_header::{EVENT_STREAM_MIME_TYPE, JSON_MIME_TYPE},
        streamable_http_client::{
            AuthRequiredError, HttpStatusError, InsufficientScopeError, StreamableHttpError,
            StreamableHttpPostResponse, StreamableHttpResponseLimits,
        },
    },
};
use rustls_platform_verifier::BuilderVerifierExt;
use sse_stream::{Error as SseError, Sse, SseStream};
use tokio_rustls::rustls::{ClientConfig, crypto};
use tower_service::Service;

use super::{Headers, HttpError, ReadError, ToolFence};

const SESSION_ID: HeaderName = HeaderName::from_static("mcp-session-id");
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

pub(in crate::reads::remote) type ToolConnector = HttpsConnector<HttpConnector>;

pub(in crate::reads::remote) fn platform_connector() -> io::Result<ToolConnector> {
    // Use the same provider selection and trust store as reqwest.
    let provider = crypto::CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(crypto::aws_lc_rs::default_provider()));
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(BuilderVerifierExt::with_platform_verifier)
        .map_err(io::Error::other)?
        .with_no_client_auth();
    Ok(connector(config))
}

pub(super) fn connector(config: ClientConfig) -> ToolConnector {
    let mut tcp = HttpConnector::new();
    tcp.enforce_http(false);
    tcp.set_nodelay(true);
    HttpsConnectorBuilder::new()
        .with_tls_config(config)
        .https_or_http()
        .enable_http1()
        .wrap_connector(tcp)
}

pub(super) struct ToolPost {
    pub uri: Arc<str>,
    pub message: ClientJsonRpcMessage,
    pub session: Option<Arc<str>>,
    pub auth: Option<String>,
    pub headers: Headers,
    pub limits: StreamableHttpResponseLimits,
}

impl ToolPost {
    pub async fn send(
        self,
        mut connector: ToolConnector,
        defaults: &HeaderMap,
        fence: ToolFence,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        let mut url = Url::parse(&self.uri).map_err(io::Error::other)?;
        url.set_fragment(None);
        let endpoint: Uri = url.as_str().parse().map_err(io::Error::other)?;
        let request = self.request(&endpoint, defaults)?;

        // DNS, TCP, and TLS run before the fence. This I/O is application-facing
        // and has finished its handshake before Hyper can queue a POST.
        let io = tokio::time::timeout(CONNECT_TIMEOUT, connector.call(endpoint))
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        let (mut sender, connection) = http1::handshake(GuardedIo {
            io,
            first_write: Some(fence),
        })
        .await
        .map_err(hyper_error)?;
        let mut driver = Some(connection);
        let mut response = std::pin::pin!(sender.send_request(request));
        let (parts, body) = poll_fn(|cx| {
            drive(&mut driver, cx);
            response.as_mut().poll(cx).map_err(hyper_error)
        })
        .await?
        .into_parts();

        // Poll the connection from the request/response stream itself. Dropping
        // it for cancellation or deadline closes the I/O and leaves no driver
        // behind that could dispatch a queued POST after this future is gone.
        let mut body = BodyDataStream::new(body);
        let response = stream::poll_fn(move |cx| {
            drive(&mut driver, cx);
            Pin::new(&mut body).poll_next(cx)
        });
        self.decode(parts.status, parts.headers, response).await
    }

    fn request(
        &self,
        endpoint: &Uri,
        defaults: &HeaderMap,
    ) -> Result<Request<Full<Bytes>>, HttpError> {
        let authority = endpoint
            .authority()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing connector host"))?;
        let target = endpoint.path_and_query().map_or("/", |path| path.as_str());
        let body = Full::new(Bytes::from(serde_json::to_vec(&self.message)?));
        let mut request = Request::post(target)
            .header(HOST, authority.as_str())
            .header(CONNECTION, "close")
            .header(ACCEPT, "text/event-stream, application/json")
            .header(CONTENT_TYPE, JSON_MIME_TYPE)
            .body(body)
            .map_err(io::Error::other)?;
        let headers = request.headers_mut();
        if let Some(auth) = &self.auth {
            let mut value =
                HeaderValue::from_str(&format!("Bearer {auth}")).map_err(io::Error::other)?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        if let Some(session) = &self.session {
            headers.insert(
                SESSION_ID,
                HeaderValue::from_str(session).map_err(io::Error::other)?,
            );
        }
        for (name, value) in &self.headers {
            // These are negotiated MCP headers supplied by the worker. The
            // adapter's separate defaults are added only to missing fields.
            if matches!(name.as_str(), "accept" | "mcp-session-id" | "last-event-id") {
                return Err(StreamableHttpError::ReservedHeaderConflict(
                    name.to_string(),
                ));
            }
            headers.append(name.clone(), value.clone());
        }
        for (name, value) in defaults {
            if let reqwest::header::Entry::Vacant(entry) = headers.entry(name) {
                entry.insert(value.clone());
            }
        }
        Ok(request)
    }

    async fn decode(
        self,
        status: StatusCode,
        headers: HeaderMap,
        body: impl Stream<Item = Result<Bytes, hyper::Error>> + Unpin + Send + 'static,
    ) -> Result<StreamableHttpPostResponse, HttpError> {
        if let Some(error) = auth_error(status, &headers)? {
            return Err(error);
        }
        if matches!(status, StatusCode::ACCEPTED | StatusCode::NO_CONTENT) {
            return Ok(StreamableHttpPostResponse::Accepted);
        }
        if status == StatusCode::NOT_FOUND && self.session.is_some() {
            return Err(StreamableHttpError::SessionExpired);
        }
        let content_type = headers
            .get(CONTENT_TYPE)
            .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
        let media_type = content_type
            .as_deref()
            .map(|value| value.split_once(';').map_or(value, |(mime, _)| mime).trim());
        let session = headers
            .get(SESSION_ID)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let is_type = |mime| media_type.is_some_and(|value| value.eq_ignore_ascii_case(mime));
        let json = is_type(JSON_MIME_TYPE);
        let status_error = || {
            let retry_after = headers
                .get(RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
                HttpStatusError::new(status.as_u16(), retry_after).into()
            } else {
                StreamableHttpError::UnexpectedServerResponse(format!("HTTP {status}").into())
            }
        };
        if !status.is_success() && (!json || status == StatusCode::TOO_MANY_REQUESTS) {
            return Err(status_error());
        }
        if json {
            let limit = self.limits.max_json_response_size;
            let content_length = headers
                .get(CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<usize>().ok());
            let result = decode_json(body, content_length, limit).await;
            if status.is_success() {
                return Ok(StreamableHttpPostResponse::Json(result?, session));
            }
            if let Ok(message @ ServerJsonRpcMessage::Error(_)) = result {
                return Ok(StreamableHttpPostResponse::Json(message, session));
            }
            return Err(status_error());
        }
        if is_type(EVENT_STREAM_MIME_TYPE) {
            let stream = bounded_events(body, self.limits.max_sse_event_size);
            return Ok(StreamableHttpPostResponse::Sse(stream, session));
        }
        Err(StreamableHttpError::UnexpectedContentType(content_type))
    }
}

fn auth_error(status: StatusCode, headers: &HeaderMap) -> Result<Option<HttpError>, HttpError> {
    if !matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        return Ok(None);
    }
    let Some(challenge) = headers.get(WWW_AUTHENTICATE) else {
        return Ok(Some(HttpStatusError::new(status.as_u16(), None).into()));
    };
    let header = challenge.to_str().map_err(|_| {
        StreamableHttpError::UnexpectedServerResponse(
            "invalid www-authenticate header value".into(),
        )
    })?;
    Ok(Some(if status == StatusCode::UNAUTHORIZED {
        StreamableHttpError::AuthRequired(AuthRequiredError::new(header.to_owned()))
    } else {
        StreamableHttpError::InsufficientScope(InsufficientScopeError::new(header.to_owned(), None))
    }))
}

async fn decode_json(
    mut body: impl Stream<Item = Result<Bytes, hyper::Error>> + Unpin,
    content_length: Option<usize>,
    limit: usize,
) -> Result<ServerJsonRpcMessage, HttpError> {
    let too_large = || StreamableHttpError::ResponseBodyTooLarge { max_size: limit };
    if content_length.is_some_and(|size| size > limit) {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = body.try_next().await.map_err(hyper_error)? {
        if chunk.len() > limit - bytes.len() {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

#[derive(Default)]
struct EventSize {
    retained: usize,
    line: usize,
    comment: bool,
    previous_cr: bool,
}

impl EventSize {
    fn observe(&mut self, chunk: &[u8], limit: usize) -> io::Result<()> {
        for &byte in chunk {
            if std::mem::take(&mut self.previous_cr) && byte == b'\n' {
                continue;
            }
            if matches!(byte, b'\r' | b'\n') {
                if self.line == 0 {
                    self.retained = 0;
                } else if !self.comment {
                    self.retained = self.retained.saturating_add(self.line).saturating_add(1);
                }
                self.line = 0;
                self.previous_cr = byte == b'\r';
            } else {
                if self.line == 0 {
                    self.comment = byte == b':';
                }
                self.line = self.line.saturating_add(1);
            }
            if self.retained.saturating_add(self.line) > limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "SSE event too large",
                ));
            }
        }
        Ok(())
    }
}

fn bounded_events(
    body: impl Stream<Item = Result<Bytes, hyper::Error>> + Unpin + Send + 'static,
    limit: usize,
) -> BoxStream<'static, Result<Sse, SseError>> {
    let bytes = stream::try_unfold(
        (body, EventSize::default()),
        move |(mut body, mut size)| async move {
            let Some(chunk) = body.try_next().await.map_err(io::Error::other)? else {
                return Ok::<_, io::Error>(None);
            };
            size.observe(&chunk, limit)?;
            Ok(Some((chunk, (body, size))))
        },
    );
    SseStream::from_bytes_stream(bytes).boxed()
}

fn drive(driver: &mut Option<impl Future + Unpin>, cx: &mut Context<'_>) {
    if let Some(connection) = driver.as_mut()
        && Pin::new(connection).poll(cx).is_ready()
    {
        // Hyper forwards connection errors to the response or its body.
        driver.take();
    }
}

fn hyper_error(error: hyper::Error) -> HttpError {
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        if let Some(error) = cause.downcast_ref::<ReadError>() {
            return io::Error::other(error.clone()).into();
        }
        source = cause.source();
    }
    io::Error::other(error).into()
}

struct GuardedIo<T> {
    io: T,
    first_write: Option<ToolFence>,
}

impl<T: Read + Unpin> Read for GuardedIo<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: ReadBufCursor<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_read(cx, buf)
    }
}

impl<T: Write + Unpin> Write for GuardedIo<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let Some(fence) = &mut this.first_write else {
            return Pin::new(&mut this.io).poll_write(cx, bytes);
        };
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let result = fence.poll_write(cx, |cx| Pin::new(&mut this.io).poll_write(cx, bytes));
        match result {
            Poll::Ready(Ok(0)) => Poll::Ready(Err(io::ErrorKind::WriteZero.into())),
            Poll::Ready(Ok(_)) => {
                this.first_write = None;
                result
            }
            Poll::Pending | Poll::Ready(Err(_)) => result,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
