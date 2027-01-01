//! What a test site tells ticketd: which record a save may change, and what that record is now.

use std::fmt;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{Request, StatusCode, header};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::site::{Server, Still};

const FILE: &str = "/.well-known/ticketd-test-site";
const BODY_LIMIT: usize = 64 * 1024;
/// A development server often builds a page when it is first asked, also the one that says "not found".
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// Ids, versions and builds end up in headers and addresses, so they stay short.
const WORD_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Contract {
    pub(crate) build: String,
    /// The address of one record, with `{id}` in it.
    record: Option<String>,
    pub(crate) sign_in: bool,
}

impl Contract {
    /// The address of this record. `None` when the site names no records or the id can't be one.
    pub(crate) fn record_path(&self, id: &str) -> Option<String> {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-._~".contains(c);
        if id.is_empty() || id.len() > WORD_LIMIT || id == "." || id == ".." {
            return None;
        }
        let record = self.record.as_ref()?;
        id.chars().all(plain).then(|| record.replace("{id}", id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) id: String,
    /// Only compared and sent back, never counted with.
    pub(crate) version: String,
    pub(crate) saves: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContractError {
    /// Another program answers the port now, or none.
    OtherServer(Still),
    NoAnswer,
    Status(u16),
    TooLarge,
    Broken(&'static str),
}

impl fmt::Display for ContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherServer(_) => f.write_str("The site's server was restarted or replaced"),
            Self::NoAnswer => f.write_str("The site gave no answer"),
            Self::Status(status) => write!(f, "The site answered with status {status}"),
            Self::TooLarge => f.write_str("The site's answer is larger than 64 KiB"),
            Self::Broken(what) => write!(f, "The site's answer is broken: {what}"),
        }
    }
}

impl std::error::Error for ContractError {}

/// `None` means the site has no contract, which is normal. Many sites answer an address they don't know with
/// their sign-in page or an error. Only an error of the server itself leaves open whether there is one.
pub(crate) async fn read_contract(server: &Server) -> Result<Option<Contract>, ContractError> {
    let io = connect(server).await?;
    let body = match get(io, server.site().authority(), FILE).await {
        Ok(Some(body)) => body,
        Ok(None) => return Ok(None),
        Err(ContractError::Status(status)) if status < 500 => return Ok(None),
        Err(error) => return Err(error),
    };
    #[derive(Deserialize)]
    struct File {
        contract: u64,
        build: String,
        record: Option<String>,
        #[serde(default)]
        sign_in: bool,
    }
    let file: File = serde_json::from_slice(&body).map_err(|_| {
        ContractError::Broken("the test site file doesn't have the expected fields")
    })?;
    if file.contract != 1 {
        return Err(ContractError::Broken("this contract version isn't known"));
    }
    if file.build.len() > WORD_LIMIT {
        return Err(ContractError::Broken("the build is too long"));
    }
    if file.record.as_ref().is_some_and(|path| {
        !path.starts_with('/')
            || path.starts_with("//")
            || !path.contains("{id}")
            || path.parse::<hyper::http::uri::PathAndQuery>().is_err()
    }) {
        return Err(ContractError::Broken(
            "the record address needs a path with {id}",
        ));
    }
    Ok(Some(Contract {
        build: file.build,
        record: file.record,
        sign_in: file.sign_in,
    }))
}

/// `path` comes from [`Contract::record_path`].
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "a save is settled with it, T-AX809")
)]
pub(crate) async fn read_record(server: &Server, path: &str) -> Result<Record, ContractError> {
    let io = connect(server).await?;
    record_over(io, server.site().authority(), path).await
}

/// The same over a connection whose server was already checked.
pub(crate) async fn record_over(
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    authority: &str,
    path: &str,
) -> Result<Record, ContractError> {
    let body = get(io, authority, path)
        .await?
        .ok_or(ContractError::Broken("there is no record at this address"))?;
    let value: Value = serde_json::from_slice(&body)
        .map_err(|_| ContractError::Broken("the record isn't JSON"))?;
    // A number or a text, and nothing that couldn't go into a header.
    let word = |name: &str| match &value[name] {
        Value::Number(number) => Some(number.to_string()),
        Value::String(text)
            if !text.is_empty()
                && text.len() <= WORD_LIMIT
                && text.bytes().all(|byte| byte.is_ascii_graphic()) =>
        {
            Some(text.clone())
        }
        _ => None,
    };
    match (word("id"), word("version"), value["saves"].as_u64()) {
        (Some(id), Some(version), Some(saves)) => Ok(Record { id, version, saves }),
        _ => Err(ContractError::Broken(
            "the record needs id, version and saves",
        )),
    }
}

