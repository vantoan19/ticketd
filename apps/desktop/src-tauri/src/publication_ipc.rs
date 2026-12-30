//! Commands to publish with the identity admitted by the app channel.

use std::sync::Arc;

use ticketd_chat_host::{ApprovalDecision, CallerAdmission, HostError};
use ticketd_connectors::reads::ReadBroker;
use ticketd_core::{
    Error,
    app_channel::{AppCommand, AppReply},
    source::{PublicationApprovalFailure, PublicationCommand, PublicationError},
};

use crate::{
    app_channel::AppPart, chats::Chats, source_commands::SourceRegistry,
    terminal::registry::OpenWorkspaceFn,
};

pub(crate) fn part(
    store: OpenWorkspaceFn,
    broker: Arc<ReadBroker>,
    registry: SourceRegistry,
    chats: Arc<Chats>,
) -> AppPart {
    AppPart::new(PublicationCommand::PART, move |admission, command| {
        let broker = broker.clone();
        let (store, registry, chats) = (store.clone(), registry.clone(), chats.clone());
        let outstanding = crate::connector_ipc::track_unattended_call(&chats, &admission);
        async move {
            let outstanding = match outstanding {
                Ok(outstanding) => outstanding,
                Err(error) => return AppReply::error(error.code(), error.to_string()),
            };
            // A disconnected CLI must not strand a waiting change or its receipt.
            tokio::spawn(async move {
                let _outstanding = outstanding;
                answer(store, broker, registry, chats, admission, command).await
            })
            .await
            .unwrap_or_else(|_| {
                AppReply::error(
                    "publication_interrupted",
                    "Check the publication in ticketd.",
                )
            })
        }
    })
}

async fn answer(
    store: OpenWorkspaceFn,
    broker: Arc<ReadBroker>,
    registry: SourceRegistry,
    chats: Arc<Chats>,
    admission: CallerAdmission,
    command: AppCommand,
) -> AppReply {
    let step_hint = command.step.as_deref().map(str::to_owned);
    let Some(command) = PublicationCommand::from_command(&command) else {
        return AppReply::error("invalid_request", "Malformed publication command.");
    };
    let reference = command.reference.clone();
    let caller = admission.caller();
    let preparation = tokio::task::spawn_blocking({
        let store = store.clone();
        let broker = broker.clone();
        move || {
            crate::ensure_bundled_sources_installed();
            let engine = registry.engine()?;
            let mut workspace = store()?;
            let mut start = workspace.prepare_command_publication(
                &engine,
                &registry,
                command,
                caller.clone(),
            )?;
            if let Some(approval) = &mut start.approval {
                // A display lookup cannot strand the prepared publication.
                approval.asker = workspace
                    .connector_asker(&caller, step_hint.as_deref())
                    .unwrap_or_else(|_| "An agent in this Chat".into());
            }
            let retirement = start
                .approval
                .as_ref()
                .and(start.publication.plugin_approval())
                .map(|plugin| broker.watch_plugin_approval(&registry.plugins(), plugin));
            Ok::<_, Error>((engine, start, retirement))
        }
    })
    .await;
    let (engine, start, retirement) = match preparation {
        Ok(Ok(prepared)) => prepared,
        Ok(Err(error)) => {
            refuse_automation(&chats, &admission, &error);
            return failed(&reference, error);
        }
        Err(_) => {
            return AppReply::error("workspace_unavailable", "Could not prepare publication.");
        }
    };
    if let Some(approval) = start.approval {
        let ask = async {
            match chats.started_host() {
                Some(host) => Some(
                    host.ask_connector_approval(admission.clone(), approval)
                        .await,
                ),
                None => None,
            }
        };
        if let Some(failure) = wait_for_approval(retirement, ask).await {
            if !matches!(
                tokio::task::spawn_blocking(move || {
                    broker.finish_publication_without_approval(start.publication, failure)
                })
                .await,
                Ok(Ok(()))
            ) {
                return AppReply::error(
                    "workspace_unavailable",
                    "Could not record why publication did not proceed.",
                );
            }
            return AppReply::error(failure.code(), failure.message());
        }
    }
    let asked = start.publication.approval_required();
    let dispatch = admission.clone();
    let result = tokio::task::spawn_blocking(move || {
        broker.publish_admitted_command(&engine, start.publication, move |write| {
            if asked {
                dispatch.with_original_stops(write).is_ok()
            } else {
                dispatch.with_admission(write).is_ok()
            }
        })
    })
    .await;
    match result {
        Ok(Ok(published)) => match serde_json::to_value(published) {
            Ok(output) => AppReply::Success { output },
            Err(_) => AppReply::error(
                "invalid_reply",
                "Could not report the publication result. Review the ticket in ticketd.",
            ),
        },
        Ok(Err(error)) => {
            refuse_automation(&chats, &admission, &error);
            failed(&reference, error)
        }
        Err(_) => AppReply::error(
            "publication_interrupted",
            format!(
                "Could not report the publication result. Run `ticketd source resolve {reference}` to check the attempt."
            ),
        ),
    }
}

