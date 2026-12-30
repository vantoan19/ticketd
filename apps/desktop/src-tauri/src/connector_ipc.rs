//! Host the Connector broker on the same authenticated app channel as terminal reads.

use std::sync::Arc;

use ticketd_connectors::{
    Atlassian, Notion,
    reads::{ChangeApproval, ReadAdmission, ReadBroker, ReadError, linear::LinearTools},
};

use crate::{
    app_channel::{AppPart, PartReply},
    terminal::registry::OpenWorkspaceFn,
};

/// Close admission, then settle already dispatched changes while local programs
/// can still answer. Shut down the shared program registry even if settling fails.
pub(crate) fn shutdown(
    channel: Option<&crate::app_channel::AppChannelServer>,
    broker: Option<&ReadBroker>,
    sources: Option<&ticketd_core::source::ExtensionRegistry>,
) -> Result<(), ticketd_core::Error> {
    if let Some(channel) = channel {
        channel.shutdown();
    }
    let settled = broker.map_or(Ok(()), ReadBroker::shutdown);
    if let Some(sources) = sources {
        sources.shutdown();
    }
    settled
}

#[cfg(all(test, unix))]
#[path = "connector_shutdown_tests.rs"]
mod shutdown_tests;

pub(crate) fn broker(open_workspace: OpenWorkspaceFn, changes_recovered: bool) -> Arc<ReadBroker> {
    let servers = std::collections::HashMap::new();
    #[cfg(debug_assertions)]
    let broker = {
        use ticketd_connectors::reads::development::Development;
        use ticketd_core::connector_calls::DEVELOPMENT_CONNECTOR;
        let service = Arc::new(Development::default());
        let mut servers: std::collections::HashMap<
            _,
            Arc<dyn ticketd_connectors::reads::ReadServer>,
        > = servers;
        servers.insert(DEVELOPMENT_CONNECTOR, service.clone());
        let broker = ReadBroker::new(open_workspace, servers);
        if changes_recovered {
            broker.with_development_changes(service)
        } else {
            broker
        }
    };
    #[cfg(not(debug_assertions))]
    let broker = { ReadBroker::new(open_workspace, servers) };
    Arc::new(
        broker
            .with_remote_connector(Arc::new(Notion), changes_recovered)
            .with_remote_connector(Arc::new(Atlassian), changes_recovered)
            .with_remote_connector(Arc::new(LinearTools::default()), changes_recovered),
    )
}

#[test]
fn failed_prompt_storage_does_not_send_the_caller_to_an_empty_chat() -> Result<(), &'static str> {
    use ticketd_chat_host::HostError;
    for failure in [
        HostError::ApprovalPromptNotSaved(Box::new(HostError::StorageFailed(
            "private storage detail".into(),
        ))),
        HostError::StorageFailed("private storage detail".into()),
    ] {
        let Err(error) = connector_approval(Some(Err(failure))) else {
            return Err("the caller needs the storage failure");
        };
        assert_eq!(error.code, "approval_not_saved");
        assert_eq!(
            error.why,
            "Could not save the approval prompt in the Workspace."
        );
        assert_eq!(error.next, "Check the Workspace before asking again.");
    }
    Ok(())
}

fn connector_approval(
    answer: Option<Result<ticketd_chat_host::ApprovalDecision, ticketd_chat_host::HostError>>,
) -> Result<Option<bool>, ReadError> {
    use ticketd_chat_host::PromptOutcome;
    match PromptOutcome::from_host(answer) {
        PromptOutcome::Allowed => Ok(Some(true)),
        PromptOutcome::Declined => Ok(Some(false)),
        PromptOutcome::Expired | PromptOutcome::Closing => Ok(None),
        PromptOutcome::Full => Err(ReadError {
            code: "question_queue_full",
            why: "This Chat already has eight open questions.".into(),
            next: "Wait for an open question to be answered before asking again.",
        }),
        PromptOutcome::NotSaved => Err(ReadError::APPROVAL_NOT_SAVED),
        PromptOutcome::Unavailable => Err(ReadError::APPROVAL_UNAVAILABLE),
    }
}

pub(crate) fn track_unattended_call(
    chats: &crate::chats::Chats,
    admission: &ticketd_chat_host::CallerAdmission,
) -> Result<Option<ticketd_chat_host::UnattendedConnector>, ticketd_chat_host::CallerError> {
    if admission.identity().run_id.is_none() {
        return Ok(None);
    }
    chats
        .started_host()
        .ok_or(ticketd_chat_host::CallerError::Inactive)?
        .track_unattended_connector(admission)
}

