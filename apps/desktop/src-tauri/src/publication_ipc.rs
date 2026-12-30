//! Commands to publish with the identity admitted by the app channel.

use std::sync::Arc;

use ticketd_chat_host::{ApprovalDecision, CallerAdmission, HostError};
use ticketd_connectors::reads::ReadBroker;
use ticketd_core::{
    Error,
    app_channel::{AppCommand, AppReply},
    source::{PublicationApprovalFailure, PublicationCaller, PublicationCommand, PublicationError},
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
        async move {
            // A disconnected CLI must not strand a waiting change or its receipt.
            tokio::spawn(answer(store, broker, registry, chats, admission, command))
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
    let Some(command) = PublicationCommand::from_command(&command) else {
        return AppReply::error("invalid_request", "Malformed publication command.");
    };
    let reference = command.reference.clone();
    let identity = admission.identity();
    let caller = PublicationCaller {
        chat_id: identity.chat_id.clone(),
        participant_id: identity.participant_id.clone(),
        advice_lead_chat_id: admission.advice_lead_chat_id().map(str::to_owned),
        run_id: identity.run_id.clone(),
        agent_id: identity.agent_id.clone(),
    };
    let preparation = tokio::task::spawn_blocking({
        let store = store.clone();
        move || {
            let engine = registry.engine()?;
            let mut workspace = store()?;
            let start =
                workspace.prepare_command_publication(&engine, &registry, command, caller)?;
            Ok::<_, Error>((engine, start))
        }
    })
    .await;
    let (engine, start) = match preparation {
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
        let answer = match chats.started_host() {
            Some(host) => Some(
                host.ask_connector_approval(admission.clone(), approval)
                    .await,
            ),
            None => None,
        };
        if let Some(failure) = approval_failure(answer) {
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

fn approval_failure(
    answer: Option<Result<ApprovalDecision, HostError>>,
) -> Option<PublicationApprovalFailure> {
    use PublicationApprovalFailure::{
        Closing, DeclinedOrExpired, HostUnavailable, PromptNotSaved, QuestionQueueFull,
    };

    Some(match answer {
        Some(Ok(ApprovalDecision::Allow)) => return None,
        Some(Ok(ApprovalDecision::Deny) | Err(HostError::InteractionExpired)) => DeclinedOrExpired,
        Some(Err(HostError::QuestionQueueFull)) => QuestionQueueFull,
        Some(Err(HostError::ApprovalPromptNotSaved(_) | HostError::StorageFailed(_))) => {
            PromptNotSaved
        }
        Some(Err(HostError::Quitting)) => Closing,
        Some(Ok(ApprovalDecision::AllowForSession) | Err(_)) | None => HostUnavailable,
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
