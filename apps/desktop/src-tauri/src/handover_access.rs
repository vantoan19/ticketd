//! What the destination of a handover can still open on its own, read for the person
//! who is about to send. Each part is asked of the code that answers the Agent:
//! core for the folder and records, the terminal channel for terminals and the
//! connector broker for services. No output, content or account is read out.

use std::sync::Weak;

use serde::Serialize;
use ticketd_connectors::reads::{ChatService, ReadBroker};
use ticketd_core::{
    ChatLinkKind, ChatLinkedRecord, HandoverAccess, HandoverAccessSnapshot, HandoverDesktopAccess,
    HandoverFolder, HandoverServiceState, connector_calls::ToolKindChoices,
    connector_setup::PluginConnectorStatus,
};
pub(crate) use ticketd_core::{HandoverServiceView, HandoverTerminal};

use crate::terminal::TerminalRegistry;
use crate::terminal::registry::{TerminalStatus, to_ipc_owner};
use ticketd_core::terminal_ipc::TerminalOwner;

#[cfg(test)]
#[path = "handover_access_tests.rs"]
mod tests;

/// The parts in the order they are shown. A part that is empty of a value could not be
/// checked: it never means there is nothing.
#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct HandoverAccessView {
    pub folder: Option<HandoverFolder>,
    pub records: Option<Vec<HandoverAccessRecord>>,
    pub terminals: Option<Vec<HandoverTerminal>>,
    pub services: Option<Vec<HandoverServiceView>>,
    pub unknown: Vec<HandoverUnknown>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct HandoverAccessRecord {
    pub kind: ChatLinkKind,
    pub id: String,
    // Only tickets have one.
    pub reference: Option<String>,
    pub title: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct HandoverUnknown {
    pub kind: HandoverUnknownKind,
    pub sentence: &'static str,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HandoverUnknownKind {
    HarnessTools,
    Computer,
}

/// No Harness reports the tools set up inside it, so this is said of every one.
const UNKNOWN: [(HandoverUnknownKind, &str); 2] = [
    (
        HandoverUnknownKind::HarnessTools,
        "ticketd can’t see the tools set up inside the Harness itself, such as its own \
         MCP servers and plugins.",
    ),
    (
        HandoverUnknownKind::Computer,
        "ticketd doesn’t check which other programs and files on this computer the next \
         Agent can use.",
    ),
];

/// Observe visible terminal metadata without opening a Workspace. The same records
/// used for the handoff will determine its scope.
pub(crate) fn terminal_observations(
    registry: &TerminalRegistry,
) -> Vec<(TerminalOwner, HandoverTerminal)> {
    registry
        .list(None)
        .into_iter()
        .filter(|terminal| !terminal.hidden_from_agents)
        .map(|terminal| {
            (
                to_ipc_owner(&terminal.owner),
                HandoverTerminal {
                    running: matches!(terminal.status, TerminalStatus::Running),
                    id: terminal.id,
                    title: terminal.title,
                    shell_name: terminal.shell_name,
                },
            )
        })
        .collect()
}

/// Observe live access for the Chat host without keeping the registry alive.
pub(crate) fn terminal_source(
    registry: Weak<TerminalRegistry>,
) -> impl Fn() -> HandoverDesktopAccess + Send + Sync {
    move || HandoverDesktopAccess {
        terminal_observations: registry
            .upgrade()
            .map(|registry| terminal_observations(&registry)),
        ..HandoverDesktopAccess::default()
    }
}

/// The connected services with their choices. Read this before core's read: a first
/// listing can save the choices core then reads.
pub(crate) fn services(broker: &ReadBroker) -> Option<Vec<HandoverServiceView>> {
    checked(broker.chat_services(), "services").map(service_views)
}

/// What core read of the folder and records, with what the desktop read besides.
pub(crate) fn view(
    access: Option<HandoverAccess>,
    terminals: Option<Vec<HandoverTerminal>>,
    services: Option<Vec<HandoverServiceView>>,
) -> HandoverAccessView {
    let (folder, records) = match access {
        Some(access) => (Some(access.folder), Some(access.records)),
        None => (None, None),
    };
    access_view(
        folder,
        records,
        HandoverDesktopAccess {
            terminals,
            services,
            ..HandoverDesktopAccess::default()
        },
    )
}

pub(crate) fn snapshot_view(snapshot: HandoverAccessSnapshot) -> HandoverAccessView {
    access_view(
        Some(snapshot.folder),
        Some(snapshot.records),
        snapshot.desktop,
    )
}

fn access_view(
    folder: Option<HandoverFolder>,
    records: Option<Vec<ChatLinkedRecord>>,
    desktop: HandoverDesktopAccess,
) -> HandoverAccessView {
    HandoverAccessView {
        folder,
        records: records.map(|records| {
            records
                .into_iter()
                .map(|record| HandoverAccessRecord {
                    kind: record.kind,
                    id: record.id,
                    reference: record.reference,
                    title: record.title,
                })
                .collect()
        }),
        terminals: desktop.terminals,
        services: desktop.services,
        unknown: UNKNOWN
            .map(|(kind, sentence)| HandoverUnknown { kind, sentence })
            .into(),
    }
}

/// A part that can't be read says so and the rest is still returned. Only the kind of
/// part is logged: the error can hold a path or a name.
pub(crate) fn checked<T, E>(read: Result<T, E>, part: &'static str) -> Option<T> {
    if read.is_err() {
        tracing::warn!(part, "could not check what a handoff leaves open");
    }
    read.ok()
}

fn service_views(services: Vec<ChatService>) -> Vec<HandoverServiceView> {
    let mut views: Vec<_> = services
        .into_iter()
        .map(|service| HandoverServiceView {
            state: match service.status {
                PluginConnectorStatus::Connected | PluginConnectorStatus::SessionOnly => {
                    HandoverServiceState::Ready
                }
                PluginConnectorStatus::SignInAgain | PluginConnectorStatus::Disconnected => {
                    HandoverServiceState::SignedOut
                }
                PluginConnectorStatus::KeychainLocked | PluginConnectorStatus::Unavailable => {
                    HandoverServiceState::Unavailable
                }
            },
            choices: ToolKindChoices::of(
                service
                    .tools
                    .iter()
                    .map(|tool| (tool.key.kind, tool.choice)),
            ),
            connector: service.connector,
            name: service.name,
        })
        .collect();
    views.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.connector.cmp(&b.connector))
    });
    views
}