async fn wait_for_approval(
    retirement: Option<
        Result<Option<tokio::sync::watch::Receiver<()>>, ticketd_core::plugins::FolderError>,
    >,
    ask: impl std::future::Future<Output = Option<Result<ApprovalDecision, HostError>>>,
) -> Option<PublicationApprovalFailure> {
    let answer = match retirement {
        None => ask.await,
        Some(Ok(Some(mut retirement))) => tokio::select! {
            biased;
            _ = retirement.changed() => return Some(PublicationApprovalFailure::DeclinedOrExpired),
            answer = ask => answer,
        },
        Some(Ok(None)) => return Some(PublicationApprovalFailure::DeclinedOrExpired),
        Some(Err(error)) => {
            if let ticketd_core::plugins::FolderError::Storage(cause) = error {
                tracing::warn!(kind = ?cause.kind(), "could not verify plugin publication approval");
            }
            return Some(PublicationApprovalFailure::PluginApprovalUnavailable);
        }
    };
    approval_failure(answer)
}

fn approval_failure(
    answer: Option<Result<ApprovalDecision, HostError>>,
) -> Option<PublicationApprovalFailure> {
    use ticketd_chat_host::PromptOutcome;
    Some(match PromptOutcome::from_host(answer) {
        PromptOutcome::Allowed => return None,
        PromptOutcome::Declined | PromptOutcome::Expired => {
            PublicationApprovalFailure::DeclinedOrExpired
        }
        PromptOutcome::Full => PublicationApprovalFailure::QuestionQueueFull,
        PromptOutcome::NotSaved => PublicationApprovalFailure::PromptNotSaved,
        PromptOutcome::Closing => PublicationApprovalFailure::Closing,
        PromptOutcome::Unavailable => PublicationApprovalFailure::HostUnavailable,
    })
}

fn refuse_automation(chats: &Chats, admission: &CallerAdmission, error: &Error) {
    if admission.identity().run_id.is_some()
        && matches!(
            error,
            Error::ConnectorSignIn(_)
                | Error::Source(ticketd_core::source::SourceError::NotSent(_))
                | Error::Publication(PublicationError::Failed {
                    source: ticketd_core::source::SourceError::NotSent(_)
                        | ticketd_core::source::SourceError::PublicationNotSent(_),
                    ..
                })
        )
        && let Some(host) = chats.started_host()
    {
        host.refuse_unattended_connector(
            admission,
            format!("Publish ticket · create issue. {error}"),
        );
    }
}

