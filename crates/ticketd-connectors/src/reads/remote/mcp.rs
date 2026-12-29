//! Limits, result classification, and secret checks shared by MCP providers.

use std::borrow::Cow;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, SystemTime};

use rmcp::{
    ClientHandler, RoleClient, ServiceError,
    model::{
        CallToolRequest, CallToolRequestParams, CallToolResponse, CallToolResult,
        CancelledNotification, CancelledNotificationParam, ClientConfig, ClientRequest, Extensions,
        ListToolsRequest, ProtocolVersion, RequestId, ServerResult, Tool,
    },
    service::{
        ClientInitializeError, NotificationContext, Peer, PeerRequestOptions, RunningService,
    },
    transport::streamable_http_client::StreamableHttpError,
};
use serde_json::Value;
use ticketd_core::connector_setup::{
    ConnectorCredential, ConnectorCredentialError, ConnectorCredentials,
};

use super::{
    super::{ReadError, ReadPermit},
    transport::{RequestPermit, WriteDispatch},
};
use crate::linear::{RESPONSE_LIMIT, TOOL_COUNT_LIMIT, TOOL_PAGE_LIMIT};

pub(in crate::reads) fn connection_changed() -> ReadError {
    ReadError {
        code: "connection_changed",
        why: "The connection changed during this read.".into(),
        next: "Check the Plugins page and use --again to request another read.",
    }
}

pub(in crate::reads) async fn load_credential(
    credentials: Arc<ConnectorCredentials>,
    refused: Option<Arc<ConnectorCredential>>,
) -> Result<Arc<ConnectorCredential>, ReadError> {
    tokio::task::spawn_blocking(move || match refused {
        Some(previous) => credentials.refused(&previous),
        None => credentials.read(),
    })
    .await
    .map_err(|_| unavailable())?
    .map(Arc::new)
    .map_err(credential_error)
}

pub(in crate::reads) struct InventoryClient(pub(in crate::reads) Arc<AtomicBool>);

impl ClientHandler for InventoryClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default().with_protocol_version(ProtocolVersion::V_2025_11_25)
    }

    async fn on_tool_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.0.store(true, Ordering::Release);
    }
}

#[derive(Clone, Copy)]
pub(super) struct RequestAuthority<'a> {
    pub read: &'a ReadPermit,
    pub write: Option<&'a Arc<WriteDispatch>>,
}

impl<'a> RequestAuthority<'a> {
    pub(super) fn read(permit: &'a ReadPermit) -> Self {
        Self {
            read: permit,
            write: None,
        }
    }

    fn bind(&self, extensions: &mut Extensions) -> RequestLifetime {
        let active = Arc::new(AtomicBool::new(true));
        extensions.insert(RequestPermit {
            read: self.read.clone(),
            write: self.write.cloned(),
            active: active.clone(),
        });
        RequestLifetime {
            active,
            cancellation: None,
        }
    }
}

struct RequestLifetime {
    active: Arc<AtomicBool>,
    cancellation: Option<(Peer<RoleClient>, RequestId)>,
}

impl RequestLifetime {
    async fn send(
        mut self,
        line: &Peer<RoleClient>,
        request: ClientRequest,
    ) -> Result<ServerResult, ServiceError> {
        let handle = line
            .send_cancellable_request(request, PeerRequestOptions::no_options())
            .await?;
        self.cancellation = Some((line.clone(), handle.id.clone()));
        let response = handle.await_response().await;
        self.cancellation.take();
        response
    }
}

impl Drop for RequestLifetime {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        if let Some((peer, id)) = self.cancellation.take() {
            let notification = CancelledNotification::new(CancelledNotificationParam::new(
                Some(id),
                Some("request abandoned by the caller".into()),
            ));
            tokio::spawn(async move {
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    peer.send_notification(notification.into()),
                )
                .await;
            });
        }
    }
}

