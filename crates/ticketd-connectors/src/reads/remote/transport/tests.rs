#![allow(clippy::unwrap_used)]

use serde_json::json;
use ticketd_core::{Workspace, WorkspaceSession, connector_setup::PluginConnectorId};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{oneshot, watch},
    time::{Duration, timeout},
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ClientConfig, RootCertStore, ServerConfig,
        crypto::aws_lc_rs,
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    },
};

use super::*;
use crate::reads::{ReadAdmission, ReadCaller, linear::LinearTools};

// Loopback-only fixture certificates with a checked-in test key. The fixture
// client trusts this private CA explicitly; the production client never does.
const CA: &[u8] = include_bytes!("fixtures/ca.der");
const CERTIFICATE: &[u8] = include_bytes!("fixtures/localhost.der");
const KEY: &[u8] = include_bytes!("fixtures/localhost-key.der");

async fn binding(address: &str) -> (tempfile::TempDir, ConnectorCredentials) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    drop(Workspace::open(&path).unwrap());
    let session = WorkspaceSession::for_file_with_memory_keys(path).unwrap();
    let pending = session
        .read(|workspace| {
            workspace.begin_plugin_connector_sign_in(
                PluginConnectorId::Linear,
                "lin_api_planted_fixture_key".into(),
            )
        })
        .unwrap();
    let checked = pending
        .check(address, &(), |_, _| {
            Box::pin(async {
                Ok(crate::SignIn {
                    account: crate::Account {
                        id: "fixture-member".into(),
                        name: "Fixture Member".into(),
                        workspace_id: "fixture-team".into(),
                        workspace: "Fixture Team".into(),
                    },
                    tools: Vec::new(),
                })
            })
        })
        .await
        .unwrap();
    session
        .write(|workspace| workspace.complete_plugin_connector_sign_in(checked))
        .unwrap();
    let binding = session
        .read(|workspace| Ok(workspace.linear_credentials(address).unwrap()))
        .unwrap();
    (directory, binding)
}

#[tokio::test]
async fn stop_before_tls_is_ready_sends_zero_tool_post_bytes() {
    exercise_tls_stop(true).await;
}

#[tokio::test]
async fn accepted_tool_post_finishes_after_stop() {
    exercise_tls_stop(false).await;
}

