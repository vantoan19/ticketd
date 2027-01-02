#![allow(clippy::unwrap_used)]

use super::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

async fn service(
    authorization_endpoint: Option<&'static str>,
) -> (
    String,
    Arc<std::sync::atomic::AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let resource = format!("http://{address}/mcp");
    let exchanges = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = exchanges.clone();
    let service = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let base = format!("http://{address}");
            let count = count.clone();
            tokio::spawn(async move {
                let request = request(&mut socket).await;
                let path = request.split_whitespace().nth(1).unwrap();
                let (status, body) = match path {
                    "/mcp" => ("401 Unauthorized", "{}".into()),
                    "/.well-known/oauth-protected-resource/mcp"
                    | "/.well-known/oauth-protected-resource"
                    | "/challenged-resource" => (
                        "200 OK",
                        serde_json::json!({
                            "resource": format!("{base}/mcp"),
                            "authorization_servers": [base],
                            "scopes_supported": ["read:me", "manage:jira:agent-interface"],
                        })
                        .to_string(),
                    ),
                    "/broader-resource" => (
                        "200 OK",
                        serde_json::json!({
                            "resource": format!("{base}/"),
                            "authorization_servers": [base],
                        })
                        .to_string(),
                    ),
                    "/.well-known/oauth-authorization-server" => (
                        "200 OK",
                        serde_json::json!({
                            "issuer": base,
                            "authorization_endpoint": authorization_endpoint.map(str::to_owned)
                                .unwrap_or_else(|| format!("{base}/authorize")),
                            "token_endpoint": format!("{base}/token"),
                            "registration_endpoint": format!("{base}/register"),
                            "code_challenge_methods_supported": ["S256"],
                        })
                        .to_string(),
                    ),
                    "/register" => {
                        let (_, body) = request.split_once("\r\n\r\n").unwrap();
                        let registration: serde_json::Value = serde_json::from_str(body).unwrap();
                        assert_eq!(registration["client_name"], "ticketd");
                        assert_eq!(registration["application_type"], "native");
                        let redirect = registration["redirect_uris"][0].as_str().unwrap();
                        assert!(redirect.starts_with("http://127.0.0.1:"));
                        (
                            "201 Created",
                            serde_json::json!({
                                "client_id": "synthetic-ticketd",
                                "redirect_uris": [redirect],
                            })
                            .to_string(),
                        )
                    }
                    "/token" => {
                        count.fetch_add(1, Ordering::SeqCst);
                        assert!(request.contains("code=synthetic-code"));
                        assert!(request.contains("code_verifier="));
                        assert!(request.contains("resource=http%3A%2F%2F127.0.0.1"));
                        (
                            "200 OK",
                            serde_json::json!({
                                "access_token": "synthetic-token".repeat(400),
                                "token_type": "bearer",
                                "refresh_token": "synthetic-refresh",
                                "expires_in": 3600,
                            })
                            .to_string(),
                        )
                    }
                    _ => ("404 Not Found", "{}".into()),
                };
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            });
        }
    });

    (resource, exchanges, service)
}

#[tokio::test]
async fn discovered_host_is_shown_and_wrong_state_cannot_complete_a_sign_in() {
    let (resource, exchanges, service) = service(None).await;
    let metadata = Url::parse(&resource)
        .unwrap()
        .join("/challenged-resource")
        .unwrap();
    let challenge = format!("Bearer resource_metadata=\"{metadata}\"");
    let attempt = BrowserSignIn::prepare_folder(&resource, Some(&challenge))
        .await
        .unwrap();
    assert_eq!(attempt.host(), Url::parse(&resource).unwrap().authority());
    let query: std::collections::HashMap<_, _> = attempt.authorization_url.query_pairs().collect();
    assert_eq!(query["code_challenge_method"], "S256");
    let redirect = Url::parse(&query["redirect_uri"]).unwrap();
    let state = query["state"].to_string();
    let wait = tokio::spawn(async move { attempt.finish().await });
    assert!(
        callback(&redirect, "state=unrelated&code=ignored")
            .await
            .starts_with("HTTP/1.1 400")
    );
    assert!(
        callback(&redirect, &format!("state={state}&code=synthetic-code"))
            .await
            .starts_with("HTTP/1.1 200")
    );
    let grant = wait.await.unwrap().unwrap();
    assert_eq!(grant.resource, resource);
    assert_eq!(grant.access_token.len(), "synthetic-token".len() * 400);
    assert_eq!(grant.refresh_token.as_deref(), Some("synthetic-refresh"));
    assert!(grant.expires_at.is_some());
    assert_eq!(exchanges.load(Ordering::SeqCst), 1);
    service.abort();
}

#[tokio::test]
async fn hosted_sign_in_rejects_metadata_for_a_broader_resource() {
    let (resource, exchanges, service) = service(None).await;
    let metadata = Url::parse(&resource)
        .unwrap()
        .join("/broader-resource")
        .unwrap();
    let challenge = format!("Bearer resource_metadata=\"{metadata}\"");
    assert!(matches!(
        BrowserSignIn::prepare_folder(&resource, Some(&challenge)).await,
        Err(BrowserSignInError::UnexpectedReply)
    ));
    assert_eq!(exchanges.load(Ordering::SeqCst), 0);
    service.abort();
}

