//! Host the Connector broker on the same authenticated app channel as terminal reads.

use std::sync::Arc;

use ticketd_connectors::reads::{ReadAdmission, ReadBroker, ReadCaller};

use crate::{app_channel::AppPart, terminal::registry::OpenWorkspaceFn};

pub(crate) fn broker(open_workspace: OpenWorkspaceFn) -> Arc<ReadBroker> {
    let servers = Default::default();
    #[cfg(debug_assertions)]
    let servers = {
        use ticketd_connectors::reads::{ReadServer, development::Development};
        use ticketd_core::connector_calls::DEVELOPMENT_CONNECTOR;

        let mut servers: std::collections::HashMap<_, Arc<dyn ReadServer>> = servers;
        servers.insert(DEVELOPMENT_CONNECTOR, Arc::new(Development));
        servers
    };
    Arc::new(ReadBroker::new(open_workspace, servers))
}

pub(crate) fn part(broker: Arc<ReadBroker>) -> AppPart {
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
            broker.clone().answers(
                ReadAdmission {
                    caller,
                    while_current: Arc::new(move |effect| admission.with_admission(effect).is_ok()),
                },
                command,
            )
        },
    )
}
