use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::Barrier,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::*;

const OLD_ACCESS: &str = "planted-expiring-access";
const NEW_ACCESS: &str = "planted-rotated-access";
const OLD_REFRESH: &str = "planted-refresh";
const NEW_REFRESH: &str = "planted-rotated-refresh";

struct OAuthServer {
    address: &'static str,
    listener: TcpListener,
}

impl OAuthServer {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap()).leak();
        listener.set_nonblocking(true).unwrap();
        Self { address, listener }
    }

    fn reply(&self, status: u16, body: &str) -> (String, HashMap<String, String>) {
        self.reply_after(status, body, || {})
    }

    fn reply_after(
        &self,
        status: u16,
        body: &str,
        before_response: impl FnOnce(),
    ) -> (String, HashMap<String, String>) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let accepted = loop {
            match self.listener.accept() {
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                accepted => break accepted,
            }
        };
        let (mut stream, _) = accepted.unwrap();
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut request = String::new();
        reader.read_line(&mut request).unwrap();
        let mut size = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                size = length.trim().parse::<usize>().unwrap();
            }
        }
        let mut form = vec![0; size];
        reader.read_exact(&mut form).unwrap();
        before_response();
        write!(
            stream,
            "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len(),
        )
        .unwrap();
        let form = url::form_urlencoded::parse(&form).into_owned().collect();
        (request, form)
    }
}

fn expires_in(seconds: u64) -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + seconds
}

fn install(workspace: &mut Workspace, server: &OAuthServer, expires_at: Option<u64>) {
    install_grant(
        workspace,
        server.address,
        BrowserGrant {
            resource: server.address.into(),
            token_endpoint: format!("{}/token", server.address),
            revocation_endpoint: Some(format!("{}/revoke", server.address)),
            client_id: "isolated-registration".into(),
            client_secret: None,
            auth_method: BrowserClientAuth::None,
            access_token: OLD_ACCESS.into(),
            refresh_token: Some(OLD_REFRESH.into()),
            expires_at,
        },
    );
}

fn install_grant(workspace: &mut Workspace, address: &'static str, grant: BrowserGrant) {
    let checked = workspace
        .begin_plugin_connector_browser_sign_in(PluginConnectorId::Linear)
        .unwrap()
        .check(address, grant, sign_in("Synthetic").tools)
        .unwrap();
    workspace
        .complete_plugin_connector_sign_in(checked)
        .unwrap();
}

#[test]
fn simultaneous_callers_use_the_same_saved_rotation() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let server = OAuthServer::new();
    install(&mut workspace, &server, Some(1));
    let first = workspace.linear_credentials(server.address).unwrap();
    let second = workspace.linear_credentials(server.address).unwrap();
    drop(workspace);

    let barrier = Barrier::new(3);
    std::thread::scope(|scope| {
        let provider = scope.spawn(|| {
            let (line, form) = server.reply(
                200,
                &format!(
                    r#"{{"access_token":"{NEW_ACCESS}","token_type":"Bearer","refresh_token":"{NEW_REFRESH}","expires_in":3600}}"#
                ),
            );
            assert_eq!(line, "POST /token HTTP/1.1\r\n");
            assert_eq!(
                form,
                HashMap::from([
                    ("client_id".into(), "isolated-registration".into()),
                    ("resource".into(), server.address.into()),
                    ("grant_type".into(), "refresh_token".into()),
                    ("refresh_token".into(), OLD_REFRESH.into()),
                ])
            );
        });
        let first = scope.spawn(|| {
            barrier.wait();
            first.read()
        });
        let second = scope.spawn(|| {
            barrier.wait();
            second.read()
        });
        barrier.wait();
        provider.join().unwrap();
        for credential in [first.join().unwrap(), second.join().unwrap()] {
            assert_eq!(credential.unwrap().access_token(), NEW_ACCESS);
        }
        assert!(matches!(
            server.listener.accept(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
        ));
    });

    let reopened = open(&path, &keychain);
    let saved = reopened
        .linear_credentials(server.address)
        .unwrap()
        .read()
        .unwrap();
    assert_eq!(saved.access_token(), NEW_ACCESS);
    assert!(saved.secrets().any(|value| value == NEW_REFRESH));
}

