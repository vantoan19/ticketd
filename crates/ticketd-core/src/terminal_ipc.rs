//! Device-local authenticated IPC protocol for read-only agent access to desktop terminals.
//!
//! Consistent with ADR 0004 and ADR 0054, the CLI never requires an always-running daemon.
//! While the desktop app is open for a Workspace, it binds a loopback TCP listener on an
//! ephemeral port and writes a `0600` endpoint metadata file next to the Workspace database
//! holding `{ version, port, token, pid }`. The CLI reads that file to issue authenticated
//! `list` and paged `read` requests, and reports a clean error when the desktop is closed
//! or the metadata is stale. Terminal access remains read-only. A separate request on
//! the same channel can open an extension dialog but cannot answer it.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 16 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const METADATA_SUFFIX: &str = ".terminal-ipc.json";

#[derive(Debug, Error)]
pub enum TerminalIpcError {
    #[error(
        "A ticketd Chat identity ({}) is required to read terminals.",
        crate::CHAT_ID_VARIABLE
    )]
    MissingChatId,
    #[error(
        "ticketd desktop is not running for this workspace; no live desktop terminals are available."
    )]
    DesktopNotRunning,
    #[error("could not prepare terminal IPC endpoint: {0}")]
    EndpointSetup(String),
    #[error("terminal IPC communication failed: {0}")]
    Transport(String),
    #[error("terminal IPC returned an invalid response: {0}")]
    Protocol(String),
    #[error("{message}")]
    Remote { code: String, message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TerminalEndpointMetadata {
    pub version: u32,
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalOwner {
    Chat { id: String },
    Ticket { id: String },
    Plan { id: String },
    Board { id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalIpcStatus {
    Running,
    Exited { code: u32 },
}

/// Summary of one agent-visible terminal returned by `ticketd terminal list`.
/// Hidden terminals are omitted before serialization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TerminalSummary {
    pub id: String,
    pub title: String,
    pub shell_name: String,
    pub folder: String,
    pub status: TerminalIpcStatus,
    pub owner: TerminalOwner,
}

/// Paged plain-text scrollback snapshot returned by `ticketd terminal read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TerminalReadPage {
    pub terminal_id: String,
    pub title: String,
    pub owner: TerminalOwner,
    pub status: TerminalIpcStatus,
    pub lines: Vec<String>,
    pub offset: u64,
    pub next_offset: u64,
    pub total_lines: u64,
    pub truncated: bool,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TerminalIpcRequest {
    pub token: String,
    pub chat_id: String,
    pub action: TerminalIpcAction,
}

/// Strictly read-only terminal actions; no write or input operation exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalIpcAction {
    List,
    Read {
        terminal_id: String,
        offset: Option<u64>,
        limit: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalIpcResponse {
    List { terminals: Vec<TerminalSummary> },
    Read { page: TerminalReadPage },
    Error { code: String, message: String },
}

/// Generates a per-run cryptographically random bearer token (64 hex chars).
pub fn generate_token() -> String {
    format!("{:x}{:x}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Constant-time comparison for bearer tokens.
pub fn tokens_equal(left: &str, right: &str) -> bool {
    let a = left.as_bytes();
    let b = right.as_bytes();
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Derives the device-local IPC metadata path beside a Workspace SQLite file.
pub fn endpoint_path_for_workspace(workspace_path: &Path) -> PathBuf {
    let mut raw: OsString = workspace_path.as_os_str().to_os_string();
    raw.push(METADATA_SUFFIX);
    PathBuf::from(raw)
}

/// Atomically writes the endpoint metadata file with restrictive owner-only permissions on Unix.
pub fn write_endpoint_metadata(
    path: &Path,
    metadata: &TerminalEndpointMetadata,
) -> Result<(), TerminalIpcError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            TerminalIpcError::EndpointSetup(format!("creating endpoint directory: {error}"))
        })?;
    }
    let payload = serde_json::to_vec(metadata).map_err(|error| {
        TerminalIpcError::EndpointSetup(format!("encoding endpoint metadata: {error}"))
    })?;

    let mut tmp_name: OsString = path.as_os_str().to_os_string();
    tmp_name.push(format!(".tmp.{}", Uuid::new_v4().simple()));
    let tmp_path = PathBuf::from(tmp_name);

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let write_result = (|| -> std::io::Result<()> {
        let mut file = options.open(&tmp_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(&payload)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(error) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(TerminalIpcError::EndpointSetup(format!(
            "writing endpoint metadata: {error}"
        )));
    }

    if let Err(error) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(TerminalIpcError::EndpointSetup(format!(
            "installing endpoint metadata: {error}"
        )));
    }
    Ok(())
}

/// Reads endpoint metadata for a Workspace, returning `None` when absent or malformed.
pub fn read_endpoint_metadata(path: &Path) -> Option<TerminalEndpointMetadata> {
    let bytes = fs::read(path).ok()?;
    let metadata: TerminalEndpointMetadata = serde_json::from_slice(&bytes).ok()?;
    if metadata.version != PROTOCOL_VERSION
        || metadata.port == 0
        || metadata.token.trim().is_empty()
    {
        return None;
    }
    Some(metadata)
}

/// Removes the endpoint metadata file only when it still belongs to this server instance.
pub fn remove_endpoint_metadata_if_matches(path: &Path, expected: &TerminalEndpointMetadata) {
    let Some(current) = read_endpoint_metadata(path) else {
        return;
    };
    if current.version == expected.version
        && current.pid == expected.pid
        && current.port == expected.port
        && tokens_equal(&current.token, &expected.token)
    {
        let _ = fs::remove_file(path);
    }
}

/// Sends one authenticated read-only terminal IPC request to the running desktop host.
pub fn send_request(
    workspace_path: &Path,
    chat_id: &str,
    action: TerminalIpcAction,
) -> Result<TerminalIpcResponse, TerminalIpcError> {
    let chat_id = chat_id.trim();
    if chat_id.is_empty() {
        return Err(TerminalIpcError::MissingChatId);
    }
    let endpoint_path = endpoint_path_for_workspace(workspace_path);
    let metadata =
        read_endpoint_metadata(&endpoint_path).ok_or(TerminalIpcError::DesktopNotRunning)?;
    send_request_to_endpoint(&metadata, chat_id, action)
}

/// Sends one request to an already-loaded endpoint descriptor.
pub fn send_request_to_endpoint(
    metadata: &TerminalEndpointMetadata,
    chat_id: &str,
    action: TerminalIpcAction,
) -> Result<TerminalIpcResponse, TerminalIpcError> {
    let chat_id = chat_id.trim();
    if chat_id.is_empty() {
        return Err(TerminalIpcError::MissingChatId);
    }
    let request = TerminalIpcRequest {
        token: metadata.token.clone(),
        chat_id: chat_id.to_owned(),
        action,
    };
    exchange(metadata, &request, IO_TIMEOUT)
}

/// This request never carries a decision, executable, environment or approval token.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtensionIpcRequest {
    pub token: String,
    pub action: crate::source::ExtensionAction,
    pub folder: PathBuf,
}

pub type ExtensionIpcResponse = Result<crate::source::RegisteredExtension, String>;

pub const EXTENSION_REVIEW_TIME: Duration = Duration::from_secs(300);

pub fn request_extension(
    workspace: &Path,
    action: crate::source::ExtensionAction,
    folder: PathBuf,
) -> ExtensionIpcResponse {
    let closed = "Open ticketd for this workspace and run the command again.";
    let endpoint = read_endpoint_metadata(&endpoint_path_for_workspace(workspace)).ok_or(closed)?;
    let request = ExtensionIpcRequest {
        token: endpoint.token.clone(),
        action,
        folder,
    };
    exchange(
        &endpoint,
        &request,
        EXTENSION_REVIEW_TIME + Duration::from_secs(30),
    )
    .map_err(|error| match error {
        TerminalIpcError::DesktopNotRunning => closed.to_owned(),
        _ => "Could not confirm the result. Check Ticket sources in ticketd.".to_owned(),
    })?
}

fn exchange<R: serde::de::DeserializeOwned>(
    metadata: &TerminalEndpointMetadata,
    request: &impl Serialize,
    wait: Duration,
) -> Result<R, TerminalIpcError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, metadata.port));
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|_| TerminalIpcError::DesktopNotRunning)?;
    let _ = stream.set_read_timeout(Some(wait));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    let mut encoded = serde_json::to_vec(request)
        .map_err(|error| TerminalIpcError::Protocol(error.to_string()))?;
    encoded.push(b'\n');
    if encoded.len() > MAX_REQUEST_BYTES {
        return Err(TerminalIpcError::Protocol(
            "request exceeds size limit".into(),
        ));
    }
    stream
        .write_all(&encoded)
        .and_then(|()| stream.flush())
        .map_err(|error| TerminalIpcError::Transport(error.to_string()))?;

    let mut line = String::new();
    let mut reader = BufReader::new(stream.take((MAX_RESPONSE_BYTES + 1) as u64));
    let read = reader
        .read_line(&mut line)
        .map_err(|error| TerminalIpcError::Transport(error.to_string()))?;
    if read == 0 {
        return Err(TerminalIpcError::Transport(
            "desktop closed the terminal IPC connection before replying".into(),
        ));
    }
    if read > MAX_RESPONSE_BYTES {
        return Err(TerminalIpcError::Protocol(
            "response exceeds size limit".into(),
        ));
    }

    let response = serde_json::from_str(line.trim_end())
        .map_err(|error| TerminalIpcError::Protocol(error.to_string()))?;
    Ok(response)
}

