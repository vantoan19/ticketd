//! Terminal reads dispatched through the authenticated app channel.

use std::sync::Arc;

use ticketd_core::ChatLinkKind;
use ticketd_core::app_channel::{AppCommand, AppReply};
use ticketd_core::terminal_ipc::{TerminalIpcAction, TerminalSummary};

use super::registry::{
    MainObjectOwner, OpenWorkspaceFn, TerminalInfo, TerminalRegistry, to_ipc_owner, to_ipc_status,
};
use crate::app_channel::AppPart;

pub(crate) fn part(registry: Arc<TerminalRegistry>) -> AppPart {
    AppPart::new("terminal", move |caller, command| {
        process_request(registry.clone(), caller, command)
    })
}

async fn process_request(
    registry: Arc<TerminalRegistry>,
    caller: ticketd_chat_host::CallerAdmission,
    command: AppCommand,
) -> AppReply {
    let Some(action) = TerminalIpcAction::from_words(&command.words) else {
        return AppReply::error(
            "invalid_request",
            "Expected terminal list or a paged terminal read.",
        );
    };
    let chat_id = &caller.identity().chat_id;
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
            return AppReply::error(code, message);
        }
        Err(_) => {
            return AppReply::error(
                "internal_error",
                "Could not resolve Chat links for terminal access.",
            );
        }
    };

    answer_while_admitted(&caller, || match action {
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
            reply(terminals)
        }
        TerminalIpcAction::Read {
            terminal_id,
            offset,
            limit,
        } => {
            let trimmed_id = terminal_id.trim().to_owned();
            let registry = Arc::clone(registry);
            let read_result = tokio::task::spawn_blocking(move || {
                registry.read_agent_output_paged_for_owners(
                    &trimmed_id,
                    &allowed_owners,
                    offset,
                    limit,
                )
            })
            .await;
            match read_result {
                Ok(Ok(page)) => {
                    tracing::debug!(
                        chat_id = %chat_id,
                        action = "read",
                        terminal_id = %page.terminal_id,
                        offset = page.offset,
                        line_count = page.lines.len(),
                        has_more = page.has_more,
                        "served terminal IPC read"
                    );
                    reply(page)
                }
                Ok(Err(failure)) => {
                    tracing::debug!(
                        chat_id = %chat_id,
                        action = "read",
                        terminal_id = %terminal_id.trim(),
                        error_kind = %failure.code,
                        "denied terminal IPC read"
                    );
                    AppReply::error(failure.code, failure.message)
                }
                Err(_) => ipc_error("internal_error", "Could not read terminal output."),
            }
        }
    })
}

fn answer_while_admitted(
    caller: &ticketd_chat_host::CallerAdmission,
    lookup: impl FnOnce() -> AppReply,
) -> AppReply {
    if let Err(error) = caller.check() {
        return AppReply::error(error.code(), error.to_string());
    }
    let response = lookup();
    // Registry and session locks may have blocked while the person pressed Stop.
    // Return the output only if the admission for this request still holds.
    match caller.check() {
        Ok(()) => response,
        Err(error) => AppReply::error(error.code(), error.to_string()),
    }
}

fn reply(output: impl serde::Serialize) -> AppReply {
    match serde_json::to_value(output) {
        Ok(output) => AppReply::Success { output },
        Err(_) => AppReply::error("internal_error", "Could not encode terminal output."),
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::time::Duration;
    use ticketd_chat_host::{ChatHost, SendMode};
    use ticketd_core::{NewChat, Workspace, WorkspaceSession, app_channel::CallerClaims};
    use ticketd_test_support::chat::FakeAdapter;
    use tokio::sync::oneshot;
    use tokio::time::timeout;

    #[tokio::test]
    async fn a_terminal_reply_cannot_leave_after_stop_during_its_registry_read() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("workspace.sqlite3");
        let chat = Workspace::open(&path)
            .unwrap()
            .create_chat(
                None,
                NewChat {
                    title: None,
                    harness: "codex".into(),
                    execution_folder: root.path().to_string_lossy().into_owned(),
                    folder_managed: false,
                    links: Vec::new(),
                },
            )
            .unwrap();
        let workspace = WorkspaceSession::for_file(&path).unwrap();
        let fake = FakeAdapter::codex();
        let host = ChatHost::new(
            Arc::new(move || workspace.workspace()),
            vec![Arc::new(fake.clone())],
        )
        .unwrap();
        host.send(&chat.id, None, "Read terminal output", SendMode::Auto)
            .await
            .unwrap();
        let limit = Duration::from_secs(5);
        timeout(limit, fake.wait_for_submissions(1)).await.unwrap();
        let admission = host
            .admit_caller(fake.opens()[0].secret, &CallerClaims::default())
            .unwrap();

        let (started, lookup_started) = oneshot::channel();
        let (release, resume_lookup) = oneshot::channel();
        let reply = tokio::task::spawn_blocking(move || {
            answer_while_admitted(&admission, || {
                started.send(()).unwrap();
                resume_lookup.blocking_recv().unwrap();
                AppReply::Success {
                    output: serde_json::json!("read output belongs only to the initial caller"),
                }
            })
        });
        timeout(limit, lookup_started).await.unwrap().unwrap();
        timeout(limit, host.stop(&chat.id)).await.unwrap().unwrap();
        release.send(()).unwrap();

        assert!(matches!(
            timeout(limit, reply).await.unwrap().unwrap(),
            AppReply::Error { code, .. } if code == "inactive_session"
        ));
    }
}
