//! The device-local channel for commands from a live ticketd Harness session.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::terminal_ipc::{
    MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, PROTOCOL_VERSION, TerminalEndpointMetadata,
    TerminalIpcError, endpoint_path_for_workspace, load_endpoint_metadata,
};

pub const SESSION_VARIABLE: &str = "TICKETD_SESSION";
pub const TRANSFER_TIMEOUT: Duration = Duration::from_secs(5);
pub const COMMAND_WAIT: Duration = Duration::from_secs(100);

/// A bearer proof sent to one Harness process and presented in the loopback command.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionSecret(Uuid);

impl SessionSecret {
    pub fn generate() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn parse(value: &str) -> Option<Self> {
        let value = Uuid::parse_str(value).ok()?;
        (value.get_version() == Some(uuid::Version::Random)).then_some(Self(value))
    }

    /// Only for passing to the Harness process or sending on the app channel.
    pub fn expose(self) -> String {
        self.0.to_string()
    }
}

impl fmt::Debug for SessionSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionSecret([redacted])")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallerClaims {
    pub chat_id: Option<String>,
    pub participant_id: Option<String>,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
}

/// Authenticated identity supplied by the host, separate from wire claims.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppCaller {
    pub chat_id: String,
    pub participant_id: Option<String>,
    pub run_id: Option<String>,
    pub agent_id: Option<String>,
    pub advice_lead_chat_id: Option<String>,
    pub turn_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppCommand {
    pub id: Uuid,
    pub part: String,
    pub words: Vec<String>,
    /// An optional display hint. It carries no authority.
    pub step: Option<String>,
}

impl AppCommand {
    pub fn new(part: impl Into<String>, words: Vec<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            part: part.into(),
            words,
            step: None,
        }
    }
}

/// Wire-only representation. Never log this value or write it into Workspace records.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppRequest {
    pub version: u32,
    pub token: String,
    pub proof: Option<String>,
    pub claims: CallerClaims,
    pub command: AppCommand,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppReply {
    Success { output: Value },
    Error { code: String, message: String },
    Waiting { id: Uuid },
}

