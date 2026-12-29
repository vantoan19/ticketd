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
        ServerConfig,
        crypto::aws_lc_rs,
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    },
};

use super::*;
use crate::reads::{ReadAdmission, ReadCaller, linear::LinearTools};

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
    timeout(Duration::from_secs(10), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: &'static str =
            Box::leak(format!("https://{}/mcp", listener.local_addr().unwrap()).into_boxed_str());
        let (handshake_waiting, wait_for_handshake) = oneshot::channel();
        let (release_handshake, handshake_released) = oneshot::channel();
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
            let mut wire = vec![0; 4096];
            let count = match socket.read(&mut wire).await {
                Ok(count) => count,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => 0,
                Err(error) => panic!("{error}"),
            };
            wire.truncate(count);
            if count != 0 {
                let body = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]}}"#;
                socket.write_all(format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len(),
                ).as_bytes()).await.unwrap();
                socket.shutdown().await.unwrap();
            }
            wire
        });
        let (_directory, credentials) = binding(address).await;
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
        let client = GuardedClient {
            client: Client::builder().no_proxy()
                .tls_certs_only([reqwest::Certificate::from_der(CA).unwrap()])
                .retry(reqwest::retry::never())
                .build().unwrap(),
            permit: ReadPermit {
                admission: ReadAdmission {
                    caller: ReadCaller {
                        chat_id: "fixture-chat".into(),
                        participant_id: None,
                        run_id: None,
                        agent_id: None,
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
            },
            credentials: Arc::new(credentials),
            inventory_changed: Arc::new(AtomicBool::new(false)),
            write: Some(write.clone()),
            adapter: Arc::new(LinearTools::default()),
        };
        let call = tokio::spawn(async move {
            let message = serde_json::from_value(json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "save_issue", "arguments": {}}
            })).unwrap();
            client.post_message(
                Arc::from(address), message, None, None, Headers::new(),
            ).await
        });
        wait_for_handshake.await.unwrap();
        stopped.store(true, Ordering::Release);
        release_handshake.send(()).unwrap();
        let result = call.await.unwrap();
        let wire = server.await.unwrap();
        assert!(wire.is_empty(), "sent {} tool POST bytes after Stop", wire.len());
        assert!(result.is_err());
        assert!(!write.finish().0);
    }).await.unwrap();
}
