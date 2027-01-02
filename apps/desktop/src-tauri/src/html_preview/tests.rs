use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

use super::{
    MAX_CONNECTIONS_PER_ORIGIN, Network, PreviewHost, PreviewSession, authorize_artifact,
    authorize_attachment, connection_permit,
};
use ticketd_core::{
    ArtifactRevision, ArtifactSource, ArtifactType, AttachmentHtmlBundle, AttachmentHtmlPreview,
    NewArtifact, NewArtifactMember, PreviewStatus, Workspace,
};

const FIRST: &[u8] = b"\xEF\xBB\xBF<!-- header -->\n<!DOCTYPE html><main>First report</main>";
const SECOND: &[u8] = b"<!doctype html><main>Second report</main>";
const IFRAME_NAVIGATION: &str = "Sec-Fetch-Dest: iframe\r\nSec-Fetch-Mode: navigate\r\n";

#[test]
fn one_origin_cannot_consume_the_shared_connection_budget() {
    let host = PreviewHost::default();
    let first_origin: Vec<_> = (0..MAX_CONNECTIONS_PER_ORIGIN)
        .map(|active| connection_permit(&host.connections, active).unwrap())
        .collect();
    assert!(connection_permit(&host.connections, first_origin.len()).is_none());

    let _second_origin = connection_permit(&host.connections, 0).unwrap();
    let _remaining = host
        .connections
        .try_acquire_many(host.connections.available_permits() as u32)
        .unwrap();
    assert!(connection_permit(&host.connections, 1).is_none());
}

#[tokio::test]
async fn external_links_require_a_live_preview() {
    let host = PreviewHost::default();
    let session = host
        .open(
            || {
                Ok(AttachmentHtmlPreview::Session((
                    AttachmentHtmlBundle {
                        default_entry: "index.html".into(),
                        pages: Vec::new(),
                    },
                    super::PreviewSource {
                        read: std::sync::Arc::new(|_| {
                            unreachable!("link authorization does not read attachments")
                        }),
                        available: std::sync::Arc::new(|| Ok(())),
                        ended: std::sync::Arc::new(|| false),
                    },
                )))
            },
            "tauri://localhost".into(),
        )
        .await
        .map(expect_session)
        .unwrap();
    tokio::time::pause();

    let expired = "This HTML preview has expired.";
    assert_eq!(
        host.authorize_external_link("unknown").unwrap_err().message,
        expired
    );
    host.authorize_external_link(&session.token).unwrap();
    assert_eq!(
        host.authorize_external_link(&session.token)
            .unwrap_err()
            .code,
        "rate_limited"
    );
    host.close(&session.token);
    assert_eq!(
        host.authorize_external_link(&session.token)
            .unwrap_err()
            .message,
        expired
    );
}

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

    let host = PreviewHost::default();
    let one = open_attachment(&host, &db, &identity, first.id)
        .await
        .unwrap();
    let two = open_attachment(&host, &db, &identity, second.id)
        .await
        .unwrap();

    assert_ne!(one.origin, two.origin);
    assert_eq!(one.token.len(), 64);
    assert_ne!(one.token, one.nonce);
    assert_eq!(one.link_nonce.len(), 64);
    assert_ne!(one.link_nonce, one.token);
    assert_ne!(one.link_nonce, one.nonce);
    assert_ne!(one.link_nonce, two.link_nonce);
    assert_eq!(
        serde_json::to_value(&one).unwrap()["linkNonce"],
        one.link_nonce
    );
    let (headers, body) = fetch(&one, "GET", &path(&one.token), "Range: bytes=0-1\r\n").await;
    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(!headers.contains("Content-Range:"));
    let report = std::str::from_utf8(&body).unwrap();
    assert!(report.starts_with("\u{feff}<!-- header -->\n<!DOCTYPE html><script>"));
    assert!(report.contains(&one.nonce));
    assert!(report.contains("tauri://localhost"));
    assert!(!report.contains(&two.nonce));
    assert!(!report.contains(&one.link_nonce));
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

    let (head, body) = fetch(&one, "HEAD", &path(&one.token), IFRAME_NAVIGATION).await;
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.contains(&format!("Content-Length: {response_length}\r\n")));
    assert!(body.is_empty());
    let (headers, body) = fetch(&one, "GET", &path(&one.token), IFRAME_NAVIGATION).await;
    let report = std::str::from_utf8(&body).unwrap();
    assert!(headers.contains("Cache-Control: no-store\r\n"));
    assert!(report.contains(&format!("\"linkNonce\":\"{}\"", one.link_nonce)));
    assert!(!report.contains(&two.link_nonce));

    for metadata in [
        "Sec-Fetch-Dest: empty\r\nSec-Fetch-Mode: same-origin\r\n",
        "Sec-Fetch-Dest: iframe\r\n",
        "Sec-Fetch-Mode: navigate\r\n",
        "Sec-Fetch-Dest: iframe\r\nsEc-Fetch-Dest: iframe\r\nSec-Fetch-Mode: navigate\r\n",
        "Sec-Fetch-Dest: iframe\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Mode: navigate\r\n",
    ] {
        let (headers, body) = fetch(&one, "GET", &path(&one.token), metadata).await;
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
        let report = std::str::from_utf8(&body).unwrap();
        assert!(report.contains("\"linkNonce\":null"));
        assert!(!report.contains(&one.link_nonce));
    }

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
    if bytes.is_empty() {
        return (String::new(), bytes);
    }
    let head = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    (
        String::from_utf8(bytes[..head].to_vec()).unwrap(),
        bytes[head..].to_vec(),
    )
}