pub(super) async fn call_tool_once(
    line: &Peer<RoleClient>,
    params: CallToolRequestParams,
    authority: RequestAuthority<'_>,
) -> Result<CallToolResponse, ServiceError> {
    let mut request = CallToolRequest::new(params);
    match authority
        .bind(&mut request.extensions)
        .send(line, request.into())
        .await?
    {
        ServerResult::CallToolResult(result) => Ok(CallToolResponse::Complete(result)),
        ServerResult::InputRequiredResult(result) => Ok(CallToolResponse::InputRequired(result)),
        ServerResult::CreateTaskResult(result) => Ok(CallToolResponse::Task(result)),
        ServerResult::EmptyResult(_) => Ok(CallToolResponse::Complete(CallToolResult::default())),
        ServerResult::TaskAckResult(ack) => {
            let mut result = CallToolResult::default();
            result.result_type = Some(ack.result_type);
            result.meta = ack.meta;
            Ok(CallToolResponse::Complete(result))
        }
        ServerResult::CustomResult(custom) => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct MetaOnly {
                #[serde(rename = "_meta")]
                meta: rmcp::model::MetaObject,
            }
            let meta = serde_json::from_value::<MetaOnly>(custom.0)
                .map_err(|_| ServiceError::UnexpectedResponse)?;
            let mut result = CallToolResult::default();
            result.meta = Some(meta.meta);
            Ok(CallToolResponse::Complete(result))
        }
        _ => Err(ServiceError::UnexpectedResponse),
    }
}

pub(super) async fn inventory(
    line: &RunningService<RoleClient, InventoryClient>,
    permit: &ReadPermit,
) -> Result<Vec<Tool>, Fault> {
    let mut cursor = None;
    let mut tools = Vec::new();
    let mut bytes = 0;
    for _ in 0..TOOL_PAGE_LIMIT {
        let params = cursor
            .take()
            .map(|cursor| rmcp::model::PaginatedRequestParams::default().with_cursor(Some(cursor)));
        let mut request = ListToolsRequest {
            method: Default::default(),
            params,
            extensions: Extensions::default(),
        };
        let response = RequestAuthority::read(permit)
            .bind(&mut request.extensions)
            .send(line, request.into())
            .await
            .map_err(service_fault)?;
        let ServerResult::ListToolsResult(page) = response else {
            return Err(unexpected().into());
        };
        if page.tools.len() > TOOL_COUNT_LIMIT - tools.len() {
            return Err(unexpected().into());
        }
        let size = serde_json::to_vec(&page.tools)
            .map_err(|_| unexpected())?
            .len();
        if size > RESPONSE_LIMIT - bytes {
            return Err(unexpected().into());
        }
        bytes += size;
        tools.extend(page.tools);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(tools);
        }
    }
    Err(unexpected().into())
}

pub(in crate::reads) fn safe_value(
    value: &impl serde::Serialize,
    current: &ConnectorCredential,
    previous: Option<&ConnectorCredential>,
) -> bool {
    safe_value_with_secrets(
        value,
        current
            .secrets()
            .chain(previous.into_iter().flat_map(ConnectorCredential::secrets)),
    )
}

pub(crate) fn safe_value_with_secrets<'a>(
    value: &impl serde::Serialize,
    secrets: impl Iterator<Item = &'a str>,
) -> bool {
    let Ok(value) = serde_json::to_value(value) else {
        return false;
    };
    fn contains(value: &Value, secret: &str) -> bool {
        match value {
            Value::String(text) => text.contains(secret),
            Value::Object(fields) => fields
                .iter()
                .any(|(key, value)| key.contains(secret) || contains(value, secret)),
            Value::Array(items) => items.iter().any(|value| contains(value, secret)),
            _ => false,
        }
    }
    !secrets
        .filter(|secret| !secret.is_empty())
        .any(|secret| contains(&value, secret))
}

pub(in crate::reads) enum Fault {
    Unauthorized,
    SessionEnded,
    Read(ReadError),
}

impl From<ReadError> for Fault {
    fn from(error: ReadError) -> Self {
        Self::Read(error)
    }
}