/// Lists agent-visible terminals for `chat_id` from the running desktop host.
pub fn list_terminals(
    workspace_path: &Path,
    chat_id: &str,
) -> Result<Vec<TerminalSummary>, TerminalIpcError> {
    match send_request(workspace_path, chat_id, TerminalIpcAction::List)? {
        TerminalIpcResponse::List { terminals } => Ok(terminals),
        TerminalIpcResponse::Error { code, message } => {
            Err(TerminalIpcError::Remote { code, message })
        }
        TerminalIpcResponse::Read { .. } => Err(TerminalIpcError::Protocol(
            "unexpected read response to list request".into(),
        )),
    }
}

/// Reads one bounded page of plain-text output from an authorized terminal.
pub fn read_terminal(
    workspace_path: &Path,
    chat_id: &str,
    terminal_id: &str,
    offset: Option<u64>,
    limit: Option<u32>,
) -> Result<TerminalReadPage, TerminalIpcError> {
    match send_request(
        workspace_path,
        chat_id,
        TerminalIpcAction::Read {
            terminal_id: terminal_id.to_owned(),
            offset,
            limit,
        },
    )? {
        TerminalIpcResponse::Read { page } => Ok(page),
        TerminalIpcResponse::Error { code, message } => {
            Err(TerminalIpcError::Remote { code, message })
        }
        TerminalIpcResponse::List { .. } => Err(TerminalIpcError::Protocol(
            "unexpected list response to read request".into(),
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_paths_stay_isolated_per_workspace_file() {
        let dir = Path::new("/tmp/ticketd-ipc-test");
        let a = endpoint_path_for_workspace(&dir.join("a.sqlite3"));
        let b = endpoint_path_for_workspace(&dir.join("b.sqlite3"));
        assert_ne!(a, b);
        assert_eq!(a, dir.join("a.sqlite3.terminal-ipc.json"));
    }

    #[test]
    fn tokens_equal_checks_exact_non_empty_match() {
        let token = generate_token();
        assert_eq!(token.len(), 64);
        assert!(tokens_equal(&token, &token));
        assert!(!tokens_equal(&token, &generate_token()));
        assert!(!tokens_equal("", ""));
        assert!(!tokens_equal(&token, &token[..63]));
    }

    #[test]
    fn metadata_write_sets_owner_only_permissions_and_guarded_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let path = endpoint_path_for_workspace(&dir.path().join("workspace.sqlite3"));
        let first = TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port: 41234,
            token: generate_token(),
            pid: 1001,
        };
        write_endpoint_metadata(&path, &first).unwrap();
        assert_eq!(read_endpoint_metadata(&path).as_ref(), Some(&first));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Overwrite with a newer desktop instance; old cleanup must not delete the new file.
        let second = TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port: 41235,
            token: generate_token(),
            pid: 1002,
        };
        write_endpoint_metadata(&path, &second).unwrap();
        remove_endpoint_metadata_if_matches(&path, &first);
        assert_eq!(read_endpoint_metadata(&path).as_ref(), Some(&second));

        // Matching cleanup removes it.
        remove_endpoint_metadata_if_matches(&path, &second);
        assert!(!path.exists());
    }

    #[test]
    fn send_request_reports_missing_chat_id_and_absent_or_stale_desktop() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace.sqlite3");

        let err = send_request(&workspace, "   ", TerminalIpcAction::List).unwrap_err();
        assert!(matches!(err, TerminalIpcError::MissingChatId));

        // Missing metadata -> desktop not running.
        let err = send_request(&workspace, "chat-1", TerminalIpcAction::List).unwrap_err();
        assert!(matches!(err, TerminalIpcError::DesktopNotRunning));

        // Stale metadata pointing to an unused port -> desktop not running.
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let closed_port = listener.local_addr().unwrap().port();
        drop(listener);
        write_endpoint_metadata(
            &endpoint_path_for_workspace(&workspace),
            &TerminalEndpointMetadata {
                version: PROTOCOL_VERSION,
                port: closed_port,
                token: generate_token(),
                pid: 999_999,
            },
        )
        .unwrap();
        let err = send_request(&workspace, "chat-1", TerminalIpcAction::List).unwrap_err();
        assert!(matches!(err, TerminalIpcError::DesktopNotRunning));
    }
}