#[tokio::test]
async fn a_zip_preview_routes_a_page_and_its_relative_assets_under_one_capability() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let contents: [(&str, &str, &[u8]); 10] = [
        ("01 page #1.html", "text/html; charset=utf-8", FIRST),
        ("02 page.htm", "text/html; charset=utf-8", SECOND),
        (
            "assets/site.css",
            "text/css; charset=utf-8",
            b"article { color: navy }",
        ),
        (
            "assets/main.mjs",
            "text/javascript; charset=utf-8",
            b"export const ready = true;",
        ),
        (
            "assets/mark.svg",
            "image/svg+xml",
            b"<svg xmlns='http://www.w3.org/2000/svg' />",
        ),
        ("assets/data.xml", "application/xml", b"<data />"),
        ("assets/sample.woff2", "font/woff2", b"wOF2"),
        ("assets/pixel.png", "image/png", b"\x89PNG\r\n\x1a\n"),
        ("assets/sample.wav", "audio/wav", b"0123456789"),
        ("assets/sample.webm", "video/webm", b"0123456789"),
    ];
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, _, content) in contents {
        writer
            .start_file(format!("wrapper/{path}"), SimpleFileOptions::default())
            .unwrap();
        writer.write_all(content).unwrap();
    }
    let archive = writer.finish().unwrap().into_inner();
    let bundle = workspace
        .import_attachment_bytes("bundle", "bundle.zip", &archive, |_, _| true)
        .unwrap();
    let report = workspace
        .import_attachment_bytes("report", "report.html", SECOND, |_, _| true)
        .unwrap();
    drop(workspace);

    let host = PreviewHost::default();
    let bundle = open_attachment(&host, &db, &identity, bundle.id)
        .await
        .unwrap();
    let report = open_attachment(&host, &db, &identity, report.id)
        .await
        .unwrap();
    assert_eq!(bundle.pages, ["01 page #1.html", "02 page.htm"]);
    let base = format!("/p/{}/", bundle.token);
    let first = format!("{base}01%20page%20%231.html");
    assert_eq!(bundle.url, format!("{}{first}", bundle.origin));
    for (path, marker) in [
        (first, "<main>First report</main>"),
        (format!("{base}02%20page.htm"), "<main>Second report</main>"),
    ] {
        let (headers, body) = fetch(&bundle, "GET", &path, "").await;
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(headers.contains("frame-ancestors 'self' tauri://localhost;"));
        let page = String::from_utf8(body).unwrap();
        assert!(page.contains(&format!("\"scope\":\"{base}\"")));
        assert!(page.contains(&bundle.nonce));
        assert!(!page.contains(&report.nonce));
        assert!(page.ends_with(marker));
    }

    for (name, mime, expected) in &contents[2..] {
        let (headers, bytes) = fetch(&bundle, "GET", &format!("{base}{name}?v=1"), "").await;
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(headers.contains(&format!("Content-Type: {mime}\r\n")));
        assert_eq!(bytes, *expected);
        if matches!(*mime, "image/svg+xml" | "application/xml") {
            assert!(headers.contains("Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; sandbox;\r\n"));
        }
    }

    for (name, mime, expected) in &contents[8..] {
        let asset = format!("{base}{name}");
        for (range, content_range, expected) in [
            ("bytes=2-5", "bytes 2-5/10", b"2345".as_slice()),
            ("bytes=7-", "bytes 7-9/10", b"789"),
            ("bytes=-3", "bytes 7-9/10", b"789"),
        ] {
            let (headers, bytes) =
                fetch(&bundle, "GET", &asset, &format!("Range: {range}\r\n")).await;
            assert!(headers.starts_with("HTTP/1.1 206 Partial Content\r\n"));
            assert!(headers.contains(&format!("Content-Type: {mime}\r\n")));
            assert!(headers.contains("Accept-Ranges: bytes\r\n"));
            assert!(headers.contains(&format!("Content-Range: {content_range}\r\n")));
            assert!(headers.contains(&format!("Content-Length: {}\r\n", expected.len())));
            assert_eq!(bytes, expected);
        }

        let (headers, body) = fetch(&bundle, "GET", &asset, "Range: bytes=10-\r\n").await;
        assert!(headers.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"));
        assert!(headers.contains("Content-Range: bytes */10\r\n"));
        assert!(headers.contains("Content-Length: 0\r\n"));
        assert!(body.is_empty());

        let (headers, body) = fetch(&bundle, "HEAD", &asset, "Range: bytes=2-5\r\n").await;
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(headers.contains("Content-Length: 10\r\n"));
        assert!(headers.contains("Accept-Ranges: bytes\r\n"));
        assert!(!headers.contains("Content-Range:"));
        assert!(body.is_empty());

        for ignored in [
            "Range: bytes=2-5,7-\r\n",
            "Range: bytes=2-5\r\nRange: bytes=7-\r\n",
            "Range: bytes=2-5\r\nIf-Range: \"different-representation\"\r\n",
        ] {
            let (headers, body) = fetch(&bundle, "GET", &asset, ignored).await;
            assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
            assert!(headers.contains("Content-Length: 10\r\n"));
            assert!(!headers.contains("Content-Range:"));
            assert_eq!(body, *expected);
        }
    }

    for (session, target) in [
        (&report, format!("{base}assets/main.mjs")),
        (&report, format!("/p/{}/assets/main.mjs", report.token)),
        (&bundle, format!("{base}%2e%2e/assets/main.mjs")),
    ] {
        assert!(
            fetch(session, "GET", &target, "")
                .await
                .0
                .starts_with("HTTP/1.1 404 Not Found\r\n")
        );
    }
    host.shutdown();
}

#[tokio::test]
async fn unreadable_zip_pages_get_recovery_documents_under_a_live_capability() {
    use std::io::{Cursor, Write};
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let broken_crc = b"CRC fixture marker";
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("index.html", b"\xff".as_slice()),
        ("linked.html", broken_crc.as_slice()),
        ("readable.html", SECOND),
    ] {
        writer
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    let mut archive = writer.finish().unwrap().into_inner();
    let payload = archive
        .windows(broken_crc.len())
        .position(|bytes| bytes == broken_crc)
        .unwrap();
    archive[payload] = b'X';
    let bundle = workspace
        .import_attachment_bytes("bundle", "bundle.zip", &archive, |_, _| true)
        .unwrap();
    drop(workspace);

    let host = PreviewHost::default();
    let session = open_attachment(&host, &db, &identity, bundle.id)
        .await
        .unwrap();
    assert_eq!(
        session.pages,
        ["index.html", "linked.html", "readable.html"]
    );
    let path = |entry: &str| format!("/p/{}/{entry}", session.token);
    for name in ["index.html", "linked.html"] {
        let (headers, body) = fetch(&session, "GET", &path(name), IFRAME_NAVIGATION).await;
        assert!(headers.starts_with("HTTP/1.1 422"), "{headers}");
        assert!(headers.contains("Content-Type: text/html; charset=utf-8"));
        assert!(headers.contains("Content-Security-Policy: default-src 'none';"));
        let body = String::from_utf8(body).unwrap();
        assert!(body.contains(&session.nonce));
        assert!(!body.contains(&session.link_nonce));
        assert!(body.contains("\"page-failed\""));
        assert!(!body.contains("fixture marker"));
    }
    let (headers, body) = fetch(&session, "GET", &path("readable.html"), "").await;
    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
    let body = std::str::from_utf8(&body).unwrap();
    assert!(body.starts_with("<!doctype html><script>"));
    assert!(body.contains(&session.nonce));
    assert!(body.ends_with("<main>Second report</main>"));
    let (headers, body) = fetch(&session, "GET", &path("absent.html"), "").await;
    assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(body.is_empty());
    host.close(&session.token);
    let (headers, body) = fetch(&session, "GET", &path("linked.html"), "").await;
    assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(body.is_empty());
}