async fn exercise_tls_stop(stop_before_tls: bool) {
    timeout(Duration::from_secs(10), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = Arc::<str>::from(format!(
            "https://{}/mcp?connector=fixture",
            listener.local_addr().unwrap(),
        ));
        let (handshake_waiting, wait_for_handshake) = oneshot::channel();
        let (release_handshake, handshake_released) = oneshot::channel();
        let (received, request_received) = oneshot::channel();
        let (reply, reply_released) = oneshot::channel();
        let server = tokio::spawn(async move {
            let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                .with_safe_default_protocol_versions().unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from(CERTIFICATE)],
                    PrivatePkcs8KeyDer::from(KEY).into(),
                )
                .unwrap();
            let (socket, _) = listener.accept().await.unwrap();
            // The actual TCP connection is established and ClientHello has
            // arrived. Withhold TLS readiness until the caller commits Stop.
            assert_ne!(socket.peek(&mut [0]).await.unwrap(), 0);
            handshake_waiting.send(()).unwrap();
            handshake_released.await.unwrap();
            let mut socket = TlsAcceptor::from(Arc::new(config)).accept(socket).await.unwrap();
            let wire = read_post(&mut socket).await;
            if !wire.is_empty() {
                let _ = received.send(());
                reply_released.await.unwrap();
                let message = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]}}"#;
                let body = format!("data: {message}\r\n\r\n");
                socket.write_all(format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len(),
                ).as_bytes()).await.unwrap();
                let _ = socket.shutdown().await;
            }
            wire
        });
        let (_directory, credentials) = binding(&address).await;
        let stopped = Arc::new(AtomicBool::new(false));
        let write = Arc::new(WriteDispatch::new("save_issue", Input::new(), Box::new({
            let stopped = stopped.clone();
            move |effect| {
                if stopped.load(Ordering::Acquire) {
                    return Err(ReadError::stopped());
                }
                effect();
                Ok(())
            }
        })));
        write.set_deadline(Instant::now() + Duration::from_secs(10));
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(CA)).unwrap();
        let config = ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions().unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let permit = ReadPermit {
                admission: ReadAdmission {
                    caller: ReadCaller {
                        chat_id: "fixture-chat".into(),
                        participant_id: None,
                        run_id: None,
                        agent_id: None,
                        turn_id: None,
                        advice_lead_chat_id: None,
                    },
                    while_current: Arc::new(|effect| {
                        effect();
                        true
                    }),
                    change_approval: None,
                    unattended_refusal: None,
                },
                shutdown: watch::channel(false).0,
                policy: None,
            };
        let client = GuardedClient {
            client: Client::builder().no_proxy().build().unwrap(),
            tool_connector: http::connector(config),
            default_headers: HeaderMap::from_iter([(
                HeaderName::from_static("x-fixture-account"), HeaderValue::from_static("fixture")
            )]),
            startup: Arc::new(Mutex::new(None)),
            credentials: Arc::new(credentials),
            inventory_changed: Arc::new(AtomicBool::new(false)),
            adapter: Arc::new(LinearTools::default()),
        };
        let request_write = Arc::clone(&write);
        let call = tokio::spawn(async move {
            let mut message: ClientJsonRpcMessage = serde_json::from_value(json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "save_issue", "arguments": {}}
            })).unwrap();
            let ClientJsonRpcMessage::Request(request) = &mut message else {
                panic!("fixture request");
            };
            let ClientRequest::CallToolRequest(call) = &mut request.request else {
                panic!("fixture tool call");
            };
            call.extensions.insert(RequestPermit {
                read: permit,
                write: Some(request_write),
                active: Arc::new(AtomicBool::new(true)),
            });
            client.post_message(
                address, message, Some(Arc::from("fixture-session")), Some("synthetic-token".into()),
                Headers::from_iter([(
                    HeaderName::from_static("mcp-protocol-version"), HeaderValue::from_static("2025-11-25")
                )]),
            ).await
        });
        wait_for_handshake.await.unwrap();
        if stop_before_tls {
            stopped.store(true, Ordering::Release);
        }
        release_handshake.send(()).unwrap();
        if !stop_before_tls {
            request_received.await.unwrap();
            stopped.store(true, Ordering::Release);
        }
        let _ = reply.send(());
        let result = call.await.unwrap();
        let wire = server.await.unwrap();
        if stop_before_tls {
            assert!(wire.is_empty(), "sent {} tool POST bytes after Stop", wire.len());
            assert!(result.is_err());
            assert!(!write.finish().0);
        } else {
            let StreamableHttpPostResponse::Sse(mut stream, _) = result.unwrap() else {
                panic!("expected the tool's event stream");
            };
            let event = stream.next().await.unwrap().unwrap();
            let message: ServerJsonRpcMessage =
                serde_json::from_str(&event.data.unwrap()).unwrap();
            assert!(matches!(message, ServerJsonRpcMessage::Response(_)));
            assert!(stream.next().await.is_none());
            assert!(write.finish().0);
            let request = String::from_utf8(wire).unwrap();
            let (headers, body) = request.split_once("\r\n\r\n").unwrap();
            assert!(headers.starts_with("POST /mcp?connector=fixture HTTP/1.1\r\n"));
            assert!(headers.contains("authorization: Bearer synthetic-token"));
            assert!(headers.contains("mcp-session-id: fixture-session"));
            assert!(headers.contains("mcp-protocol-version: 2025-11-25"));
            assert!(headers.contains("x-fixture-account: fixture"));
            let body: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(body["method"], "tools/call");
            assert_eq!(body["params"]["name"], "save_issue");
        }
    }).await.unwrap();
}

async fn read_post(socket: &mut (impl tokio::io::AsyncRead + Unpin)) -> Vec<u8> {
    let mut wire = Vec::new();
    let mut chunk = [0; 4096];
    loop {
        match socket.read(&mut chunk).await {
            Ok(0) => return wire,
            Ok(count) => wire.extend_from_slice(&chunk[..count]),
            // A stopped client can reset the socket or abort it on Windows.
            // Preserve even a partial POST for the caller's zero-byte assertion.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::ConnectionAborted
                ) =>
            {
                return wire;
            }
            Err(error) => panic!("{error}"),
        }
        let Some(end) = wire.windows(4).position(|bytes| bytes == b"\r\n\r\n") else {
            continue;
        };
        let headers = std::str::from_utf8(&wire[..end]).unwrap();
        let length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap();
        if wire.len() >= end + 4 + length {
            return wire;
        }
    }
}
