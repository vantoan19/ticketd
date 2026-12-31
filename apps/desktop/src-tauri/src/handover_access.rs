//! What the destination of a handover can still open on its own, read for the person
//! who is about to continue. Each part is asked of the code that answers the Agent:
//! core for the folder and records, the terminal channel for terminals and the
//! connector broker for services. No output, content or account is read out.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use serde::Serialize;
use tauri::State;
use ticketd_connectors::reads::{ChatService, ReadBroker};
use ticketd_core::{
    ChatLinkKind, HandoverAccess, HandoverFolder, connector_calls::ToolKindChoices,
    connector_setup::PluginConnectorStatus,
};

use crate::BridgeFailure;
use crate::terminal::TerminalRegistry;
use crate::terminal::ipc::resolve_allowed_owners;
use crate::terminal::registry::{OpenWorkspaceFn, TerminalStatus};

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
    // Changes when a part above does.
    pub version: String,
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
pub(crate) struct HandoverTerminal {
    pub id: String,
    pub title: String,
    pub shell_name: String,
    pub running: bool,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Serialize)]
pub(crate) struct HandoverServiceView {
    pub connector: String,
    pub name: String,
    pub state: HandoverServiceState,
    pub choices: ToolKindChoices,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HandoverServiceState {
    Ready,
    // Calls to it fail until the person signs in again.
    SignedOut,
    // Calls to it fail for another reason, such as a locked keychain.
    Unavailable,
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

pub(crate) fn read_access(
    open_workspace: &OpenWorkspaceFn,
    terminals: &TerminalRegistry,
    broker: &ReadBroker,
    handover_id: &str,
) -> Result<HandoverAccessView, BridgeFailure> {
    let chat_id = open_workspace()?.chat_handover(handover_id)?.chat_id;
    // Before core's read: a first listing can save the choices core then reads.
    let services = checked(broker.chat_services(), "services").map(service_views);
    let access: Option<HandoverAccess> =
        match open_workspace().and_then(|workspace| workspace.chat_handover_access(handover_id)) {
            // The handoff itself is refused, which is not a part that failed.
            Err(error @ ticketd_core::Error::Chat(_)) => return Err(error.into()),
            read => checked(read, "folder and records"),
        };
    let listed = checked(
        resolve_allowed_owners(&terminals.open_workspace_fn(), &chat_id),
        "terminals",
    )
    .map(|owners| terminals.list_for_owners(&owners));

    let mut version = DefaultHasher::new();
    listed
        .as_ref()
        .map(|listed| {
            listed
                .iter()
                .map(|terminal| {
                    (
                        &terminal.id,
                        &terminal.title,
                        format!("{:?}", terminal.owner),
                    )
                })
                .collect::<Vec<_>>()
        })
        .hash(&mut version);
    services
        .as_ref()
        .map(|services| {
            services
                .iter()
                .map(|service| (&service.connector, &service.name, service.state))
                .collect::<Vec<_>>()
        })
        .hash(&mut version);
    let version = format!(
        "{}:{:016x}",
        access
            .as_ref()
            .map_or("unchecked", |access| &access.version),
        version.finish()
    );

    let (folder, records) = match access {
        Some(access) => (
            Some(access.folder),
            Some(
                access
                    .records
                    .into_iter()
                    .map(|record| HandoverAccessRecord {
                        kind: record.kind,
                        id: record.id,
                        reference: record.reference,
                        title: record.title,
                    })
                    .collect(),
            ),
        ),
        None => (None, None),
    };
    Ok(HandoverAccessView {
        folder,
        records,
        terminals: listed.map(|listed| {
            listed
                .into_iter()
                .map(|terminal| HandoverTerminal {
                    running: matches!(terminal.status, TerminalStatus::Running),
                    id: terminal.id,
                    title: terminal.title,
                    shell_name: terminal.shell_name,
                })
                .collect()
        }),
        services,
        unknown: UNKNOWN
            .map(|(kind, sentence)| HandoverUnknown { kind, sentence })
            .into(),
        version,
    })
}

/// A part that can't be read says so and the rest is still returned. Only the kind of
/// part is logged: the error can hold a path or a name.
fn checked<T, E>(read: Result<T, E>, part: &'static str) -> Option<T> {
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

#[tauri::command]
fn chat_handover_access(
    handover_id: String,
    terminals: State<'_, Arc<TerminalRegistry>>,
    broker: State<'_, Arc<ReadBroker>>,
) -> Result<HandoverAccessView, BridgeFailure> {
    read_access(
        &terminals.open_workspace_fn(),
        &terminals,
        &broker,
        &handover_id,
    )
}

command_family![chat_handover_access: blocking];