async fn open_attachment(
    host: &PreviewHost,
    db: &std::path::Path,
    identity: &str,
    id: String,
) -> Result<PreviewSession, crate::BridgeFailure> {
    open_attachment_result(host, db, identity, id)
        .await
        .map(expect_session)
}

fn expect_session(preview: AttachmentHtmlPreview<PreviewSession>) -> PreviewSession {
    let AttachmentHtmlPreview::Session(session) = preview else {
        panic!("expected a live HTML preview");
    };
    session
}

async fn open_attachment_result(
    host: &PreviewHost,
    db: &std::path::Path,
    identity: &str,
    id: String,
) -> Result<AttachmentHtmlPreview<PreviewSession>, crate::BridgeFailure> {
    let db = db.to_owned();
    let identity = identity.to_owned();
    host.open(
        move || authorize_attachment(move || Workspace::open(&db).map(Box::new), &identity, &id),
        "tauri://localhost".to_owned(),
    )
    .await
}

#[tokio::test]
async fn ordinary_and_rejected_zips_return_file_fallbacks_without_opening_a_session() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("readme.txt", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"Ordinary archive").unwrap();
    let ordinary = zip.finish().unwrap().into_inner();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for entry in 0..2001 {
        zip.start_file(format!("{entry}.html"), SimpleFileOptions::default())
            .unwrap();
    }
    let too_large = zip.finish().unwrap().into_inner();
    let host = PreviewHost::default();
    for (name, bytes, expected_status, expected_message) in [
        (
            "ordinary",
            ordinary.as_slice(),
            PreviewStatus::Unsupported,
            None,
        ),
        (
            "invalid",
            b"Not a ZIP archive",
            PreviewStatus::InvalidArchive,
            Some("This ZIP archive is damaged or uses an unsupported format."),
        ),
        (
            "too large",
            too_large.as_slice(),
            PreviewStatus::TooLarge,
            Some("This ZIP archive exceeds the preview limit of 2,000 entries."),
        ),
    ] {
        let file = workspace
            .import_attachment_bytes(name, "bundle.zip", bytes, |_, _| true)
            .unwrap();
        let AttachmentHtmlPreview::Archive {
            archive_status,
            message,
        } = open_attachment_result(&host, &db, &identity, file.id)
            .await
            .unwrap()
        else {
            panic!("{name} ZIP should give a file fallback");
        };
        assert_eq!(archive_status, expected_status, "{name}");
        assert_eq!(message.as_deref(), expected_message, "{name}");
        assert!(host.registry.lock().unwrap().listeners.is_empty());
    }
}

#[tokio::test]
async fn restoring_while_a_report_is_open_releases_the_snapshot_and_retires_the_url() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let backup = dir.path().join("other.backup");
    let mut workspace = Workspace::open(&db).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let file = workspace
        .import_attachment_bytes("original", "report.html", FIRST, |_, _| true)
        .unwrap();
    drop(workspace);
    let mut other = Workspace::open(dir.path().join("other.sqlite3")).unwrap();
    let next = other
        .import_attachment_bytes("next", "report.html", SECOND, |_, _| true)
        .unwrap();
    other.backup(&backup).unwrap();
    drop(other);

    let host = PreviewHost::default();
    let report = open_attachment(&host, &db, &identity, file.id)
        .await
        .unwrap();
    assert!(
        fetch(&report, "GET", &path(&report.token), "")
            .await
            .0
            .starts_with("HTTP/1.1 200")
    );
    crate::chat_commands::replace_workspace(&db, &backup, &host, || {
        ticketd_core::WorkspaceSession::for_file(&db)
    })
    .unwrap();
    assert!(
        fetch(&report, "GET", &path(&report.token), "")
            .await
            .0
            .starts_with("HTTP/1.1 404")
    );
    let restored = Workspace::open(&db)
        .unwrap()
        .attachment_workspace_id()
        .unwrap();
    let fresh = open_attachment(&host, &db, &restored, next.id)
        .await
        .unwrap();
    assert!(
        fetch(&fresh, "GET", &path(&fresh.token), "")
            .await
            .0
            .starts_with("HTTP/1.1 200")
    );
}

async fn open_version(
    host: &PreviewHost,
    db: &std::path::Path,
    artifact: &str,
    version: &str,
) -> PreviewSession {
    let (db, artifact, version) = (db.to_owned(), artifact.to_owned(), version.to_owned());
    host.open_with_network(
        move || {
            authorize_artifact(
                move || Workspace::open(&db).map(Box::new),
                &artifact,
                &version,
            )
        },
        "tauri://localhost".into(),
        Network::None,
    )
    .await
    .map(expect_session)
    .unwrap()
}

/// Passes time for the server without letting it pass during any read.
async fn idle(minutes: u64) {
    tokio::time::pause();
    tokio::time::advance(std::time::Duration::from_secs(minutes * 60)).await;
    tokio::task::yield_now().await;
    tokio::time::resume();
}

#[tokio::test]
async fn a_design_zip_serves_its_folders_and_lasts_while_it_is_shown() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("index.html", FIRST),
        ("pages/pay.html", SECOND),
        ("assets/site.css", b"main { color: navy }".as_slice()),
    ] {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    let zip = dir.path().join("checkout.zip");
    std::fs::write(&zip, writer.finish().unwrap().into_inner()).unwrap();
    let mut workspace = Workspace::open(&db).unwrap();
    let first = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: None,
                    role: "primary".into(),
                    source: ArtifactSource::Path(zip),
                }],
                primary: Some("checkout.zip".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();

    let host = PreviewHost::default();
    let session = open_version(&host, &db, &first.id, &first.version.id).await;
    let base = format!("/p/{}", session.token);
    for (path, kind) in [
        ("pages/pay.html", "text/html"),
        ("assets/site.css", "text/css"),
    ] {
        let (headers, _) = fetch(&session, "GET", &format!("{base}/{path}"), "").await;
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"), "{path}");
        assert!(headers.contains(&format!("Content-Type: {kind}")), "{path}");
    }
    for escape in [
        "pages%2Fpay.html",
        "pages%5Cpay.html",
        "%2e%2e/index.html",
        "C%3A/index.html",
    ] {
        let (headers, _) = fetch(&session, "GET", &format!("{base}/{escape}"), "").await;
        assert!(headers.starts_with("HTTP/1.1 404"), "{escape}");
    }

    let page = format!("{base}/pages/pay.html");
    for _ in 0..2 {
        idle(29).await;
        assert!(host.renew(&session.token).await);
    }
    assert!(
        fetch(&session, "GET", &page, "")
            .await
            .0
            .starts_with("HTTP/1.1 200")
    );
    idle(31).await;
    assert!(!host.renew(&session.token).await);

    // A removed version ends the preview that still shows it.
    let shown = open_version(&host, &db, &first.id, &first.version.id).await;
    let next = dir.path().join("next.zip");
    std::fs::write(&next, zip_with_css(b"next")).unwrap();
    workspace
        .replace_artifact_primary(
            "next",
            &first.id,
            &first.version.id,
            ArtifactSource::Path(next),
            None,
        )
        .unwrap();
    assert!(host.renew(&shown.token).await);
    workspace
        .release_artifact_versions(
            "release",
            &first.id,
            std::slice::from_ref(&first.version.id),
            None,
        )
        .unwrap();
    assert!(!host.renew(&shown.token).await);
    host.shutdown();
}