fn failed(reference: &str, error: Error) -> AppReply {
    let message = if matches!(
        error,
        Error::Publication(PublicationError::Unresolved { .. })
    ) {
        format!("{error}. Run `ticketd source resolve {reference}` to review the open attempt.")
    } else {
        error.to_string()
    };
    AppReply::error(error.diagnostic_name(), message)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // Assertions fail the test when the result is missing.
    use super::*;

    #[tokio::test]
    async fn removing_a_plugin_with_no_registered_tools_expires_its_publication_question() {
        use std::{fs, time::Duration};
        use ticketd_core::{Workspace, source::ExtensionRegistry};

        let fixture = tempfile::tempdir().unwrap();
        let folder = fixture.path().join("source");
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("plugin.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/plugin.schema.json","name":"publication-fixture"}"#,
        )
        .unwrap();
        fs::write(
            folder.join("mcp.json"),
            r#"{"$schema":"https://agent-plugins.org/schemas/1.1.0/mcp.schema.json","mcpServers":{"fixture":{"type":"streamable-http","url":"https://fixture.example/mcp"}}}"#,
        )
        .unwrap();
        let registry = ExtensionRegistry::new(fixture.path().join("extensions")).plugins();
        let workspace = Workspace::open(fixture.path().join("workspace.sqlite3")).unwrap();
        let plugin = registry
            .add(registry.prepare(&folder).unwrap(), &workspace)
            .unwrap();
        let broker = ReadBroker::new(
            Arc::new(|| unreachable!("no connector registered")),
            Default::default(),
        );
        let mut paused = broker
            .watch_plugin_approval(&registry, &plugin)
            .unwrap()
            .unwrap();
        broker.pause_plugin_approval(&plugin.folder.name, &plugin.approval_id());
        assert!(paused.has_changed().unwrap());
        paused.borrow_and_update();

        // The same approval can accept new questions after a development
        // pause. The new subscriber must not inherit the old notification.
        let retirement = broker.watch_plugin_approval(&registry, &plugin);
        let (shown, waiting) = tokio::sync::oneshot::channel::<()>();
        let (answer, unanswered) = tokio::sync::oneshot::channel();
        let question = tokio::spawn(wait_for_approval(Some(retirement), async {
            let _ = shown.send(());
            unanswered.await.ok()
        }));
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .unwrap()
            .unwrap();

        let reviewed = workspace
            .preview_plugin_removal(&registry, &plugin.folder.name)
            .unwrap();
        workspace.remove_plugin(&registry, &reviewed).unwrap();
        broker.unregister_plugin_connectors(&reviewed.name, &reviewed.approval);
        let outcome = tokio::time::timeout(Duration::from_secs(5), question)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(outcome.unwrap().code(), "publication_declined");
        assert!(answer.is_closed());
        assert!(
            broker
                .watch_plugin_approval(&registry, &plugin)
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn unreadable_plugin_approval_never_opens_a_question_or_exposes_local_paths() {
        let failure = wait_for_approval(
            Some(Err(std::io::Error::other("private fixture path").into())),
            async { panic!("no approval question without a verified plugin") },
        )
        .await
        .unwrap();
        assert_eq!(failure.code(), "plugin_approval_unavailable");
        assert_eq!(
            failure.message(),
            "Could not read the saved plugin approval."
        );
    }

    #[test]
    fn unavailable_approvals_keep_their_reason_without_exposing_storage_details() {
        for (answer, expected_code, expected_message) in [
            (
                Some(Err(HostError::ApprovalPromptNotSaved(Box::new(
                    HostError::StorageFailed("private fixture detail".into()),
                )))),
                "publication_approval_not_saved",
                "Could not save the approval prompt in the Workspace.",
            ),
            (
                None,
                "publication_approval_unavailable",
                "The Chat could not request publication approval.",
            ),
            (
                Some(Err(HostError::QuestionQueueFull)),
                "question_queue_full",
                "This Chat already has eight open questions.",
            ),
            (
                Some(Ok(ApprovalDecision::Deny)),
                "publication_declined",
                "Publication was declined or its approval expired.",
            ),
        ] {
            let failure = approval_failure(answer).unwrap();
            assert_eq!(failure.code(), expected_code);
            assert_eq!(failure.message(), expected_message);
        }
    }
}
