use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

use super::{EntryReader, PreviewHost, PreviewSession};
use ticketd_core::Workspace;

const FIRST: &[u8] = b"\xEF\xBB\xBF<!-- header -->\n<!DOCTYPE html><main>First report</main>";
const SECOND: &[u8] = b"<!doctype html><main>Second report</main>";

#[tokio::test]
async fn an_http_preview_serves_only_its_authorized_report_until_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let first = workspace
        .import_attachment_bytes("first", "first.html", FIRST, |_, _| true)
        .unwrap();
    let second = workspace
        .import_attachment_bytes("second", "second.htm", SECOND, |_, _| true)
        .unwrap();
    drop(workspace);

    let reader = |id: String| -> EntryReader {
        let db = db.clone();
        let identity = identity.clone();
        std::sync::Arc::new(move |path| {
            Workspace::open(&db)?.attachment_html_entry(&identity, &id, path)
        })
    };
    let host = PreviewHost::default();
    let one = host
        .open(reader(first.id), "tauri://localhost".to_owned())
        .await
        .unwrap();
    let two = host
        .open(reader(second.id), "tauri://localhost".to_owned())
        .await
        .unwrap();

    assert_ne!(one.origin, two.origin);
    assert_eq!(one.token.len(), 64);
    assert_ne!(one.token, one.nonce);
    let (headers, body) = fetch(&one, "GET", &path(&one.token), "").await;
    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
    let report = std::str::from_utf8(&body).unwrap();
    assert!(report.starts_with("\u{feff}<!-- header -->\n<!DOCTYPE html><script>"));
    assert!(report.contains(&one.nonce));
    assert!(report.contains("tauri://localhost"));
    assert!(!report.contains(&two.nonce));
    assert!(report.ends_with("<main>First report</main>"));
    let response_length = body.len();
    let headers = headers.to_ascii_lowercase();
    for header in [
        "content-type: text/html; charset=utf-8",
        "x-content-type-options: nosniff",
        "cache-control: no-store",
        "referrer-policy: no-referrer",
        "content-security-policy:",
        "frame-ancestors 'self' tauri://localhost;",
        "frame-src 'self' https: data: blob: about:;",
        "worker-src blob:;",
        "object-src 'none';",
        "base-uri 'self';",
        "form-action 'self' https:;",
        "'unsafe-eval'",
    ] {
        assert!(headers.contains(header), "missing {header} in {headers}");
    }
    for source in ["ipc:", "asset:", "file:", "attachment-media:", "http:"] {
        assert!(!headers.contains(source));
    }

    let (head, body) = fetch(&one, "HEAD", &path(&one.token), "").await;
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.contains(&format!("Content-Length: {response_length}\r\n")));
    assert!(body.is_empty());
    let second = fetch(&two, "GET", &path(&two.token), "").await.1;
    let second = std::str::from_utf8(&second).unwrap();
    assert!(second.contains(&two.nonce));
    assert!(second.ends_with("<main>Second report</main>"));

    for target in [
        path(&two.token),
        path(&"0".repeat(64)),
        format!("/p/{}/../index.html", one.token),
    ] {
        assert!(
            fetch(&one, "GET", &target, "")
                .await
                .0
                .starts_with("HTTP/1.1 404 Not Found\r\n")
        );
    }
    let (headers, body) = fetch(
        &one,
        "GET",
        &path(&one.token),
        "Sec-Fetch-Dest: document\r\n",
    )
    .await;
    assert!(headers.starts_with("HTTP/1.1 204 No Content\r\n"));
    assert!(!headers.contains("Content-Length:"));
    assert!(body.is_empty());
    assert!(
        fetch(&one, "POST", &path(&one.token), "Content-Length: 16\r\n")
            .await
            .0
            .starts_with("HTTP/1.1 405 Method Not Allowed\r\n")
    );
    host.close(&one.token);
    assert!(
        fetch(&one, "GET", &path(&one.token), "")
            .await
            .0
            .starts_with("HTTP/1.1 404 Not Found\r\n")
    );
    host.shutdown();
}

fn path(token: &str) -> String {
    format!("/p/{token}/index.html")
}

async fn fetch(
    session: &PreviewSession,
    method: &str,
    path: &str,
    extra_headers: &str,
) -> (String, Vec<u8>) {
    let host = session.origin.strip_prefix("http://").unwrap();
    let mut stream = TcpStream::connect(host).await.unwrap();
    stream
        .write_all(
            format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n{extra_headers}\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    let head = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    (
        String::from_utf8(bytes[..head].to_vec()).unwrap(),
        bytes[head..].to_vec(),
    )
}