#[tokio::test]
async fn a_claude_design_zip_gets_ticketds_script_and_its_uploads_by_path() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let canvas = br#"{"boards":{"Home.dc.html":{"x":0,"y":0,"w":800,"h":600},
        "Gone.dc.html":{"x":900,"y":0,"w":800,"h":600}}}"#;
    let home = br#"<!doctype html><head><script src="./support.js"></script></head>
<x-dc><img src="/_blob/abc123"></x-dc>"#;
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("project/canvas.json", canvas.as_slice()),
        ("project/Home.dc.html", home.as_slice()),
        // Claude Design's own script, which is never served.
        ("project/support.js", b"theirs".as_slice()),
        ("assets.json", br#"{"abc123":"assets/logo.png"}"#.as_slice()),
        ("assets/logo.png", b"png".as_slice()),
    ] {
        writer
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    let zip = dir.path().join("board.zip");
    std::fs::write(&zip, writer.finish().unwrap().into_inner()).unwrap();
    let saved = Workspace::open(&db)
        .unwrap()
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![NewArtifactMember {
                    name: None,
                    role: "primary".into(),
                    source: ArtifactSource::Path(zip),
                }],
                primary: Some("board.zip".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();

    let host = PreviewHost::default();
    let session = open_version(&host, &db, &saved.id, &saved.version.id).await;
    let base = format!("/p/{}/project", session.token);
    let get = async |file: &str| {
        let (headers, body) = fetch(&session, "GET", &format!("{base}/{file}"), "").await;
        (headers, String::from_utf8(body).unwrap())
    };
    let (headers, page) = get("Home.dc.html").await;
    assert!(headers.contains("Content-Type: text/html"), "{headers}");
    assert!(headers.contains("Content-Security-Policy: default-src 'self' data: blob:;"));
    assert!(page.contains(r#"<img src="../assets/logo.png">"#), "{page}");
    let (headers, script) = get("support.js").await;
    assert!(
        headers.contains("Content-Type: text/javascript"),
        "{headers}"
    );
    assert!(script.starts_with("// ticketd dc-runtime"), "{script}");
    let (headers, gone) = get("Gone.dc.html").await;
    assert!(headers.starts_with("HTTP/1.1 200"), "{headers}");
    assert!(gone.contains("Gone.dc.html</b>"), "{gone}");
    let (headers, _) = fetch(
        &session,
        "GET",
        &format!("/p/{}/assets/logo.png", session.token),
        "",
    )
    .await;
    assert!(headers.contains("Content-Type: image/png"), "{headers}");
    host.shutdown();
}

/// A path that leaves the ZIP, for every separator, refuses the whole archive.
#[test]
fn a_canvas_zip_with_a_path_that_leads_out_is_refused() {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let dir = tempfile::tempdir().unwrap();
    let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    for (at, path) in [
        "../x.css",
        "a\\..\\..\\x.css",
        "/x.css",
        "C:\\x.css",
        "\\server\\x.css",
    ]
    .into_iter()
    .enumerate()
    {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["canvas.json", "A.dc.html", path] {
            writer
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(br#"{"boards":{"A.dc.html":{}}}"#).unwrap();
        }
        let zip = dir.path().join(format!("{at}.zip"));
        std::fs::write(&zip, writer.finish().unwrap().into_inner()).unwrap();
        let attachment = workspace
            .import_attachment_bytes(
                &format!("zip-{at}"),
                "board.zip",
                &std::fs::read(zip).unwrap(),
                |_, _| true,
            )
            .unwrap();
        let refused = workspace.open_attachment_html_preview(&identity, &attachment.id);
        assert!(
            matches!(
                refused,
                Ok(AttachmentHtmlPreview::Archive {
                    archive_status: PreviewStatus::InvalidArchive,
                    ..
                })
            ),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_live_zip_cannot_serve_a_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let first = b"body { color: red; }";
    let second = b"body { color: tan; }";
    let file = workspace
        .import_attachment_bytes("zip", "bundle.zip", &zip_with_css(first), |_, _| true)
        .unwrap();
    let revision = &workspace.attachment_history(&file.id).unwrap()[0].id;
    let version = format!("{}~{revision}", file.id);
    let host = PreviewHost::default();
    let current = open_attachment(&host, &db, &identity, file.id.clone())
        .await
        .unwrap();
    let historic = open_attachment(&host, &db, &identity, version)
        .await
        .unwrap();
    let asset = |session: &PreviewSession| format!("/p/{}/style.css", session.token);
    assert_eq!(fetch(&current, "GET", &asset(&current), "").await.1, first);

    let replacement = dir.path().join("replacement.zip");
    std::fs::write(&replacement, zip_with_css(second)).unwrap();
    workspace
        .update_attachment_content(&file.id, &replacement, None)
        .unwrap();
    let (headers, payload) = fetch(&current, "GET", &asset(&current), "").await;
    assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(payload.is_empty());
    assert_eq!(
        fetch(&historic, "GET", &asset(&historic), "").await.1,
        first
    );

    let fresh = open_attachment(&host, &db, &identity, file.id.clone())
        .await
        .unwrap();
    assert_eq!(fetch(&fresh, "GET", &asset(&fresh), "").await.1, second);
    workspace.quarantine_attachment(&file.id).unwrap();
    let fresh_asset = asset(&fresh);
    let historic_asset = asset(&historic);
    let (one, two) = tokio::join!(
        fetch(&fresh, "GET", &fresh_asset, ""),
        fetch(&historic, "GET", &historic_asset, "")
    );
    for (headers, payload) in [one, two] {
        assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
        assert!(payload.is_empty());
    }
    workspace.purge_attachment(&file.id).unwrap();
    assert!(fetch(&fresh, "GET", &asset(&fresh), "").await.1.is_empty());
}

fn zip_with_css(css: &[u8]) -> Vec<u8> {
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("index.html", options).unwrap();
    zip.write_all(FIRST).unwrap();
    zip.start_file("style.css", options).unwrap();
    zip.write_all(css).unwrap();
    zip.finish().unwrap().into_inner()
}

#[tokio::test]
async fn a_live_zip_rejects_same_size_edits_and_workspace_switches() {
    use std::sync::{Arc, Mutex};

    let dir = tempfile::tempdir().unwrap();
    let original_db = dir.path().join("original.sqlite3");
    let mut original = Workspace::open(&original_db).unwrap();
    let identity = original.attachment_workspace_id().unwrap();
    let first = zip_with_css(b"body { color: red; }");
    let second = zip_with_css(b"body { color: tan; }");
    assert_eq!(first.len(), second.len());
    let file = original
        .import_attachment_bytes("zip", "bundle.zip", &first, |_, _| true)
        .unwrap();
    let history = original.attachment_history(&file.id).unwrap();
    let bytes = original
        .attachment_revision_path(&file.id, &history[0].id)
        .unwrap();

    let host = PreviewHost::default();
    let changed = open_attachment(&host, &original_db, &identity, file.id.clone())
        .await
        .unwrap();
    let asset = |session: &PreviewSession| format!("/p/{}/style.css", session.token);
    assert_eq!(
        fetch(&changed, "GET", &asset(&changed), "").await.1,
        b"body { color: red; }"
    );

    #[cfg(unix)]
    {
        let modified = std::fs::metadata(&bytes).unwrap().modified().unwrap();
        std::fs::write(&bytes, &second).unwrap();
        // A stored length and mtime do not detect an edit that preserves both.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&bytes)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
    }
    #[cfg(windows)]
    {
        // Opening a writer would make the identity insufficient to prove that
        // the cached offsets still describe the bytes.
        assert!(std::fs::write(&bytes, &second).is_err());
        // The live handle shares delete access, so a managed rename remains possible.
        std::fs::rename(&bytes, bytes.with_extension("previous.zip")).unwrap();
        std::fs::write(&bytes, &second).unwrap();
    }
    let (headers, payload) = fetch(&changed, "GET", &asset(&changed), "").await;
    assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(payload.is_empty());

    let active_db = Arc::new(Mutex::new(original_db.clone()));
    let open_db = Arc::clone(&active_db);
    let active = host
        .open(
            move || {
                authorize_attachment(
                    move || Workspace::open(open_db.lock().unwrap().as_path()).map(Box::new),
                    &identity,
                    &file.id,
                )
            },
            "tauri://localhost".into(),
        )
        .await
        .map(expect_session)
        .unwrap();
    assert_eq!(
        fetch(&active, "GET", &asset(&active), "").await.1,
        b"body { color: tan; }"
    );
    let other_dir = tempfile::tempdir().unwrap();
    *active_db.lock().unwrap() = other_dir.path().join("other.sqlite3");
    let (headers, payload) = fetch(&active, "GET", &asset(&active), "").await;
    assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(payload.is_empty());

    *active_db.lock().unwrap() = original_db;
    let (headers, payload) = fetch(&active, "GET", &asset(&active), "").await;
    assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(payload.is_empty());

    tokio::time::pause();
    tokio::time::advance(super::SESSION_IDLE_TIMEOUT + std::time::Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    let address = active.origin.strip_prefix("http://").unwrap();
    assert!(TcpStream::connect(address).await.is_err());
}

#[tokio::test]
async fn a_preview_held_before_delivery_obeys_workspace_file_and_session_revocation() {
    use std::sync::{Arc, Mutex};
    use tokio::sync::oneshot;

    for (archive, change) in [
        (true, "quarantine"),
        (true, "quarantine and restore"),
        (true, "Workspace switch"),
        (true, "merge and undo"),
        (true, "revision expiry"),
        (false, "merge and undo"),
        (false, "revision expiry"),
        (false, "quarantine"),
        (false, "quarantine and restore"),
        (false, "Workspace switch"),
        (false, "replacement"),
        (false, "purge"),
        (false, "close"),
        (false, "expiry"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&db).unwrap();
        let identity = workspace.attachment_workspace_id().unwrap();
        let file = workspace
            .import_attachment_bytes(
                "zip",
                if archive { "bundle.zip" } else { "report.html" },
                &if archive {
                    zip_with_css(b"old authorization")
                } else {
                    FIRST.to_vec()
                },
                |_, _| true,
            )
            .unwrap();
        let file_id = if matches!(change, "quarantine and restore" | "revision expiry") {
            // Quarantine moves the current payload. The kept payload does not
            // move, so even a change-time stamp cannot detect the lifecycle.
            let revision = &workspace.attachment_history(&file.id).unwrap()[0].id;
            let replacement = dir.path().join(if archive {
                "replacement.zip"
            } else {
                "replacement.html"
            });
            let bytes = if archive {
                zip_with_css(b"new current")
            } else {
                SECOND.to_vec()
            };
            std::fs::write(&replacement, bytes).unwrap();
            workspace
                .update_attachment_content(&file.id, &replacement, None)
                .unwrap();
            format!("{}~{revision}", file.id)
        } else {
            file.id.clone()
        };
        let active_db = Arc::new(Mutex::new(db));
        let open_db = active_db.clone();
        let (read_finished, finished_read) = oneshot::channel();
        let (resume_delivery, delivery_resumed) = oneshot::channel();
        let read_finished = Mutex::new(Some(read_finished));
        let delivery_resumed = Mutex::new(Some(delivery_resumed));
        let host = PreviewHost::default();
        let session = host
            .open(
                move || {
                    let AttachmentHtmlPreview::Session((manifest, source)) = authorize_attachment(
                        move || Workspace::open(open_db.lock().unwrap().as_path()).map(Box::new),
                        &identity,
                        &file_id,
                    )?
                    else {
                        panic!("the report should open a live session");
                    };
                    let held = std::sync::Arc::new(move |path: &str| {
                        let payload = (source.read)(path)?;
                        if let Some(ready) = read_finished.lock().unwrap().take() {
                            ready.send(()).unwrap();
                            delivery_resumed
                                .lock()
                                .unwrap()
                                .take()
                                .unwrap()
                                .blocking_recv()
                                .unwrap();
                        }
                        Ok(payload)
                    });
                    let held = super::PreviewSource {
                        read: held,
                        available: std::sync::Arc::new(|| Ok(())),
                        ended: source.ended,
                    };
                    Ok(AttachmentHtmlPreview::Session((manifest, held)))
                },
                "tauri://localhost".into(),
            )
            .await
            .map(expect_session)
            .unwrap();
        let token = session.token.clone();
        let fetch_asset = tokio::spawn(async move {
            let path = if archive {
                format!("/p/{}/style.css", session.token)
            } else {
                path(&session.token)
            };
            fetch(&session, "GET", &path, "").await
        });
        tokio::time::timeout(super::REQUEST_TIMEOUT, finished_read)
            .await
            .unwrap_or_else(|_| panic!("{change}: checked response did not reach the hold point"))
            .unwrap();
        if change == "Workspace switch" {
            let replaced = dir.path().join("replacement.sqlite3");
            drop(Workspace::open(&replaced).unwrap());
            *active_db.lock().unwrap() = replaced;
        } else if change == "replacement" {
            let replacement = dir.path().join("replacement.html");
            std::fs::write(&replacement, SECOND).unwrap();
            workspace
                .update_attachment_content(&file.id, &replacement, None)
                .unwrap();
        } else if change == "close" {
            host.close(&token);
        } else if change == "expiry" {
            tokio::time::pause();
            tokio::time::advance(super::SESSION_IDLE_TIMEOUT).await;
            tokio::task::yield_now().await;
        } else if change == "revision expiry" {
            workspace
                .expire_attachment_revisions(Some(&file.id), Some("2099-01-01T00:00:00Z"))
                .unwrap();
        } else if change == "merge and undo" {
            let target = workspace
                .import_attachment_bytes("target", "target.txt", b"target", |_, _| true)
                .unwrap();
            let merge = workspace
                .merge_attachment(&file.id, &target.id, None)
                .unwrap();
            workspace.undo_attachment_merge(&merge).unwrap();
        } else {
            workspace.quarantine_attachment(&file.id).unwrap();
            if change == "quarantine and restore" {
                workspace.restore_attachment(&file.id).unwrap();
            } else if change == "purge" {
                workspace.purge_attachment(&file.id).unwrap();
            }
        }
        resume_delivery.send(()).unwrap();
        let (headers, payload) = fetch_asset.await.unwrap();
        assert!(
            headers.starts_with("HTTP/1.1 404 Not Found\r\n")
                || (matches!(change, "close" | "expiry") && headers.is_empty()),
            "{change}: {headers}"
        );
        assert!(payload.is_empty());
    }
}

#[tokio::test]
async fn a_damaged_zip_marker_store_leaves_file_recovery_usable() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let identity = workspace.attachment_workspace_id().unwrap();
    let note = workspace
        .import_attachment_bytes("plain", "not-a-zip.txt", b"plain text", |_, _| true)
        .unwrap();
    let bundle = workspace
        .import_attachment_bytes(
            "zip",
            "bundle.zip",
            &zip_with_css(b"only while authorized"),
            |_, _| true,
        )
        .unwrap();
    let revision = &workspace.attachment_history(&bundle.id).unwrap()[0].id;
    let saved_zip = format!("{}~{revision}", bundle.id);
    let replacement = dir.path().join("new-current.txt");
    std::fs::write(&replacement, b"plain current bytes").unwrap();
    workspace
        .update_attachment_content(&bundle.id, &replacement, None)
        .unwrap();

    let host = PreviewHost::default();
    let old = open_attachment(&host, &db, &identity, saved_zip.clone())
        .await
        .unwrap();
    let asset = |session: &PreviewSession| format!("/p/{}/style.css", session.token);
    assert_eq!(
        fetch(&old, "GET", &asset(&old), "").await.1,
        b"only while authorized"
    );
    let store = dir
        .path()
        .join("workspace.sqlite3.attachments.preview-revocations");
    let saved_store = dir.path().join("saved-markers");
    std::fs::rename(&store, &saved_store).unwrap();
    std::fs::write(&store, b"occupied cache directory path").unwrap();
    assert!(
        workspace
            .quarantine_attachment(&note.id)
            .unwrap()
            .quarantined
    );
    assert!(!workspace.restore_attachment(&note.id).unwrap().quarantined);
    assert!(
        workspace
            .quarantine_attachment(&bundle.id)
            .unwrap()
            .quarantined
    );
    assert!(
        !workspace
            .restore_attachment(&bundle.id)
            .unwrap()
            .quarantined
    );

    std::fs::remove_file(&store).unwrap();
    std::fs::rename(saved_store, &store).unwrap();
    let (headers, payload) = fetch(&old, "GET", &asset(&old), "").await;
    assert!(headers.starts_with("HTTP/1.1 404 Not Found\r\n"));
    assert!(payload.is_empty());
    let fresh = open_attachment(&host, &db, &identity, saved_zip)
        .await
        .unwrap();
    assert_eq!(
        fetch(&fresh, "GET", &asset(&fresh), "").await.1,
        b"only while authorized"
    );
}

/// Saves a Design of one page and two assets, each in its own File.
fn saved_design(dir: &std::path::Path, workspace: &mut Workspace) -> ticketd_core::Artifact {
    let members = [
        ("index.html", FIRST),
        ("app.js", b"export const ready = true;".as_slice()),
        ("style.css", b"main { color: navy }".as_slice()),
    ]
    .map(|(name, contents)| {
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        NewArtifactMember {
            name: None,
            role: "part".into(),
            source: ArtifactSource::Path(path),
        }
    });
    workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: members.into(),
                primary: Some("index.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap()
}

// Its timings are printed on every system (.config/nextest.toml).
#[tokio::test]
async fn pages_load_while_another_part_of_ticketd_holds_a_long_write() {
    use std::time::{Duration, Instant};

    const HELD: Duration = Duration::from_secs(3);
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let saved = saved_design(dir.path(), &mut workspace);
    drop(workspace);
    let host = PreviewHost::default();
    let session = open_version(&host, &db, &saved.id, &saved.version.id).await;
    let load = |name: &'static str| {
        let session = &session;
        async move {
            let started = Instant::now();
            let target = format!("/p/{}/{name}", session.token);
            let (headers, _) = fetch(session, "GET", &target, IFRAME_NAVIGATION).await;
            assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"), "{headers}");
            assert!(
                headers.contains("Cache-Control: private, max-age=1800\r\n"),
                "{headers}"
            );
            (name, started.elapsed())
        }
    };
    let pages = || async {
        let (page, script, style) =
            tokio::join!(load("index.html"), load("app.js"), load("style.css"));
        [page, script, style]
    };
    let idle = pages().await;

    let writer = rusqlite::Connection::open(&db).unwrap();
    writer
        .execute_batch("PRAGMA journal_mode=WAL; BEGIN IMMEDIATE")
        .unwrap();
    let held = tokio::task::spawn_blocking(move || {
        std::thread::sleep(HELD);
        writer.execute_batch("COMMIT").unwrap();
    });
    let during = pages().await;
    held.await.unwrap();

    println!("PAGE-LOAD idle: {idle:?}");
    println!("PAGE-LOAD while a write was held for {HELD:?}: {during:?}");
    for (name, took) in during {
        assert!(
            took < HELD / 2,
            "{name} waited for the write; idle {idle:?}, held {during:?}"
        );
    }
}

const REMOVAL: &str = "TICKETD_PREVIEW_REMOVAL";

/// Releases a version and quarantines one of its Files in another process.
fn remove_from_another_process(removal: &[&str; 4]) {
    let test = format!(
        "{}::a_removal_stops_a_design_page_in_the_middle_of_its_request",
        module_path!().split_once("::").unwrap().1
    );
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([test.as_str(), "--exact", "--nocapture"])
        .env(REMOVAL, removal.join("\n"))
        .status()
        .unwrap();
    assert!(status.success());
}

fn release_and_quarantine(db: &str, artifact: &str, version: &str, file: &str) {
    let mut workspace = Workspace::open(db).unwrap();
    workspace
        .release_artifact_versions("release", artifact, &[version.to_owned()], None)
        .unwrap();
    workspace.quarantine_attachment(file).unwrap();
}

#[tokio::test]
async fn a_removal_stops_a_design_page_in_the_middle_of_its_request() {
    use std::sync::{Arc, Mutex};
    use tokio::sync::oneshot;

    // The other process: this same test, told what to remove.
    if let Ok(removal) = std::env::var(REMOVAL) {
        let [db, artifact, version, file] = removal.lines().collect::<Vec<_>>()[..] else {
            panic!("{removal}");
        };
        return release_and_quarantine(db, artifact, version, file);
    }

    for change in [
        "quarantine in another process",
        "quarantine and restore",
        "purge",
        "revision expiry",
        "Workspace restore",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("workspace.sqlite3");
        let mut workspace = Workspace::open(&db).unwrap();
        // A File of its own, whose kept revision can expire once nothing holds it.
        let page = workspace
            .import_attachment_bytes("page", "index.html", FIRST, |_, _| true)
            .unwrap();
        let first = workspace
            .save_artifact(
                "save",
                NewArtifact {
                    title: "Checkout".into(),
                    summary: None,
                    artifact_type: ArtifactType::Design,
                    members: vec![NewArtifactMember {
                        name: Some("index.html".into()),
                        role: "part".into(),
                        source: ArtifactSource::File {
                            id: page.id.clone(),
                            revision: None,
                        },
                    }],
                    primary: Some("index.html".into()),
                    agent: None,
                    alternative_of: None,
                    note: None,
                },
            )
            .unwrap();
        let replacement = dir.path().join("index.html");
        std::fs::write(&replacement, SECOND).unwrap();
        workspace
            .update_attachment_content(&page.id, &replacement, None)
            .unwrap();
        workspace
            .revise_artifact(
                "revise",
                &first.id,
                ArtifactRevision {
                    expected_version_id: first.version.id.clone(),
                    members: vec![NewArtifactMember {
                        name: Some("index.html".into()),
                        role: "part".into(),
                        source: ArtifactSource::Path(replacement),
                    }],
                    primary: None,
                    agent: None,
                    note: None,
                },
            )
            .unwrap();
        let backup = dir.path().join("before.ticketd-backup");
        workspace.backup(&backup).unwrap();

        let open_db = db.clone();
        let (artifact, version) = (first.id.clone(), first.version.id.clone());
        let (read_finished, finished_read) = oneshot::channel();
        let (resume_delivery, delivery_resumed) = oneshot::channel();
        let held_once = Mutex::new(Some((read_finished, delivery_resumed)));
        let held_once = Arc::new(held_once);
        let host = PreviewHost::default();
        let session = host
            .open_with_network(
                move || {
                    let AttachmentHtmlPreview::Session((manifest, source)) = authorize_artifact(
                        move || Workspace::open(&open_db).map(Box::new),
                        &artifact,
                        &version,
                    )?
                    else {
                        panic!("the version should open a live session");
                    };
                    let read = source.read.clone();
                    let held = super::PreviewSource {
                        read: Arc::new(move |path: &str| {
                            let payload = (read)(path)?;
                            let hold = held_once.lock().unwrap().take();
                            if let Some((ready, resume)) = hold {
                                ready.send(()).unwrap();
                                resume.blocking_recv().unwrap();
                            }
                            Ok(payload)
                        }),
                        ..source
                    };
                    Ok(AttachmentHtmlPreview::Session((manifest, held)))
                },
                "tauri://localhost".into(),
                Network::None,
            )
            .await
            .map(expect_session)
            .unwrap();
        let target = path(&session.token);
        let fetched = fetch(&session, "GET", &target, "");
        let remove = async {
            tokio::time::timeout(super::REQUEST_TIMEOUT, finished_read)
                .await
                .unwrap()
                .unwrap();
            let removal = [db.to_str().unwrap(), &first.id, &first.version.id, &page.id];
            match change {
                "quarantine in another process" => remove_from_another_process(&removal),
                "revision expiry" => {
                    workspace
                        .release_artifact_versions(
                            "release",
                            &first.id,
                            std::slice::from_ref(&first.version.id),
                            None,
                        )
                        .unwrap();
                    workspace
                        .expire_attachment_revisions(None, Some("2099-01-01T00:00:00Z"))
                        .unwrap();
                }
                "Workspace restore" => {
                    drop(workspace);
                    Workspace::restore(&db, &backup).unwrap();
                }
                _ => {
                    release_and_quarantine(removal[0], removal[1], removal[2], removal[3]);
                    if change == "purge" {
                        workspace.purge_attachment(&page.id).unwrap();
                    } else {
                        workspace.restore_attachment(&page.id).unwrap();
                    }
                }
            }
            resume_delivery.send(()).unwrap();
        };
        let ((headers, payload), ()) = tokio::join!(fetched, remove);
        assert!(
            headers.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "{change}: {headers}"
        );
        assert!(payload.is_empty(), "{change}");
        // The address answers nothing from then on, and the viewer is told so.
        let (headers, payload) = fetch(&session, "GET", &target, IFRAME_NAVIGATION).await;
        assert!(
            headers.starts_with("HTTP/1.1 404 Not Found\r\n"),
            "{change}: {headers}"
        );
        assert!(payload.is_empty(), "{change}");
        assert!(!host.renew(&session.token).await, "{change}");
    }
}

#[tokio::test]
async fn playing_a_changed_screen_can_follow_a_link_to_an_unchanged_page() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut workspace = Workspace::open(&db).unwrap();
    let write = |name: &str, contents: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        path
    };
    let member = |name: &str, contents: &str| NewArtifactMember {
        name: Some(name.into()),
        role: if name == "ticketd-design.json" {
            "design"
        } else {
            "page"
        }
        .into(),
        source: ArtifactSource::Path(write(name, contents)),
    };
    let list = r#"{"screens":[
        {"id":"payment","title":"Payment","file":"payment.html","size":{"width":390,"height":844}},
        {"id":"done","title":"Order placed","file":"done.html","size":{"width":390,"height":844}}
    ]}"#;
    let design = write("ticketd-design.json", list);
    let saved = workspace
        .save_artifact(
            "save",
            NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ArtifactType::Design,
                members: vec![
                    member("ticketd-design.json", list),
                    member("payment.html", "<p>Old payment</p>"),
                    member("done.html", "<main>Order placed</main>"),
                ],
                primary: Some("payment.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let attempt = workspace
        .start_artifact_attempt(
            "begin",
            ticketd_core::NewArtifactAttempt {
                target: ticketd_core::ArtifactAttemptTarget::Artifact {
                    artifact_id: saved.id.clone(),
                    expected_version_id: Some(saved.version.id.clone()),
                },
                design: Some(design),
                unit: None,
                total: None,
                primary: None,
                note: None,
                agent: None,
            },
        )
        .unwrap();
    workspace
        .add_artifact_attempt_part(
            &attempt.id,
            ticketd_core::ArtifactAttemptAdd {
                screen: Some("payment".into()),
                members: vec![member(
                    "payment.html",
                    r#"<a href="done.html">Complete order</a>"#,
                )],
                done: None,
            },
        )
        .unwrap();
    let id = attempt.id.clone();
    let host = PreviewHost::default();
    let preview = host
        .open_with_network(
            move || super::authorize_play_attempt(move || Workspace::open(&db).map(Box::new), &id),
            "tauri://localhost".into(),
            Network::None,
        )
        .await
        .map(expect_session)
        .unwrap();
    let address = |file: &str| format!("/p/{}/{file}", preview.token);
    let (headers, body) = fetch(&preview, "GET", &address("payment.html"), IFRAME_NAVIGATION).await;
    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(String::from_utf8(body).unwrap().contains("Complete order"));
    let (headers, body) = fetch(&preview, "GET", &address("done.html"), IFRAME_NAVIGATION).await;
    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(String::from_utf8(body).unwrap().contains("Order placed"));
    assert!(preview.pages.iter().any(|page| page == "done.html"));

    workspace
        .revise_artifact(
            "revise",
            &saved.id,
            ArtifactRevision {
                expected_version_id: saved.version.id.clone(),
                members: vec![member("payment.html", "<p>Another version</p>")],
                primary: Some("payment.html".into()),
                agent: None,
                note: None,
            },
        )
        .unwrap();
    let released = workspace
        .release_artifact_versions("release", &saved.id, &[saved.version.id], None)
        .unwrap();
    assert_eq!(released.released.len(), 1);
    let (_, body) = fetch(&preview, "GET", &address("done.html"), IFRAME_NAVIGATION).await;
    assert!(!String::from_utf8(body).unwrap().contains("Order placed"));
    assert!(!host.renew(&preview.token).await);
}

#[tokio::test]
async fn only_the_window_that_takes_pictures_may_load_a_design_as_its_document() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let page = dir.path().join("index.html");
    std::fs::write(&page, "<p>pay</p>").unwrap();
    let saved = Workspace::open(&db)
        .unwrap()
        .save_artifact(
            "save",
            ticketd_core::NewArtifact {
                title: "Checkout".into(),
                summary: None,
                artifact_type: ticketd_core::ArtifactType::Design,
                members: vec![ticketd_core::NewArtifactMember {
                    name: None,
                    role: "part".into(),
                    source: ticketd_core::ArtifactSource::Path(page),
                }],
                primary: Some("index.html".into()),
                agent: None,
                alternative_of: None,
                note: None,
            },
        )
        .unwrap();
    let pictures = PreviewHost::for_pictures();
    let open = {
        let db = db.clone();
        move || Workspace::open(&db).map(Box::new)
    };
    let (for_pictures, _) = pictures
        .open_for_pictures(open, saved.id.clone(), saved.version.id.clone())
        .await
        .unwrap();
    let document = "Sec-Fetch-Dest: document\r\nSec-Fetch-Mode: navigate\r\n";

    let (headers, body) = fetch(&for_pictures, "GET", &path(&for_pictures.token), document).await;

    assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"), "{headers}");
    // No network: the page may load only from its own origin.
    assert!(headers.contains("default-src 'self' data: blob:;"));
    assert!(!headers.contains("https:"));
    assert!(String::from_utf8(body).unwrap().contains("<p>pay</p>"));

    // Each draw starts clean: its first document clears what an earlier one left behind,
    // and a page that sends itself on keeps what it stored since.
    let token = &for_pictures.token;
    let ask = async |name: &str| {
        let path = format!("/p/{token}/{name}");
        fetch(&for_pictures, "GET", &path, document).await.0
    };
    pictures.begin_draw(token);
    assert!(!pictures.document_served(token));
    let first = ask("index.html").await;
    assert!(
        first.contains("Clear-Site-Data: \"cookies\", \"storage\"\r\n"),
        "{first}"
    );
    // A kept document would be drawn again without asking, and so without clearing.
    assert!(first.contains("Cache-Control: no-store"), "{first}");
    assert!(pictures.document_served(token));
    assert!(!ask("index.html").await.contains("Clear-Site-Data"));
    pictures.begin_draw(token);
    ask("gone.html").await;
    assert!(!pictures.document_served(token));
    assert_eq!(pictures.take_missing(token), ["gone.html"]);
    // A page that sends itself on to a document it does not get is not the screen.
    pictures.begin_draw(token);
    ask("index.html").await;
    ask("gone.html").await;
    ask("index.html").await;
    assert!(!pictures.document_served(token));
    // What the page before still asked for is not a File the next page lacks.
    pictures.begin_draw(token);
    fetch(&for_pictures, "GET", &format!("/p/{token}/old.png"), "").await;
    ask("index.html").await;
    assert!(pictures.take_missing(token).is_empty());
    assert!(pictures.document_served(token));
    // Nor is one behind a request too large to read, as the cookies of an earlier
    // drawing make every request of a window: nothing was cleared and nothing given.
    pictures.begin_draw(token);
    ask("index.html").await;
    let host = for_pictures.origin.strip_prefix("http://").unwrap();
    let mut request = format!("GET /p/{token}/index.html HTTP/1.1\r\nHost: {host}\r\nCookie: a=");
    request.push_str(&"x".repeat(8192 - request.len()));
    let mut stream = TcpStream::connect(host).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 400 "), "{answer}");
    assert!(!pictures.document_served(token));

    // The preview people look at stays an iframe only.
    let seen = PreviewHost::default();
    let (in_app, _) = seen
        .open_for_pictures(
            move || Workspace::open(&db).map(Box::new),
            saved.id,
            saved.version.id,
        )
        .await
        .unwrap();
    let (headers, _) = fetch(&in_app, "GET", &path(&in_app.token), document).await;
    assert!(
        headers.starts_with("HTTP/1.1 204 No Content\r\n"),
        "{headers}"
    );
}