#[test]
fn diagnostic_read_reports_busy_during_rotation_then_reads_the_saved_grant() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let mut workspace = open(&path, &Arc::new(MemoryKeychain::default()));
    let server = OAuthServer::new();
    install(&mut workspace, &server, Some(1));
    let renewal = workspace.linear_credentials(server.address).unwrap();
    let diagnostic = workspace.linear_credentials(server.address).unwrap();
    drop(workspace);

    std::thread::scope(|scope| {
        let provider = scope.spawn(|| {
            server.reply_after(
                200,
                &format!(r#"{{"access_token":"{NEW_ACCESS}","token_type":"Bearer"}}"#),
                || {
                    assert!(matches!(
                        diagnostic.read_for_check(),
                        Err(ConnectorCredentialError::NotNow(
                            "Another ticketd may be updating the browser sign-in. Try again."
                        ))
                    ));
                },
            )
        });
        assert_eq!(renewal.read().unwrap().access_token(), NEW_ACCESS);
        assert_eq!(provider.join().unwrap().1["refresh_token"], OLD_REFRESH);
    });
    assert_eq!(
        diagnostic.read_for_check().unwrap().access_token(),
        NEW_ACCESS
    );
    assert!(matches!(
        server.listener.accept(),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
    ));
}

#[test]
fn a_late_refusal_uses_the_rotation_without_retiring_the_original_call() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let mut workspace = open(&path, &Arc::new(MemoryKeychain::default()));
    let server = OAuthServer::new();
    install(&mut workspace, &server, None);
    let active = workspace.linear_credentials(server.address).unwrap();
    let other_chat = workspace.linear_credentials(server.address).unwrap();
    drop(workspace);
    let in_flight = active.read().unwrap();
    let refused = other_chat.read().unwrap();
    std::thread::scope(|scope| {
        let provider = scope.spawn(|| {
            server.reply(
                200,
                &format!(r#"{{"access_token":"{NEW_ACCESS}","token_type":"bearer"}}"#),
            )
        });
        let rotated = other_chat.refused(&refused).unwrap();
        assert_eq!(rotated.access_token(), NEW_ACCESS);
        assert_eq!(provider.join().unwrap().1["refresh_token"], OLD_REFRESH);
    });
    let rotated = active.refused(&in_flight).unwrap();
    assert_eq!(rotated.access_token(), NEW_ACCESS);
    assert!(rotated.secrets().any(|secret| secret == OLD_REFRESH));
    assert_eq!(in_flight.access_token(), OLD_ACCESS);
    assert_eq!(active.check_current(), Ok(()));
    assert!(matches!(
        server.listener.accept(),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
    ));
}

