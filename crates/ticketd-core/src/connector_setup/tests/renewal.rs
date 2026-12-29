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
        Self { address, listener }
    }

    fn reply(&self, status: u16, body: &str) -> (String, HashMap<String, String>) {
        let (mut stream, _) = self.listener.accept().unwrap();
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

fn install(workspace: &Workspace, server: &OAuthServer, expires_at: Option<u64>) {
    let grant = BrowserGrant {
        resource: server.address.into(),
        token_endpoint: format!("{}/token", server.address),
        revocation_endpoint: Some(format!("{}/revoke", server.address)),
        client_id: "isolated-registration".into(),
        client_secret: None,
        auth_method: BrowserClientAuth::None,
        access_token: OLD_ACCESS.into(),
        refresh_token: Some(OLD_REFRESH.into()),
        expires_at,
    };
    let checked = workspace
        .begin_plugin_connector_browser_sign_in(PluginConnectorId::Linear)
        .unwrap()
        .check(server.address, grant, sign_in("Synthetic").tools)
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
    let workspace = open(&path, &keychain);
    let server = OAuthServer::new();
    install(&workspace, &server, Some(1));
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
            server.listener.set_nonblocking(true).unwrap();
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
