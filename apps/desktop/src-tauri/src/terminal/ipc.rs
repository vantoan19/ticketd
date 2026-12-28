//! Desktop-owned loopback IPC server for terminal reads and extension review requests.
//!
//! Runs only while the desktop process is active for an open Workspace (no background daemon).
//! Every request is authenticated with a per-run bearer token stored in a `0600` endpoint file
//! beside the Workspace database. Terminal reads also require the current Chat links.
//! A separate request can open the extension dialog and wait for a decision.

use std::net::{Ipv4Addr, TcpListener as StdTcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::extension_requests::ExtensionDialogs;
use ticketd_core::ChatLinkKind;
use ticketd_core::terminal_ipc::ExtensionIpcRequest;
use ticketd_core::terminal_ipc::{
    MAX_REQUEST_BYTES, PROTOCOL_VERSION, TerminalEndpointMetadata, TerminalIpcAction,
    TerminalIpcRequest, TerminalIpcResponse, TerminalSummary, endpoint_path_for_workspace,
    generate_token, remove_endpoint_metadata_if_matches, tokens_equal, write_endpoint_metadata,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use super::registry::{
    MainObjectOwner, OpenWorkspaceFn, TerminalInfo, TerminalRegistry, to_ipc_owner, to_ipc_status,
};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);

struct RunningServer {
    endpoint_path: PathBuf,
    metadata: TerminalEndpointMetadata,
    shutdown_tx: Option<oneshot::Sender<()>>,
    accept_task: tokio::task::JoinHandle<()>,
}

impl RunningServer {
    fn stop(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        self.accept_task.abort();
        remove_endpoint_metadata_if_matches(&self.endpoint_path, &self.metadata);
        tracing::info!(port = self.metadata.port, "stopped terminal IPC server");
    }
}

pub struct TerminalIpcServer {
    state: Mutex<Option<RunningServer>>,
}

impl TerminalIpcServer {
    /// Starts the local loopback IPC server for `workspace_path` on the given Tokio runtime.
    /// The socket is bound and its `0600` metadata file is written before this returns.
    pub fn start(
        handle: &tokio::runtime::Handle,
        workspace_path: &Path,
        registry: Arc<TerminalRegistry>,
        dialogs: ExtensionDialogs,
    ) -> Result<Self, String> {
        let std_listener = StdTcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|error| format!("binding loopback terminal IPC listener: {error}"))?;
        std_listener
            .set_nonblocking(true)
            .map_err(|error| format!("configuring terminal IPC listener: {error}"))?;
        let port = std_listener
            .local_addr()
            .map_err(|error| format!("reading terminal IPC port: {error}"))?
            .port();

        let _runtime_guard = handle.enter();
        let listener = TcpListener::from_std(std_listener)
            .map_err(|error| format!("adopting terminal IPC listener: {error}"))?;

        let metadata = TerminalEndpointMetadata {
            version: PROTOCOL_VERSION,
            port,
            token: generate_token(),
            pid: std::process::id(),
        };
        let endpoint_path = endpoint_path_for_workspace(workspace_path);
        write_endpoint_metadata(&endpoint_path, &metadata).map_err(|error| error.to_string())?;

        let expected_token = Arc::new(metadata.token.clone());
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        let accept_task = handle.spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, _peer)) => {
                                let registry = Arc::clone(&registry);
                                let token = Arc::clone(&expected_token);
                                let dialogs = dialogs.clone();
                                tokio::spawn(async move {
                                    handle_connection(stream, registry, token, dialogs).await;
                                });
                            }
                            Err(error) => {
                                tracing::debug!(%error, "terminal IPC accept failed");
                            }
                        }
                    }
                }
            }
        });

        tracing::info!(port, "started terminal IPC server");
        Ok(Self {
            state: Mutex::new(Some(RunningServer {
                endpoint_path,
                metadata,
                shutdown_tx: Some(shutdown_tx),
                accept_task,
            })),
        })
    }

    pub fn shutdown(&self) {
        let running = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(server) = running {
            server.stop();
        }
    }
}

impl Drop for TerminalIpcServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn ipc_error(code: &str, message: impl Into<String>) -> TerminalIpcResponse {
    TerminalIpcResponse::Error {
        code: code.to_owned(),
        message: message.into(),
    }
}

async fn handle_connection(
    stream: TcpStream,
    registry: Arc<TerminalRegistry>,
    expected_token: Arc<String>,
    dialogs: ExtensionDialogs,
) {
    let (reader, mut writer) = stream.into_split();
    let mut line = String::new();
    let mut buf = BufReader::new(reader.take((MAX_REQUEST_BYTES + 1) as u64));
    let Ok(Ok(size)) = tokio::time::timeout(CONNECTION_TIMEOUT, buf.read_line(&mut line)).await
    else {
        return;
    };
    if size == 0 {
        return;
    }
    let request = line.trim_end();
    let encoded = if size > MAX_REQUEST_BYTES {
        serde_json::to_vec(&ipc_error(
            "invalid_request",
            "Terminal IPC request exceeded size limit.",
        ))
    } else if let Ok(dialog) = serde_json::from_str::<ExtensionIpcRequest>(request) {
        if !tokens_equal(&dialog.token, &expected_token) {
            return;
        }
        let result = dialogs
            .request(
                dialog,
                registry.open_workspace_fn(),
                buf.into_inner().into_inner(),
            )
            .await;
        serde_json::to_vec(&result)
    } else if let Ok(request) = serde_json::from_str::<TerminalIpcRequest>(request) {
        let Ok(response) = tokio::time::timeout(
            CONNECTION_TIMEOUT,
            process_request(request, &registry, &expected_token),
        )
        .await
        else {
            return;
        };
        serde_json::to_vec(&response)
    } else {
        serde_json::to_vec(&ipc_error(
            "invalid_request",
            "Malformed terminal IPC request.",
        ))
    };
    if let Ok(mut encoded) = encoded {
        encoded.push(b'\n');
        let _ = tokio::time::timeout(CONNECTION_TIMEOUT, writer.write_all(&encoded)).await;
    }
}