#[tokio::test]
async fn denial_and_wrong_issuer_do_not_exchange_tokens_and_two_attempts_are_independent() {
    let (resource, exchanges, service) = service(None).await;
    let first = BrowserSignIn::prepare(&resource, None).await.unwrap();
    let second = BrowserSignIn::prepare(&resource, None).await.unwrap();
    let (first_redirect, first_state) = callback_address(&first);
    let (second_redirect, second_state) = callback_address(&second);
    assert_ne!(first_redirect, second_redirect);
    assert_ne!(first_state, second_state);

    let first = tokio::spawn(first.finish());
    let second = tokio::spawn(second.finish());
    callback(
        &first_redirect,
        &format!(
            "state={first_state}&error=access_denied&error_description=private-provider-detail"
        ),
    )
    .await;
    callback(
        &second_redirect,
        &format!("state={second_state}&code=not-for-this-issuer&iss=https%3A%2F%2Fwrong.example"),
    )
    .await;
    assert!(matches!(
        first.await.unwrap(),
        Err(BrowserSignInError::Denied)
    ));
    assert!(matches!(
        second.await.unwrap(),
        Err(BrowserSignInError::UnexpectedReply)
    ));
    assert_eq!(exchanges.load(Ordering::SeqCst), 0);
    service.abort();
}

#[tokio::test]
async fn dropping_the_wait_releases_its_callback_address_without_an_exchange() {
    let (resource, exchanges, service) = service(None).await;
    let attempt = BrowserSignIn::prepare(&resource, None).await.unwrap();
    let (redirect, _) = callback_address(&attempt);
    let wait = tokio::spawn(attempt.finish());
    callback(&redirect, "state=unrelated").await;
    wait.abort();
    assert!(matches!(wait.await, Err(error) if error.is_cancelled()));
    // Windows may spend more than two seconds retrying even a refused
    // connection. Require an actual refusal, not just a probe timeout.
    let refused = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match TcpStream::connect(redirect.authority()).await {
                Ok(socket) => drop(socket),
                // macOS can reset a connection made while the address closes.
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {}
                Err(error) => break error,
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(refused.kind(), std::io::ErrorKind::ConnectionRefused);
    assert_eq!(exchanges.load(Ordering::SeqCst), 0);
    service.abort();
}

#[tokio::test]
async fn prepare_refuses_an_insecure_authorization_host() {
    let (resource, exchanges, service) =
        service(Some("http://sign-in.example.test/authorize")).await;
    assert!(matches!(
        BrowserSignIn::prepare(&resource, None).await,
        Err(BrowserSignInError::InsecurePage)
    ));
    assert_eq!(exchanges.load(Ordering::SeqCst), 0);
    service.abort();
}

fn callback_address(attempt: &BrowserSignIn) -> (Url, String) {
    let redirect = single_query_parameter(&attempt.authorization_url, "redirect_uri").unwrap();
    let state = single_query_parameter(&attempt.authorization_url, "state").unwrap();
    (Url::parse(&redirect).unwrap(), state)
}

async fn request(socket: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    loop {
        let mut buffer = [0; 1024];
        let length = socket.read(&mut buffer).await.unwrap();
        bytes.extend_from_slice(&buffer[..length]);
        if let Some((head, body)) = std::str::from_utf8(&bytes).unwrap().split_once("\r\n\r\n") {
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or_default();
            if body.len() >= length {
                return String::from_utf8(bytes).unwrap();
            }
        }
        assert_ne!(length, 0);
    }
}

async fn callback(redirect: &Url, query: &str) -> String {
    let mut socket = TcpStream::connect(redirect.authority()).await.unwrap();
    socket
        .write_all(
            format!(
                "GET {}?{query} HTTP/1.1\r\nHost: {}\r\n\r\n",
                redirect.path(),
                redirect.authority()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).await.unwrap();
    response
}

#[tokio::test]
async fn built_in_sign_in_requests_only_the_selected_scopes() {
    let (resource, _, server) = service(Some("https://auth.example.test/authorize")).await;
    let issuer = Url::parse(&resource)
        .unwrap()
        .origin()
        .ascii_serialization();
    assert!(matches!(
        BrowserSignIn::prepare_with_issuer(
            &resource,
            "https://other.example.test",
            crate::builtins::atlassian::SCOPES
        )
        .await,
        Err(BrowserSignInError::UnexpectedReply)
    ));
    let attempt =
        BrowserSignIn::prepare_with_issuer(&resource, &issuer, crate::builtins::atlassian::SCOPES)
            .await
            .unwrap();
    assert_eq!(attempt.host(), "auth.example.test");
    let scope = single_query_parameter(&attempt.authorization_url, "scope").unwrap();
    assert_eq!(
        scope,
        "read:me read:account offline_access read:jira:agent-interface write:jira:agent-interface search:jira:agent-interface read:confluence:agent-interface write:confluence:agent-interface search:confluence:agent-interface"
    );
    server.abort();
}