#[test]
fn renewal_keeps_grants_that_are_safe_to_retry() {
    let cases = [
        (400, r#"{"error":"invalid_grant"}"#, true),
        (401, r#"{"error":"invalid_client"}"#, true),
        (400, r#"{"error":"unauthorized_client"}"#, true),
        (200, "{", true),
        (
            200,
            r#"{"access_token":"planted-access","token_type":"bearer","refresh_token":""}"#,
            true,
        ),
        (504, "Gateway timeout", true),
        (400, "<html>sign in</html>", false),
        (429, r#"{"error":"invalid_grant"}"#, false),
        (503, r#"{"error":"invalid_grant"}"#, false),
    ];
    for (status, body, ended) in cases {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.ticketd");
        let keychain = Arc::new(MemoryKeychain::default());
        let mut workspace = open(&path, &keychain);
        let server = OAuthServer::new();
        install(&mut workspace, &server, Some(1));
        let saved = workspace.linear_credentials(server.address).unwrap();
        drop(workspace);
        let failure = std::thread::scope(|scope| {
            scope.spawn(|| server.reply(status, body));
            saved.read().err().unwrap()
        });
        let expected = if ended {
            assert_eq!(failure, ConnectorCredentialError::SignInAgain);
            PluginConnectorStatus::SignInAgain
        } else {
            assert!(matches!(failure, ConnectorCredentialError::NotNow(_)));
            drop(server);
            assert!(matches!(
                saved.read(),
                Err(ConnectorCredentialError::NotNow(_))
            ));
            PluginConnectorStatus::Connected
        };
        let reopened = open(&path, &keychain);
        assert_eq!(reopened.linear_connector().unwrap().status, expected);
    }
}

#[test]
fn a_temporary_renewal_failure_only_falls_back_to_an_unrefused_token_with_time_left() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let server = OAuthServer::new();
    install(&mut workspace, &server, Some(expires_in(55)));
    let address = server.address;
    let saved = workspace.linear_credentials(address).unwrap();
    drop(workspace);
    drop(server);
    let usable = saved.read().unwrap();
    assert_eq!(usable.access_token(), OLD_ACCESS);
    assert!(matches!(
        saved.refused(&usable),
        Err(ConnectorCredentialError::NotNow(_))
    ));
    let reopened = open(&path, &keychain);
    assert_eq!(
        reopened.linear_connector().unwrap().status,
        PluginConnectorStatus::Connected
    );
    let reopened_credentials = reopened.linear_credentials(address).unwrap();
    drop(reopened);
    assert!(matches!(
        reopened_credentials.read(),
        Err(ConnectorCredentialError::NotNow(_))
    ));
}

#[test]
fn disconnect_removes_the_sign_in_before_revoking_its_registered_client_token() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let server = OAuthServer::new();
    install(&mut workspace, &server, None);
    let saved = workspace.linear_credentials(server.address).unwrap();
    let (status, revoke) = workspace
        .disconnect_plugin_connector_with_grant(PluginConnectorId::Linear)
        .unwrap();
    assert_eq!(status.status, PluginConnectorStatus::Disconnected);
    drop(workspace);
    assert_eq!(
        saved.check_current(),
        Err(ConnectorCredentialError::SignInAgain)
    );
    assert!(matches!(
        saved.read(),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    assert!(keychain.entries.lock().unwrap().is_empty());
    assert!(matches!(
        server.listener.accept(),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
    ));

    std::thread::scope(|scope| {
        let provider = scope.spawn(|| server.reply(503, r#"{"error":"try_again_later"}"#));
        revoke.unwrap().revoke();
        let (line, form) = provider.join().unwrap();
        assert_eq!(line, "POST /revoke HTTP/1.1\r\n");
        assert_eq!(
            form,
            HashMap::from([
                ("client_id".into(), "isolated-registration".into()),
                ("token".into(), OLD_REFRESH.into()),
                ("token_type_hint".into(), "refresh_token".into()),
            ])
        );
    });
    let reopened = open(&path, &keychain);
    assert_eq!(
        reopened.linear_connector().unwrap().status,
        PluginConnectorStatus::Disconnected
    );
}

#[test]
fn disconnect_during_renewal_revokes_the_replacement_grant() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let server = OAuthServer::new();
    install(&mut workspace, &server, Some(1));
    let credentials = workspace.linear_credentials(server.address).unwrap();
    std::thread::scope(|scope| {
        let (entered, waiting) = std::sync::mpsc::channel();
        let fixture = &server;
        let provider = scope.spawn(move || {
            fixture.reply_after(
                200,
                &format!(
                    r#"{{"access_token":"{NEW_ACCESS}","token_type":"Bearer","refresh_token":"{NEW_REFRESH}","expires_in":3600}}"#
                ),
                || {
                    entered.send(()).unwrap();
                    // Hold the rotation past the ordinary two-second cleanup lock budget.
                    std::thread::sleep(Duration::from_millis(2300));
                },
            )
        });
        let renewing = scope.spawn(|| credentials.read());
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        let (connection, revoke) = workspace
            .disconnect_plugin_connector_with_grant(PluginConnectorId::Linear)
            .unwrap();
        assert_eq!(connection.status, PluginConnectorStatus::Disconnected);
        assert_eq!(provider.join().unwrap().1["refresh_token"], OLD_REFRESH);
        let _ = renewing.join().unwrap();
        assert!(keychain.entries.lock().unwrap().is_empty());
        let revoke = revoke.unwrap();
        let revocation = scope.spawn(|| server.reply(200, "{}"));
        revoke.revoke();
        let (line, form) = revocation.join().unwrap();
        assert_eq!(line, "POST /revoke HTTP/1.1\r\n");
        assert_eq!(form["token"], NEW_REFRESH);
    });
}

#[test]
fn disconnecting_a_client_without_revocation_only_unlinks_locally() {
    let directory = tempfile::tempdir().unwrap();
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&directory.path().join("workspace.ticketd"), &keychain);
    let mut grant = browser_grant();
    grant.revocation_endpoint = None;
    install_grant(&mut workspace, ADDRESS, grant);
    let (status, revoke) = workspace
        .disconnect_plugin_connector_with_grant(PluginConnectorId::Linear)
        .unwrap();
    assert_eq!(status.status, PluginConnectorStatus::Disconnected);
    assert!(revoke.is_none());
    assert!(keychain.entries.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_refused_pasted_key_does_not_retire_a_replacement_connection() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let mut workspace = open(&path, &Arc::new(MemoryKeychain::default()));
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, PLANTED), "Casey").await)
        .unwrap();
    let original = workspace.linear_credentials(ADDRESS).unwrap();
    let original_key = original.read().unwrap();
    workspace
        .complete_plugin_connector_sign_in(checked(begin(&workspace, REPLACEMENT), "Robin").await)
        .unwrap();
    assert!(matches!(
        original.refused(&original_key),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::Connected
    );

    let current = workspace.linear_credentials(ADDRESS).unwrap();
    let current_key = current.read().unwrap();
    assert_eq!(current_key.access_token(), REPLACEMENT);
    assert!(matches!(
        current.refused(&current_key),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    assert_eq!(
        workspace.linear_connector().unwrap().status,
        PluginConnectorStatus::SignInAgain
    );
    assert!(matches!(
        workspace.linear_credentials(ADDRESS),
        Err(ConnectorCredentialError::SignInAgain)
    ));
}

#[test]
fn an_unsaved_rotation_requires_sign_in_again_after_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let server = OAuthServer::new();
    install(&mut workspace, &server, Some(1));
    let saved = workspace.linear_credentials(server.address).unwrap();
    drop(workspace);

    let rotation = format!(
        r#"{{"access_token":"{NEW_ACCESS}","token_type":"Bearer","refresh_token":"{NEW_REFRESH}","expires_in":3600}}"#
    );
    std::thread::scope(|scope| {
        let provider = scope.spawn(|| {
            server.reply_after(200, &rotation, || {
                *keychain.fail_put.lock().unwrap() = true;
            })
        });
        let call = saved.read();
        assert_eq!(provider.join().unwrap().1["refresh_token"], OLD_REFRESH);
        assert!(matches!(call, Err(ConnectorCredentialError::SignInAgain)));
    });
    *keychain.fail_put.lock().unwrap() = false;
    let reopened = open(&path, &keychain);
    assert_eq!(
        reopened.linear_connector().unwrap().status,
        PluginConnectorStatus::SignInAgain
    );
    let current = reopened.linear_credentials(server.address).unwrap();
    assert!(matches!(
        current.read_for_check(),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    assert!(matches!(
        current.read(),
        Err(ConnectorCredentialError::SignInAgain)
    ));
    assert!(matches!(
        server.listener.accept(),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock
    ));
}

#[test]
fn renewal_requires_a_distinct_token_after_refusal_even_after_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.ticketd");
    let keychain = Arc::new(MemoryKeychain::default());
    let mut workspace = open(&path, &keychain);
    let server = OAuthServer::new();
    install(&mut workspace, &server, None);
    let saved = workspace.linear_credentials(server.address).unwrap();
    drop(workspace);
    let refused = saved.read().unwrap();
    std::thread::scope(|scope| {
        let provider = scope.spawn(|| {
            server.reply(
                200,
                &format!(r#"{{"access_token":"{OLD_ACCESS}","token_type":"bearer"}}"#),
            )
        });
        assert!(matches!(
            saved.refused(&refused),
            Err(ConnectorCredentialError::NotNow(_))
        ));
        assert_eq!(provider.join().unwrap().1["refresh_token"], OLD_REFRESH);
    });

    let reopened = open(&path, &keychain);
    let saved = reopened.linear_credentials(server.address).unwrap();
    drop(reopened);
    std::thread::scope(|scope| {
        let provider = scope.spawn(|| {
            server.reply(
                200,
                &format!(r#"{{"access_token":"{NEW_ACCESS}","token_type":"bearer"}}"#),
            )
        });
        assert_eq!(saved.read().unwrap().access_token(), NEW_ACCESS);
        assert_eq!(provider.join().unwrap().1["refresh_token"], OLD_REFRESH);
    });
    assert_eq!(saved.read().unwrap().access_token(), NEW_ACCESS);
}