impl Fault {
    pub(in crate::reads) fn guidance(self) -> ReadError {
        match self {
            Self::Read(error) => error,
            Self::Unauthorized => ReadError {
                code: "service_refused",
                why: "The service still refused the saved sign-in.".into(),
                next: "Check the account in Settings → Plugins before trying again.",
            },
            Self::SessionEnded => ReadError {
                code: "session_ended",
                why: "The service ended the connection before returning the result.".into(),
                next: "Use --again to request another read.",
            },
        }
    }
}

pub(in crate::reads) fn initialize_fault(error: ClientInitializeError) -> Fault {
    match error {
        ClientInitializeError::TransportError { error, .. } => transport_fault(&error),
        _ => unexpected().into(),
    }
}

pub(in crate::reads) fn service_fault(error: ServiceError) -> Fault {
    match error {
        ServiceError::TransportSend(error) => transport_fault(&error),
        _ => unexpected().into(),
    }
}

fn transport_fault(error: &rmcp::transport::DynamicTransportError) -> Fault {
    match error
        .error
        .downcast_ref::<StreamableHttpError<reqwest::Error>>()
    {
        Some(StreamableHttpError::AuthRequired(_)) => Fault::Unauthorized,
        Some(StreamableHttpError::SessionExpired | StreamableHttpError::UnexpectedEndOfStream) => {
            Fault::SessionEnded
        }
        Some(StreamableHttpError::InsufficientScope(_)) => forbidden().into(),
        Some(StreamableHttpError::HttpStatus(status)) if status.status == 401 => {
            Fault::Unauthorized
        }
        Some(StreamableHttpError::HttpStatus(status)) if status.status == 403 => forbidden().into(),
        Some(StreamableHttpError::HttpStatus(status)) if status.status == 429 => {
            limited(status.retry_after.as_deref()).into()
        }
        Some(StreamableHttpError::HttpStatus(status)) if status.status >= 500 => {
            unavailable().into()
        }
        // reqwest's MCP adapter currently retains unchallenged 401/403 on POST
        // as a status prefix it creates itself. The error body limit above is zero.
        Some(StreamableHttpError::UnexpectedServerResponse(status))
            if status.starts_with("HTTP 401 ") =>
        {
            Fault::Unauthorized
        }
        Some(StreamableHttpError::UnexpectedServerResponse(status))
            if status.starts_with("HTTP 403 ") =>
        {
            forbidden().into()
        }
        Some(StreamableHttpError::Client(error))
            if error.status() == Some(reqwest::StatusCode::UNAUTHORIZED) =>
        {
            Fault::Unauthorized
        }
        Some(StreamableHttpError::Client(error))
            if error.status() == Some(reqwest::StatusCode::FORBIDDEN) =>
        {
            forbidden().into()
        }
        Some(StreamableHttpError::Client(_)) => unavailable().into(),
        Some(StreamableHttpError::Io(error)) => error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<ReadError>())
            .cloned()
            .unwrap_or_else(unavailable)
            .into(),
        _ => unexpected().into(),
    }
}

fn limited(retry_after: Option<&str>) -> ReadError {
    let retry = retry_after.and_then(|header| {
        header.trim().parse::<u64>().ok().or_else(|| {
            httpdate::parse_http_date(header).ok().map(|when| {
                when.duration_since(SystemTime::now())
                    .unwrap_or_default()
                    .as_secs()
            })
        })
    });
    let why = match retry {
        Some(seconds) => {
            format!("The service’s rate limit was reached. Try again in {seconds} seconds.").into()
        }
        None => "The service’s rate limit was reached. The service didn’t say when it will reset."
            .into(),
    };
    ReadError {
        code: "rate_limited",
        why,
        next: "Use --again when you retry the read.",
    }
}

pub(in crate::reads) fn credential_error(error: ConnectorCredentialError) -> ReadError {
    match error {
        ConnectorCredentialError::Disconnected => ReadError {
            code: "disconnected",
            why: "The service isn’t connected.".into(),
            next: "The person can connect the service in the Chat or in Settings → Plugins.",
        },
        ConnectorCredentialError::SignInAgain => ReadError {
            code: "sign_in_again",
            why: "The sign-in ended.".into(),
            next: "The person can sign in again in the Chat or in Settings → Plugins.",
        },
        ConnectorCredentialError::NotNow(why) => ReadError {
            code: "connection_unavailable",
            why: why.into(),
            next: "Continue with the rest of the task while the sign-in is unavailable.",
        },
    }
}