pub(crate) fn part(broker: Arc<ReadBroker>, chats: Arc<crate::chats::Chats>) -> AppPart {
    AppPart::new(
        ticketd_core::connector_calls::PART,
        move |admission, command| {
            let caller = admission.caller();
            let chats = chats.clone();
            let asking = admission.clone();
            let stopped = admission.clone();
            let refused = admission.clone();
            let unattended_refusal = caller.run_id.is_some().then(|| {
                let chats = chats.clone();
                Arc::new(move |why| {
                    if let Some(host) = chats.started_host() {
                        host.refuse_unattended_connector(&refused, why);
                    }
                }) as Arc<dyn Fn(String) + Send + Sync>
            });
            let broker = broker.clone();
            let outstanding = track_unattended_call(&chats, &admission);
            async move {
                let outstanding = match outstanding {
                    Ok(outstanding) => outstanding,
                    Err(error) => {
                        return ticketd_core::app_channel::AppReply::error(
                            error.code(),
                            error.to_string(),
                        )
                        .into();
                    }
                };
                let (reply, receipt) = broker
                    .clone()
                    .answers_with_receipt(
                        ReadAdmission {
                            caller,
                            unattended_refusal,
                            change_approval: Some(ChangeApproval {
                                ask: Arc::new(move |approval| {
                                    let asking = asking.clone();
                                    let host = chats.started_host();
                                    Box::pin(async move {
                                        let answer = match host {
                                            Some(host) => Some(
                                                host.ask_connector_approval(asking, approval).await,
                                            ),
                                            None => None,
                                        };
                                        connector_approval(answer)
                                    })
                                }),
                                while_current: Arc::new(move |effect| {
                                    stopped.with_original_stops(effect).is_ok()
                                }),
                            }),
                            while_current: Arc::new(move |effect| {
                                // The worker keeps this admission when its CLI returns Waiting.
                                let _outstanding = &outstanding;
                                admission.with_admission(effect).is_ok()
                            }),
                        },
                        command,
                    )
                    .await;
                let printed = receipt.map(|receipt| {
                    let callback: Box<dyn FnOnce() + Send> = Box::new(move || {
                        tauri::async_runtime::spawn_blocking(move || {
                            if let Err(error) = broker.acknowledge_result(receipt) {
                                tracing::warn!(
                                    error_kind = error.kind().code(),
                                    "could not mark connector outcome as received"
                                );
                            }
                        });
                    });
                    callback
                });
                PartReply { reply, printed }
            }
        },
    )
}

pub(crate) fn plugin_check_part(
    broker: Arc<ReadBroker>,
    registry: ticketd_core::plugins::PluginRegistry,
) -> AppPart {
    use ticketd_core::plugins::CHECK_PART;

    let agent_broker = broker.clone();
    let agent_registry = registry.clone();
    AppPart::new(CHECK_PART, move |admission, command| {
        let caller = admission.caller();
        let admission = ReadAdmission {
            caller,
            while_current: Arc::new(move |effect| admission.with_admission(effect).is_ok()),
            change_approval: None,
            unattended_refusal: None,
        };
        check_plugin(
            agent_broker.clone(),
            agent_registry.clone(),
            command,
            Some(admission),
        )
    })
    .with_person(move |command| check_plugin(broker.clone(), registry.clone(), command, None))
}

async fn check_plugin(
    broker: Arc<ReadBroker>,
    registry: ticketd_core::plugins::PluginRegistry,
    command: ticketd_core::app_channel::AppCommand,
    admission: Option<ReadAdmission>,
) -> ticketd_core::app_channel::AppReply {
    use ticketd_core::{
        app_channel::AppReply,
        connector_setup::ConnectorId,
        plugins::{CheckReport, CheckTarget},
    };

    let Some(target) = CheckTarget::from_words(&command.words) else {
        return AppReply::error(
            "invalid_check_target",
            "Give an installed plugin name or its folder path.",
        );
    };
    let builtin = match &target {
        CheckTarget::Name(name) if matches!(name.as_str(), "linear" | "notion" | "atlassian") => {
            Some(name.clone())
        }
        _ => None,
    };
    let (plugin_name, approval, connectors) = if let Some(connector) = builtin {
        (connector.clone(), None, vec![connector])
    } else {
        let plugin =
            match crate::command_dispatch::blocking(move || registry.for_check(&target)).await {
                Ok(Ok(plugin)) => plugin,
                Ok(Err(error)) => return AppReply::error("plugin_unavailable", error.to_string()),
                Err(_) => {
                    return AppReply::error(
                        "plugin_unavailable",
                        "Open Settings → Plugins and check this approval.",
                    );
                }
            };
        let approval = Some(plugin.approval_id());
        let connectors = plugin
            .folder
            .servers
            .iter()
            .filter_map(|entry| {
                ConnectorId::from_plugin(&plugin.folder, &entry.name)
                    .map(|id| id.as_str().to_owned())
            })
            .collect::<Vec<_>>();
        (plugin.folder.name, approval, connectors)
    };
    let mut report = CheckReport {
        plugin: plugin_name,
        findings: Vec::new(),
    };
    let checks = async {
        let mut jobs = tokio::task::JoinSet::new();
        for id in connectors {
            let broker = broker.clone();
            let admission = admission.clone();
            let approval = approval.clone();
            jobs.spawn(async move {
                broker
                    .check_connection(&id, approval.as_deref(), admission.as_ref())
                    .await
            });
        }
        while let Some(result) = jobs.join_next().await {
            report.findings.extend(result.map_err(|_| ())?);
        }
        Ok::<_, ()>(())
    };
    if !matches!(
        tokio::time::timeout(std::time::Duration::from_secs(85), checks).await,
        Ok(Ok(()))
    ) {
        return AppReply::error(
            "check_unavailable",
            "Could not finish the plugin check. Check that the service is reachable and try again.",
        );
    }
    report
        .findings
        .sort_by(|a, b| a.connector.cmp(&b.connector));
    match serde_json::to_value(report) {
        Ok(output) => AppReply::Success { output },
        Err(_) => AppReply::error(
            "check_unavailable",
            "Could not prepare the plugin check results.",
        ),
    }
}
