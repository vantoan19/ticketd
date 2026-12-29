//! Host the Connector broker on the same authenticated app channel as terminal reads.

use std::sync::Arc;

use ticketd_connectors::reads::{ChangeApproval, ReadAdmission, ReadBroker, ReadCaller};

use crate::{
    app_channel::{AppPart, PartReply},
    terminal::registry::OpenWorkspaceFn,
};

pub(crate) fn broker(open_workspace: OpenWorkspaceFn, changes_recovered: bool) -> Arc<ReadBroker> {
    #[cfg(debug_assertions)]
    let broker = {
        use ticketd_connectors::reads::{ReadServer, development::Development};
        use ticketd_core::connector_calls::DEVELOPMENT_CONNECTOR;
        let service = Arc::new(Development::default());
        let servers = [(
            DEVELOPMENT_CONNECTOR,
            service.clone() as Arc<dyn ReadServer>,
        )]
        .into();
        let broker = ReadBroker::new(open_workspace, servers);
        if changes_recovered {
            broker.with_development_changes(service)
        } else {
            broker
        }
    };
    #[cfg(not(debug_assertions))]
    let broker = {
        let _ = changes_recovered;
        ReadBroker::new(open_workspace, Default::default())
    };
    Arc::new(broker)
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
            let broker = broker.clone();
            async move {
                let (reply, receipt) = broker
                    .clone()
                    .answers_with_receipt(
                        ReadAdmission {
                            caller,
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
