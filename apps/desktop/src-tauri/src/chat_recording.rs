use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use tauri::http::StatusCode;
use ticketd_core::ChatRecording;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::timeout;
use uuid::Uuid;

use crate::{attachment_media::byte_range, html_preview::read_head};

const CHUNK_BYTES: usize = 64 * 1024;
const CONNECTIONS: usize = 8;
const IO_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct RecordingListener(tauri::async_runtime::JoinHandle<()>);

impl Drop for RecordingListener {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl RecordingListener {
    pub fn start(recording: ChatRecording, origin: String) -> io::Result<(String, Self)> {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let host = listener.local_addr()?.to_string();
        let path = format!("/recording/{}", Uuid::new_v4().simple());
        let url = format!("http://{host}{path}");
        let server = Arc::new(Server {
            recording,
            origin,
            host,
            path,
        });
        let task = tauri::async_runtime::spawn(async move {
            if let Ok(listener) = TcpListener::from_std(listener) {
                server.serve(listener).await;
            }
        });
        Ok((url, Self(task)))
    }
}

struct Server {
    recording: ChatRecording,
    origin: String,
    host: String,
    path: String,
}

impl Server {
    async fn serve(self: Arc<Self>, listener: TcpListener) {
        let mut requests = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = requests.join_next(), if !requests.is_empty() => {}
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { break };
                    if requests.len() < CONNECTIONS {
                        let server = Arc::clone(&self);
                        requests.spawn(async move {
                            let _ = server.respond(stream).await;
                        });
                    }
                }
            }
        }
    }

    async fn respond(self: Arc<Self>, mut stream: TcpStream) -> io::Result<()> {
        let Some(head) = timeout(IO_TIMEOUT, read_head(&mut stream)).await?? else {
            return Ok(());
        };
        let total = self.recording.len();
        let request = self.selection(&head, total);
        let (status, start, length, range, head_only) = match request {
            Ok(selection) => selection,
            Err(status) => (
                status,
                0,
                0,
                (status == StatusCode::RANGE_NOT_SATISFIABLE).then(|| format!("bytes */{total}")),
                true,
            ),
        };
        let range = range.map_or_else(String::new, |value| format!("Content-Range: {value}\r\n"));
        let cors = if status.is_success() || status == StatusCode::RANGE_NOT_SATISFIABLE {
            format!("Access-Control-Allow-Origin: {}\r\n", self.origin)
        } else {
            String::new()
        };
        let allow = if status == StatusCode::METHOD_NOT_ALLOWED {
            "Allow: GET, HEAD\r\n"
        } else {
            ""
        };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {length}\r\n\
             Accept-Ranges: bytes\r\n{range}{cors}{allow}Connection: close\r\n\
             X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\
             Referrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; sandbox\r\n\r\n",
            self.recording.media_type(),
        );
        timeout(IO_TIMEOUT, stream.write_all(response.as_bytes())).await??;
        if head_only {
            return Ok(());
        }

        let mut offset = start;
        let end = start + length;
        let mut chunk = vec![0; CHUNK_BYTES];
        while offset < end {
            let server = Arc::clone(&self);
            let size = (end - offset).min(CHUNK_BYTES as u64) as usize;
            let (buffer, read) = tokio::task::spawn_blocking(move || {
                let read = server.recording.read_at(offset, &mut chunk[..size]);
                (chunk, read)
            })
            .await
            .map_err(io::Error::other)?;
            let read = read?;
            if read == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            chunk = buffer;
            timeout(IO_TIMEOUT, stream.write_all(&chunk[..read])).await??;
            offset += read as u64;
        }
        Ok(())
    }

    fn selection(
        &self,
        head: &[u8],
        total: u64,
    ) -> Result<(StatusCode, u64, u64, Option<String>, bool), StatusCode> {
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        if !request.parse(head).is_ok_and(|status| status.is_complete())
            || request.version != Some(1)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let header = |name: &str| {
            let mut matching = request
                .headers
                .iter()
                .filter(|header| header.name.eq_ignore_ascii_case(name));
            let value = matching.next().map(|header| header.value);
            if matching.next().is_some() {
                Err(StatusCode::BAD_REQUEST)
            } else {
                Ok(value)
            }
        };
        if header("Host")? != Some(self.host.as_bytes())
            || header("Origin")? != Some(self.origin.as_bytes())
            || !header("Sec-Fetch-Dest")?.is_none_or(|value| matches!(value, b"audio" | b"video"))
            || request.path != Some(self.path.as_str())
        {
            return Err(StatusCode::NOT_FOUND);
        }
        if header("Transfer-Encoding")?.is_some()
            || header("Content-Length")?.is_some_and(|value| value != b"0")
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let range = match request.method {
            Some("HEAD") => return Ok((StatusCode::OK, 0, total, None, true)),
            Some("GET") if header("If-Range")?.is_some() => None,
            Some("GET") => header("Range")?.and_then(|value| std::str::from_utf8(value).ok()),
            _ => return Err(StatusCode::METHOD_NOT_ALLOWED),
        };
        match byte_range(range, total).map_err(|()| StatusCode::RANGE_NOT_SATISFIABLE)? {
            Some((start, end)) => Ok((
                StatusCode::PARTIAL_CONTENT,
                start,
                end - start + 1,
                Some(format!("bytes {start}-{end}/{total}")),
                false,
            )),
            None => Ok((StatusCode::OK, 0, total, None, false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, SeekFrom, Write};

    use tokio::io::AsyncReadExt;

    use super::*;

    async fn connect(host: &str, request: &str) -> TcpStream {
        let mut connection = TcpStream::connect(host).await.unwrap();
        connection.write_all(request.as_bytes()).await.unwrap();
        connection
    }

    async fn complete(host: &str, request: &str) -> (String, Vec<u8>) {
        let mut stream = connect(host, request).await;
        let mut response = Vec::new();
        timeout(IO_TIMEOUT, stream.read_to_end(&mut response))
            .await
            .unwrap()
            .unwrap();
        let end = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        (
            String::from_utf8(response[..end].to_vec()).unwrap(),
            response.split_off(end + 4),
        )
    }

    #[tokio::test]
    async fn a_recording_streams_full_requests_and_seeks_until_its_capability_is_closed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("import.wav");
        let mut output = std::fs::File::create(&file).unwrap();
        let prefix = b"RIFF\0\0\0\0WAVEfmt ";
        output.write_all(prefix).unwrap();
        let total = 32 * 1024 * 1024;
        output.set_len(total).unwrap();
        output.seek(SeekFrom::Start(total - 4)).unwrap();
        output.write_all(b"last").unwrap();
        drop(output);

        let (_, _, recording, _) =
            ticketd_core::preview_local_chat_file_with_refresh(folder.path(), &file).unwrap();
        let origin = "http://tauri.localhost";
        let (url, listener) =
            RecordingListener::start(recording.unwrap(), origin.to_owned()).unwrap();
        let (host, path) = url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let request = |method: &str, request_origin: &str, headers: &str| {
            format!(
                "{method} /{path} HTTP/1.1\r\nHost: {host}\r\nOrigin: {request_origin}\r\nSec-Fetch-Dest: audio\r\n{headers}\r\n",
            )
        };
        let (head, body) = complete(host, &request("HEAD", origin, "")).await;
        assert!(head.starts_with("HTTP/1.1 200 OK"));
        assert!(head.contains(&format!("Content-Length: {total}")));
        assert!(body.is_empty());

        for extra in ["", "Range: bytes=0-4,8-12\r\n"] {
            let mut response = connect(host, &request("GET", origin, extra)).await;
            let mut start = [0; 1024];
            timeout(IO_TIMEOUT, response.read_exact(&mut start))
                .await
                .unwrap()
                .unwrap();
            let split = start
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
                .unwrap();
            let head = std::str::from_utf8(&start[..split]).unwrap();
            assert!(head.starts_with("HTTP/1.1 200 OK"));
            assert!(head.contains(&format!("Content-Length: {total}")));
            assert!(start[split + 4..].starts_with(prefix));
            drop(response);

            let (head, body) = complete(host, &request("GET", origin, "Range: bytes=-4\r\n")).await;
            assert!(head.starts_with("HTTP/1.1 206 Partial Content"));
            assert!(head.contains(&format!(
                "Content-Range: bytes {}-{}/{total}",
                total - 4,
                total - 1
            )));
            assert_eq!(body, b"last");
        }
        let (head, body) = complete(
            host,
            &request("GET", origin, &format!("Range: bytes={total}-\r\n")),
        )
        .await;
        assert!(head.starts_with("HTTP/1.1 416"));
        assert!(body.is_empty());
        let (head, body) = complete(host, &request("GET", "http://localhost:5561", "")).await;
        assert!(head.starts_with("HTTP/1.1 404"));
        assert!(body.is_empty());

        drop(listener);
        timeout(IO_TIMEOUT, async {
            while TcpStream::connect(host).await.is_ok() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
}
