//! Host the Connector broker on the same authenticated app channel as terminal reads.

use std::sync::Arc;

use ticketd_connectors::{
    Atlassian, Notion,
    reads::{ChangeApproval, ReadAdmission, ReadBroker, ReadCaller, linear::LinearTools},
};

use crate::{
    app_channel::{AppPart, PartReply},
    terminal::registry::OpenWorkspaceFn,
};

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

pub(crate) fn part(broker: Arc<ReadBroker>, chats: Arc<crate::chats::Chats>) -> AppPart {
    AppPart::new(
        ticketd_core::connector_calls::PART,
        move |admission, command| {
            let identity = admission.identity();
            let caller = ReadCaller {
                chat_id: identity.chat_id.clone(),
                participant_id: identity.participant_id.clone(),
                run_id: identity.run_id.clone(),
                agent_id: identity.agent_id.clone(),
                advice_lead_chat_id: admission.advice_lead_chat_id().map(str::to_owned),
            };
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
            async move {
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
                                        use ticketd_chat_host::ApprovalDecision;
                                        match host?
                                            .ask_connector_approval(asking, approval)
                                            .await
                                            .ok()?
                                        {
                                            ApprovalDecision::Allow => Some(true),
                                            ApprovalDecision::Deny => Some(false),
                                            ApprovalDecision::AllowForSession => None,
                                        }
                                    })
                                }),
                                while_current: Arc::new(move |effect| {
                                    stopped.with_original_stops(effect).is_ok()
                                }),
                            }),
                            while_current: Arc::new(move |effect| {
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
