use tauri::http::{Method, Request, Response, StatusCode};
use ticketd_core::AttachmentMedia;
#[cfg(test)]
use ticketd_core::Workspace;
use tokio::sync::Semaphore;

const RANGE_BYTES: u64 = 1024 * 1024;

fn response(
    status: StatusCode,
    mime: &'static str,
    length: u64,
    range: Option<String>,
    body: Vec<u8>,
) -> Response<Vec<u8>> {
    let mut builder = Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Content-Length", length)
        .header("Accept-Ranges", "bytes")
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .header("Content-Security-Policy", "default-src 'none'; sandbox");
    if let Some(range) = range {
        builder = builder.header("Content-Range", range);
    }
    if status == StatusCode::METHOD_NOT_ALLOWED {
        builder = builder.header("Allow", "GET, HEAD");
    }
    builder
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

pub(crate) fn denied(status: StatusCode) -> Response<Vec<u8>> {
    response(status, "text/plain", 0, None, Vec::new())
}

fn valid_cache_query(query: &str) -> bool {
    let mut has_payload = false;
    let mut has_retry = false;
    // A replacement changes the payload URL, and a failed load may retry that same URL.
    query
        .split('&')
        .all(|parameter| match parameter.split_once('=') {
            Some(("payload", value)) if !has_payload => {
                has_payload = true;
                uuid::Uuid::parse_str(value).is_ok()
            }
            Some(("thumbnail_retry", value)) if !has_retry => {
                has_retry = true;
                value.parse::<u64>().is_ok()
            }
            _ => false,
        })
}

/// Validates headers, HTTP method, URI shape, and path segments before touching SQLite.
fn parse_request(request: &Request<Vec<u8>>) -> Result<(&str, &str), StatusCode> {
    if request
        .headers()
        .get("Sec-Fetch-Dest")
        .is_some_and(|destination| {
            matches!(
                destination.as_bytes(),
                b"document" | b"iframe" | b"object" | b"embed" | b"script"
            )
        })
    {
        return Err(StatusCode::FORBIDDEN);
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Err(StatusCode::METHOD_NOT_ALLOWED);
    }
    let uri = request.uri();
    if !matches!(
        (uri.scheme_str(), uri.host()),
        (Some("attachment-media"), Some("localhost"))
            | (Some("http" | "https"), Some("attachment-media.localhost"))
    ) || !uri.query().is_none_or(valid_cache_query)
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let mut segments = uri.path().strip_prefix('/').unwrap_or("").split('/');
    let (Some(workspace_id), Some(attachment_id), None) =
        (segments.next(), segments.next(), segments.next())
    else {
        return Err(StatusCode::NOT_FOUND);
    };
    Ok((workspace_id, attachment_id))
}

/// Serves an already-authorized media handle after the Workspace guard has been released.
fn serve_media(mut media: AttachmentMedia, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let total = media.len();
    if request.method() == Method::HEAD {
        return response(StatusCode::OK, media.media_type(), total, None, Vec::new());
    }
    let range = request
        .headers()
        .get("Range")
        .and_then(|value| value.to_str().ok());
    let selection = match byte_range(range, total) {
        Ok(range) => range,
        Err(()) => {
            return response(
                StatusCode::RANGE_NOT_SATISFIABLE,
                media.media_type(),
                0,
                Some(format!("bytes */{total}")),
                Vec::new(),
            );
        }
    };
    let (status, start, length, content_range) = match selection {
        Some((start, end)) => {
            let end = end.min(start.saturating_add(RANGE_BYTES - 1));
            (
                StatusCode::PARTIAL_CONTENT,
                start,
                end - start + 1,
                Some(format!("bytes {start}-{end}/{total}")),
            )
        }
        None => (StatusCode::OK, 0, total, None),
    };
    match media.read(start, length) {
        Ok(bytes) => response(status, media.media_type(), length, content_range, bytes),
        Err(_) => denied(StatusCode::NOT_FOUND),
    }
}

/// Protocol translation only. Workspace owns identity, byte authorization and media policy.
#[cfg(test)]
fn respond(workspace: &Workspace, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let (workspace_id, attachment_id) = match parse_request(request) {
        Ok(parts) => parts,
        Err(status) => return denied(status),
    };
    let Ok(media) = workspace.attachment_media(workspace_id, attachment_id) else {
        return denied(StatusCode::NOT_FOUND);
    };
    serve_media(media, request)
}

pub(crate) fn byte_range(header: Option<&str>, total: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(range) = header.and_then(|h| h.strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Multiple ranges may be ignored; a full 200 must remain a complete representation.
    if range.contains(',') {
        return Ok(None);
    }
    let (start, end) = range.split_once('-').ok_or(())?;
    let number = |value: &str| {
        if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(());
        }
        value.parse::<u64>().map_err(|_| ())
    };
    if total == 0 {
        return Err(());
    }
    let (start, end) = if start.is_empty() {
        let suffix = number(end)?;
        if suffix == 0 {
            return Err(());
        }
        (total.saturating_sub(suffix), total - 1)
    } else {
        let start = number(start)?;
        let end = if end.is_empty() {
            total - 1
        } else {
            number(end)?.min(total - 1)
        };
        if start >= total || end < start {
            return Err(());
        }
        (start, end)
    };
    Ok(Some((start, end)))
}

/// A whole File is read into memory, so only this many are read at once.
static READS: Semaphore = Semaphore::const_new(4);

pub(crate) fn handle(request: Request<Vec<u8>>, responder: tauri::UriSchemeResponder) {
    let (workspace_id, attachment_id) = match parse_request(&request) {
        Ok((workspace_id, attachment_id)) => (workspace_id.to_owned(), attachment_id.to_owned()),
        Err(status) => {
            responder.respond(denied(status));
            return;
        }
    };
    tauri::async_runtime::spawn(in_turn(move || {
        let media = match super::open_workspace() {
            Ok(workspace) => {
                let result = workspace
                    .attachment_media(&workspace_id, &attachment_id)
                    .ok();
                drop(workspace);
                result
            }
            Err(_) => None,
        };
        let response = match media {
            Some(media) => serve_media(media, &request),
            None => denied(StatusCode::NOT_FOUND),
        };
        responder.respond(response);
    }));
}

async fn in_turn(read: impl FnOnce() + Send + 'static) {
    let Ok(permit) = READS.acquire().await else {
        return; // Never closed.
    };
    let read = tauri::async_runtime::spawn_blocking(move || {
        let _permit = permit;
        read();
    });
    if let Err(error) = read.await {
        tracing::warn!(%error, "could not answer a media request");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    use super::{in_turn, respond};

    #[test]
    fn every_request_past_the_limit_is_answered_in_its_turn() {
        let gate = Arc::new(Mutex::new(()));
        let held = gate.lock().unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let (answer, answers) = mpsc::channel();
        let requests: Vec<_> = (0..6)
            .map(|request| {
                let (gate, active, answer) = (gate.clone(), active.clone(), answer.clone());
                tauri::async_runtime::spawn(in_turn(move || {
                    let reading = active.fetch_add(1, Ordering::SeqCst) + 1;
                    drop(gate.lock().unwrap());
                    active.fetch_sub(1, Ordering::SeqCst);
                    answer.send((request, reading)).unwrap();
                }))
            })
            .collect();
        drop(answer);
        // Four hold every place while the others arrive.
        while active.load(Ordering::SeqCst) < 4 {
            std::thread::yield_now();
        }
        drop(held);
        for request in requests {
            tauri::async_runtime::block_on(request).unwrap();
        }
        let (mut answered, reading): (Vec<_>, Vec<_>) = answers.iter().unzip();
        answered.sort_unstable();
        assert_eq!(answered, [0, 1, 2, 3, 4, 5]);
        assert_eq!(reading.into_iter().max(), Some(4));
    }

    #[test]
    fn large_ranges_are_bounded_without_truncating_full_responses_or_serving_active_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let mut bytes = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        bytes.resize(3 * 1024 * 1024, 42);
        let file = workspace
            .import_attachment_bytes("large", "recording.wav", &bytes, |_, _| true)
            .unwrap();
        let prefix = format!(
            "http://attachment-media.localhost/{}",
            workspace.attachment_workspace_id().unwrap()
        );
        let request = |id: &str, range: Option<&str>| {
            let mut request = Request::builder().uri(format!("{prefix}/{id}"));
            if let Some(range) = range {
                request = request.header("Range", range);
            }
            request.body(Vec::new()).unwrap()
        };
        let response = respond(&workspace, &request(&file.id, Some("bytes=1048576-")));
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(
            response.headers()["Content-Range"],
            "bytes 1048576-2097151/3145728"
        );
        assert_eq!(response.body(), &bytes[1048576..2097152]);
        let full = respond(&workspace, &request(&file.id, None));
        assert_eq!(full.status(), StatusCode::OK);
        assert_eq!(full.body(), &bytes);
        let with_query = |query: &str| {
            let request = Request::builder()
                .uri(format!("{prefix}/{}?{query}", file.id))
                .body(Vec::new())
                .unwrap();
            respond(&workspace, &request)
        };
        assert_eq!(with_query("thumbnail_retry=1").body(), &bytes);
        assert_eq!(
            with_query("payload=87c28922-2fc8-4c0f-b079-63668e6ea2f0").body(),
            &bytes
        );
        assert_eq!(
            with_query("payload=87c28922-2fc8-4c0f-b079-63668e6ea2f0&thumbnail_retry=1").body(),
            &bytes
        );
        assert_eq!(
            with_query("thumbnail_retry=1&extra=value").status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            with_query("thumbnail_retry=1&thumbnail_retry=2").status(),
            StatusCode::NOT_FOUND
        );
        for (id, content) in [
            ("html", b"<html><script>throw 1</script></html>".as_slice()),
            ("empty", b"".as_slice()),
        ] {
            let file = workspace
                .import_attachment_bytes(id, "fake.png", content, |_, _| true)
                .unwrap();
            let response = respond(&workspace, &request(&file.id, None));
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
            assert!(response.body().is_empty());
        }
        // The viewer renders an HTML report from text over IPC, never through this scheme.
        let report = workspace
            .import_attachment_bytes("report", "report.html", b"<p>hi</p>", |_, _| true)
            .unwrap();
        let response = respond(&workspace, &request(&report.id, None));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        // The same for a PDF, which the viewer reads over IPC and renders itself.
        let pdf = workspace
            .import_attachment_bytes("pdf", "plan.pdf", b"%PDF-1.7\n%%EOF", |_, _| true)
            .unwrap();
        let response = respond(&workspace, &request(&pdf.id, None));
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    use tauri::http::{Request, StatusCode};
    use ticketd_core::Workspace;

    #[test]
    fn media_responses_support_head_and_exact_ranges_with_defensive_headers() {
        let dir = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::open(dir.path().join("workspace.sqlite3")).unwrap();
        let bytes = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0";
        let file = workspace
            .import_attachment_bytes("audio", "sound.wav", bytes, |_, _| true)
            .unwrap();
        let uri = format!(
            "attachment-media://localhost/{}/{}",
            workspace.attachment_workspace_id().unwrap(),
            file.id
        );
        let request = |method, range: Option<&str>| {
            let mut request = Request::builder().uri(&uri).method(method);
            if let Some(range) = range {
                request = request.header("Range", range);
            }
            request.body(Vec::new()).unwrap()
        };
        let full = respond(&workspace, &request("GET", None));
        assert_eq!(full.status(), StatusCode::OK);
        assert_eq!(full.body(), bytes);
        assert_eq!(full.headers()["Content-Type"], "audio/wav");
        assert_eq!(full.headers()["X-Content-Type-Options"], "nosniff");
        assert_eq!(full.headers()["Cache-Control"], "no-store");
        assert!(!full.headers().contains_key("Access-Control-Allow-Origin"));
        let navigation = Request::builder()
            .uri(&uri)
            .header("Sec-Fetch-Dest", "document")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            respond(&workspace, &navigation).status(),
            StatusCode::FORBIDDEN
        );
        for (range, content_range, expected) in [
            ("bytes=2-5", "bytes 2-5/24", &bytes[2..6]),
            ("bytes=20-", "bytes 20-23/24", &bytes[20..]),
            ("bytes=-3", "bytes 21-23/24", &bytes[21..]),
        ] {
            let response = respond(&workspace, &request("GET", Some(range)));
            assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(response.headers()["Content-Range"], content_range);
            assert_eq!(response.body(), expected);
            assert_eq!(
                response.headers()["Content-Length"],
                expected.len().to_string()
            );
        }
        let head = respond(&workspace, &request("HEAD", Some("bytes=2-5")));
        assert_eq!(head.status(), StatusCode::OK);
        assert_eq!(head.headers()["Content-Length"], "24");
        assert!(head.body().is_empty());
        for range in [
            "bytes=24-",
            "bytes=5-2",
            "bytes=-0",
            "bytes=18446744073709551616-",
        ] {
            let response = respond(&workspace, &request("GET", Some(range)));
            assert_eq!(
                response.status(),
                StatusCode::RANGE_NOT_SATISFIABLE,
                "{range}"
            );
            assert_eq!(response.headers()["Content-Range"], "bytes */24");
        }
        for range in ["bytes=0-1,4-5", "items=0-1"] {
            assert_eq!(
                respond(&workspace, &request("GET", Some(range))).status(),
                StatusCode::OK
            );
        }
        assert_eq!(
            respond(&workspace, &request("POST", None)).status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
        for path in [
            "/foreign/id",
            "/../secret",
            "/%2e%2e/secret",
            "/C:/secret",
            "/workspace/id?path=secret",
        ] {
            let request = Request::builder()
                .uri(format!("attachment-media://localhost{path}"))
                .body(Vec::new())
                .unwrap();
            assert_eq!(
                respond(&workspace, &request).status(),
                StatusCode::NOT_FOUND
            );
        }
    }
}