impl AppReply {
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Error {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acknowledgement {
    pub got: Uuid,
}

pub struct CommandResult {
    pub reply: AppReply,
    id: Uuid,
    stream: Option<TcpStream>,
}

impl CommandResult {
    /// Call after successfully flushing the reply to the Agent. Failure to deliver this
    /// receipt does not change the printed outcome and must never trigger a retry.
    pub fn acknowledge_printed(self) {
        if let Some(mut stream) = self.stream
            && let Ok(mut bytes) = serde_json::to_vec(&Acknowledgement { got: self.id })
        {
            bytes.push(b'\n');
            let _ = write_frame(&mut stream, &bytes);
        }
    }
}

pub fn call(
    workspace: &Path,
    claims: CallerClaims,
    proof: SessionSecret,
    command: AppCommand,
) -> Result<CommandResult, TerminalIpcError> {
    let endpoint = load_endpoint_metadata(&endpoint_path_for_workspace(workspace))?;
    call_endpoint(&endpoint, claims, proof, command)
}

pub fn call_endpoint(
    endpoint: &TerminalEndpointMetadata,
    claims: CallerClaims,
    proof: SessionSecret,
    command: AppCommand,
) -> Result<CommandResult, TerminalIpcError> {
    send_command(endpoint, claims, Some(proof), command)
}

pub fn check_plugin_endpoint(
    endpoint: &TerminalEndpointMetadata,
    claims: CallerClaims,
    proof: Option<SessionSecret>,
    target: &crate::plugins::CheckTarget,
) -> Result<CommandResult, TerminalIpcError> {
    let command = target
        .command()
        .map_err(|_| TerminalIpcError::Protocol("invalid plugin check target".into()))?;
    send_command(endpoint, claims, proof, command)
}

fn send_command(
    endpoint: &TerminalEndpointMetadata,
    claims: CallerClaims,
    proof: Option<SessionSecret>,
    command: AppCommand,
) -> Result<CommandResult, TerminalIpcError> {
    if endpoint.version != PROTOCOL_VERSION {
        return Err(TerminalIpcError::VersionMismatch);
    }
    let id = command.id;
    let request = AppRequest {
        version: PROTOCOL_VERSION,
        token: endpoint.token.clone(),
        proof: proof.map(SessionSecret::expose),
        claims,
        command,
    };
    let encoded =
        encode_frame(&request, MAX_REQUEST_BYTES).map_err(|_| TerminalIpcError::RequestTooLarge)?;

    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|error| {
            match error.kind() {
                io::ErrorKind::PermissionDenied => TerminalIpcError::LocalNetworkDenied,
                _ => TerminalIpcError::DesktopNotRunning,
            }
        })?;
    write_frame(&mut stream, &encoded).map_err(transport)?;
    stream
        .set_read_timeout(Some(COMMAND_WAIT))
        .map_err(transport)?;
    let mut first = [0u8];
    match stream.read_exact(&mut first) {
        Ok(()) => {}
        Err(error) if is_timeout(&error) => return Ok(waiting(id)),
        Err(error) => return Err(transport(error)),
    }
    let mut frame = Vec::new();
    let mut reader = BufReader::new(
        first
            .as_slice()
            .chain(DeadlineReader {
                stream: &mut stream,
                deadline: Instant::now() + TRANSFER_TIMEOUT,
            })
            .take((MAX_RESPONSE_BYTES + 1) as u64),
    );
    match reader.read_until(b'\n', &mut frame) {
        Ok(_) => {}
        Err(error) if is_timeout(&error) => return Ok(waiting(id)),
        Err(error) => return Err(transport(error)),
    }
    if frame.len() > MAX_RESPONSE_BYTES || !frame.ends_with(b"\n") {
        return Err(TerminalIpcError::Protocol(
            "response exceeded the size limit or had no line ending".into(),
        ));
    }
    let reply = serde_json::from_slice(&frame)
        .map_err(|_| TerminalIpcError::Protocol("malformed command response".into()))?;
    Ok(CommandResult {
        reply,
        id,
        stream: Some(stream),
    })
}

/// Encodes one JSON line with a limit that includes the newline.
pub fn encode_frame(value: &impl Serialize, limit: usize) -> Result<Vec<u8>, serde_json::Error> {
    struct Frame {
        bytes: Vec<u8>,
        limit: usize,
    }

    impl Write for Frame {
        fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
            if self.bytes.len().saturating_add(chunk.len()) > self.limit {
                return Err(io::Error::other("app channel frame exceeds size limit"));
            }
            self.bytes.extend_from_slice(chunk);
            Ok(chunk.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut frame = Frame {
        bytes: Vec::new(),
        limit: limit.saturating_sub(1),
    };
    serde_json::to_writer(&mut frame, value)?;
    frame.bytes.push(b'\n');
    Ok(frame.bytes)
}

fn waiting(id: Uuid) -> CommandResult {
    CommandResult {
        reply: AppReply::Waiting { id },
        id,
        stream: None,
    }
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

fn transport(error: io::Error) -> TerminalIpcError {
    TerminalIpcError::Transport(error.to_string())
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "app channel transfer timed out"))
}

fn write_frame(stream: &mut TcpStream, mut bytes: &[u8]) -> io::Result<()> {
    let deadline = Instant::now() + TRANSFER_TIMEOUT;
    while !bytes.is_empty() {
        stream.set_write_timeout(Some(remaining(deadline)?))?;
        match stream.write(bytes) {
            Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    stream.flush()
}

struct DeadlineReader<'a> {
    stream: &'a mut TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader<'_> {
    fn read(&mut self, destination: &mut [u8]) -> io::Result<usize> {
        self.stream
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.stream.read(destination)
    }
}