async fn process_request(
    request: TerminalIpcRequest,
    registry: &Arc<TerminalRegistry>,
    expected_token: &str,
) -> TerminalIpcResponse {
    if !tokens_equal(&request.token, expected_token) {
        tracing::debug!("rejected terminal IPC request with invalid token");
        return ipc_error("unauthorized", "Unauthorized terminal IPC request.");
    }

    let chat_id = request.chat_id.trim();
    if chat_id.is_empty() {
        return ipc_error(
            "missing_chat_id",
            format!(
                "A ticketd Chat identity ({}) is required to read terminals.",
                ticketd_core::CHAT_ID_VARIABLE
            ),
        );
    }

    let open_workspace = registry.open_workspace_fn();
    let chat_id_owned = chat_id.to_owned();
    let owners_result = tokio::task::spawn_blocking(move || {
        resolve_allowed_owners(&open_workspace, &chat_id_owned)
    })
    .await;

    let allowed_owners = match owners_result {
        Ok(Ok(owners)) => owners,
        Ok(Err((code, message))) => {
            tracing::debug!(chat_id = %chat_id, error_kind = %code, "denied terminal IPC request");
            return TerminalIpcResponse::Error { code, message };
        }
        Err(_) => {
            return ipc_error(
                "internal_error",
                "Could not resolve Chat links for terminal access.",
            );
        }
    };

    match request.action {
        TerminalIpcAction::List => {
            let terminals: Vec<TerminalSummary> = registry
                .list_for_owners(&allowed_owners)
                .into_iter()
                .map(to_summary)
                .collect();
            tracing::debug!(
                chat_id = %chat_id,
                action = "list",
                count = terminals.len(),
                "served terminal IPC list"
            );
            TerminalIpcResponse::List { terminals }
        }
        TerminalIpcAction::Read {
            terminal_id,
            offset,
            limit,
        } => {
            let trimmed_id = terminal_id.trim();
            match registry.read_agent_output_paged_for_owners(
                trimmed_id,
                &allowed_owners,
                offset,
                limit,
            ) {
                Ok(page) => {
                    tracing::debug!(
                        chat_id = %chat_id,
                        action = "read",
                        terminal_id = %page.terminal_id,
                        offset = page.offset,
                        line_count = page.lines.len(),
                        has_more = page.has_more,
                        "served terminal IPC read"
                    );
                    TerminalIpcResponse::Read { page }
                }
                Err(failure) => {
                    tracing::debug!(
                        chat_id = %chat_id,
                        action = "read",
                        terminal_id = %trimmed_id,
                        error_kind = %failure.code,
                        "denied terminal IPC read"
                    );
                    TerminalIpcResponse::Error {
                        code: failure.code.to_owned(),
                        message: failure.message,
                    }
                }
            }
        }
    }
}

fn to_summary(info: TerminalInfo) -> TerminalSummary {
    TerminalSummary {
        id: info.id,
        title: info.title,
        shell_name: info.shell_name,
        folder: info.folder,
        status: to_ipc_status(info.status),
        owner: to_ipc_owner(&info.owner),
    }
}

/// Re-reads the Workspace on every request so link/unlink/trash changes take effect immediately.
/// Allowed owners are strictly:
///   `{ Chat(chat_id) } U { directly linked non-trashed Tickets } U { directly linked Plans }`.
fn resolve_allowed_owners(
    open_workspace: &OpenWorkspaceFn,
    chat_id: &str,
) -> Result<Vec<MainObjectOwner>, (String, String)> {
    let workspace = open_workspace()
        .map_err(|error| ("workspace_unavailable".to_owned(), error.to_string()))?;
    let chat = match workspace.chat(chat_id) {
        Ok(chat) => chat,
        Err(ticketd_core::Error::NotFound(_)) => {
            return Err((
                "not_found".to_owned(),
                "That Chat could not be found.".to_owned(),
            ));
        }
        Err(error) => return Err(("workspace_error".to_owned(), error.to_string())),
    };
    if chat.trashed {
        return Err((
            "not_found".to_owned(),
            "That Chat could not be found.".to_owned(),
        ));
    }
    let linked = workspace
        .chat_linked_records(&chat.id)
        .map_err(|error| ("workspace_error".to_owned(), error.to_string()))?;

    let mut owners = vec![MainObjectOwner::Chat { id: chat.id }];
    for record in linked {
        if record.trashed {
            continue;
        }
        match record.kind {
            ChatLinkKind::Ticket => {
                owners.push(MainObjectOwner::Ticket { id: record.id });
                if let Some(reference) = record.reference {
                    owners.push(MainObjectOwner::Ticket { id: reference });
                }
            }
            ChatLinkKind::Plan => {
                owners.push(MainObjectOwner::Plan { id: record.id });
            }
            ChatLinkKind::Project | ChatLinkKind::Document => {}
        }
    }
    Ok(owners)
}