async fn connect(server: &Server) -> Result<tokio::net::TcpStream, ContractError> {
    let stream = server.connect().await;
    let asked = server.clone();
    let still = tokio::task::spawn_blocking(move || asked.check())
        .await
        .unwrap_or(Still::Gone);
    match (still, stream) {
        (Still::Same, Ok(stream)) => Ok(stream),
        (Still::Same, Err(_)) => Err(ContractError::NoAnswer),
        (other, _) => Err(ContractError::OtherServer(other)),
    }
}

/// The JSON at `path`, or `None` for a 404 or another content type.
async fn get(
    io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    authority: &str,
    path: &str,
) -> Result<Option<Bytes>, ContractError> {
    let answer = async {
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(io))
            .await
            .map_err(|_| ContractError::NoAnswer)?;
        let request = Request::get(path)
            .header(header::HOST, authority)
            .header(header::CONNECTION, "close")
            .body(Empty::<Bytes>::new())
            .map_err(|_| ContractError::Broken("the address can't be asked for"))?;
        let exchange = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| ContractError::NoAnswer)?;
            let json = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(';').next())
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"));
            match response.status() {
                StatusCode::NOT_FOUND => return Ok(None),
                StatusCode::OK if json => {}
                StatusCode::OK => return Ok(None),
                status => return Err(ContractError::Status(status.as_u16())),
            }
            let body = Limited::new(response.into_body(), BODY_LIMIT)
                .collect()
                .await
                .map_err(|_| ContractError::TooLarge)?;
            Ok(Some(body.to_bytes()))
        };
        tokio::pin!(exchange);
        // The connection has to be driven while the answer is read.
        tokio::select! {
            biased;
            answer = &mut exchange => answer,
            _ = connection => exchange.await,
        }
    };
    tokio::time::timeout(TIME_LIMIT, answer)
        .await
        .map_err(|_| ContractError::NoAnswer)?
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::site::Site;

    /// A server that gives every request the same answer.
    async fn server(status: &str, kind: &str, body: &str) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer = format!(
            "HTTP/1.1 {status}\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        );
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let _ = stream.read(&mut [0; 4096]).await;
                let _ = stream.write_all(answer.as_bytes()).await;
            }
        });
        Site::parse(&format!("http://127.0.0.1:{port}"))
            .unwrap()
            .find_server()
            .unwrap()
    }

    const JSON: &str = "application/json; charset=utf-8";

    #[tokio::test]
    async fn a_contract_is_read_a_missing_one_is_normal_and_a_broken_one_says_why() {
        let good = r#"{"contract":1,"build":"82","record":"/api/issues/{id}","more":true}"#;
        let contract = read_contract(&server("200 OK", JSON, good).await)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((contract.build.as_str(), contract.sign_in), ("82", false));
        assert_eq!(contract.record_path("42").unwrap(), "/api/issues/42");
        for id in ["", "..", "4/2", "4?x", "4 2", "%2e"] {
            assert_eq!(contract.record_path(id), None, "{id}");
        }

        for missing in [
            ("404 Not Found", JSON, "{}"),
            ("200 OK", "text/html", "<p>"),
            ("302 Found\r\nlocation: /login", JSON, "{}"),
            ("401 Unauthorized", JSON, "{}"),
        ] {
            let server = server(missing.0, missing.1, missing.2).await;
            assert_eq!(read_contract(&server).await, Ok(None), "{missing:?}");
        }
        let starting = server("503 Starting", JSON, "{}").await;
        assert_eq!(
            read_contract(&starting).await,
            Err(ContractError::Status(503))
        );

        let large = format!(r#"{{"contract":1,"build":"{}"}}"#, "8".repeat(BODY_LIMIT));
        for body in [
            "{",
            r#"{"build":"82"}"#,
            r#"{"contract":2,"build":"82"}"#,
            r#"{"contract":1,"build":"82","record":"/api/issues"}"#,
            r#"{"contract":1,"build":"82","record":"//other/{id}"}"#,
            large.as_str(),
        ] {
            let server = server("200 OK", JSON, body).await;
            assert!(read_contract(&server).await.is_err(), "{body:.60}");
        }
    }

    #[tokio::test]
    async fn a_record_has_an_id_a_version_and_a_count_of_saves() {
        let read = async |body: &str| {
            read_record(&server("200 OK", JSON, body).await, "/api/issues/42").await
        };
        assert_eq!(
            read(r#"{"id":42,"version":"7a","saves":3,"title":"Oak"}"#).await,
            Ok(Record {
                id: "42".into(),
                version: "7a".into(),
                saves: 3
            })
        );
        assert!(read(r#"{"id":42,"version":7}"#).await.is_err());
        assert!(
            read(r#"{"id":42,"version":"a\nb","saves":0}"#)
                .await
                .is_err()
        );
    }
}