pub(in crate::reads) fn changed() -> ReadError {
    ReadError {
        code: "blocked",
        why: "This tool is missing or differs from the reviewed version.".into(),
        next: "Ask the person to check the connection in Settings → Plugins.",
    }
}

pub(in crate::reads) fn withheld() -> ReadError {
    ReadError {
        code: "answer_withheld",
        why: "The connector result was withheld because it contained sign-in information.".into(),
        next: "Continue without using this connector result.",
    }
}

fn forbidden() -> ReadError {
    ReadError {
        code: "forbidden",
        why: "The signed-in account doesn’t have access to this read.".into(),
        next: "Check the account’s permissions before trying again.",
    }
}

pub(in crate::reads) fn unavailable() -> ReadError {
    ReadError {
        code: "service_unavailable",
        why: "Couldn’t reach the service.".into(),
        next: "Check the connection and use --again to request another read.",
    }
}

pub(in crate::reads) fn unexpected() -> ReadError {
    ReadError {
        code: "unexpected_reply",
        why: "The service returned a response ticketd couldn’t use.".into(),
        next: "Check the service before trying again.",
    }
}

pub(crate) fn result_payloads(result: &Value) -> impl Iterator<Item = Cow<'_, Value>> {
    result
        .get("structuredContent")
        .map(Cow::Borrowed)
        .into_iter()
        .chain(
            result
                .get("content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|part| serde_json::from_str(part.get("text")?.as_str()?).ok())
                .map(Cow::Owned),
        )
}

pub(crate) fn contradictory_result(result: &Value) -> bool {
    contradictory_change(result)
        || result_payloads(result).any(|payload| contradictory_change(&payload))
}

// A successful protocol exchange can still explicitly report a failed or
// partially applied change. Only inspect outcome fields, not arbitrary item data.
pub(crate) fn contradictory_change(value: &Value) -> bool {
    ["isError", "partial", "partialSuccess", "partial_success"]
        .into_iter()
        .any(|field| value.get(field).and_then(Value::as_bool) == Some(true))
        || ["ok", "success", "complete"]
            .into_iter()
            .any(|field| value.get(field).and_then(Value::as_bool) == Some(false))
        || ["error", "errors", "errorMessages", "warnings"]
            .into_iter()
            .filter_map(|field| value.get(field))
            .any(|value| match value {
                Value::Null | Value::Bool(false) => false,
                Value::String(value) => !value.is_empty(),
                Value::Array(items) => !items.is_empty(),
                Value::Object(fields) => !fields.is_empty(),
                _ => true,
            })
        || matches!(
            value.get("status").and_then(Value::as_str),
            Some("error" | "failed" | "partial" | "partial_success" | "cancelled" | "canceled")
        )
}

pub(in crate::reads) fn discovery_timeout() -> ReadError {
    ReadError {
        code: "timeout",
        why: "The service did not list its tools within 30 seconds.".into(),
        next: "Check the service and use --again to request another read.",
    }
}

pub(in crate::reads) async fn watch_binding(
    credentials: &Arc<ConnectorCredentials>,
    permit: &ReadPermit,
) -> ReadError {
    // Renewal preserves the binding revision, so it does not end a line already
    // in use. Disconnect and replacement end it even while waiting for a reply.
    loop {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let credentials = credentials.clone();
        match tokio::task::spawn_blocking(move || credentials.check_current()).await {
            Ok(Err(
                ConnectorCredentialError::SignInAgain | ConnectorCredentialError::Disconnected,
            )) => {
                return connection_changed();
            }
            Ok(_) => {}
            Err(_) => return unavailable(),
        }
        if let Err(error) = permit.check() {
            return error;
        }
    }
}
